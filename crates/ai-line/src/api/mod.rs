//! What is asked of the services with the person's own key, and what their answers mean.
//!
//! Each has a module with how it is asked and how it answers; what is said to the person is here, and the same for all.

mod anthropic;
mod google;
mod responses;

pub use anthropic::parts;

use ft_plugin_guest::core::protocol::Header;
use lang::{tr, trf, Spoken, Text};
use serde::ser::SerializeSeq;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::borrow::Cow;
use std::sync::Arc;

use crate::shot::{Asked, Shot};
use crate::who::Who;

/// A question that was answered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    pub question: String,
    pub answer: String,
    /// The answer was cut short.
    pub cut: bool,
    pub model: String,
    /// What was pointed at for it. That was on the screen for a moment, and is not kept.
    #[serde(skip)]
    pub shot: Option<Arc<Shot>>,
    /// Something was.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pictured: bool,
    /// What the model did, as the service sent it: it is to have its own thoughts back with the next question.
    #[serde(skip)]
    steps: Vec<Value>,
}

impl Turn {
    /// One whose words are all there is.
    pub fn plain(question: String, answer: String, model: String) -> Turn {
        Turn {
            question,
            answer,
            cut: false,
            model,
            shot: None,
            pictured: false,
            steps: Vec::new(),
        }
    }

    /// The same, asked with what `asked` was asked with.
    pub fn about(mut self, asked: &Asked) -> Turn {
        (self.shot, self.pictured) = (asked.shot.clone(), asked.pictured);
        self
    }

    /// Leaves the words alone: the thoughts are good only for the account they were made with.
    pub fn forget_steps(&mut self) {
        self.steps.clear();
    }

    /// The thoughts, when they are `model`'s: another's mean nothing to it.
    fn steps_for(&self, model: &str) -> Option<&[Value]> {
        (self.model == model && !self.steps.is_empty()).then_some(&self.steps)
    }
}

/// What a service said.
#[derive(Debug, PartialEq)]
enum Said {
    Answer {
        text: String,
        cut: bool,
        steps: Vec<Value>,
    },
    /// It came to its limit before it wrote a word.
    TooLong,
    /// It would not answer, or gave nothing and no reason.
    Declined,
}

/// Why a service took no question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refusal {
    Key,
    /// The model is only for accounts that pay.
    Unpaid,
    /// What was paid ahead is used up.
    Empty,
    /// A limit that no short wait clears.
    Spent,
    Fast,
    Denied,
    NoModel,
    /// The talk is longer than the model reads.
    Talk,
    Busy,
    Other,
}

/// A key goes into an HTTP header, so it is printable ASCII without spaces.
pub fn key_ok(key: &str) -> bool {
    (8..=512).contains(&key.len()) && key.bytes().all(|b| (0x21..0x7f).contains(&b))
}

/// Why `key` cannot be one for `who`.
pub fn key_fault(who: Who, key: &str) -> Option<Spoken> {
    match Who::of_key(key) {
        Some(other) if other != who => Some(Spoken::of(|| trf!(
            "这是 {}；这里要填 {}",
            "This looks like your {}. Enter your {} here instead.",
            other.key_name(),
            who.key_name()
        ))),
        _ if key_ok(key) => None,
        _ => Some(Text::new(
            "这不像一个密钥：不能有空格和中文，至少 8 个字符",
            "This doesn’t look like an API key. A key has at least 8 characters, no spaces, and only English letters, numbers, and symbols."
        ).into()),
    }
}

pub fn endpoint(who: Who) -> &'static str {
    match who {
        Who::Gemini => google::ENDPOINT,
        Who::Claude => anthropic::ENDPOINT,
        Who::ChatGpt => responses::OPENAI,
        Who::Grok => responses::XAI,
    }
}

pub fn headers(who: Who, key: &str) -> Vec<Header> {
    let own = match who {
        Who::Gemini => google::headers(key),
        Who::Claude => anthropic::headers(key),
        Who::ChatGpt | Who::Grok => responses::headers(key),
    };
    own.into_iter()
        .chain([("Content-Type", "application/json".to_string())])
        .map(|(name, value)| Header {
            name: name.into(),
            value,
        })
        .collect()
}

