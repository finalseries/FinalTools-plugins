//! The panel: where a question goes, what became of it, and the answers of the API.

use ft_plugin_guest::core::protocol::{
    FromPlugin, HttpOutcome, Level, Method, RecordOutcome, RequestId, SaveOutcome, ToPlugin,
    MAX_WAIT,
};
use ft_plugin_guest::core::ui::{Event, Kind, Node, RowButton, TextStyle, Tree};
use ft_plugin_guest::Remote;
use serde::{Deserialize, Serialize};

use crate::answer;
use crate::api::{self, Turn, MODELS};
use crate::app::{Step, Why};

const WEB: &str = "https://gemini.google.com/app";
const KEYS: &str = "https://aistudio.google.com/apikey";
/// Lines of all the answers together: each may be a component, of which a panel holds 2000.
const MAX_LINES: usize = 1_500;
/// Characters of a question over its answer.
const MAX_TITLE: usize = 200;

pub trait Desktop: Send {
    fn installed(&self) -> bool;
    fn copy(&self, text: &str) -> bool;
    fn browse(&self, url: &str);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum To {
    #[default]
    App,
    Api,
}

/// What the host keeps between two openings; it encrypts it for the person's Windows account.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    v: u32,
    to: To,
    key: String,
    model: String,
}

const VERSION: u32 = 1;

/// A question for the app, which a thread is to send.
#[derive(Debug, PartialEq, Eq)]
pub struct Question {
    pub number: u32,
    pub text: String,
}

struct Asking {
    request: RequestId,
    question: String,
    model: &'static str,
}

pub struct Panel {
    remote: Remote,
    desktop: Box<dyn Desktop>,
    installed: bool,
    /// What is in the input box.
    text: String,
    kept: Kept,
    /// What the host was last given.
    saved: Kept,
    /// The save that has it.
    saving: Option<RequestId>,
    /// The host has a record that may be written over.
    keeps: bool,
    next: u32,
    sending: Option<(u32, Step)>,
    failed: Option<Why>,
    /// The key that is being typed, while the person changes it.
    draft: Option<String>,
    asking: Option<Asking>,
    /// The oldest first.
    turns: Vec<Turn>,
    /// Why the last thing asked for did not come.
    trouble: String,
}

impl Panel {
    pub fn new(
        remote: Remote,
        desktop: Box<dyn Desktop>,
        record: Option<RecordOutcome>,
        payload: &[u8],
    ) -> Panel {
        let mut keeps = matches!(
            record,
            Some(RecordOutcome::Data { .. } | RecordOutcome::Empty | RecordOutcome::Unreadable)
        );
        let mut kept = Kept::default();
        if let Some(RecordOutcome::Data { .. }) = record {
            match serde_json::from_slice::<Kept>(payload) {
                Ok(k) if k.v == VERSION => kept = k,
                // A newer version's, which is not written over.
                _ => keeps = false,
            }
        }
        if !keeps {
            let text = "读不到之前的设置，这次填的密钥和选择不会保存";
            remote.notify(text, Level::Warning);
        } else if record == Some(RecordOutcome::Unreadable) {
            remote.notify("之前的设置已损坏，密钥要重新填", Level::Warning);
        }
        kept.v = VERSION;
        kept.model = api::model(&kept.model).id.into();
        let mut panel = Panel {
            installed: desktop.installed(),
            remote,
            desktop,
            text: String::new(),
            saved: kept.clone(),
            draft: kept.key.is_empty().then(String::new),
            kept,
            saving: None,
            keeps,
            next: 0,
            sending: None,
            failed: None,
            asking: None,
            turns: Vec::new(),
            trouble: String::new(),
        };
        panel.draw();
        panel
    }

    fn number(&mut self) -> u32 {
        self.next += 1;
        self.next
    }

    /// What a message comes to; a question that is to be sent to the app is given back.
    pub fn hear(&mut self, message: ToPlugin, payload: &[u8]) -> Option<Question> {
        let mut question = None;
        match message {
            ToPlugin::Input { text } => self.write(text),
            ToPlugin::Event { event } => question = self.event(event),
            ToPlugin::Http { request, outcome } => self.answered(request, outcome, payload),
            // What became of one before it does not matter: the last has everything.
            ToPlugin::Saved { request, outcome } if self.saving == Some(request) => {
                self.saving = None;
                if outcome != SaveOutcome::Saved {
                    self.keeps = false;
                    let text = "没有保存成功：下次打开时要重新填密钥和选择";
                    self.remote.notify(text, Level::Warning);
                }
            }
            _ => {}
        }
        self.save();
        self.draw();
        question
    }

