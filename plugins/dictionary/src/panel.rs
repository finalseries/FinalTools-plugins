//! The panel: what is asked for, what is known of it, and what the person does with it. Nothing here touches Windows:
//! [`Desktop`] does.
//!
//! The words that come with the plug-in are shown at once. Youdao is asked when the person stops typing, and what it says is
//! put under what is there. What came for another word than the one on show is kept for when that is asked for again, and
//! never drawn. A sentence goes nowhere, and what may be one only when the person says so.

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use ft_plugin_guest::core::process::AskFrom;
use ft_plugin_guest::core::protocol::{
    Answer, FileId, FromPlugin, HttpOutcome, Level, Method, RecordOutcome, RequestId, SaveOutcome,
    ToPlugin, WriteOutcome,
};
use ft_plugin_guest::core::settings::{self, Trouble as Refusal, Value};
use ft_plugin_guest::core::ui::{Event, Tree};
use ft_plugin_guest::Remote;

use crate::kept::{self, Kept};
use crate::kinds::{Accent, Asked, Entry, Found, Sense};
use crate::{answer, terms, view, words, youdao};

/// Milliseconds without another key before Youdao is asked.
const PAUSE: u64 = 300;
/// Milliseconds after which what is on show counts as looked up.
const STAYS: u64 = 1000;
/// Milliseconds a panel that opens waits for its text, so that the list is not seen for a moment before the word.
const FIRST: u64 = 40;
/// Seconds Youdao has to answer.
const WAIT: u32 = 10;
/// Answers that are kept.
const MOST_FOUND: usize = 50;
const MOST_CLIPS: usize = 20;
const FILE: &str = "查词收藏.csv";

/// What the panel needs of the computer.
pub trait Desktop: Send {
    fn copy(&self, text: &str) -> bool;
    /// Opens a page in the person's browser.
    fn browse(&self, url: &str) -> bool;
    /// Plays what Youdao sent in place of what still plays, and returns while it does.
    fn play(&self, sound: &[u8]);
    /// Whatever still plays is over.
    fn hush(&self);
    /// In Unix seconds.
    fn now(&self) -> u64;
    /// Seconds the person's clock is ahead of UTC.
    fn east(&self) -> i64;
    /// From any moment on, and never back.
    fn millis(&self) -> u64;
    /// What [`Desktop::set_offline`] was told last, in an earlier run too.
    fn is_offline(&self) -> bool;
    fn set_offline(&self, off: bool);
}

/// Where the panel looks things up.
#[derive(Clone, Copy)]
pub struct Books {
    pub read: fn(&str) -> Asked,
    pub look: fn(&str) -> Option<Entry>,
    pub url: fn(&str) -> String,
    pub found: fn(&[u8]) -> Option<Found>,
    pub voice: fn(&str, Accent) -> String,
}

impl Default for Books {
    fn default() -> Books {
        Books {
            read: terms::read,
            look: words::look,
            url: youdao::url,
            found: |body| youdao::read(body).ok(),
            voice: youdao::voice,
        }
    }
}

/// What the panel shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    /// Those looked up last and those starred.
    Empty,
    Export,
    Word {
        word: String,
        offline: Option<Entry>,
        /// The name in code it was taken out of.
        inside: Option<String>,
    },
    Parts(Vec<Entry>),
    Chinese(String),
    /// Nothing for a dictionary.
    Other(String),
}

impl Page {
    fn word(entry: Entry) -> Page {
        Page::Word {
            word: entry.word.clone(),
            offline: Some(entry),
            inside: None,
        }
    }

    /// What Youdao may be asked.
    fn query(&self) -> Option<&str> {
        match self {
            Page::Word { word, .. } | Page::Chinese(word) => Some(word),
            _ => None,
        }
    }
}

/// Why Youdao said nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trouble {
    Net,
    Service,
}

/// Whether what the person sets and stars is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keeps {
    Yes,
    /// FinalTools could not read the record, or keeps none.
    No,
    /// The record is not one that is understood: it is written over only when the person says so.
    Odd(kept::Odd),
}

enum Job {
    Look(String),
    Voice(Clip),
    /// With the row of the settings it is for.
    Save(Option<String>),
    Write,
}

type Clip = (String, Accent);

