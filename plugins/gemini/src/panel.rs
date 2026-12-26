//! The panel: whom a question goes to, what became of it, and the answers of the APIs.
//!
//! Whom to ask is what a person decides from one question to the next, so it is always there, with the model where the
//! answer comes here. How each is asked, in its app or here with a key, is chosen once and kept for each, on the lower half
//! that the settings take.
//!
//! Nothing is sent before Enter is pressed in the panel, also when it was opened with a question: only here can be seen who
//! gets it, and another be chosen.
//!
//! Each has a talk of its own. What one was told and answered is never given to another.

mod kept;
mod view;

use ft_plugin_guest::core::protocol::{
    FromPlugin, HttpOutcome, Level, Method, RecordOutcome, RequestId, SaveOutcome, ToPlugin,
    MAX_WAIT,
};
use ft_plugin_guest::core::ui::Event;
use ft_plugin_guest::Remote;

use crate::api::{self, Turn};
use crate::app::{Step, Why};
use crate::route::{route, web, Route};
use crate::who::Who;
use kept::{Kept, Way};

pub trait Desktop: Send {
    /// Whether there is an app here that takes a question.
    fn installed(&self, who: Who) -> bool;
    fn copy(&self, text: &str) -> bool;
    fn browse(&self, url: &str) -> bool;
}

/// A question for the Gemini app, which a thread is to send.
#[derive(Debug, PartialEq, Eq)]
pub struct Question {
    pub number: u32,
    pub text: String,
}

struct Asking {
    request: RequestId,
    question: String,
    model: &'static str,
    key: String,
}

/// What was said with one of them since the panel opened.
#[derive(Default)]
struct Talk {
    asking: Option<Asking>,
    /// The oldest first.
    turns: Vec<Turn>,
    /// Why what the person did last came to nothing.
    trouble: String,
    /// Why the last question that was asked here has no answer. It can come while another thing is looked at, and stays
    /// until it was seen.
    lost: String,
    /// The key that is being typed, while the person changes it.
    draft: Option<String>,
    /// Something came while another was looked at.
    news: bool,
}

impl Talk {
    /// The person goes on: what they have read of what went wrong is over.
    fn go_on(&mut self) {
        self.trouble.clear();
        if !self.news {
            self.lost.clear();
        }
    }
}

