//! The Grok CLI, over the Agent Client Protocol (`grok agent stdio`), which its maker offers to other programs. It keeps the
//! talk among its own sessions, as it does with any.

use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};

use super::{command_in, wrong, Heard, Lost, Offer, Told, Tongue, Wish, Words};

pub fn start(program: &Path, folder: &Path, wish: &Wish) -> Option<(Command, Box<dyn Tongue>)> {
    let profile = folder.join("grok-answer.md");
    let tools = if wish.task.searches() {
        "web_search"
    } else {
        // With none named it has all of them. This one only keeps a list for itself.
        "todo_write"
    };
    let text = format!(
        "---\nname: answer\ndescription: Answers a question in a small panel.\ntools: {tools}\n---\n{}\n",
        wish.task.manner()
    );
    std::fs::write(&profile, text).ok()?;
    let mut command = command_in(program, folder);
    command.args(["agent", "--no-leader", "--reasoning-effort", wish.effort()]);
    if !wish.model.is_empty() {
        command.args(["--model", &wish.model]);
    }
    // Nothing of what other programs, a manager or earlier talks have for it.
    for what in ["CLAUDE", "CURSOR"] {
        for kind in ["HOOKS", "MCPS", "RULES", "SKILLS"] {
            command.env(format!("GROK_{what}_{kind}_ENABLED"), "false");
        }
    }
    command
        .env("GROK_MANAGED_MCPS_ENABLED", "false")
        .env("GROK_MEMORY", "0")
        // Its own sign-in is used, not a key that stands in for it.
        .env_remove("XAI_API_KEY");
    command.arg("--agent-profile").arg(profile).arg("stdio");
    let tongue = Grok {
        folder: folder.to_string_lossy().into(),
        ..Grok::default()
    };
    Some((command, Box::new(tongue)))
}

#[derive(Default)]
pub struct Grok {
    folder: String,
    session: String,
    asked: u64,
    words: Words,
}

fn call(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

/// Asks what the plan has left, which comes with its name.
pub fn billing() -> Value {
    call(2, "_x.ai/billing", json!({}))
}

impl Tongue for Grok {
    fn hello(&mut self) -> Vec<Value> {
        let files = json!({"readTextFile": false, "writeTextFile": false});
        let can = json!({"fs": files, "terminal": false});
        let first = json!({"protocolVersion": 1, "clientCapabilities": can});
        vec![call(1, "initialize", first)]
    }

    fn ask(&mut self, question: &str, picture: Option<&str>) -> Value {
        self.words = Words::default();
        self.asked += 1;
        let mut prompt = vec![json!({"type": "text", "text": question})];
        if let Some(picture) = picture {
            let picture = json!({"type": "image", "mimeType": "image/png", "data": picture});
            prompt.insert(0, picture);
        }
        let params = json!({"sessionId": self.session, "prompt": prompt});
        call(9 + self.asked, "session/prompt", params)
    }

    fn hear(&mut self, said: &Value, heard: &mut Heard) {
        match (said["method"].as_str(), said.get("id")) {
            (None, Some(id)) => self.answered(id.as_u64().unwrap_or_default(), said, heard),
            (Some("session/request_permission"), Some(id)) => {
                let result = json!({"outcome": {"outcome": "cancelled"}});
                heard
                    .say
                    .push(json!({"jsonrpc": "2.0", "id": id, "result": result}));
            }
            (Some(_), Some(id)) => {
                let error = json!({"code": -32601, "message": "not allowed here"});
                heard
                    .say
                    .push(json!({"jsonrpc": "2.0", "id": id, "error": error}));
            }
            (Some("session/update"), None) => {
                let update = &said["params"]["update"];
                match update["sessionUpdate"].as_str() {
                    Some("agent_message_chunk") => {
                        let words = update["content"]["text"].as_str().unwrap_or_default();
                        self.words.add(words, heard);
                    }
                    // A tool of a server the person has for their work. It asks for leave first, which is refused, unless
                    // the person gave it for always.
                    Some("tool_call") if update["_meta"]["x.ai/tool"]["name"] == "use_tool" => {
                        heard.told.push(Told::Lost(Lost::Tools));
                    }
                    Some("tool_call") => {
                        self.words.pause();
                        heard.told.push(Told::Looking);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

impl Grok {
    fn answered(&mut self, id: u64, said: &Value, heard: &mut Heard) {
        let result = &said["result"];
        if let Some(error) = said.get("error") {
            // ACP's own number for one that nobody is signed in to.
            heard.told.push(Told::Lost(if error["code"] == -32000 {
                Lost::SignedOut
            } else {
                wrong(error["message"].as_str().unwrap_or_default())
            }));
        } else if id == 1 {
            let params = json!({"cwd": self.folder, "mcpServers": []});
            heard.say.push(call(2, "session/new", params));
        } else if id == 2 {
            self.session = result["sessionId"].as_str().unwrap_or_default().into();
            let models = result["models"]["availableModels"].as_array();
            let offer = |m: &Value| {
                Some(Offer {
                    id: m["modelId"].as_str()?.into(),
                    name: m["name"].as_str()?.trim_start_matches("Grok ").into(),
                })
            };
            let offers = models.into_iter().flatten().filter_map(offer).collect();
            heard.told.push(Told::Ready(offers));
        } else if id == 9 + self.asked {
            heard.told.push(match result["stopReason"].as_str() {
                Some("end_turn") => Told::Done,
                _ => Told::Cut,
            });
        }
    }
}