    fn write(&mut self, text: String) {
        if text != self.text {
            self.text = text;
            self.trouble.clear();
            if self.sending.is_none() {
                self.failed = None;
            }
        }
    }

    fn event(&mut self, event: Event) -> Option<Question> {
        match event {
            Event::Entered { text } => {
                self.write(text);
                return self.enter();
            }
            Event::Clicked { id } => match id.as_str() {
                "send" | "ask" => return self.enter(),
                "stop" => {
                    self.sending = None;
                    self.asking = None;
                }
                "web" => self.web(),
                "change_key" => self.draft = Some(String::new()),
                "keep_key" => self.draft = None,
                "forget_key" => {
                    self.kept.key.clear();
                    self.draft = Some(String::new());
                }
                "get_key" => self.desktop.browse(KEYS),
                "new" => {
                    self.asking = None;
                    self.turns.clear();
                    self.trouble.clear();
                }
                "copy" => {
                    let copied = self
                        .turns
                        .last()
                        .is_some_and(|t| self.desktop.copy(&t.answer));
                    let (text, level) = if copied {
                        ("已复制回答", Level::Info)
                    } else {
                        ("没复制成：剪贴板被别的程序占用，再按一次", Level::Warning)
                    };
                    self.remote.notify(text, level);
                }
                _ => {}
            },
            Event::Changed { id, value } if id == "key" => {
                self.draft = Some(value);
                self.trouble.clear();
            }
            Event::Submitted { id, value } if id == "key" => self.take_key(value.trim()),
            Event::Chosen { id, option } => match id.as_str() {
                "to" => {
                    self.kept.to = if option == "api" { To::Api } else { To::App };
                    self.trouble.clear();
                }
                "model" => self.kept.model = api::model(&option).id.into(),
                _ => {}
            },
            Event::LinkClicked { link, .. } => self.desktop.browse(&link),
            _ => {}
        }
        None
    }

    fn take_key(&mut self, key: &str) {
        self.trouble.clear();
        if key.starts_with("sk-") {
            self.trouble = "这像是别家的密钥；这里要填 Gemini 的".into();
        } else if api::key_ok(key) {
            self.kept.key = key.into();
            self.draft = None;
        } else {
            self.trouble = "这不像一个密钥：不能有空格和中文，至少 8 个字符".into();
        }
    }

    /// At once, though the one before may not be answered yet: the panel can be closed at any moment, and the host saves
    /// them in order.
    fn save(&mut self) {
        if !self.keeps || self.kept == self.saved {
            return;
        }
        let request = RequestId(self.number());
        let record = serde_json::to_vec(&self.kept).unwrap_or_default();
        self.remote.save(request, &record);
        self.saving = Some(request);
        self.saved = self.kept.clone();
    }

    // The question.

    fn enter(&mut self) -> Option<Question> {
        let text = self.text.trim().to_string();
        if text.is_empty() {
            return None;
        }
        match self.kept.to {
            To::App => {
                if self.sending.is_some() {
                    return None;
                }
                self.failed = None;
                if !self.installed {
                    self.web();
                    return None;
                }
                let number = self.number();
                self.sending = Some((number, Step::Opening));
                Some(Question { number, text })
            }
            To::Api => {
                self.ask(text);
                None
            }
        }
    }

    /// The person is to paste it there: no address takes a question along.
    fn web(&mut self) {
        let text = self.text.trim();
        if text.is_empty() {
            return;
        }
        if self.desktop.copy(text) {
            self.desktop.browse(WEB);
            self.remote.close();
        } else {
            self.trouble = "没复制成：剪贴板被别的程序占用，再试一次".into();
        }
    }

    /// Where question `number` is on its way to the app. Whether it is still wanted.
    pub fn step(&mut self, number: u32, step: Step) -> bool {
        let Some((sending, at)) = &mut self.sending else {
            return false;
        };
        if *sending != number {
            return false;
        }
        if *at != step {
            *at = step;
            self.draw();
        }
        true
    }

    /// What became of question `number`.
    pub fn sent(&mut self, number: u32, done: Result<(), Why>) {
        if self.sending.is_none_or(|(sending, _)| sending != number) {
            return;
        }
        self.sending = None;
        match done {
            // The panel would stand over the answer.
            Ok(()) => self.remote.close(),
            Err(why) => {
                self.installed = why != Why::NotInstalled;
                self.failed = Some(why);
                self.draw();
            }
        }
    }

