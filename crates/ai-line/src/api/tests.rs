use serde_json::json;

use super::*;

/// An answer of two pieces of text after a thought, as each service writes it, that ended as `whole` says.
fn body(who: Who, whole: bool) -> Value {
    match who {
        Who::Gemini => json!({"status": if whole { "completed" } else { "incomplete" }, "steps": [
            {"type": "thought", "signature": "abc"},
            {"type": "model_output", "content": [{"type": "text", "text": "因为"}, {"type": "text", "text": "散射。"}]},
        ]}),
        Who::Claude => {
            json!({"type": "message", "stop_reason": if whole { "end_turn" } else { "max_tokens" }, "content": [
                {"type": "thinking", "thinking": "", "signature": "abc"},
                {"type": "text", "text": "因为"}, {"type": "text", "text": "散射。"},
            ]})
        }
        Who::ChatGpt | Who::Grok => {
            let mut value = json!({"status": "completed", "incomplete_details": null, "output": [
                {"type": "reasoning", "id": "rs_1", "encrypted_content": "abc", "summary": []},
                {"type": "message", "role": "assistant", "content": [
                    {"type": "output_text", "text": "因为"}, {"type": "output_text", "text": "散射。"},
                ]},
            ]});
            if !whole {
                value["status"] = "incomplete".into();
                value["incomplete_details"] = json!({"reason": "max_output_tokens"});
            }
            value
        }
    }
}

fn read(who: Who, body: &Value) -> Result<Turn, Spoken> {
    answer(
        who,
        who.models()[0].id,
        "为什么",
        200,
        body.to_string().as_bytes(),
    )
}

/// What is asked after `turns`: the messages, as the service has them.
fn asked(who: Who, model: usize, turns: &[Turn]) -> Vec<Value> {
    let sent = request(who, who.models()[model].id, turns, "那晚霞呢", None);
    let sent: Value = serde_json::from_slice(&sent).unwrap();
    assert_eq!(sent["model"], who.models()[model].id);
    let list = if who == Who::Claude {
        "messages"
    } else {
        // Anthropic has nothing to switch off: it keeps no talk to go on with.
        assert_eq!(sent["store"], false);
        "input"
    };
    sent[list].as_array().unwrap().clone()
}

fn refused(who: Who, status: u16, body: Value) -> String {
    answer(
        who,
        who.models()[0].id,
        "q",
        status,
        body.to_string().as_bytes(),
    )
    .unwrap_err()
    .to_string()
}

#[test]
fn an_answer_is_all_that_the_model_wrote() {
    for who in Who::ALL {
        let whole = read(who, &body(who, true)).unwrap();
        assert_eq!((whole.answer.as_str(), whole.cut), ("因为散射。", false));
        assert!(read(who, &body(who, false)).unwrap().cut);
    }
}

#[test]
fn an_answer_without_a_text_says_why() {
    for who in Who::ALL {
        for (whole, word) in [(true, "没有回答"), (false, "长度上限")] {
            let mut value = body(who, whole);
            for list in ["steps", "content", "output"] {
                if let Some(items) = value[list].as_array_mut() {
                    items.truncate(1);
                }
            }
            let why = read(who, &value).unwrap_err();
            assert!(why.contains(word) && why.contains(who.name()), "{why}");
        }
        for odd in [json!([1]), json!({"status": "completed"}), Value::Null] {
            assert!(read(who, &odd).unwrap_err().contains("看不懂"));
        }
        assert!(answer(who, "", "q", 200, b"<html>").is_err());
    }
}

#[test]
fn what_claude_wrote_before_it_declined_is_not_an_answer() {
    let mut value = body(Who::Claude, true);
    value["stop_reason"] = "refusal".into();
    assert!(read(Who::Claude, &value).unwrap_err().contains("没有回答"));
}

#[test]
fn a_question_goes_with_what_was_said_and_thought_before() {
    for who in Who::ALL {
        let turns = [read(who, &body(who, true)).unwrap()];
        let list = asked(who, 0, &turns);
        let text = serde_json::to_string(&list).unwrap();
        let at = |what: &str| text.find(what).unwrap();
        assert!(at("为什么") < at("abc") && at("abc") < at("散射") && at("散射") < at("那晚霞呢"));
        // Another model, and another account, are told the words alone.
        let words = asked(who, 1, &turns);
        let mut forgot = turns.clone();
        forgot[0].forget_steps();
        assert_eq!(words, asked(who, 0, &forgot));
        let text = serde_json::to_string(&words).unwrap();
        assert!(words.len() == 3 && text.contains("因为散射。") && !text.contains("abc"));
    }
}