// As with Google, keep the standalone plug-in's sorted keys for the objects we
// make, and write the service's steps in their own order.
#[derive(Serialize)]
struct Message<T> {
    content: T,
    role: &'static str,
}

fn message<T>(role: &'static str, content: T) -> Message<T> {
    Message { content, role }
}

enum Steps {
    AssistantContent,
    InputItems,
}

/// What is said for a turn whose picture is not there any more.
pub const UNSEEN: &str = "(I pointed at a part of my screen here. You cannot see it now.)\n";

/// The words of a question, and the picture that goes with them.
fn said_of<'a>(
    question: &'a str,
    shot: Option<&'a Shot>,
    pictured: bool,
) -> (Cow<'a, str>, Option<&'a str>) {
    match shot {
        Some(shot) => (shot.asked(question).into(), Some(shot.coded())),
        None if pictured => (format!("{UNSEEN}{question}").into(), None),
        None => (question.into(), None),
    }
}

/// What the person said: a text, or a picture and a text.
#[derive(Serialize)]
#[serde(untagged)]
enum Content<'a> {
    Text(Cow<'a, str>),
    Parts([Value; 2]),
}

struct History<'a> {
    model: &'a str,
    turns: &'a [Turn],
    question: &'a str,
    shot: Option<&'a Shot>,
    steps: Steps,
}

impl History<'_> {
    fn content<'a>(
        &self,
        question: &'a str,
        shot: Option<&'a Shot>,
        pictured: bool,
    ) -> Content<'a> {
        let (text, picture) = said_of(question, shot, pictured);
        let Some(picture) = picture else {
            return Content::Text(text);
        };
        Content::Parts(match self.steps {
            Steps::AssistantContent => anthropic::parts(&text, picture),
            Steps::InputItems => responses::parts(&text, picture),
        })
    }
}

impl Serialize for History<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(None)?;
        for turn in self.turns {
            let asked = self.content(&turn.question, turn.shot.as_deref(), turn.pictured);
            seq.serialize_element(&message("user", asked))?;
            match (turn.steps_for(self.model), &self.steps) {
                (None, _) => seq.serialize_element(&message("assistant", &turn.answer))?,
                (Some(steps), Steps::AssistantContent) => {
                    seq.serialize_element(&message("assistant", steps))?;
                }
                (Some(steps), Steps::InputItems) => {
                    for step in steps {
                        seq.serialize_element(step)?;
                    }
                }
            }
        }
        let asked = self.content(self.question, self.shot, false);
        seq.serialize_element(&message("user", asked))?;
        seq.end()
    }
}

/// The body that asks `question` after `turns`. The service is asked to keep nothing, so all that was said goes along.
pub fn request(
    who: Who,
    model: &str,
    turns: &[Turn],
    question: &str,
    shot: Option<&Shot>,
) -> Vec<u8> {
    match who {
        Who::Gemini => google::request(model, turns, question, shot),
        Who::Claude => anthropic::request(model, turns, question, shot),
        Who::ChatGpt | Who::Grok => responses::request(model, turns, question, shot),
    }
}

/// What an answer comes to, or why there is none, in the person's words.
pub fn answer(
    who: Who,
    model: &str,
    question: &str,
    status: u16,
    body: &[u8],
) -> Result<Turn, Spoken> {
    let name = who.name();
    let value: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    if status != 200 {
        return Err(Spoken::of(|| refused(who, status, &value)));
    }
    let said = match who {
        Who::Gemini => google::said(&value),
        Who::Claude => anthropic::said(&value),
        Who::ChatGpt | Who::Grok => responses::said(&value),
    };
    match said {
        None => Err(Spoken::of(|| {
            trf!(
            "看不懂 {name} 的回答：接口可能改了，等插件更新",
            "Couldn’t read the answer from {name}. Its API may have changed. Look for an update to this extension."
        )
        })),
        Some(Said::TooLong) => Err(Spoken::of(|| {
            trf!(
            "{name} 想得太久，没写出回答就到了长度上限；把问题问得小一点",
            "{name} reached its length limit before it wrote an answer. Try a smaller question."
        )
        })),
        Some(Said::Declined) => Err(Spoken::of(|| {
            trf!(
            "{name} 没有回答：可能被它的内容审查拦下，换个说法再试",
            "{name} didn’t answer. Its content filter may have blocked the question. Try different wording."
        )
        })),
        Some(Said::Answer { text, cut, steps }) => Ok(Turn {
            question: question.into(),
            answer: text,
            cut,
            model: model.into(),
            shot: None,
            pictured: false,
            steps,
        }),
    }
}