    fn ask(&mut self, question: String) {
        if self.asking.is_some() {
            return;
        }
        self.trouble.clear();
        if self.kept.key.is_empty() {
            self.trouble = "先填 Gemini API 密钥".into();
            return;
        }
        // The box keeps what was asked, and Enter in it once more would be paid for once more.
        if self.turns.last().is_some_and(|t| t.question == question) {
            self.trouble = "输入框里还是刚才的问题：改成要追问的话，再按 Enter".into();
            return;
        }
        let model = api::model(&self.kept.model).id;
        let request = RequestId(self.number());
        let http = FromPlugin::Http {
            request,
            method: Method::Post,
            url: api::ENDPOINT.into(),
            headers: api::headers(&self.kept.key),
            wait: Some(MAX_WAIT),
            after: None,
        };
        let body = api::request(model, &self.turns, &question);
        self.remote.send(&http, &body);
        self.asking = Some(Asking {
            request,
            question,
            model,
        });
    }

    fn answered(&mut self, request: RequestId, outcome: HttpOutcome, body: &[u8]) {
        let Some(asked) = self.asking.take_if(|a| a.request == request) else {
            return;
        };
        let turn = match outcome {
            HttpOutcome::Response { status, .. } => {
                api::answer(asked.model, &asked.question, status, body)
            }
            HttpOutcome::TooLarge => Err("回答太大了，收不下".into()),
            _ => Err("连不上 Gemini，或等了五分钟还没有回答：检查网络后再问".into()),
        };
        match turn {
            Ok(turn) => self.turns.push(turn),
            Err(why) => self.trouble = why,
        }
    }

    // What is shown.

    fn draw(&mut self) {
        self.remote.ui(self.tree());
    }

    fn tree(&self) -> Tree {
        let to = match self.kept.to {
            To::App => "app",
            To::Api => "api",
        };
        let ways = [("app", "Gemini 应用"), ("api", "在这里回答（API 密钥）")];
        let mut children = vec![node(
            "to",
            Kind::Choice {
                label: "发到".into(),
                options: ways.map(|(id, label)| option(id, label)).into(),
                chosen: to.into(),
                enabled: self.sending.is_none() && self.asking.is_none(),
            },
        )];
        match self.kept.to {
            To::App => self.app_part(&mut children),
            To::Api => self.api_part(&mut children),
        }
        let kind = Kind::Column { children };
        Tree {
            root: node("root", kind),
        }
    }

    fn app_part(&self, children: &mut Vec<Node>) {
        let some = !self.text.trim().is_empty();
        if let Some((_, step)) = self.sending {
            let at = match step {
                Step::Opening => "正在打开 Gemini…",
                Step::Starting => "正在开新对话…",
                Step::Writing => "正在写进问题…",
                Step::Sent => "已按下发送…",
            };
            children.push(text("state", at, TextStyle::Body));
            children.push(node("busy", Kind::Progress { value: None }));
            if step != Step::Sent {
                children.push(button("stop", "停止", true, false));
            }
            return;
        }
        if let Some(why) = self.failed {
            children.push(text("failed", reason(why), TextStyle::Body));
            let again = if why == Why::Unsure {
                "再发一次"
            } else {
                "再试一次"
            };
            children.push(row(
                "after",
                vec![
                    button("send", again, some, true),
                    button("web", "复制问题并打开网页版", some, false),
                ],
            ));
        } else if self.installed {
            children.push(button("send", "发送到新对话", some, true));
        } else {
            children.push(button("web", "复制问题并打开网页版", some, true));
        }
        self.trouble_part(children);
        let hint = if self.installed {
            "按 Enter 在 Gemini 桌面版开新对话并发送，用你在那里登录的账号和用量。"
        } else {
            "没找到 Gemini 桌面版。按 Enter 复制问题并打开网页版，在那里按 Ctrl+V 和 Enter。"
        };
        children.push(text("hint", hint, TextStyle::Hint));
    }

    fn trouble_part(&self, children: &mut Vec<Node>) {
        if !self.trouble.is_empty() {
            children.push(text("trouble", &self.trouble, TextStyle::Body));
        }
    }