pub struct Panel {
    remote: Remote,
    desktop: Box<dyn Desktop>,
    books: Books,
    kept: Kept,
    keeps: Keeps,
    /// What the host has may be any of these ([`mark`]): the record it gave, and those it was sent since.
    sent: Vec<u64>,
    open: bool,
    /// The settings are looked at.
    setting: bool,
    /// The row that is being set.
    set: Option<String>,
    text: String,
    /// What the text comes to.
    page: Page,
    /// What was opened from a list on it, and from a list on that.
    over: Vec<Page>,
    drawn: Option<Tree>,
    /// When the first tree is due, if no text comes before.
    first: Option<u64>,
    /// When Youdao is to be asked.
    due: Option<u64>,
    /// Since when there is something to read.
    since: Option<u64>,
    /// It is among those looked up.
    noted: bool,
    jobs: HashMap<RequestId, Job>,
    next: u32,
    /// The latest last.
    found: VecDeque<(String, Found)>,
    trouble: Option<Trouble>,
    /// What is to be heard once it is there.
    say: Option<Clip>,
    clips: VecDeque<(Clip, Vec<u8>)>,
    wrote: Option<FileId>,
}

impl Panel {
    pub fn new(remote: Remote, desktop: Box<dyn Desktop>, books: Books) -> Panel {
        Panel {
            remote,
            desktop,
            books,
            kept: Kept::default(),
            keeps: Keeps::No,
            sent: Vec::new(),
            open: false,
            setting: false,
            set: None,
            text: String::new(),
            page: Page::Empty,
            over: Vec::new(),
            drawn: None,
            first: None,
            due: None,
            since: None,
            noted: false,
            jobs: HashMap::new(),
            next: 0,
            found: VecDeque::new(),
            trouble: None,
            say: None,
            clips: VecDeque::new(),
            wrote: None,
        }
    }

    pub fn hear(&mut self, message: ToPlugin, payload: &[u8]) {
        match message {
            ToPlugin::Open { record, .. } => self.opened(record, payload),
            ToPlugin::Close => self.closed(),
            _ if !self.open && !matches!(message, ToPlugin::Saved { .. }) => {}
            ToPlugin::Input { text } => self.typed(text),
            ToPlugin::Event { event } => self.event(event),
            ToPlugin::Http { request, outcome } => self.answered(request, &outcome, payload),
            ToPlugin::Written { request, outcome } => self.written(request, outcome),
            ToPlugin::Saved { request, outcome } => self.saved(request, &outcome),
            _ => {}
        }
    }

    /// What the result list says of `text`. The record may not have been told yet, so nothing in here is kept or sent, and
    /// whether the net may be used is known from the last time.
    pub fn answer(&self, text: &str, from: AskFrom) -> Option<Answer> {
        let answer = answer::answer((self.books.read)(text), text, from, self.kept.accent);
        let off = !self.kept.online || self.keeps == Keeps::No && self.desktop.is_offline();
        answer.filter(|answer| !(answer.offer && off))
    }

    /// In how many milliseconds [`Panel::tick`] has something to do.
    pub fn wait(&self) -> Option<u64> {
        let noted = self.since.map(|since| since + STAYS);
        let next = [self.first, self.due, noted].into_iter().flatten().min()?;
        Some(next.saturating_sub(self.desktop.millis()))
    }

    pub fn tick(&mut self) {
        let now = self.desktop.millis();
        if self.first.is_some_and(|at| at <= now) {
            self.draw();
        }
        if self.due.is_some_and(|at| at <= now) {
            self.ask();
        }
        if self.since.is_some_and(|since| since + STAYS <= now) {
            self.since = None;
            self.note();
        }
    }

    fn opened(&mut self, record: Option<RecordOutcome>, payload: &[u8]) {
        self.take_record(record, payload);
        self.open = true;
        self.text.clear();
        (self.page, self.over) = (Page::Empty, Vec::new());
        (self.drawn, self.wrote) = (None, None);
        self.turned();
        self.first = Some(self.desktop.millis() + FIRST);
        let text = match self.keeps {
            Keeps::Yes => return,
            Keeps::No if self.kept.online => return,
            Keeps::No => "没读到保存的设置，这次只查本机的词库，也不保存",
            Keeps::Odd(kept::Odd::Newer) => {
                "保存的设置来自更新版的查词，这次只查本机的词库，也不保存"
            }
            Keeps::Odd(kept::Odd::Broken) => "保存的设置已损坏，这次只查本机的词库，也不保存",
        };
        self.remote.notify(text, Level::Warning);
    }