#[test]
fn google_keeps_the_steps_of_its_own_model_even_when_cut_short() {
    let who = Who::Gemini;
    let model = who.models()[0].id;
    let mut reply = body(who, false);
    reply["steps"][0]["extra"] = json!([null, {}, [], "", true, 1.5]);
    let mut turn = read(who, &reply).unwrap();
    assert!(turn.cut);
    turn.question = "問\n\"🌐\"\0".into();
    let mut other = turn.clone();
    other.model = who.models()[1].id.into();
    let mut forgot = turn.clone();
    forgot.forget_steps();

    // Other crates can enable serde_json's preserve_order. Spell out the plug-in's key order
    // for the messages we make, leaving the service's steps in their own order.
    let question =
        json!({"content": [{"text": turn.question, "type": "text"}], "type": "user_input"});
    let words = json!({"content": [{"text": turn.answer, "type": "text"}], "type": "model_output"});
    let expected = json!({"input": [
        question, reply["steps"][0], reply["steps"][1],
        question, words, question, words,
        {"content": [{"text": "", "type": "text"}], "type": "user_input"}
    ], "model": model, "store": false});
    let sent = request(who, model, &[turn, other, forgot], "", None);
    assert_eq!(serde_json::from_slice::<Value>(&sent).unwrap(), expected);
    assert_eq!(std::str::from_utf8(&sent).unwrap(), expected.to_string());
}

#[test]
fn messages_and_responses_keep_the_service_steps_and_repeat_the_same_request() {
    for who in [Who::Claude, Who::ChatGpt, Who::Grok] {
        let model = who.models()[0].id;
        let mut reply = body(who, false);
        let steps = if who == Who::Claude {
            "content"
        } else {
            "output"
        };
        reply[steps][0]["extra"] = json!({"z": [null, {}, 1.5], "a": "原樣\n\0"});
        let mut turn = read(who, &reply).unwrap();
        turn.question = "問\n\"🌐\"\0".into();
        let mut other = turn.clone();
        other.model = who.models()[1].id.into();
        let mut forgot = turn.clone();
        forgot.forget_steps();

        // Only the objects we make have sorted keys. The steps above deliberately do not
        // when serde_json's preserve_order is enabled.
        let user = json!({"content": turn.question, "role": "user"});
        let words = json!({"content": turn.answer, "role": "assistant"});
        let last = json!({"content": "\\\t新問題", "role": "user"});
        let expected = if who == Who::Claude {
            json!({
                "max_tokens": 16000,
                "messages": [user, {"content": reply["content"], "role": "assistant"},
                    user, words, user, words, last],
                "model": model, "output_config": {"effort": "medium"}
            })
        } else {
            json!({
                "include": ["reasoning.encrypted_content"],
                "input": [user, reply["output"][0], reply["output"][1],
                    user, words, user, words, last],
                "model": model, "store": false
            })
        };
        let turns = [turn, other, forgot];
        let sent = request(who, model, &turns, "\\\t新問題", None);
        assert_eq!(serde_json::from_slice::<Value>(&sent).unwrap(), expected);
        assert_eq!(sent, expected.to_string().as_bytes());
        assert_eq!(request(who, model, &turns, "\\\t新問題", None), sent);
    }
}

#[test]
fn a_key_goes_where_each_looks_for_it() {
    for (who, name, value) in [
        (Who::Gemini, "x-goog-api-key", "k"),
        (Who::Claude, "x-api-key", "k"),
        (Who::ChatGpt, "Authorization", "Bearer k"),
        (Who::Grok, "Authorization", "Bearer k"),
    ] {
        let headers = headers(who, "k");
        assert!(headers.iter().any(|h| h.name == name && h.value == value));
        assert!(headers.iter().any(|h| h.name == "Content-Type"));
    }
}

#[test]
fn a_wrong_key_is_told_in_every_form_there_is() {
    // As they came on 2026-12-24 and 25.
    for (who, status, body) in [
        (
            Who::Gemini,
            400,
            json!([{"error": {"code": 400, "message": "API key not valid. Please pass a valid API key.", "status": "INVALID_ARGUMENT"}}]),
        ),
        (
            Who::Gemini,
            401,
            json!({"error": {"code": "authentication", "message": "The API key is missing, invalid, or expired."}}),
        ),
        (
            Who::Claude,
            401,
            json!({"type": "error", "error": {"type": "authentication_error", "message": "invalid x-api-key"}}),
        ),
        (
            Who::ChatGpt,
            401,
            json!({"error": {"code": "invalid_api_key", "message": "Incorrect API key provided", "type": "invalid_request_error"}}),
        ),
        (
            Who::Grok,
            400,
            json!({"code": "invalid-argument", "error": "Incorrect API key provided."}),
        ),
    ] {
        let why = refused(who, status, body);
        assert!(
            why.contains("密钥无效") && why.contains(who.name()),
            "{why}"
        );
    }
}

