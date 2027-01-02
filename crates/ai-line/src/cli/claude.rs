//! Claude Code, over the JSON lines it speaks with a program that runs it (`claude -p` with `stream-json` both ways).

use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};

use crate::api::parts;

use super::{command_in, wrong, Heard, Lost, Offer, Told, Tongue, Wish, Words};

/// Its own word for the model that is fast and good enough for a question in passing.
pub const MODEL: &str = "sonnet";

pub fn start(program: &Path, folder: &Path, wish: &Wish) -> Option<(Command, Box<dyn Tongue>)> {
    // In a file: quotes do not come through every way a program may be installed.
    let settings = folder.join("claude-settings.json");
    std::fs::write(&settings, r#"{"disableAllHooks":true}"#).ok()?;
    let model = if wish.model.is_empty() {
        MODEL
    } else {
        &wish.model
    };
    // No name at all is none of them.
    let tools = if wish.task.searches() {
        "WebSearch"
    } else {
        ""
    };
    let mut command = command_in(program, folder);
    command
        .args(["-p", "--verbose", "--no-session-persistence"])
        .args(["--input-format", "stream-json"])
        .args([
            "--output-format",
            "stream-json",
            "--include-partial-messages",
        ])
        // None of the person's servers, hooks and rules, and no tool but the one that searches, if any.
        .args(["--strict-mcp-config", "--setting-sources", ""])
        .args(["--tools", tools, "--allowedTools", tools])
        .args(["--model", model, "--effort", wish.effort()])
        .args(["--system-prompt", &wish.task.manner(), "--settings"])
        .arg(settings)
        .env("DISABLE_AUTOUPDATER", "1")
        .env("CLAUDE_CODE_AUTO_CONNECT_IDE", "0")
        .env("CLAUDE_CODE_IDE_SKIP_AUTO_INSTALL", "1")
        .env("ENABLE_CLAUDEAI_MCP_SERVERS", "false");
    // The program's own sign-in is used, not a key or another service that stands in for it.
    for name in [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "ANTHROPIC_BASE_URL",
        "CLAUDECODE",
        "CLAUDE_CODE_ENTRYPOINT",
        "CLAUDE_CODE_USE_BEDROCK",
        "CLAUDE_CODE_USE_FOUNDRY",
        "CLAUDE_CODE_USE_VERTEX",
    ] {
        command.env_remove(name);
    }
    Some((command, Box::<Claude>::default()))
}

#[derive(Default)]
pub struct Claude {
    words: Words,
}

impl Tongue for Claude {
    fn hello(&mut self) -> Vec<Value> {
        let request = json!({"subtype": "initialize"});
        vec![json!({"type": "control_request", "request_id": "1", "request": request})]
    }

    fn ask(&mut self, question: &str, picture: Option<&str>) -> Value {
        self.words = Words::default();
        let content = match picture {
            Some(picture) => json!(parts(question, picture)),
            None => json!([{"type": "text", "text": question}]),
        };
        json!({"type": "user", "message": {"role": "user", "content": content},
            "parent_tool_use_id": null, "session_id": ""})
    }

    fn hear(&mut self, said: &Value, heard: &mut Heard) {
        match said["type"].as_str().unwrap_or_default() {
            "control_response" if said["response"]["request_id"] == "1" => {
                let answer = &said["response"];
                heard.told.push(if answer["subtype"] == "success" {
                    Told::Ready(offers(&answer["response"]["models"]))
                } else {
                    Told::Lost(wrong(answer["error"].as_str().unwrap_or_default()))
                });
            }
            // It asks whether it may: it may not.
            "control_request" => heard.say.push(json!({"type": "control_response", "response":
                {"subtype": "error", "request_id": said["request_id"], "error": "not allowed here"}})),
            "stream_event" => {
                let event = &said["event"];
                match event["type"].as_str().unwrap_or_default() {
                    "content_block_start" => match event["content_block"]["type"].as_str() {
                        Some("tool_use" | "server_tool_use") => {
                            self.words.pause();
                            heard.told.push(Told::Looking);
                        }
                        Some("text") => self.words.pause(),
                        _ => {}
                    },
                    "content_block_delta" if event["delta"]["type"] == "text_delta" => {
                        let words = event["delta"]["text"].as_str().unwrap_or_default();
                        self.words.add(words, heard);
                    }
                    _ => {}
                }
            }
            "result" => {
                let words = said["result"].as_str().unwrap_or_default();
                if said["subtype"] != "success" || said["is_error"] == true {
                    let first = said["errors"][0].as_str().unwrap_or_default();
                    let words = if words.is_empty() { first } else { words };
                    heard.told.push(Told::Lost(match wrong(words) {
                        Lost::Said(words) if words.is_empty() => Lost::Ended,
                        lost => lost,
                    }));
                    return;
                }
                if !self.words.any {
                    self.words.add(words, heard);
                }
                heard.told.push(if said["stop_reason"] == "max_tokens" {
                    Told::Cut
                } else {
                    Told::Done
                });
            }
            _ => {}
        }
    }
}

/// Those it shows first; the older ones it has more of are not for here.
fn offers(models: &Value) -> Vec<Offer> {
    let models = models.as_array().into_iter().flatten();
    let models = models.filter(|m| m["value"] != "default" && m["overflow"] != true);
    let offer = |m: &Value| {
        Some(Offer {
            id: m["value"].as_str()?.into(),
            name: m["displayName"].as_str()?.into(),
        })
    };
    models.filter_map(offer).collect()
}