    fn closed(&mut self) {
        self.open = false;
        // What was on show is not looked up again by what the settings do.
        self.text.clear();
        (self.page, self.over) = (Page::Empty, Vec::new());
        self.desktop.hush();
        (self.first, self.due, self.since, self.say) = (None, None, None, None);
        self.drawn = None;
        // The host answers these no more.
        self.jobs.retain(|_, job| matches!(job, Job::Save(_)));
    }

    /// With the panel or the settings open already, what is here is newer than the record.
    fn take_record(&mut self, record: Option<RecordOutcome>, payload: &[u8]) {
        if self.open || self.setting {
            return;
        }
        let ours = std::mem::take(&mut self.sent);
        self.sent.push(mark(payload));
        // Not known to be on: the person may have turned it off.
        let quiet = || {
            let mut kept = Kept::default();
            kept.online = false;
            kept
        };
        let (kept, keeps) = match record {
            None => (Kept::default(), Keeps::No),
            Some(RecordOutcome::Empty) => (Kept::default(), Keeps::Yes),
            Some(RecordOutcome::Data { .. }) => match Kept::read(payload) {
                Ok(kept) => (kept, Keeps::Yes),
                Err(odd) => (quiet(), Keeps::Odd(odd)),
            },
            Some(RecordOutcome::Unreadable) => (quiet(), Keeps::Odd(kept::Odd::Broken)),
            Some(RecordOutcome::Failed) => (quiet(), Keeps::No),
        };
        // The host takes nothing once both are closed, and says that a save which was on its way then failed. Where nobody
        // else wrote the record since, what is here is that record and what came after it.
        let ours = keeps == Keeps::Yes && self.keeps == Keeps::Yes && ours.contains(&mark(payload));
        if ours && kept != self.kept {
            self.save();
        } else {
            (self.kept, self.keeps) = (kept, keeps);
        }
        self.note_online();
    }

    fn typed(&mut self, text: String) {
        let page = self.read(&text);
        let typed = text != self.text;
        let same = page == self.page && (self.over.is_empty() || !typed);
        self.text = text;
        if !same {
            (self.page, self.over) = (page, Vec::new());
            self.turned();
        } else if typed && self.due.is_some() {
            // A blank after the word: the person still types.
            self.due = Some(self.desktop.millis() + PAUSE);
        }
        self.draw();
    }

    fn read(&self, text: &str) -> Page {
        let text = text.trim();
        if text == view::EXPORT {
            return Page::Export;
        }
        match (self.books.read)(text) {
            Asked::Nothing => Page::Empty,
            Asked::Known(entry) => Page::word(entry),
            Asked::Parts(entries) => match <[Entry; 1]>::try_from(entries) {
                Ok([entry]) => Page::Word {
                    word: entry.word.clone(),
                    offline: Some(entry),
                    inside: Some(text.into()),
                },
                Err(entries) if entries.is_empty() => Page::Other(text.into()),
                Err(mut entries) => {
                    once(&mut entries, |e| &e.word);
                    Page::Parts(entries)
                }
            },
            Asked::Unknown(word) => Page::Word {
                word,
                offline: None,
                inside: None,
            },
            Asked::Chinese(text) => Page::Chinese(text),
            Asked::Other => Page::Other(text.into()),
        }
    }

    fn page(&self) -> &Page {
        self.over.last().unwrap_or(&self.page)
    }

    /// Another page is on show.
    fn turned(&mut self) {
        (self.trouble, self.say, self.since) = (None, None, None);
        self.noted = false;
        let due = self.wanted().filter(|_| self.at_once());
        self.due = due.map(|_| self.desktop.millis() + PAUSE);
        self.settle();
    }

    /// Whether Youdao is asked for what is on show without a word from the person. What is among the words is no secret.
    fn at_once(&self) -> bool {
        match self.page() {
            Page::Word {
                offline: Some(_), ..
            } => true,
            page => page.query().is_some_and(terms::at_once),
        }
    }