    fn api_part(&self, children: &mut Vec<Node>) {
        let mut key = Vec::new();
        if let Some(draft) = &self.draft {
            let first = "Gemini API 密钥，填完按 Enter；加密存在这台电脑";
            let new = "新的 Gemini API 密钥，填完按 Enter；填好之前原来的还在";
            let none = self.kept.key.is_empty();
            let placeholder = if none { first } else { new }.into();
            let value: String = draft.chars().filter(|c| !c.is_control()).collect();
            key.push(node(
                "key",
                Kind::TextField {
                    value,
                    placeholder,
                    masked: true,
                },
            ));
            if none {
                key.push(button("get_key", "去建立密钥", true, false));
            } else {
                key.push(button("keep_key", "不换了", true, false));
                key.push(button("forget_key", "删掉原来的", true, false));
            }
        } else {
            key.push(text("key_there", "密钥：已填入（已隐藏）", TextStyle::Body));
            key.push(button("change_key", "更换密钥", true, false));
        }
        children.push(row("key_row", key));
        let model = api::model(&self.kept.model);
        children.push(node(
            "model",
            Kind::Select {
                label: "模型".into(),
                options: MODELS.iter().map(|m| option(m.id, m.name)).collect(),
                chosen: model.id.into(),
                placeholder: String::new(),
                enabled: self.asking.is_none(),
            },
        ));
        if self.asking.is_some() {
            children.push(node("busy", Kind::Progress { value: None }));
            children.push(button("stop", "不等了", true, false));
        } else {
            let some = !self.text.trim().is_empty() && !self.kept.key.is_empty();
            let label = if self.turns.is_empty() {
                "提问"
            } else {
                "追问"
            };
            let mut buttons = vec![button("ask", label, some, true)];
            if !self.turns.is_empty() {
                buttons.push(button("copy", "复制最新的回答", true, false));
                buttons.push(button("new", "清空，开始新对话", true, false));
            }
            children.push(row("ask_row", buttons));
        }
        self.trouble_part(children);
        if let Some(asking) = &self.asking {
            let title = short(&asking.question);
            children.push(text("asked", &title, TextStyle::Title));
            children.push(text("waiting", "正在回答…", TextStyle::Hint));
        }
        self.turns_part(children);
        if self.turns.is_empty() && self.asking.is_none() {
            let hint = format!(
                "{}。用免费额度时，Google 会用你的问题和回答改进它的产品。回答不会联网搜索；关掉面板，对话就没了。",
                model.price
            );
            children.push(text("hint", &hint, TextStyle::Hint));
        }
    }

    /// The answers, the newest first, since the panel is seen from its top.
    fn turns_part(&self, children: &mut Vec<Node>) {
        let mut lines = 0;
        for (i, turn) in self.turns.iter().enumerate().rev() {
            let shown = answer::shown(&turn.answer);
            lines += shown.lines;
            if lines > MAX_LINES {
                let more = format!("更早的 {} 条不显示了，但追问时仍然算在内。", i + 1);
                children.push(text("older", &more, TextStyle::Hint));
                return;
            }
            let id = |what: &str| format!("{what}.{i}");
            children.push(node(&id("line"), Kind::Divider));
            children.push(text(&id("q"), &short(&turn.question), TextStyle::Title));
            children.push(node(&id("a"), Kind::Document { text: shown.text }));
            let note = match (turn.cut, shown.cut) {
                (true, _) => "Gemini 没写完就停了。",
                (_, true) => "太长了，只显示前面这些；「复制最新的回答」里是全部。",
                _ => continue,
            };
            children.push(text(&id("cut"), note, TextStyle::Hint));
        }
    }
}

fn reason(why: Why) -> &'static str {
    match why {
        Why::Stopped => "已停止。",
        Why::NotInstalled => "没找到 Gemini 桌面版。",
        Why::NoPage => "Gemini 没有显示对话页面：看一下它是不是还没登录、没联网，或停在别的窗口。",
        Why::Draft => "Gemini 的输入框里有你没发出去的字，所以没有动它：发掉或删掉后再试。",
        Why::NoNewChat => "没能在 Gemini 里开新对话。没有发送。",
        Why::NotWritten => "没能把问题写进 Gemini 的输入框。没有发送。",
        Why::NoButton => {
            "问题已经写进 Gemini 的输入框，但没认出发送按钮：到 Gemini 里按 Enter 就会发送。"
        }
        Why::Unsure => "按了发送，但看不出有没有发出去：先看一下 Gemini，免得发两次。",
    }
}

/// A question as one line over its answer.
fn short(question: &str) -> String {
    let line = |c: char| if c.is_control() { ' ' } else { c };
    let mut out: String = question.chars().take(MAX_TITLE).map(line).collect();
    if question.chars().nth(MAX_TITLE).is_some() {
        out.push('…');
    }
    out
}

fn node(id: &str, kind: Kind) -> Node {
    Node {
        id: id.into(),
        kind,
    }
}

fn row(id: &str, children: Vec<Node>) -> Node {
    node(id, Kind::Row { children })
}

fn text(id: &str, text: &str, style: TextStyle) -> Node {
    node(
        id,
        Kind::Text {
            text: text.into(),
            style,
        },
    )
}

fn button(id: &str, label: &str, enabled: bool, strong: bool) -> Node {
    let label = label.into();
    node(
        id,
        Kind::Button {
            label,
            enabled,
            strong,
        },
    )
}

fn option(id: &str, label: &str) -> RowButton {
    RowButton {
        id: id.into(),
        label: label.into(),
    }
}

#[cfg(test)]
mod tests;
