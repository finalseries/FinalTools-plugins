//! What is asked of Google's Gemini API, and what its answers mean.

use ft_plugin_guest::core::protocol::Header;
use serde_json::{json, Value};

pub const ENDPOINT: &str = "https://generativelanguage.googleapis.com/v1beta/interactions";
/// The shape of Google's request and answer this module knows.
const REVISION: &str = "2026-05-20";

pub struct Model {
    pub id: &'static str,
    pub name: &'static str,
    /// Google's price list of December 2026.
    pub price: &'static str,
}

/// The first is the one to begin with.
pub const MODELS: [Model; 3] = [
    Model {
        id: "gemini-helium",
        name: "Gemini Helium",
        price: "有免费额度；付费时每百万 token 输入 US$1.50、输出 US$7.50",
    },
    Model {
        id: "gemini-3.5-flash-lite",
        name: "Gemini 3.5 Flash-Lite（快、便宜）",
        price: "有免费额度；付费时每百万 token 输入 US$0.30、输出 US$2.50",
    },
    Model {
        id: "gemini-4-neon",
        name: "Gemini Neon（更强，只能付费）",
        price: "没有免费额度，密钥的项目要先开通付费；每百万 token 输入 US$3、输出 US$15",
    },
];

/// The model of that id, or the one to begin with when it is no longer offered.
pub fn model(id: &str) -> &'static Model {
    MODELS.iter().find(|m| m.id == id).unwrap_or(&MODELS[0])
}

/// A question that was answered.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub question: String,
    pub answer: String,
    /// The answer was cut short.
    pub cut: bool,
    pub model: &'static str,
    /// What the model did, as Google sent it: it is to have its own thoughts back with the next question.
    steps: Vec<Value>,
}

/// A key goes into an HTTP header, so it is printable ASCII without spaces.
pub fn key_ok(key: &str) -> bool {
    (8..=512).contains(&key.len()) && key.bytes().all(|b| (0x21..0x7f).contains(&b))
}

pub fn headers(key: &str) -> Vec<Header> {
    let header = |name: &str, value: &str| Header {
        name: name.into(),
        value: value.into(),
    };
    vec![
        header("Content-Type", "application/json"),
        header("x-goog-api-key", key),
        header("Api-Revision", REVISION),
    ]
}

/// The body that asks `question` after `turns`. Google keeps nothing of it, so all that was said goes along.
pub fn request(model: &str, turns: &[Turn], question: &str) -> Vec<u8> {
    let said =
        |kind: &str, text: &str| json!({"type": kind, "content": [{"type": "text", "text": text}]});
    let mut input = Vec::new();
    for turn in turns {
        input.push(said("user_input", &turn.question));
        // Another model's thoughts mean nothing to this one.
        if turn.model == model {
            input.extend(turn.steps.iter().cloned());
        } else {
            input.push(said("model_output", &turn.answer));
        }
    }
    input.push(said("user_input", question));
    json!({"model": model, "store": false, "input": input})
        .to_string()
        .into_bytes()
}

/// What an answer comes to, or why there is none, in the person's words.
pub fn answer(
    model: &'static str,
    question: &str,
    status: u16,
    body: &[u8],
) -> Result<Turn, String> {
    if status != 200 {
        return Err(refusal(status, body));
    }
    const UNREADABLE: &str = "看不懂 Gemini 的回答：接口可能改了，等插件更新";
    let value: Value = serde_json::from_slice(body).map_err(|_| UNREADABLE)?;
    let steps = value["steps"].as_array().ok_or(UNREADABLE)?;
    let texts = steps
        .iter()
        .filter(|s| s["type"] == "model_output")
        .filter_map(|s| s["content"].as_array())
        .flatten()
        .filter(|c| c["type"] == "text")
        .filter_map(|c| c["text"].as_str());
    let text: String = texts.collect();
    let state = value["status"].as_str().unwrap_or_default();
    if text.trim().is_empty() {
        return Err(match state {
            "incomplete" => "Gemini 想得太久，没写出回答就到了长度上限；把问题问得小一点",
            _ => "Gemini 没有回答：可能被 Google 的内容审查拦下，换个说法再试",
        }
        .into());
    }
    Ok(Turn {
        question: question.into(),
        answer: text,
        cut: state != "completed",
        model,
        steps: steps.clone(),
    })
}