    /// Opens what a list or an answer names, which is no sentence whatever it looks like.
    fn open_word(&mut self, word: &str) {
        self.note();
        // Long Chinese that was looked up before may be a sentence all the same: that is asked for again.
        let theirs = matches!(self.page(), Page::Empty);
        let page = match self.read(word) {
            page @ (Page::Word { inside: None, .. } | Page::Chinese(_)) => page,
            _ => Page::Word {
                word: word.into(),
                offline: (self.books.look)(word),
                inside: None,
            },
        };
        self.go(page, !theirs);
    }

    /// `ours`: it is named by the words here or by Youdao, and not by what the person typed once.
    fn go(&mut self, page: Page, ours: bool) {
        self.over.push(page);
        self.turned();
        // Nobody types, and the person chose it: there is nothing to wait for.
        if ours || self.at_once() {
            self.ask();
        }
    }

    /// What Youdao is still to be asked.
    fn wanted(&self) -> Option<String> {
        // With no panel there is nobody to ask for.
        let may = self.open && self.kept.online;
        let query = self.page().query().filter(|_| may)?;
        let known = self.found_for(query).is_some() || self.asks_for(query);
        (!known).then(|| query.to_string())
    }

    fn found_for(&self, query: &str) -> Option<&Found> {
        let found = self.found.iter().find(|(of, _)| of == query);
        found.map(|(_, found)| found)
    }

    fn asks_for(&self, query: &str) -> bool {
        let mut jobs = self.jobs.values();
        jobs.any(|job| matches!(job, Job::Look(of) if of == query))
    }

    fn ask(&mut self) {
        self.due = None;
        if let Some(query) = self.wanted() {
            self.trouble = None;
            let url = (self.books.url)(&query);
            self.get(url, Job::Look(query));
        }
    }

    fn get(&mut self, url: String, job: Job) {
        let request = self.begin(job);
        let message = FromPlugin::Http {
            request,
            method: Method::Get,
            url,
            headers: Vec::new(),
            wait: Some(WAIT),
            after: None,
        };
        self.remote.send(&message, &[]);
    }

    fn begin(&mut self, job: Job) -> RequestId {
        self.next = self.next.wrapping_add(1);
        let request = RequestId(self.next);
        self.jobs.insert(request, job);
        request
    }

    fn answered(&mut self, request: RequestId, outcome: &HttpOutcome, body: &[u8]) {
        let came = match outcome {
            HttpOutcome::Response { status, .. } if (200..300).contains(status) => Ok(body),
            HttpOutcome::Unreachable => Err(Trouble::Net),
            _ => Err(Trouble::Service),
        };
        match self.jobs.remove(&request) {
            Some(Job::Look(query)) => self.looked(query, came),
            Some(Job::Voice(clip)) => self.heard(clip, came),
            _ => {}
        }
    }

    fn looked(&mut self, query: String, came: Result<&[u8], Trouble>) {
        let found = came.and_then(|body| (self.books.found)(body).ok_or(Trouble::Service));
        let shown = self.page().query() == Some(&query);
        match found {
            Ok(mut found) => {
                once(&mut found.english, |w| &w.word);
                let unknown = found.english.iter_mut().filter(|w| w.meaning.is_empty());
                for word in unknown {
                    let entry = (self.books.look)(&word.word);
                    word.meaning = entry.map(|e| gist(&e)).unwrap_or_default();
                }
                // What is on show is not the oldest, however long ago it was asked for.
                let page = self.over.last().unwrap_or(&self.page);
                let on_show = |(of, _): &(String, Found)| page.query() == Some(of);
                if let Some(at) = self.found.iter().position(on_show) {
                    let shows = self.found.remove(at);
                    self.found.extend(shows);
                }
                keep(&mut self.found, query, found, MOST_FOUND);
            }
            Err(trouble) if shown => self.trouble = Some(trouble),
            Err(_) => {}
        }
        if shown {
            self.settle();
            self.draw();
        }
    }

