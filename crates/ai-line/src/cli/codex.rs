//! Codex, over what `codex app-server` speaks with an editor.

use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};

use super::{command_in, wrong, Heard, Lost, Offer, Told, Tongue, Wish, Words};

/// All it could do beside searching. With nothing of the person's to load it is also ready sooner.
const OFF: &[&str] = &[
    "shell_tool",
    "unified_exec",
    "hooks",
    "apps",
    "plugins",
    "view_image",
    "image_generation",
    "multi_agent",
    "goals",
    "computer_use",
    "browser_use",
    "tool_suggest",
    "code_mode_host",
    "memories",
];

pub fn start(program: &Path, folder: &Path, wish: &Wish) -> Option<(Command, Box<dyn Tongue>)> {
    let mut command = command_in(program, folder);
    for feature in OFF {
        command.args(["-c", &format!("features.{feature}=false")]);
    }
    command.arg("app-server");
    Some((command, Box::new(Codex::new(folder, wish))))
}

/// What it is told that is asked for the plan alone, with the second.
pub fn plan_lines() -> Vec<Value> {
    let mut lines = Codex::default().hello();
    lines.truncate(2);
    lines.push(json!({"id": 2, "method": "account/read", "params": {"refreshToken": false}}));
    lines
}

#[derive(Default)]
pub struct Codex {
    folder: String,
    model: String,
    effort: &'static str,
    manner: String,
    searches: bool,
    thread: String,
    /// What it offers, once it said so.
    offers: Option<Vec<Offer>>,
    ready: bool,
    asked: u32,
    words: Words,
}

impl Tongue for Codex {
    fn hello(&mut self) -> Vec<Value> {
        let client = json!({"name": "finaltools-ask", "version": env!("CARGO_PKG_VERSION")});
        vec![
            json!({"id": 1, "method": "initialize", "params": {"clientInfo": client}}),
            json!({"method": "initialized"}),
            json!({"id": 2, "method": "model/list", "params": {}}),
            json!({"id": 4, "method": "config/read", "params": {"includeLayers": false}}),
        ]
    }

    fn ask(&mut self, question: &str, picture: Option<&str>) -> Value {
        self.words = Words::default();
        self.asked += 1;
        let mut input = vec![json!({"type": "text", "text": question})];
        if let Some(picture) = picture {
            let url = format!("data:image/png;base64,{picture}");
            input.insert(0, json!({"type": "image", "url": url}));
        }
        let mut params = json!({
            "threadId": self.thread,
            "effort": self.effort,
            "input": input,
        });
        if !self.model.is_empty() {
            params["model"] = json!(self.model);
        }
        json!({"id": 9 + self.asked, "method": "turn/start", "params": params})
    }

    fn hear(&mut self, said: &Value, heard: &mut Heard) {
        let method = said["method"].as_str().unwrap_or_default();
        let params = &said["params"];
        match (method, said.get("id")) {
            ("", Some(id)) => self.answered(id, said, heard),
            // It asks for something: nothing is given.
            (_, Some(id)) if !method.is_empty() => {
                let error = json!({"code": -32601, "message": "not allowed here"});
                heard.say.push(json!({"id": id, "error": error}));
            }
            ("item/started", _) => match params["item"]["type"].as_str() {
                Some("webSearch") => {
                    self.words.pause();
                    heard.told.push(Told::Looking);
                }
                Some("agentMessage") => self.words.pause(),
                // Newer ones keep some tools that `OFF` does not name. What is in a text does not get to use them.
                Some(
                    "commandExecution"
                    | "fileChange"
                    | "mcpToolCall"
                    | "dynamicToolCall"
                    | "collabToolCall"
                    | "collabAgentToolCall",
                ) => heard.told.push(Told::Lost(Lost::Tools)),
                _ => {}
            },
            ("item/agentMessage/delta", _) => {
                self.words
                    .add(params["delta"].as_str().unwrap_or_default(), heard);
            }
            ("turn/completed", _) => {
                let error = &params["turn"]["error"];
                heard.told.push(match error["codexErrorInfo"].as_str() {
                    _ if error.is_null() => match params["turn"]["status"].as_str() {
                        Some("interrupted") => Told::Cut,
                        _ => Told::Done,
                    },
                    Some("unauthorized") => Told::Lost(Lost::SignedOut),
                    Some("usageLimitExceeded" | "rateLimitExceeded") => Told::Lost(Lost::Spent),
                    _ => Told::Lost(wrong(error["message"].as_str().unwrap_or_default())),
                });
            }
            _ => {}
        }
    }
}

impl Codex {
    pub fn new(folder: &Path, wish: &Wish) -> Codex {
        Codex {
            folder: folder.to_string_lossy().into(),
            model: wish.model.clone(),
            effort: wish.effort(),
            manner: wish.task.manner(),
            searches: wish.task.searches(),
            ..Codex::default()
        }
    }

    /// `own` are the servers the person has for their work, which are named only to be left out: there is no other way to.
    fn begin(&self, own: &Value) -> Value {
        let names = own.as_object().into_iter().flat_map(|own| own.keys());
        let servers: serde_json::Map<_, _> = names
            .map(|name| (name.clone(), json!({"enabled": false})))
            .collect();
        let search = if self.searches { "live" } else { "disabled" };
        let thread = json!({
            "cwd": self.folder,
            // It keeps no record of the talk.
            "ephemeral": true,
            "approvalPolicy": "never",
            "sandbox": "read-only",
            "baseInstructions": self.manner,
            "config": {"web_search": search, "project_doc_max_bytes": 0, "mcp_servers": servers},
        });
        json!({"id": 3, "method": "thread/start", "params": thread})
    }

    fn answered(&mut self, id: &Value, said: &Value, heard: &mut Heard) {
        let error = said.get("error");
        match (id.as_u64(), error) {
            // Without the list there is still what is known here.
            (Some(2), _) => {
                let offers = offers(&said["result"]["data"]);
                // Its own choice may be one that is made to think for long.
                if self.model.is_empty() && !self.searches {
                    let quick = offers.iter().find(|o| o.id.ends_with("-sol"));
                    self.model = quick.map(|o| o.id.clone()).unwrap_or_default();
                }
                self.offers = Some(offers);
            }
            // Not without knowing what to leave out.
            (Some(4), Some(_)) => heard.told.push(Told::Lost(Lost::Ended)),
            (Some(4), None) => {
                heard
                    .say
                    .push(self.begin(&said["result"]["config"]["mcp_servers"]));
            }
            (_, Some(error)) => {
                let words = error["message"].as_str().unwrap_or_default();
                heard.told.push(Told::Lost(wrong(words)));
            }
            (Some(3), None) => {
                self.thread = said["result"]["thread"]["id"]
                    .as_str()
                    .unwrap_or_default()
                    .into();
            }
            _ => {}
        }
        if !self.ready && !self.thread.is_empty() {
            if let Some(offers) = self.offers.take() {
                self.ready = true;
                heard.told.push(Told::Ready(offers));
            }
        }
    }
}

fn offers(models: &Value) -> Vec<Offer> {
    let models = models.as_array().into_iter().flatten();
    let offer = |m: &Value| {
        // All of them are GPT, and there is little room.
        let name = m["displayName"].as_str()?.trim_start_matches("GPT-");
        Some(Offer {
            id: m["id"].as_str()?.into(),
            name: name.replace('-', " "),
        })
    };
    models
        .filter(|m| m["hidden"] != true)
        .filter_map(offer)
        .collect()
}