fn answered(text: String, cut: bool, steps: &[Value]) -> Said {
    match (text.trim().is_empty(), cut) {
        (false, _) => Said::Answer {
            text,
            cut,
            steps: steps.to_vec(),
        },
        (true, true) => Said::TooLong,
        (true, false) => Said::Declined,
    }
}

/// What a status other than 200 means. The service's own prose is read but never shown: it can hold part of the key.
fn refused(who: Who, status: u16, value: &Value) -> String {
    let (word, why) = match who {
        Who::Gemini => google::refusal(status, value),
        Who::Claude => anthropic::refusal(status, value),
        Who::ChatGpt | Who::Grok => responses::refusal(status, value),
    };
    let name = who.name();
    let site = who
        .keys()
        .trim_start_matches("https://")
        .split('/')
        .next()
        .unwrap_or_default();
    match why {
        Refusal::Key => {
            trf!(
                "{name} 说这个密钥无效；刚建立的密钥要等一分钟左右才能用，不然就到设置里更换",
                "{name} says this key isn’t valid. A new key takes about a minute to work. If it still doesn’t, replace it in Settings."
            )
        }
        Refusal::Unpaid => {
            trf!(
                "这个密钥的项目没开通付费，用不了这个模型：换一个模型，或到 {site} 开通",
                "This model requires billing, which isn’t set up for your key’s project. Choose another model, or set up billing at {site}."
            )
        }
        Refusal::Empty => {
            trf!(
                "{name} 的 API 余额用完了，到 {site} 充值后再问；它和网页版的订阅是分开的",
                "You’ve used up your {name} API credits. Add more at {site}, then ask again. A subscription to the {name} app doesn’t include them."
            )
        }
        Refusal::Spent => trf!(
            "额度用完了：过一阵再问，换一个模型，或到 {site} 提高额度",
            "You’ve reached your usage limit. Ask again later, choose another model, or raise the limit at {site}."
        ),
        Refusal::Fast => tr!(
            "问得太快或额度用完了，过一分钟再问",
            "You’re asking too quickly or have reached your usage limit. Ask again in a minute."
        ).into(),
        Refusal::Denied => trf!(
            "{name} 拒绝了这个密钥：权限不够，或所在地区不支持",
            "{name} refused this key. It may not have permission, or your region may not be supported."
        ),
        Refusal::NoModel => tr!(
            "这个密钥用不了选的模型，到设置里换一个再问",
            "This key can’t use the chosen model. Choose another one in Settings, then ask again."
        ).into(),
        Refusal::Talk => tr!(
            "对话太长，超过了模型能读的长度：开新对话再问",
            "This chat is too long for the model to read. Start a new chat, then ask again."
        ).into(),
        Refusal::Busy => trf!(
            "{name} 暂时出错或太忙，稍后再问",
            "{name} is busy or having a problem. Ask again later."
        ),
        Refusal::Other => {
            let plain = |c: char| c.is_ascii_lowercase() || c == '_' || c == '-';
            let shown = !word.is_empty() && word.len() <= 40 && word.chars().all(plain);
            let word = if shown {
                trf!("，{word}", ", {word}")
            } else {
                String::new()
            };
            trf!(
                "{name} 不接受这个请求（{status}{word}）",
                "{name} didn’t accept this request ({status}{word})."
            )
        }
    }
}

/// A field of an error, in lower case; empty when it is not there or no text.
fn field(error: &Value, name: &str) -> String {
    error[name]
        .as_str()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// What a status says by itself, where a service has no more to say.
fn by_status(status: u16) -> Refusal {
    match status {
        401 => Refusal::Key,
        402 => Refusal::Empty,
        403 => Refusal::Denied,
        404 => Refusal::NoModel,
        413 => Refusal::Talk,
        429 => Refusal::Fast,
        500..=599 => Refusal::Busy,
        _ => Refusal::Other,
    }
}

#[cfg(test)]
mod tests;