    /// What is known of the word on show. Where only Youdao had it and cannot be asked, that is what was kept of it.
    fn entry(&self) -> Option<Entry> {
        let page = self.page();
        let found = page.query().and_then(|q| self.found_for(q));
        entry(page, found).or_else(|| {
            let Page::Word { word, .. } = page else {
                return None;
            };
            let note = self.kept.note(word)?;
            let meaning = Some(note.meaning.clone()).filter(|m| !m.is_empty());
            let sense = |text| Sense {
                part: String::new(),
                text,
            };
            Some(Entry {
                word: note.word.clone(),
                senses: meaning.map(sense).into_iter().collect(),
                ..Entry::default()
            })
        })
    }

    /// What is on show, as it is kept: the word or the Chinese, and what it means.
    fn subject(&self) -> Option<(String, String)> {
        if let Page::Chinese(text) = self.page() {
            let english = &self.found_for(text)?.english;
            let first: Vec<&str> = english.iter().take(3).map(|w| w.word.as_str()).collect();
            return (!first.is_empty()).then(|| (text.clone(), first.join("；")));
        }
        self.entry().map(|entry| (entry.word.clone(), gist(&entry)))
    }

    /// The person has something to read from now on.
    fn settle(&mut self) {
        if !self.noted && self.since.is_none() && self.subject().is_some() {
            self.since = Some(self.desktop.millis());
        }
    }

    /// What is on show was looked up: it was there long enough, or the person did something with it.
    fn note(&mut self) {
        let Some((word, meaning)) = self.subject().filter(|_| !self.noted) else {
            return;
        };
        (self.noted, self.since) = (true, None);
        if self.kept.remember && self.keeps == Keeps::Yes {
            self.kept.saw(&word, &meaning, self.desktop.now());
            self.save();
        }
    }

    fn save(&mut self) {
        if self.keeps == Keeps::Yes {
            let request = self.begin(Job::Save(self.set.clone()));
            let record = self.kept.record();
            self.sent.push(mark(&record));
            self.remote.save(request, &record);
        }
    }