#[test]
fn what_costs_money_is_told_from_what_takes_a_minute() {
    let google = |code: &str, message: &str| json!({"error": {"code": code, "message": message}});
    let claude = |message: &str, code: &str| json!({"error": {"type": "x", "message": message, "details": {"error_code": code}}});
    let xai = |message: &str| json!({"code": "x", "error": message});
    for (who, status, body, word) in [
        (Who::Gemini, 429, google("quota_exceeded", "x"), "额度用完"),
        (
            Who::Gemini,
            429,
            google("rate_limit_exceeded", "x"),
            "一分钟",
        ),
        (
            Who::Gemini,
            429,
            google("", "Quota exceeded, limit: 0"),
            "付费",
        ),
        (
            Who::Claude,
            400,
            claude("Your credit balance is too low", ""),
            "充值",
        ),
        (Who::Claude, 402, claude("", ""), "充值"),
        (
            Who::Claude,
            400,
            claude("You have reached your API usage limits: x", ""),
            "提高额度",
        ),
        (
            Who::Claude,
            429,
            claude("", "enforced_spend_limit_reached"),
            "提高额度",
        ),
        (Who::Claude, 429, claude("", ""), "一分钟"),
        (Who::Claude, 529, claude("", ""), "太忙"),
        (
            Who::ChatGpt,
            429,
            google("credit_balance_exhausted", ""),
            "充值",
        ),
        (Who::ChatGpt, 429, google("insufficient_quota", ""), "充值"),
        (
            Who::ChatGpt,
            429,
            google("project_spend_limit_exceeded", ""),
            "提高额度",
        ),
        (
            Who::ChatGpt,
            429,
            google("rate_limit_exceeded", ""),
            "一分钟",
        ),
        (Who::ChatGpt, 404, google("model_not_found", ""), "换一个"),
        (
            Who::ChatGpt,
            400,
            google("context_length_exceeded", ""),
            "对话太长",
        ),
        (
            Who::Grok,
            403,
            xai("Your team doesn't have any credits yet"),
            "充值",
        ),
        (Who::Grok, 403, xai("blocked"), "拒绝"),
        (Who::Grok, 429, xai("Too many requests"), "一分钟"),
    ] {
        let why = refused(who, status, body.clone());
        assert!(why.contains(word), "{who:?} {status} {body}: {why}");
    }
}

#[test]
fn a_refusal_never_shows_the_services_own_words() {
    let other = json!({"error": {"code": "invalid_request", "message": "secret"}});
    let why = refused(Who::Gemini, 400, other);
    assert_eq!(why, "Gemini 不接受这个请求（400，invalid_request）");
    for who in Who::ALL {
        for status in 400..600 {
            for body in [
                json!({"error": {"code": "a b", "type": "a b", "message": "secret"}}),
                json!({"code": "a b", "error": "secret"}),
                json!("secret"),
            ] {
                assert!(!refused(who, status, body).contains("secret"));
            }
        }
        assert!(answer(who, "", "q", 418, b"secret")
            .unwrap_err()
            .contains("（418）"));
    }
}

#[test]
fn a_key_can_be_a_header() {
    assert!(key_ok("AIza-abcdefg"));
    for bad in ["", "short", "with a space", "密钥密钥密钥", "line\nbreak"] {
        assert!(!key_ok(bad), "{bad}");
    }
}

#[test]
fn every_refusal_is_in_english_too() {
    lang::with(lang::Lang::En, || {
        for who in Who::ALL {
            for status in [400, 401, 402, 403, 404, 413, 429, 500] {
                let why = answer(who, "m", "q", status, b"{}").unwrap_err();
                assert!(!lang::has_chinese(&why), "{why}");
            }
            let why = answer(who, "m", "q", 200, b"?").unwrap_err();
            assert!(!lang::has_chinese(&why), "{why}");
        }
        let odd = answer(Who::Claude, "m", "q", 418, b"{}").unwrap_err();
        assert!(
            odd.starts_with("Claude didn’t accept this request (418"),
            "{odd}"
        );
    });
}

#[test]
fn a_picture_goes_with_its_question_as_each_service_takes_it() {
    let shot = Shot::new(1, crate::shot::tests::picked());
    let data = "data:image/png;base64,Zm9vYg==";
    for (who, list, picture, text) in [
        (
            Who::Gemini,
            "input",
            json!({"type": "image", "mime_type": "image/png", "data": "Zm9vYg=="}),
            "text",
        ),
        (
            Who::Claude,
            "messages",
            json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "Zm9vYg=="}}),
            "text",
        ),
        (
            Who::ChatGpt,
            "input",
            json!({"type": "input_image", "image_url": data}),
            "input_text",
        ),
        (
            Who::Grok,
            "input",
            json!({"type": "input_image", "image_url": data}),
            "input_text",
        ),
    ] {
        let model = who.models()[0].id;
        let mut before = Turn::plain("before".into(), "answer".into(), model.into());
        before.pictured = true;
        let sent = request(who, model, &[before], "q", Some(&shot));
        let sent: Value = serde_json::from_slice(&sent).unwrap();
        let said = sent[list].as_array().unwrap();
        assert!(said[0]["content"]
            .to_string()
            .contains("You cannot see it now"));
        let last = &said[said.len() - 1]["content"];
        assert_eq!(last[0], picture);
        assert_eq!(last[1]["type"], text);
        assert!(last[1]["text"]
            .as_str()
            .unwrap()
            .ends_with("</screen>\n\nq"));
    }
}
