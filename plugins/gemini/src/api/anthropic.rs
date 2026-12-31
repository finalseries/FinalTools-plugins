//! Anthropic's Messages API.

use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::Value;

use super::{answered, by_status, field, History, Refusal, Said, Steps, Turn, PRESERVE_ORDER};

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

#[derive(serde::Serialize)]
struct OutputConfig {
    effort: &'static str,
}

struct Request<'a>(History<'a>);

impl Serialize for Request<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(4))?;
        let config = OutputConfig { effort: "medium" };
        if *PRESERVE_ORDER {
            map.serialize_entry("model", self.0.model)?;
            map.serialize_entry("max_tokens", &MAX_TOKENS)?;
            map.serialize_entry("output_config", &config)?;
            map.serialize_entry("messages", &self.0)?;
        } else {
            map.serialize_entry("max_tokens", &MAX_TOKENS)?;
            map.serialize_entry("messages", &self.0)?;
            map.serialize_entry("model", self.0.model)?;
            map.serialize_entry("output_config", &config)?;
        }
        map.end()
    }
}

pub fn request(model: &str, turns: &[Turn], question: &str) -> Vec<u8> {
    serde_json::to_vec(&Request(History {
        model,
        turns,
        question,
        steps: Steps::AssistantContent,
    }))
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