    fn saved(&mut self, request: RequestId, outcome: &SaveOutcome) {
        let Some(Job::Save(row)) = self.jobs.remove(&request) else {
            return;
        };
        // With both closed the next of them to open sees to it (`take_record`).
        let away = !self.open && !self.setting;
        if *outcome == SaveOutcome::Saved || away {
            return;
        }
        let text = "没能保存，请再试一次";
        let row = row.filter(|_| self.setting);
        let mut page = self.settings();
        if let Some(row) = row.filter(|row| page.row(row).is_some()) {
            page.trouble = Some(Refusal {
                row,
                text: text.into(),
            });
            self.remote.settings(page);
        } else {
            self.remote.notify(text, Level::Error);
        }
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Acted { action, .. } => self.act(&action),
            Event::RowClicked { row, .. } => self.pick(&row, false),
            Event::RowButton { row, .. } => self.pick(&row, true),
            // The panel was opened with a text, or there is nothing yet for Enter to do. Either way nobody types on. But the
            // person has not seen yet that this would send what may be a sentence.
            Event::Entered { .. } if self.at_once() => self.ask(),
            _ => {}
        }
        self.draw();
    }

    fn act(&mut self, action: &str) {
        match action {
            "say" => self.say(),
            "star" => self.star(),
            "copy" => {
                let text = match self.page() {
                    Page::Other(text) => text.clone(),
                    page => match self.entry() {
                        Some(entry) => entry.word,
                        None => page.query().unwrap_or_default().into(),
                    },
                };
                self.note();
                self.copy(&text, "");
            }
            "accent" => self.set_accent(match self.kept.accent {
                Accent::Uk => Accent::Us,
                Accent::Us => Accent::Uk,
            }),
            "again" => {
                self.trouble = None;
                self.ask();
            }
            "back" => {
                self.over.pop();
                self.turned();
            }
            "first" => self.pick_first(false),
            "details" => self.pick_first(true),
            "export" => self.export(),
            "folder" => {
                if let Some(file) = self.wrote {
                    self.remote.reveal(file);
                }
            }
            "forget" => {
                self.kept.forget_seen();
                self.save();
            }
            "restart" => self.restart(),
            "online" => self.go_online(!self.kept.online),
            "remember" => {
                self.kept.remember = !self.kept.remember;
                self.save();
            }
            _ => {
                let site = view::SITES.iter().find(|site| site.id == action);
                if let (Some(site), Some((word, _))) = (site, self.word()) {
                    self.note();
                    self.browse(&site.url(&word));
                }
            }
        }
    }

    /// The word on show, whether anything is known of it or not.
    fn word(&self) -> Option<(String, Option<Entry>)> {
        let Page::Word { word, .. } = self.page() else {
            return None;
        };
        let entry = self.entry();
        let word = entry.as_ref().map_or(word, |entry| &entry.word).clone();
        Some((word, entry))
    }

    /// What the rows of the list on show are about, from the top.
    fn rows(&self) -> Vec<String> {
        match self.page() {
            Page::Empty => view::notes(&self.kept).map(|n| n.word.clone()).collect(),
            Page::Parts(entries) => entries.iter().map(|e| e.word.clone()).collect(),
            Page::Chinese(text) => {
                let english = self.found_for(text).map(view::english);
                let words = english.into_iter().flatten();
                words.map(|w| w.word.clone()).collect()
            }
            _ => Vec::new(),
        }
    }

    fn pick(&mut self, row: &str, details: bool) {
        let rows = self.rows();
        if let Some(word) = rows.iter().find(|word| view::row_id(word) == row) {
            self.take(word, details);
        }
    }

    fn pick_first(&mut self, details: bool) {
        if let Some(word) = self.rows().first() {
            self.take(word, details);
        }
    }

    fn take(&mut self, word: &str, details: bool) {
        if let Page::Parts(entries) = self.page() {
            if let Some(entry) = entries.iter().find(|e| e.word == word).cloned() {
                self.go(Page::word(entry), true);
            }
        } else if matches!(self.page(), Page::Chinese(_)) && !details {
            self.give(word);
        } else {
            self.open_word(word);
        }
    }

    /// The English the person chose goes to where they write, by themselves where this FinalTools does not paste.
    fn give(&mut self, text: &str) {
        self.note();
        if self.remote.takes_paste() {
            self.remote.paste(text);
        } else {
            self.copy(text, "，回到原来的地方按 Ctrl+V");
        }
    }

    fn copy(&self, text: &str, then: &str) {
        if self.desktop.copy(text) {
            let text = view::line(text, view::MOST_SAID);
            self.remote
                .notify(&format!("已复制 {text}{then}"), Level::Info);
        } else {
            let text = "没复制成：剪贴板被别的程序占用，再试一次";
            self.remote.notify(text, Level::Error);
        }
    }

    fn browse(&self, url: &str) {
        if self.desktop.browse(url) {
            // The input window would stay over the browser.
            self.remote.close();
        } else {
            self.remote.notify("没能打开默认浏览器", Level::Error);
        }
    }

    fn star(&mut self) {
        let Page::Word { .. } = self.page() else {
            return;
        };
        let Some((word, meaning)) = self.subject() else {
            return;
        };
        self.note();
        if self.keeps != Keeps::Yes {
            self.remote.notify("现在保存不了收藏", Level::Warning);
            return;
        }
        if self.kept.is_starred(&word) {
            self.kept.unstar(&word);
        } else if !self.kept.star(&word, &meaning, self.desktop.now()) {
            let text = format!("最多收藏 {} 个，先取消一些", kept::MAX_STARRED);
            self.remote.notify(&text, Level::Warning);
            return;
        }
        self.save();
    }

    fn say(&mut self) {
        let Some((word, _)) = self.word() else {
            return;
        };
        self.note();
        let clip = (word, self.kept.accent);
        if let Some((_, sound)) = self.clips.iter().find(|(of, _)| *of == clip) {
            self.desktop.play(sound);
        } else if !self.kept.online {
            let text = "发音要联网，「联网查词」现在关着";
            self.remote.notify(text, Level::Warning);
        } else {
            let asked = |job: &Job| matches!(job, Job::Voice(of) if *of == clip);
            if !self.jobs.values().any(asked) {
                let url = (self.books.voice)(&clip.0, clip.1);
                self.get(url, Job::Voice(clip.clone()));
            }
            self.say = Some(clip);
        }
    }

    fn heard(&mut self, clip: Clip, came: Result<&[u8], Trouble>) {
        let awaited = self.say.as_ref() == Some(&clip);
        if awaited {
            self.say = None;
        }
        match came {
            Ok(sound) if !sound.is_empty() => {
                if awaited {
                    self.desktop.play(sound);
                }
                keep(&mut self.clips, clip, sound.to_vec(), MOST_CLIPS);
            }
            _ if !awaited => {}
            Err(Trouble::Net) => self.remote.notify("没连上网，放不了发音", Level::Warning),
            _ => self.remote.notify("有道没有给出发音", Level::Warning),
        }
    }

    fn export(&mut self) {
        if self.kept.starred().is_empty() {
            return;
        }
        let csv = kept::csv(self.kept.starred(), self.desktop.east());
        let request = self.begin(Job::Write);
        let message = FromPlugin::Write {
            request,
            name: FILE.into(),
            beside: None,
        };
        self.remote.send(&message, &csv);
    }

    fn written(&mut self, request: RequestId, outcome: WriteOutcome) {
        if self.jobs.remove(&request).is_none() {
            return;
        }
        match outcome {
            WriteOutcome::Written { file, name } => {
                self.wrote = Some(file);
                self.remote.notify(&format!("已导出 {name}"), Level::Info);
            }
            WriteOutcome::Declined => {}
            _ => self.remote.notify("没能写出文件，请再试一次", Level::Error),
        }
        self.draw();
    }

    /// Everything anew, over a record that is not understood.
    fn restart(&mut self) {
        if let Keeps::Odd(_) = self.keeps {
            (self.kept, self.keeps) = (Kept::default(), Keeps::Yes);
            self.note_online();
            self.save();
            self.turned();
        }
    }

    fn set_accent(&mut self, accent: Accent) {
        self.kept.accent = accent;
        // What is on its way is in the other one.
        self.say = None;
        self.save();
    }

    /// For [`Panel::answer`], which may be asked before the record is told.
    fn note_online(&self) {
        if self.keeps != Keeps::No {
            self.desktop.set_offline(!self.kept.online);
        }
    }

    fn go_online(&mut self, online: bool) {
        self.kept.online = online;
        self.note_online();
        self.save();
        self.say = None;
        self.due = None;
        if online && self.open && self.at_once() {
            self.ask();
        }
    }

    fn draw(&mut self) {
        self.first = None;
        if !self.open {
            return;
        }
        let query = self.page().query();
        let found = query.and_then(|q| self.found_for(q));
        let waits = found.is_none() && self.trouble.is_none() && self.kept.online;
        let held = waits && !self.at_once() && self.wanted().is_some();
        let tree = view::tree(&view::Scene {
            page: self.page(),
            entry: self.entry(),
            found,
            waits: waits && !held,
            held,
            trouble: self.trouble,
            kept: &self.kept,
            keeps: self.keeps,
            back: !self.over.is_empty(),
            wrote: self.wrote.is_some(),
            all: !self.remote.takes_settings(),
            pastes: self.remote.takes_paste(),
        });
        if self.drawn.as_ref() != Some(&tree) {
            self.remote.ui(tree.clone());
            self.drawn = Some(tree);
        }
    }

    pub fn settings_open(&mut self, record: Option<RecordOutcome>, payload: &[u8]) {
        self.take_record(record, payload);
        self.setting = true;
    }

    pub fn settings_closed(&mut self) {
        self.setting = false;
    }

    pub fn settings(&self) -> settings::Page {
        view::settings_page(&self.kept, self.keeps)
    }

    pub fn changed(&mut self, id: &str, value: &Value) -> Result<(), String> {
        self.set = Some(id.into());
        let done = self.change(id, value);
        self.set = None;
        done
    }

    fn change(&mut self, id: &str, value: &Value) -> Result<(), String> {
        if id == "restart" {
            self.restart();
        } else if self.keeps != Keeps::Yes {
            return Err("现在保存不了设置，请重新打开再试一次".into());
        } else {
            match (id, value) {
                ("online", Value::On(on)) => self.go_online(*on),
                ("accent", Value::Chosen(accent)) => {
                    let uk = accent == view::UK;
                    self.set_accent(if uk { Accent::Uk } else { Accent::Us });
                }
                ("remember", Value::On(on)) => {
                    self.kept.remember = *on;
                    self.save();
                }
                ("forget", Value::Pressed) => {
                    self.kept.forget_seen();
                    self.save();
                }
                _ => return Ok(()),
            }
        }
        self.draw();
        Ok(())
    }
}

