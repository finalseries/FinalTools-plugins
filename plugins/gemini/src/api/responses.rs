//! OpenAI's Responses API, which xAI has as well.

use serde_json::{json, Value};

use super::{answered, by_status, field, Refusal, Said, Turn};

pub const OPENAI: &str = "https://api.openai.com/v1/responses";
pub const XAI: &str = "https://api.x.ai/v1/responses";

pub fn headers(key: &str) -> Vec<(&'static str, String)> {
    vec![("Authorization", format!("Bearer {key}"))]
}

pub fn request(model: &str, turns: &[Turn], question: &str) -> Value {
    let mut input = Vec::new();
    for turn in turns {
        input.push(json!({"role": "user", "content": turn.question}));
        match turn.steps_for(model) {
            Some(steps) => input.extend(steps.iter().cloned()),
            None => input.push(json!({"role": "assistant", "content": turn.answer})),
        }
    }
    input.push(json!({"role": "user", "content": question}));
    json!({
        "model": model,
        "store": false,
        // The service keeps nothing, so its thoughts come along, sealed.
        "include": ["reasoning.encrypted_content"],
        "input": input,
    })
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
