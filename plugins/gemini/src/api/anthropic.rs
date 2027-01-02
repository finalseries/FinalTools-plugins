//! Anthropic's Messages API.

use serde::Serialize;
use serde_json::{json, Value};

use super::{answered, by_status, field, History, Refusal, Said, Steps, Turn};
use crate::shot::Shot;

pub const ENDPOINT: &str = "https://api.anthropic.com/v1/messages";
/// The shape of the request and the answer this module knows.
const VERSION: &str = "2026-10-21";
/// What a model may think and write for one answer: as much as comes well within the time the host waits.
const MAX_TOKENS: u32 = 16_000;

pub fn headers(key: &str) -> Vec<(&'static str, String)> {
    vec![
        ("x-api-key", key.into()),
        ("anthropic-version", VERSION.into()),
    ]
}

#[derive(Serialize)]
struct OutputConfig {
    effort: &'static str,
}

#[derive(Serialize)]
struct Request<'a> {
    max_tokens: u32,
    messages: History<'a>,
    model: &'a str,
    output_config: OutputConfig,
}

/// Claude Code takes the same.
pub fn parts(text: &str, picture: &str) -> [Value; 2] {
    let source = json!({"type": "base64", "media_type": "image/png", "data": picture});
    [
        json!({"type": "image", "source": source}),
        json!({"type": "text", "text": text}),
    ]
}

pub fn request(model: &str, turns: &[Turn], question: &str, shot: Option<&Shot>) -> Vec<u8> {
    serde_json::to_vec(&Request {
        max_tokens: MAX_TOKENS,
        messages: History {
            model,
            turns,
            question,
            shot,
            steps: Steps::AssistantContent,
        },
        model,
        output_config: OutputConfig { effort: "medium" },
    })
    .expect("an Anthropic request contains only JSON values")
}

pub fn said(value: &Value) -> Option<Said> {
    let content = value["content"].as_array()?;
    let stop = value["stop_reason"].as_str()?;
    // What was written until then is not to be used.
    if stop == "refusal" {
        return Some(Said::Declined);
    }
    let text = content
        .iter()
        .filter(|c| c["type"] == "text")
        .filter_map(|c| c["text"].as_str())
        .collect();
    Some(answered(text, stop != "end_turn", content))
}

/// The error's own word, and what it comes to.
pub fn refusal(status: u16, value: &Value) -> (String, Refusal) {
    let error = &value["error"];
    let text = field(error, "message");
    let why = match status {
        // Both the account's credit and a limit the person set are told in words alone.
        400 if text.contains("credit balance") => Refusal::Empty,
        400 if text.contains("usage limits") => Refusal::Spent,
        400 if text.contains("prompt is too long") => Refusal::Talk,
        429 if field(&error["details"], "error_code") == "enforced_spend_limit_reached" => {
            Refusal::Spent
        }
        _ => by_status(status),
    };
    (field(error, "type"), why)
}
