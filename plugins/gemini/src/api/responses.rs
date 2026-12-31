//! OpenAI's Responses API, which xAI has as well.

use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::Value;

use super::{answered, by_status, field, History, Refusal, Said, Steps, Turn, PRESERVE_ORDER};

pub const OPENAI: &str = "https://api.openai.com/v1/responses";
pub const XAI: &str = "https://api.x.ai/v1/responses";

pub fn headers(key: &str) -> Vec<(&'static str, String)> {
    vec![("Authorization", format!("Bearer {key}"))]
}

struct Request<'a>(History<'a>);

impl Serialize for Request<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(4))?;
        // The service keeps nothing, so its thoughts come along, sealed.
        let include = ["reasoning.encrypted_content"];
        if *PRESERVE_ORDER {
            map.serialize_entry("model", self.0.model)?;
            map.serialize_entry("store", &false)?;
            map.serialize_entry("include", &include)?;
            map.serialize_entry("input", &self.0)?;
        } else {
            map.serialize_entry("include", &include)?;
            map.serialize_entry("input", &self.0)?;
            map.serialize_entry("model", self.0.model)?;
            map.serialize_entry("store", &false)?;
        }
        map.end()
    }
}

pub fn request(model: &str, turns: &[Turn], question: &str) -> Vec<u8> {
    serde_json::to_vec(&Request(History {
        model,
        turns,
        question,
        steps: Steps::InputItems,
    }))
    .expect("a Responses request contains only JSON values")
}

pub fn said(value: &Value) -> Option<Said> {
    let output = value["output"].as_array()?;
    let status = value["status"].as_str()?;
    let text = output
        .iter()
        .filter(|o| o["type"] == "message")
        .filter_map(|o| o["content"].as_array())
        .flatten()
        .filter(|c| c["type"] == "output_text")
        .filter_map(|c| c["text"].as_str())
        .collect();
    let long = value["incomplete_details"]["reason"] == "max_output_tokens";
    Some(match answered(text, status != "completed", output) {
        Said::TooLong if !long => Said::Declined,
        said => said,
    })
}

/// The error's own word, and what it comes to.
pub fn refusal(status: u16, value: &Value) -> (String, Refusal) {
    // xAI has the code beside the message, and the message where OpenAI has them both.
    let error = &value["error"];
    let (code, text) = match error.as_str() {
        Some(text) => (field(value, "code"), text.to_ascii_lowercase()),
        None => (field(error, "code"), field(error, "message")),
    };
    let why = match (status, code.as_str()) {
        // xAI's answer to a wrong key.
        (400, _) if text.contains("api key") => Refusal::Key,
        (400, "context_length_exceeded") => Refusal::Talk,
        (429, "credit_balance_exhausted" | "insufficient_quota") => Refusal::Empty,
        (429, limit) if limit.ends_with("_limit_exceeded") && limit != "rate_limit_exceeded" => {
            Refusal::Spent
        }
        (403 | 429, _) if text.contains("credits") => Refusal::Empty,
        _ => by_status(status),
    };
    (code, why)
}