pub struct Panel {
    remote: Remote,
    desktop: Box<dyn Desktop>,
    /// Whose app is here, as [`Who::ALL`] has them.
    apps: [bool; Who::ALL.len()],
    /// What is in the input box.
    text: String,
    kept: Kept,
    /// What the host was last given.
    saved: Kept,
    /// What it is known to have.
    stored: Kept,
    /// The saves the host has not answered yet, the oldest first, and what is in each.
    saving: Vec<(RequestId, Kept)>,
    /// The host has a record that may be written over.
    keeps: bool,
    next: u32,
    /// The settings are shown.
    setting: bool,
    /// A question on its way to the Gemini app.
    sending: Option<(u32, Step)>,
    /// Why the last one did not get there.
    failed: Option<Why>,
    talks: [Talk; Who::ALL.len()],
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
        let mut kept = None;
        if let Some(RecordOutcome::Data { .. }) = record {
            kept = Kept::read(payload);
            // A newer version's, which is not written over.
            keeps = kept.is_some();
        }
        if !keeps {
            let text = "读不到之前的设置，这次填的密钥和选择不会保存";
            remote.notify(text, Level::Warning);
        } else if record == Some(RecordOutcome::Unreadable) {
            remote.notify("之前的设置已损坏，密钥要重新填", Level::Warning);
        }
        let apps = Who::ALL.map(|who| desktop.installed(who));
        let mut kept = kept.unwrap_or_else(|| {
            // Whoever's app is here is who the person uses.
            let first = Who::ALL.into_iter().zip(apps).find(|(_, app)| *app);
            Kept::new(first.map(|(who, _)| who).unwrap_or_default())
        });
        kept.who = kept.first.unwrap_or(kept.who);
        let talks = Who::ALL.map(|who| Talk {
            draft: kept.of(who).key.is_empty().then(String::new),
            ..Talk::default()
        });
        let mut panel = Panel {
            apps,
            remote,
            desktop,
            text: String::new(),
            saved: kept.clone(),
            stored: kept.clone(),
            kept,
            saving: Vec::new(),
            keeps,
            next: 0,
            setting: false,
            sending: None,
            failed: None,
            talks,
        };
        panel.draw();
        panel
    }

    fn number(&mut self) -> u32 {
        self.next += 1;
        self.next
    }

    fn who(&self) -> Who {
        self.kept.who
    }

    fn talk(&self) -> &Talk {
        &self.talks[self.who() as usize]
    }

    fn talk_mut(&mut self) -> &mut Talk {
        &mut self.talks[self.kept.who as usize]
    }

    /// Whether the one that is chosen answers here.
    fn here(&self) -> bool {
        self.kept.of(self.who()).way == Way::Here
    }

    /// Whether the talk with `who` is what the person sees.
    fn sees(&self, who: Who) -> bool {
        who == self.who() && self.here() && !self.setting
    }

    fn route(&self) -> Route {
        let app = self.apps[self.who() as usize];
        route(self.who(), app, self.text.trim())
    }

    /// What a message comes to; a question that is to be sent to the Gemini app is given back.
    pub fn hear(&mut self, message: ToPlugin, payload: &[u8]) -> Option<Question> {
        let mut question = None;
        let mut redraw = true;
        match message {
            ToPlugin::Input { text } => {
                redraw = !self.same_talk_after_edit(&text);
                self.write(text);
            }
            ToPlugin::Event { event } => question = self.event(event),
            ToPlugin::Http { request, outcome } => self.answered(request, outcome, payload),
            ToPlugin::Saved { request, outcome } => self.was_saved(request, outcome),
            _ => {}
        }
        if self.sees(self.who()) {
            self.talk_mut().news = false;
        }
        self.save();
        if redraw {
            self.draw();
        }
        question
    }

    /// The host keeps the last tree. In a talk the draft only enables Enter, but editing can also clear a warning.
    fn same_talk_after_edit(&self, text: &str) -> bool {
        let talk = self.talk();
        self.sees(self.who())
            && !talk.turns.is_empty()
            && talk.trouble.is_empty()
            && talk.lost.is_empty()
            && !talk.news
            && !self.text.trim().is_empty()
            && !text.trim().is_empty()
    }

    fn write(&mut self, text: String) {
        if text != self.text {
            self.text = text;
            self.talk_mut().go_on();
            if self.sending.is_none() {
                self.failed = None;
            }
        }
    }

    fn event(&mut self, event: Event) -> Option<Question> {
        match event {
            // The panel is opened with a question. Enter in the panel, the first of the actions, sends it.
            Event::Entered { text } => self.write(text),
            Event::Acted { action, .. } => return self.act(&action),
            Event::Clicked { id } => match id.as_str() {
                "get_key" => self.browse(self.who().keys(), false),
                "change_key" => self.talk_mut().draft = Some(String::new()),
                "keep_key" => {
                    self.talk_mut().draft = None;
                    self.talk_mut().go_on();
                }
                "forget_key" => {
                    self.set_key(String::new());
                    self.talk_mut().draft = Some(String::new());
                }
                _ => {}
            },
            Event::Changed { id, value } if id == "key" => {
                self.talk_mut().draft = Some(value);
                self.talk_mut().go_on();
            }
            Event::Submitted { id, value } if id == "key" => self.take_key(value.trim()),
            Event::Chosen { id, option } => match id.as_str() {
                "who" => self.choose(Who::of(&option).unwrap_or(self.who())),
                "way" => self.go(if option == "here" {
                    Way::Here
                } else {
                    Way::App
                }),
                "model" => {
                    let who = self.who();
                    self.kept.of_mut(who).model = who.model(&option).id.into();
                }
                _ => {}
            },
            Event::Switched { id, on } if id == "first" => {
                self.kept.first = on.then_some(self.who());
            }
            // An answer may have any link in it.
            Event::LinkClicked { link, .. } if link.starts_with("https://") => {
                self.browse(&link, false);
            }
            _ => {}
        }
        None
    }

    fn act(&mut self, action: &str) -> Option<Question> {
        match action {
            "ask" => return self.enter(),
            "back" => self.setting = false,
            "settings" => self.setting = true,
            "save_key" => {
                let key = self.talk().draft.clone().unwrap_or_default();
                self.take_key(key.trim());
            }
            "stop" => {
                if self.here() {
                    self.talk_mut().asking = None;
                } else {
                    self.sending = None;
                }
            }
            "web" => self.paste(web(self.who())),
            "next" => self.choose(self.after()),
            "way" => self.go(if self.here() { Way::App } else { Way::Here }),
            "copy" => {
                let last = self.talk().turns.last();
                let copied = last.is_some_and(|t| self.desktop.copy(&t.answer));
                let (text, level) = if copied {
                    ("已复制回答", Level::Info)
                } else {
                    ("没复制成：剪贴板被别的程序占用，再按一次", Level::Warning)
                };
                self.remote.notify(text, level);
            }
            "new" => {
                let talk = self.talk_mut();
                talk.asking = None;
                talk.turns.clear();
                talk.trouble.clear();
                talk.lost.clear();
            }
            _ => {}
        }
        None
    }

    /// Who comes after the one that is chosen.
    fn after(&self) -> Who {
        Who::ALL[(self.who() as usize + 1) % Who::ALL.len()]
    }

    fn choose(&mut self, who: Who) {
        // One that is on its way to the app is looked after until it is there.
        if self.sending.is_none() && who != self.who() {
            self.kept.who = who;
            self.failed = None;
        }
    }

    fn go(&mut self, way: Way) {
        if self.sending.is_none() {
            let who = self.who();
            self.kept.of_mut(who).way = way;
            self.failed = None;
            self.talk_mut().go_on();
        }
    }

    fn take_key(&mut self, key: &str) {
        let who = self.who();
        let of = Who::of_key(key);
        self.talk_mut().go_on();
        self.talk_mut().trouble = match of {
            Some(other) if other != who => {
                format!("这是 {}；这里要填 {}", other.key_name(), who.key_name())
            }
            _ if api::key_ok(key) => {
                self.set_key(key.into());
                self.talk_mut().draft = None;
                String::new()
            }
            _ => "这不像一个密钥：不能有空格和中文，至少 8 个字符".into(),
        };
    }

    fn set_key(&mut self, key: String) {
        let who = self.who();
        self.kept.of_mut(who).key = key;
        // It may be another account's.
        for turn in &mut self.talk_mut().turns {
            turn.forget_steps();
        }
    }

    /// At once, though the one before may not be answered yet: the panel can be closed at any moment, and the host saves
    /// them in order.
    fn save(&mut self) {
        if !self.keeps || self.kept == self.saved {
            return;
        }
        let request = RequestId(self.number());
        self.remote.save(request, &self.kept.record());
        self.saving.push((request, self.kept.clone()));
        self.saved = self.kept.clone();
    }

    fn was_saved(&mut self, request: RequestId, outcome: SaveOutcome) {
        let Some(at) = self.saving.iter().position(|(r, _)| *r == request) else {
            return;
        };
        if outcome == SaveOutcome::Saved {
            // Those before it are written over by now.
            let (_, kept) = self.saving.remove(at);
            self.saving.drain(..at);
            self.stored = kept;
            return;
        }
        self.saving.remove(at);
        // What became of one before the last does not matter to the person: the last has everything.
        if at == self.saving.len() {
            self.keeps = false;
            let text = "没有保存成功：下次打开时要重新填密钥和选择";
            self.remote.notify(text, Level::Warning);
        }
    }

    fn enter(&mut self) -> Option<Question> {
        let text = self.text.trim().to_string();
        if text.is_empty() {
            return None;
        }
        // Pasted here instead of the field for it, it would be told to somebody.
        if self.is_key(&text) {
            self.talk_mut().trouble = "输入框里像是一个密钥，没有发送：先把它删掉".into();
            return None;
        }
        if self.here() {
            self.ask(text);
            return None;
        }
        match self.route() {
            Route::Drive if self.sending.is_some() => {}
            Route::Drive => {
                self.failed = None;
                let number = self.number();
                self.sending = Some((number, Step::Opening));
                return Some(Question { number, text });
            }
            Route::Link(link) => self.browse(&link, true),
            Route::Paste(page) => self.paste(page),
        }
        None
    }

    /// Whether `text` is one of the keys that are kept, or looks like one.
    fn is_key(&self, text: &str) -> bool {
        Who::ALL.iter().any(|who| self.kept.of(*who).key == text)
            || Who::of_key(text).is_some() && text.len() >= 20 && api::key_ok(text)
    }

    fn browse(&mut self, page: &str, close: bool) {
        if !self.desktop.browse(page) {
            self.talk_mut().trouble = "没能打开应用或网页，请再试一次".into();
        } else if close {
            self.remote.close();
        }
    }

    fn paste(&mut self, page: &str) {
        let text = self.text.trim();
        if text.is_empty() {
            return;
        }
        if self.desktop.copy(text) {
            self.browse(page, true);
        } else {
            self.talk_mut().trouble = "没复制成：剪贴板被别的程序占用，再试一次".into();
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
                self.apps[Who::Gemini as usize] = why != Why::NotInstalled;
                self.failed = Some(why);
                self.draw();
            }
        }
    }

    fn ask(&mut self, question: String) {
        let who = self.who();
        let own = self.kept.of(who);
        let (key, model) = (own.key.clone(), who.model(&own.model).id);
        // Without a key the panel is asking for one.
        if self.talk().asking.is_some() || key.is_empty() {
            return;
        }
        self.setting = false;
        // The box keeps what was asked, and Enter in it once more would be paid for once more.
        let talk = self.talk_mut();
        if talk.turns.last().is_some_and(|t| t.question == question) {
            talk.trouble = "输入框里还是刚才的问题：改成要追问的话，再按 Enter".into();
            return;
        }
        talk.trouble.clear();
        talk.lost.clear();
        let body = api::request(who, model, &talk.turns, &question);
        let request = RequestId(self.number());
        let http = FromPlugin::Http {
            request,
            method: Method::Post,
            url: api::endpoint(who).into(),
            headers: api::headers(who, &key),
            wait: Some(MAX_WAIT),
            after: None,
        };
        self.remote.send(&http, &body);
        self.talk_mut().asking = Some(Asking {
            request,
            question,
            model,
            key,
        });
    }

    fn answered(&mut self, request: RequestId, outcome: HttpOutcome, body: &[u8]) {
        let mine = |talk: &mut Talk| talk.asking.take_if(|a| a.request == request);
        let found = Who::ALL
            .into_iter()
            .zip(&mut self.talks)
            .find_map(|(who, talk)| mine(talk).map(|asked| (who, asked)));
        // One that was not waited for.
        let Some((who, asked)) = found else { return };
        let turn = match outcome {
            HttpOutcome::Response { status, .. } => {
                api::answer(who, asked.model, &asked.question, status, body)
            }
            HttpOutcome::TooLarge => Err("回答太大了，收不下".into()),
            _ => Err(format!(
                "连不上 {}，或等了五分钟还没有回答：检查网络后再问",
                who.name()
            )),
        };
        let key_changed = self.kept.of(who).key != asked.key;
        let news = !self.sees(who);
        let talk = &mut self.talks[who as usize];
        talk.news = news;
        match turn {
            Ok(mut turn) => {
                if key_changed {
                    turn.forget_steps();
                }
                talk.turns.push(turn);
            }
            Err(why) => talk.lost = why,
        }
    }

    fn draw(&mut self) {
        self.remote.ui(self.tree());
    }
}

#[cfg(test)]
mod tests;