/// Tells one record from another, which may be of some megabytes.
fn mark(record: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    record.hash(&mut hasher);
    hasher.finish()
}

/// Leaves the first of each word: two rows of a list may not be the same.
fn once<T>(all: &mut Vec<T>, word: impl Fn(&T) -> &String) {
    let mut seen = HashSet::new();
    all.retain(|one| seen.insert(word(one).clone()));
}

/// Puts `value` last, in place of the one there was and of the oldest where there are too many.
fn keep<K: PartialEq, V>(all: &mut VecDeque<(K, V)>, key: K, value: V, most: usize) {
    all.retain(|(of, _)| *of != key);
    all.push_back((key, value));
    while all.len() > most {
        all.pop_front();
    }
}

/// What is known of the word: what the plug-in has stays as it is and in its place, and what only Youdao has comes under it.
fn entry(page: &Page, found: Option<&Found>) -> Option<Entry> {
    let Page::Word { word, offline, .. } = page else {
        return None;
    };
    let online = found.and_then(|f| f.entry.as_ref());
    let Some(mut entry) = offline.clone() else {
        let mut entry = online.cloned()?;
        if entry.word.trim().is_empty() {
            entry.word.clone_from(word);
        }
        return Some(entry);
    };
    if let Some(online) = online.filter(|o| o.word.eq_ignore_ascii_case(&entry.word)) {
        for (own, theirs) in [(&mut entry.uk, &online.uk), (&mut entry.us, &online.us)] {
            if own.is_empty() {
                own.clone_from(theirs);
            }
        }
        // The same part of speech is the same thing said in other words.
        let there: Vec<String> = entry.senses.iter().map(|s| kin(&s.part)).collect();
        let new = online.senses.iter().filter(|s| {
            let kin = kin(&s.part);
            !kin.is_empty() && !there.contains(&kin)
        });
        entry.senses.extend(new.cloned());
    }
    Some(entry)
}

