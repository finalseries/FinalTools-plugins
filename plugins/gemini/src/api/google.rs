//! Google's Gemini API, by its Interactions.

use serde::Serialize;
use serde_json::Value;

use super::{answered, by_status, field, Refusal, Said, Turn};

pub const ENDPOINT: &str = "https://generativelanguage.googleapis.com/v1beta/interactions";
/// The shape of Google's request and answer this module knows.
const REVISION: &str = "2026-05-20";

pub fn headers(key: &str) -> Vec<(&'static str, String)> {
    vec![
        ("x-goog-api-key", key.into()),
        ("Api-Revision", REVISION.into()),
    ]
}

// Match the sorted JSON keys of the standalone plug-in. Borrow the history to write each step as received.
#[derive(Serialize)]
struct Request<'a> {
    input: Vec<Input<'a>>,
    model: &'a str,
    store: bool,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Input<'a> {
    Message {
        content: [Text<'a>; 1],
        r#type: &'static str,
    },
    Step(&'a Value),
}

#[derive(Serialize)]
struct Text<'a> {
    text: &'a str,
    r#type: &'static str,
}

fn message<'a>(kind: &'static str, text: &'a str) -> Input<'a> {
    Input::Message {
        content: [Text {
            text,
            r#type: "text",
        }],
        r#type: kind,
    }
}

pub fn request(model: &str, turns: &[Turn], question: &str) -> Vec<u8> {
    let mut input = Vec::with_capacity(2 * turns.len() + 1);
    for turn in turns {
        input.push(message("user_input", &turn.question));
        match turn.steps_for(model) {
            Some(steps) => input.extend(steps.iter().map(Input::Step)),
            None => input.push(message("model_output", &turn.answer)),
        }
    }
    input.push(message("user_input", question));
    serde_json::to_vec(&Request {
        input,
        model,
        store: false,
    })
    .expect("a Google request contains only JSON values")
}

pub fn said(value: &Value) -> Option<Said> {
    let steps = value["steps"].as_array()?;
    let text = steps
        .iter()
        .filter(|s| s["type"] == "model_output")
        .filter_map(|s| s["content"].as_array())
        .flatten()
        .filter(|c| c["type"] == "text")
        .filter_map(|c| c["text"].as_str())
        .collect();
    // What was stopped for another reason than its length says that it failed.
    Some(
        match (
            answered(text, value["status"] != "completed", steps),
            value["status"].as_str(),
        ) {
            (Said::TooLong, status) if status != Some("incomplete") => Said::Declined,
            (said, _) => said,
        },
    )
}

/// The error's own word, and what it comes to.
pub fn refusal(status: u16, value: &Value) -> (String, Refusal) {
    // What is refused before it reaches the models comes in an older form: in a list, with a number for its code.
    let error = &value.get(0).unwrap_or(value)["error"];
    let word = Some(field(error, "code"))
        .filter(|w| !w.is_empty())
        .unwrap_or_else(|| field(error, "status"));
    let text = field(error, "message");
    let why = match (status, word.as_str()) {
        (400, _) if text.contains("api key") => Refusal::Key,
        (400, "failed_precondition") => Refusal::Unpaid,
        // Without billing the limit is nought, which no wait clears.
        (429, _) if text.contains("limit: 0") => Refusal::Unpaid,
        (429, "quota_exceeded") => Refusal::Spent,
        _ => by_status(status),
    };
    (word, why)
}