/// What a status other than 200 means. Google's own prose is read but never shown: it can hold part of the key.
fn refusal(status: u16, body: &[u8]) -> String {
    let value: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    // What is refused before it reaches the models comes in an older form: in a list, with a number for its code.
    let error = &value.get(0).unwrap_or(&value)["error"];
    let field = |name: &str| error[name].as_str().unwrap_or_default().to_string();
    let word = [field("code"), field("status")]
        .into_iter()
        .find(|w| !w.is_empty())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let text = field("message").to_ascii_lowercase();
    const KEY: &str = "Gemini 说这个密钥无效；刚建立的密钥要等一分钟左右才能用，不然就更换密钥";
    const UNPAID: &str =
        "这个密钥的 Google 项目没开通付费，用不了这个模型：换一个模型，或到 aistudio.google.com 开通";
    match (status, word.as_str()) {
        (401, _) => KEY.into(),
        (400, _) if text.contains("api key") => KEY.into(),
        (400, "failed_precondition") => UNPAID.into(),
        (402, _) => "Gemini 账户预付的余额用完了，到 aistudio.google.com 充值后再问".into(),
        (403, _) => "Gemini 拒绝了这个密钥：权限不够，或所在地区不支持".into(),
        (404, _) => "这个密钥用不了选的模型，换一个模型再问".into(),
        // Without billing the limit is nought, which no wait clears.
        (429, _) if text.contains("limit: 0") => UNPAID.into(),
        (429, "quota_exceeded") => {
            "今天的额度用完了：明天再问，换一个模型，或到 aistudio.google.com 提高额度".into()
        }
        (429, _) => "问得太快或额度用完了，过一分钟再问".into(),
        (500..=599, _) => "Gemini 暂时出错或太忙，稍后再问".into(),
        _ => {
            let plain = |c: char| c.is_ascii_lowercase() || c == '_';
            let name = !word.is_empty() && word.len() <= 40 && word.chars().all(plain);
            let name = if name {
                format!("，{word}")
            } else {
                String::new()
            };
            format!("Gemini 不接受这个请求（{status}{name}）")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELIUM: &str = MODELS[0].id;

    fn body(status: &str) -> Value {
        json!({"object": "interaction", "status": status, "steps": [
            {"type": "thought", "signature": "abc"},
            {"type": "model_output", "content": [{"type": "text", "text": "因为"}, {"type": "text", "text": "散射。"}]},
        ]})
    }

    fn turn(status: &str) -> Turn {
        let body = body(status).to_string();
        answer(HELIUM, "为什么", 200, body.as_bytes()).unwrap()
    }

    #[test]
    fn an_answer_is_all_that_the_model_wrote() {
        let whole = turn("completed");
        assert_eq!((whole.answer.as_str(), whole.cut), ("因为散射。", false));
        assert!(turn("incomplete").cut);
    }

    #[test]
    fn an_answer_without_a_text_says_so() {
        for body in [
            json!({"status": "completed", "steps": []}),
            json!({"status": "incomplete", "steps": [{"type": "thought"}]}),
            json!({"status": "completed"}),
            json!([1]),
        ] {
            assert!(answer(HELIUM, "q", 200, body.to_string().as_bytes()).is_err());
        }
        assert!(answer(HELIUM, "q", 200, b"<html>").is_err());
    }

    #[test]
    fn a_question_goes_with_what_was_said_before() {
        let turns = [turn("completed")];
        let sent: Value = serde_json::from_slice(&request(HELIUM, &turns, "那晚霞呢")).unwrap();
        assert_eq!(sent["model"], HELIUM);
        assert_eq!(sent["store"], false);
        let input = sent["input"].as_array().unwrap();
        let kinds: Vec<_> = input.iter().map(|s| s["type"].as_str().unwrap()).collect();
        assert_eq!(
            kinds,
            ["user_input", "thought", "model_output", "user_input"]
        );
        assert_eq!(input[1]["signature"], "abc");
        assert_eq!(input[3]["content"][0]["text"], "那晚霞呢");
    }

    #[test]
    fn another_model_is_told_the_words_alone() {
        let turns = [turn("completed")];
        let sent: Value = serde_json::from_slice(&request(MODELS[1].id, &turns, "q")).unwrap();
        let input = sent["input"].as_array().unwrap();
        assert_eq!(input.len(), 3);
        assert_eq!(input[1]["content"][0]["text"], "因为散射。");
    }

    #[test]
    fn a_wrong_key_is_told_in_both_forms_google_has() {
        // As it came on 2026-12-24.
        let old = br#"[{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT"}}]"#;
        let new = br#"{"error":{"code":"authentication","message":"The API key is missing, invalid, or expired."}}"#;
        assert!(refusal(400, old).contains("密钥无效"));
        assert!(refusal(401, new).contains("密钥无效"));
    }

    #[test]
    fn a_refusal_never_shows_googles_own_words() {
        let error = |code: &str, message: &str| {
            json!({"error": {"code": code, "message": message}})
                .to_string()
                .into_bytes()
        };
        let quota = refusal(429, &error("quota_exceeded", "x"));
        assert!(quota.contains("今天"));
        assert!(refusal(429, &error("rate_limit_exceeded", "x")).contains("一分钟"));
        assert!(refusal(429, &error("", "Quota exceeded, limit: 0")).contains("付费"));
        let other = refusal(400, &error("invalid_request", "secret"));
        assert_eq!(other, "Gemini 不接受这个请求（400，invalid_request）");
        assert_eq!(refusal(418, b"secret"), "Gemini 不接受这个请求（418）");
        for status in 400..600 {
            assert!(!refusal(status, &error("a b", "secret")).contains("secret"));
        }
    }

    #[test]
    fn a_key_can_be_a_header() {
        assert!(key_ok("AIza-abcdefg"));
        for bad in ["", "short", "with a space", "密钥密钥密钥", "line\nbreak"] {
            assert!(!key_ok(bad), "{bad}");
        }
    }
}