/// Dictionaries write the same part of speech in more than one way.
fn kin(part: &str) -> String {
    let part = part.trim().trim_end_matches('.').to_lowercase();
    match part.as_str() {
        "a" | "s" | "adj" => "adj".into(),
        "ad" | "r" | "adv" => "adv".into(),
        "vt" | "vi" | "v" | "vt.& vi" | "vt.&vi" => "v".into(),
        "int" | "interj" => "int".into(),
        _ => part,
    }
}

/// What a word means, in one line.
pub(crate) fn gist(entry: &Entry) -> String {
    let sense = |s: &crate::kinds::Sense| format!("{} {}", s.part, s.text).trim().to_string();
    let all: Vec<String> = entry.senses.iter().map(sense).collect();
    view::line(&all.join("；"), view::MOST_GIST)
}

/// The panel and a thread that sees to its [`Panel::tick`]. The thread ends with it.
pub struct Timed(Arc<Shared>);

struct Shared {
    /// None once it is over.
    panel: Mutex<Option<Panel>>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Option<Panel>> {
        self.panel.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Timed {
    pub fn new(panel: Panel) -> Timed {
        let shared = Arc::new(Shared {
            panel: Mutex::new(Some(panel)),
            changed: Condvar::new(),
        });
        let own = Arc::clone(&shared);
        std::thread::spawn(move || {
            let mut held = own.lock();
            while let Some(panel) = held.as_mut() {
                held = match panel.wait() {
                    Some(0) => {
                        panel.tick();
                        held
                    }
                    Some(ms) => {
                        let time = std::time::Duration::from_millis(ms);
                        let woken = own.changed.wait_timeout(held, time);
                        woken.unwrap_or_else(PoisonError::into_inner).0
                    }
                    None => own
                        .changed
                        .wait(held)
                        .unwrap_or_else(PoisonError::into_inner),
                };
            }
        });
        Timed(shared)
    }

    pub fn with<R>(&self, act: impl FnOnce(&mut Panel) -> R) -> R {
        let mut held = self.0.lock();
        let panel = held.as_mut().expect("it is there until this is dropped");
        let result = act(panel);
        self.0.changed.notify_all();
        result
    }
}

impl Drop for Timed {
    fn drop(&mut self) {
        *self.0.lock() = None;
        self.0.changed.notify_all();
    }
}

#[cfg(test)]
mod tests;
