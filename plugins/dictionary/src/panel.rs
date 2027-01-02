//! The panel: what is asked for, what is known of it, and what the person does with it. Nothing here touches Windows:
//! [`Desktop`] does.
//!
//! The words that come with the plug-in are shown at once. Youdao is asked when the person stops typing, and what it says is
//! put under what is there. What came for another word than the one on show is kept for when that is asked for again, and
//! never drawn. A sentence is never put to Youdao, and what may be one only when the person says so: it is translated
//! ([`translating`]), which they say as well.

mod translating;

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use ft_plugin_guest::core::process::AskFrom;
use ft_plugin_guest::core::protocol::{
    Answer, FileId, FromPlugin, HttpOutcome, Level, Method, RecordOutcome, RequestId, SaveOutcome,
    ToPlugin, WriteOutcome,
};
use ft_plugin_guest::core::settings::{self, Trouble as Refusal, Value};
use ft_plugin_guest::core::ui::{Event, Tree};
use ft_plugin_guest::Remote;

use crate::chosen::Chosen;
use crate::kept::{self, Kept};
use crate::kinds::{Accent, Asked, Entry, Found, Lang, Sense, Term, Tongue, Voice};
use crate::passage::Way;
use crate::translate::{Ask, By};
use crate::{answer, chinese, japanese, terms, view, words, youdao};
use ai_line::cli::{Live, Told};
use ai_line::who::Who;
use translating::Talk;
pub(crate) use translating::{Fault, Shown};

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
    /// What [`Desktop::jot`] was told last, in an earlier run too, if anything.
    fn jotted(&self) -> Option<Chosen>;
    fn jot(&self, chosen: &Chosen);
    /// Those whose program is on this computer.
    fn programs(&self) -> Vec<Who>;
    /// Starts the program of `who` as one that translates, after `wait` or once it is asked something. What it tells comes to
    /// [`Panel::told`] with this number.
    fn start(&self, number: u32, who: Who, wait: Duration) -> Box<dyn Live>;
}

/// Where the panel looks things up.
#[derive(Clone, Copy)]
pub struct Books {
    pub read: fn(&str, Lang) -> Asked,
    pub look: fn(&Term, Lang) -> Option<Entry>,
    /// Whether this is Japanese and no Chinese.
    pub only: fn(&str) -> bool,
    pub url: fn(&Term) -> String,
    pub found: fn(&[u8], Tongue) -> Option<Found>,
    pub voice: fn(&str, Voice) -> String,
}

impl Default for Books {
    fn default() -> Books {
        Books {
            read: terms::read,
            look: |term, lang| match term.tongue {
                Tongue::English => words::look(&term.text),
                Tongue::Japanese => japanese::look(&term.text, lang).into_iter().next(),
                Tongue::Chinese => chinese::look(&term.text),
            },
            only: japanese::only,
            url: youdao::url,
            found: |body, tongue| youdao::read(body, tongue).ok(),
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
        term: Term,
        offline: Option<Entry>,
        /// The name in code it was taken out of.
        inside: Option<String>,
        /// What the same characters are in the other language, where a Chinese word is one that is explained: 学校.
        other: Option<Box<Entry>>,
    },
    /// An English word, and the Chinese for it that is here. For one who has FinalTools in English.
    Given {
        entry: Entry,
        words: Vec<Entry>,
    },
    Parts(Vec<Entry>),
    Chinese {
        text: String,
        /// It is a Japanese word too.
        japanese: Option<Entry>,
    },
    /// What is translated as a whole.
    Passage {
        text: String,
        way: Way,
        /// The page of it where it may be an expression all the same, which Youdao can be asked for.
        word: Option<Box<Page>>,
    },
    /// Nothing for a dictionary.
    Other(String),
}

impl Page {
    fn word(entry: Entry) -> Page {
        Page::Word {
            term: entry.term(),
            offline: Some(entry),
            inside: None,
            other: None,
        }
    }

    /// What there is of a word that is here, for one who has FinalTools in `lang`.
    fn known(entry: Entry, lang: Lang) -> Page {
        if lang == Lang::English && entry.tongue == Tongue::English {
            let words = chinese::given(&entry);
            if !words.is_empty() {
                return Page::Given { entry, words };
            }
        }
        Page::word(entry)
    }

    fn tongue(&self) -> Option<Tongue> {
        match self {
            Page::Word { term, .. } => Some(term.tongue),
            _ => None,
        }
    }

    /// The other language of it comes to the front, if there is one.
    fn turn(&mut self) -> bool {
        let Page::Word {
            term,
            offline,
            other,
            ..
        } = self
        else {
            return false;
        };
        let Some(entry) = other.take() else {
            return false;
        };
        *term = entry.term();
        *other = offline.replace(*entry).map(Box::new);
        true
    }

    /// What Youdao may be asked, where Chinese is looked up in `to`.
    fn query(&self, to: Tongue) -> Option<Term> {
        match self {
            Page::Word { term, .. } => Some(term.clone()),
            Page::Chinese { text, .. } => Some(Term::new(text, to)),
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
    Look(Term),
    Voice(Clip),
    Translate(Ask, By),
    /// With the row of the settings it is for.
    Save(Option<String>),
    Write,
}

type Clip = (String, Voice);

pub struct Panel {
    remote: Remote,
    desktop: Box<dyn Desktop>,
    books: Books,
    lang: Lang,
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
    /// It was opened from the result list, and nothing was typed since.
    fresh: bool,
    /// The first of those over the page came by itself: the Japanese word the result list told of.
    told: bool,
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
    found: VecDeque<(Term, Found)>,
    trouble: Option<Trouble>,
    /// What is to be heard once it is there.
    say: Option<Clip>,
    clips: VecDeque<(Clip, Vec<u8>)>,
    wrote: Option<FileId>,
    talk: Talk,
}

impl Panel {
    pub fn new(remote: Remote, desktop: Box<dyn Desktop>, books: Books) -> Panel {
        Panel {
            remote,
            desktop,
            books,
            lang: Lang::default(),
            kept: Kept::default(),
            keeps: Keeps::No,
            sent: Vec::new(),
            open: false,
            setting: false,
            set: None,
            text: String::new(),
            page: Page::Empty,
            over: Vec::new(),
            fresh: false,
            told: false,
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
            talk: Talk::default(),
        }
    }

    /// FinalTools is in this language from now on.
    pub fn set_lang(&mut self, lang: Lang) {
        if lang == self.lang {
            return;
        }
        // In English what is typed may have been turned over to its other language.
        let passage = matches!(self.page, Page::Passage { .. });
        let turned = !passage && self.page != self.read(&self.text);
        let asked = self.query();
        self.lang = lang;
        let mut found = std::mem::take(&mut self.found);
        for (query, found) in &mut found {
            for word in &mut found.words {
                word.meaning.clear();
            }
            self.explain(query, found);
        }
        self.found = found;
        if self.setting {
            self.remote.settings(self.settings());
        }
        if self.open {
            let page = self.read(&self.text);
            let page = std::mem::replace(&mut self.page, page);
            if passage || matches!(self.page, Page::Passage { .. }) {
                self.drop_passage();
            }
            let mut over = std::mem::take(&mut self.over);
            if std::mem::take(&mut self.told) {
                // It came by itself, and in English what is under it is that word.
                over.remove(0);
            } else if turned {
                over.insert(0, page);
            }
            self.over = over.into_iter().map(|p| self.again_in(p)).collect();
            // A word and all that is said of it are one page in Chinese.
            self.over.dedup();
            if self.over.first() == Some(&self.page) {
                self.over.remove(0);
            }
            // What was heard of the same word, and why nothing was, stays.
            if self.query() != asked {
                self.turned();
            }
            // One that waits for its first text goes on waiting.
            if self.first.is_none() {
                self.draw();
            }
        }
    }

    pub fn hear(&mut self, message: ToPlugin, payload: &[u8]) {
        match message {
            ToPlugin::Open { record, answer, .. } => {
                self.opened(record, payload);
                self.fresh = answer.is_some();
                self.opened_passage(self.fresh);
            }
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
    pub fn answer(&mut self, text: &str, from: AskFrom) -> Option<Answer> {
        let word = answer::answer(
            (self.books.read)(text, self.lang),
            text,
            from,
            self.kept.accent,
            self.lang,
        );
        let off = !self.kept.online || self.keeps == Keeps::No && self.desktop.is_offline();
        let word = word.filter(|word| !(word.offer && off));
        // What is typed without the keyword is for whatever the person is after.
        word.or_else(|| match from {
            AskFrom::Typed => None,
            from => self.offer(text, from == AskFrom::Attached),
        })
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
        self.look_for_programs();
        self.open = true;
        self.text.clear();
        (self.page, self.over, self.told) = (Page::Empty, Vec::new(), false);
        (self.drawn, self.wrote) = (None, None);
        self.turned();
        self.first = Some(self.desktop.millis() + FIRST);
        let text = match self.keeps {
            Keeps::Yes => return,
            Keeps::No if self.kept.online => return,
            Keeps::No => self.lang.say(
                "没读到保存的设置，这次只查本机的词库，不翻译句子，也不保存",
                "Couldn’t read your saved settings. For now, only the dictionary on this PC is used, sentences aren’t translated, and nothing is saved",
            ),
            Keeps::Odd(kept::Odd::Newer) => self.lang.say(
                "保存的设置来自更新版的翻译，这次只查本机的词库，不翻译句子，也不保存",
                "Your settings are from a newer version of Translate. For now, only the dictionary on this PC is used, sentences aren’t translated, and nothing is saved",
            ),
            Keeps::Odd(kept::Odd::Broken) => self.lang.say(
                "保存的设置已损坏，这次只查本机的词库，不翻译句子，也不保存",
                "Your settings are damaged. For now, only the dictionary on this PC is used, sentences aren’t translated, and nothing is saved",
            ),
        };
        self.remote.notify(text, Level::Warning);
    }

    fn closed(&mut self) {
        self.open = false;
        // What was on show is not looked up again by what the settings do.
        self.text.clear();
        (self.page, self.over) = (Page::Empty, Vec::new());
        self.desktop.hush();
        self.closed_passage();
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
        self.jot();
    }

    fn typed(&mut self, text: String) {
        let page = self.read(&text);
        let typed = text != self.text;
        let same = page == self.page && (self.over.is_empty() || !typed);
        self.text = text;
        let fresh = std::mem::take(&mut self.fresh);
        if !fresh {
            self.opened_passage(false);
        }
        if !same {
            self.drop_passage();
            (self.page, self.over) = (page, Vec::new());
            self.told = false;
            if let (Page::Chinese { text, japanese }, true) = (&self.page, fresh) {
                let word = japanese.clone().filter(|_| (self.books.only)(text));
                self.over.extend(word.map(Page::word));
                self.told = !self.over.is_empty();
            }
            self.turned();
        } else if typed && self.due.is_some() {
            // A blank after the word: the person still types.
            self.due = Some(self.desktop.millis() + PAUSE);
        }
        self.tend_passage();
        self.draw();
    }

    fn read(&self, text: &str) -> Page {
        self.or_passage(text.trim(), self.read_word(text))
    }

    /// As a dictionary reads it.
    fn read_word(&self, text: &str) -> Page {
        let text = text.trim();
        if view::is_export(text) {
            return Page::Export;
        }
        match (self.books.read)(text, self.lang) {
            Asked::Nothing => Page::Empty,
            Asked::Known(entry) => Page::known(entry, self.lang),
            Asked::Parts(entries) => match <[Entry; 1]>::try_from(entries) {
                Ok([entry]) => Page::Word {
                    term: entry.term(),
                    offline: Some(entry),
                    inside: Some(text.into()),
                    other: None,
                },
                Err(entries) if entries.is_empty() => Page::Other(text.into()),
                Err(mut entries) => {
                    once(&mut entries, |e| &e.word);
                    Page::Parts(entries)
                }
            },
            Asked::Unknown(word) => Page::Word {
                term: Term::new(&word, terms::tongue(&word)),
                offline: None,
                inside: None,
                other: None,
            },
            Asked::Chinese(text) if self.lang == Lang::English => match chinese::either(&text) {
                Some((entry, other)) => Page::Word {
                    term: entry.term(),
                    offline: Some(entry),
                    inside: None,
                    other: other.map(Box::new),
                },
                None => Page::Chinese {
                    text,
                    japanese: None,
                },
            },
            Asked::Chinese(text) => {
                let entry = (self.books.look)(&Term::new(&text, Tongue::Japanese), self.lang);
                Page::Chinese {
                    japanese: entry.filter(|e| e.form.is_none()),
                    text,
                }
            }
            Asked::Other => Page::Other(text.into()),
        }
    }

    /// A page over another one as it is in the language in use, which was the other one when it was opened.
    fn again_in(&self, page: Page) -> Page {
        match page {
            // Chinese is explained in English only, and looked up in another language in Chinese only.
            Page::Chinese { text, .. }
            | Page::Word {
                term:
                    Term {
                        text,
                        tongue: Tongue::Chinese,
                    },
                ..
            } => match self.read_word(&text) {
                page @ (Page::Word { .. } | Page::Chinese { .. }) => page,
                _ => Page::Chinese {
                    text,
                    japanese: None,
                },
            },
            Page::Given { entry, .. } => Page::known(entry, self.lang),
            Page::Word {
                term,
                offline,
                inside,
                ..
            } => Page::Word {
                offline: offline.map(|entry| japanese::again(entry, self.lang)),
                term,
                inside,
                other: None,
            },
            page => page,
        }
    }

    fn page(&self) -> &Page {
        self.over.last().unwrap_or(&self.page)
    }

    fn query(&self) -> Option<Term> {
        self.page().query(self.to())
    }

    /// What Chinese is looked up in. There is a choice for one who has it in Chinese alone.
    fn to(&self) -> Tongue {
        match self.lang {
            Lang::Chinese if self.kept.to == Tongue::Japanese => Tongue::Japanese,
            _ => Tongue::English,
        }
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
        !self.is_held(self.page()) && self.query().is_some()
    }

    /// Whether `page` is of something that Youdao is asked for only when the person says so.
    fn is_held(&self, page: &Page) -> bool {
        match page {
            Page::Word {
                offline: Some(_), ..
            } => false,
            page => (page.query(self.to())).is_some_and(|q| !terms::at_once(&q.text)),
        }
    }

    /// Opens what a list or an answer names, which is no sentence whatever it looks like.
    fn open_word(&mut self, term: &Term) {
        self.note();
        // Long Chinese that was looked up before may be a sentence all the same: that is asked for again.
        let theirs = matches!(self.page(), Page::Empty);
        let mut read = self.read_word(&term.text);
        let japanese = term.tongue == Tongue::Japanese;
        if let (Page::Chinese { .. }, Lang::English) = (&read, self.lang) {
            // It was starred where it was put together, and says as much again.
            let made = chinese::made(&term.text).filter(|_| !theirs || terms::at_once(&term.text));
            read = made.map_or(read, Page::word);
        } else if !japanese && read.tongue() == Some(Tongue::Japanese) {
            // Kept as Chinese: 手紙 is Japanese first only for who types it.
            read.turn();
        }
        let page = match read {
            page
            @ (Page::Word { inside: None, .. } | Page::Chinese { .. } | Page::Given { .. })
                if !japanese =>
            {
                page
            }
            _ => Page::Word {
                offline: (self.books.look)(term, self.lang),
                term: term.clone(),
                inside: None,
                other: None,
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
    fn wanted(&self) -> Option<Term> {
        // With no panel there is nobody to ask for.
        let may = self.open && self.kept.online;
        let query = self.query().filter(|_| may)?;
        let known = self.found_for(&query).is_some() || self.asks_for(&query);
        (!known).then_some(query)
    }

    fn found_for(&self, query: &Term) -> Option<&Found> {
        let found = self.found.iter().find(|(of, _)| of == query);
        found.map(|(_, found)| found)
    }

    fn asks_for(&self, query: &Term) -> bool {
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
            Some(Job::Translate(ask, by)) => self.translated(ask, by, outcome, body),
            _ => {}
        }
    }

    fn looked(&mut self, query: Term, came: Result<&[u8], Trouble>) {
        let found =
            came.and_then(|body| (self.books.found)(body, query.tongue).ok_or(Trouble::Service));
        let on_show = self.query();
        let shown = on_show.as_ref() == Some(&query);
        match found {
            Ok(mut found) => {
                once(&mut found.words, |w| &w.word);
                self.explain(&query, &mut found);
                // What is on show is not the oldest, however long ago it was asked for.
                let on_show = |(of, _): &(Term, Found)| on_show.as_ref() == Some(of);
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

    /// What the words mean that Youdao has for `query`: it gives the words alone.
    fn explain(&self, query: &Term, found: &mut Found) {
        // What an English word means is only known in Chinese.
        if query.tongue != Tongue::Japanese && self.lang != Lang::Chinese {
            return;
        }
        for word in found.words.iter_mut().filter(|w| w.meaning.is_empty()) {
            let term = Term::new(&word.word, query.tongue);
            let entry = (self.books.look)(&term, self.lang);
            word.meaning = entry.map(|e| brief(&e, self.lang)).unwrap_or_default();
        }
    }

    /// What is known of the word on show. Where only Youdao had it and cannot be asked, that is what was kept of it.
    fn entry(&self) -> Option<Entry> {
        let page = self.page();
        let found = self.query().and_then(|q| self.found_for(&q));
        entry(page, found).or_else(|| {
            let Page::Word { term, .. } = page else {
                return None;
            };
            let note = self.kept.note(term)?;
            let meaning = Some(note.meaning.clone()).filter(|m| !m.is_empty());
            let sense = |text| Sense {
                part: String::new(),
                text,
            };
            Some(Entry {
                word: note.word.clone(),
                tongue: term.tongue,
                senses: meaning.map(sense).into_iter().collect(),
                ..Entry::default()
            })
        })
    }

    /// What is on show, as it is kept: the word or the Chinese, and what it means.
    fn subject(&self) -> Option<(Term, String)> {
        if let Page::Chinese { text, .. } = self.page() {
            let words = &self.found_for(&self.query()?)?.words;
            let first: Vec<&str> = words.iter().take(3).map(|w| w.word.as_str()).collect();
            // It is the same Chinese, whatever it was looked up in.
            let term = Term::new(text, Tongue::English);
            let means = first.join(self.lang.say("；", "; "));
            return (!first.is_empty()).then_some((term, means));
        }
        if let Page::Given { entry, words } = self.page() {
            let first = words.iter().take(3);
            let first: Vec<String> = first.map(|w| format!("{} {}", w.word, w.pinyin)).collect();
            return Some((entry.term(), first.join("; ")));
        }
        self.entry()
            .map(|entry| (entry.term(), brief(&entry, self.lang)))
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
            self.jot();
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
        let text = self.lang.say(
            "没能保存，请再试一次",
            "Couldn’t save your changes. Try again",
        );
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
            Event::Chosen { option, .. } => self.choose_tone(&option),
            Event::Entered { .. } if self.entered_passage() => {}
            // The panel was opened with a text, or there is nothing yet for Enter to do. Either way nobody types on. But the
            // person has not seen yet that this would send what may be a sentence.
            Event::Entered { .. } if self.at_once() => self.ask(),
            _ => {}
        }
        self.draw();
    }

    fn act(&mut self, action: &str) {
        let passage = matches!(self.page(), Page::Passage { .. });
        match action {
            _ if passage && !matches!(action, "back" | "export" | "folder") => {
                self.act_on_passage(action);
            }
            "say" => self.say(),
            "star" => self.star(),
            "copy" => {
                let text = match self.page() {
                    Page::Other(text) => text.clone(),
                    Page::Given { entry, .. } => entry.word.clone(),
                    page => match self.entry() {
                        Some(entry) => entry.word,
                        None => page.query(self.to()).unwrap_or_default().text,
                    },
                };
                self.note();
                self.copy(&text, "");
            }
            "kana" => {
                let kana = self.entry().map(|e| e.kana).unwrap_or_default();
                self.note();
                self.copy(&kana, "");
            }
            "to" => self.set_to(match self.kept.to {
                Tongue::Japanese => Tongue::English,
                _ => Tongue::Japanese,
            }),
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
                self.told = false;
                self.turned();
            }
            "other" => self.turn_over(),
            "whole" => {
                if let Page::Given { entry, .. } = self.page() {
                    let page = Page::word(entry.clone());
                    self.note();
                    self.go(page, true);
                }
            }
            "also" => {
                if let Some(term) = self.also().map(Entry::term) {
                    self.take(&term, false);
                }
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
            "passages" => {
                self.kept.translate.on = Some(!self.chosen().on);
                self.save();
            }
            "remember" => {
                self.kept.remember = !self.kept.remember;
                self.save();
            }
            _ => {
                let Some((term, _)) = self.word() else {
                    return;
                };
                let mut sites = view::sites(term.tongue, self.lang).iter();
                if let Some(site) = sites.find(|site| site.id == action) {
                    self.note();
                    self.browse(&site.url(&term.text));
                }
            }
        }
    }

    /// The word on show, whether anything is known of it or not.
    fn word(&self) -> Option<(Term, Option<Entry>)> {
        let Page::Word { term, .. } = self.page() else {
            return None;
        };
        let entry = self.entry();
        let term = entry.as_ref().map_or_else(|| term.clone(), Entry::term);
        Some((term, entry))
    }

    /// What the rows of the list on show are about, from the top.
    fn rows(&self) -> Vec<Term> {
        match self.page() {
            Page::Empty => view::notes(&self.kept).map(kept::Note::term).collect(),
            Page::Parts(entries) => entries.iter().map(Entry::term).collect(),
            Page::Given { words, .. } => words.iter().map(Entry::term).collect(),
            Page::Chinese { .. } => {
                let found = self.query().and_then(|q| self.found_for(&q));
                let words = found.into_iter().flat_map(view::given);
                let words = words.map(|w| Term::new(&w.word, self.to()));
                words.chain(self.also().map(Entry::term)).collect()
            }
            Page::Passage { .. } => {
                let words = self.shown().map(|shown| shown.said.words);
                words.into_iter().flatten().map(|w| w.term).collect()
            }
            _ => Vec::new(),
        }
    }

    /// The Japanese word that the Chinese on show is as well, where it is not among those given for it.
    fn also(&self) -> Option<&Entry> {
        let Page::Chinese { japanese, .. } = self.page() else {
            return None;
        };
        let found = self.query().and_then(|q| self.found_for(&q));
        let mut words = found.into_iter().flat_map(view::given);
        let entry = japanese.as_ref()?;
        let there = self.to() == Tongue::Japanese && words.any(|w| w.word == entry.word);
        (!there).then_some(entry)
    }

    fn pick(&mut self, row: &str, details: bool) {
        let rows = self.rows();
        if let Some(word) = rows.iter().find(|term| view::row_id(term) == row) {
            self.take(word, details);
        }
    }

    fn pick_first(&mut self, details: bool) {
        if let Some(word) = self.rows().first() {
            self.take(word, details);
        }
    }

    fn take(&mut self, term: &Term, details: bool) {
        if let Page::Parts(entries) = self.page() {
            if let Some(entry) = entries.iter().find(|e| e.term() == *term).cloned() {
                self.go(Page::known(entry, self.lang), true);
            }
        } else if let Some(entry) = self.also().filter(|e| e.term() == *term).cloned() {
            self.note();
            self.go(Page::word(entry), true);
        } else if matches!(self.page(), Page::Chinese { .. } | Page::Given { .. }) && !details {
            self.give(&term.text);
        } else if let Some(made) = self.made(term).cloned() {
            self.note();
            self.go(Page::word(made), true);
        } else {
            self.open_word(term);
        }
    }

    /// Of the Chinese on show for an English word, what is made of words, and is found nowhere by itself.
    fn made(&self, term: &Term) -> Option<&Entry> {
        let Page::Given { words, .. } = self.page() else {
            return None;
        };
        let made = |e: &&Entry| e.term() == *term && !chinese::has(&e.word);
        words.iter().find(made)
    }

    /// The word the person chose goes to where they write, by themselves where this FinalTools does not paste.
    fn give(&mut self, text: &str) {
        self.note();
        if self.remote.takes_paste() {
            self.remote.paste(text);
        } else {
            let then = self
                .lang
                .say("，回到原来的地方按 Ctrl+V", ". Go back and press Ctrl+V");
            self.copy(text, then);
        }
    }

    fn copy(&self, text: &str, then: &str) {
        if self.desktop.copy(text) {
            let text = view::line(text, view::MOST_SAID);
            let text = self.lang.say(
                format!("已复制 {text}{then}"),
                format!("Copied “{text}”{then}"),
            );
            self.remote.notify(&text, Level::Info);
        } else {
            let text = self.lang.say(
                "没复制成：剪贴板被别的程序占用，再试一次",
                "Couldn’t copy because another app is using the clipboard. Try again",
            );
            self.remote.notify(text, Level::Error);
        }
    }

    fn browse(&self, url: &str) {
        if self.desktop.browse(url) {
            // The input window would stay over the browser.
            self.remote.close();
        } else {
            let text = self
                .lang
                .say("没能打开默认浏览器", "Couldn’t open your default browser");
            self.remote.notify(text, Level::Error);
        }
    }

    fn star(&mut self) {
        let (Page::Word { .. } | Page::Given { .. }) = self.page() else {
            return;
        };
        let Some((word, meaning)) = self.subject() else {
            return;
        };
        self.note();
        if self.keeps != Keeps::Yes {
            let text = self
                .lang
                .say("现在保存不了收藏", "Words can’t be starred right now");
            self.remote.notify(text, Level::Warning);
            return;
        }
        if self.kept.is_starred(&word) {
            self.kept.unstar(&word);
        } else if !self.kept.star(&word, &meaning, self.desktop.now()) {
            let most = kept::MAX_STARRED;
            let text = self.lang.say(
                format!("最多收藏 {most} 个，先取消一些"),
                format!(
                    "You can star up to {}. Unstar some first",
                    lang::count(most, "word", "words")
                ),
            );
            self.remote.notify(&text, Level::Warning);
            return;
        }
        self.save();
    }

    fn say(&mut self) {
        let Some((term, entry)) = self.word() else {
            return;
        };
        self.note();
        let clip = match term.tongue {
            Tongue::English => (term.text, Voice::English(self.kept.accent)),
            // 角 is said in three ways, かど in one.
            Tongue::Japanese => {
                let kana = entry.map(|e| e.kana).filter(|kana| !kana.is_empty());
                (kana.unwrap_or(term.text), Voice::Japanese)
            }
            Tongue::Chinese => (term.text, Voice::Chinese),
        };
        if let Some((_, sound)) = self.clips.iter().find(|(of, _)| *of == clip) {
            self.desktop.play(sound);
        } else if !self.kept.online {
            let text = self.lang.say(
                "发音要联网，「联网查词」现在关着",
                "Pronunciations come from the internet, and looking up words online is turned off",
            );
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
            failed => {
                let text = if failed == Err(Trouble::Net) {
                    self.lang.say(
                        "没连上网，放不了发音",
                        "Couldn’t play the pronunciation. There’s no internet connection",
                    )
                } else {
                    self.lang.say(
                        "有道没有给出发音",
                        "Youdao has no pronunciation for this word",
                    )
                };
                self.remote.notify(text, Level::Warning);
            }
        }
    }

    fn export(&mut self) {
        if self.kept.starred().is_empty() {
            return;
        }
        let csv = kept::csv(self.kept.starred(), self.desktop.east(), self.lang);
        let request = self.begin(Job::Write);
        let message = FromPlugin::Write {
            request,
            name: self.lang.say("查词收藏.csv", "Starred Words.csv").into(),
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
                let text = self
                    .lang
                    .say(format!("已导出 {name}"), format!("Exported “{name}”"));
                self.remote.notify(&text, Level::Info);
            }
            WriteOutcome::Declined => {}
            _ => {
                let text = self.lang.say(
                    "没能写出文件，请再试一次",
                    "Couldn’t save the file. Try again",
                );
                self.remote.notify(text, Level::Error);
            }
        }
        self.draw();
    }

    /// Everything anew, over a record that is not understood.
    fn restart(&mut self) {
        if let Keeps::Odd(_) = self.keeps {
            (self.kept, self.keeps) = (Kept::default(), Keeps::Yes);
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

    /// The same characters in the other language.
    fn turn_over(&mut self) {
        if self.over.last_mut().unwrap_or(&mut self.page).turn() {
            self.turned();
            self.ask();
        }
    }

    /// What Chinese is looked up in from now on, and what is on show at once.
    fn set_to(&mut self, to: Tongue) {
        if to == self.kept.to {
            return;
        }
        // Where the person let it be sent once, it is no secret from the same dictionary.
        let sent = self.query().is_some_and(|q| self.found_for(&q).is_some());
        self.note();
        self.kept.to = to;
        self.save();
        if matches!(self.page(), Page::Chinese { .. }) {
            self.turned();
            if sent || self.at_once() {
                self.ask();
            }
        }
    }

    /// For [`Panel::answer`], which may be asked before the record is told.
    fn jot(&self) {
        if self.keeps != Keeps::No {
            self.desktop.set_offline(!self.kept.online);
            self.desktop.jot(&self.chosen());
        }
    }

    fn go_online(&mut self, online: bool) {
        self.kept.online = online;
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
        let found = self.query().and_then(|q| self.found_for(&q));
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
            to: self.to(),
            lang: self.lang,
            keeps: self.keeps,
            also: self.also(),
            shown: self.shown(),
            off: !self.chosen().on,
            back: match self.over.len() {
                0 => None,
                1 if self.told => Some(self.lang.say("当中文查", "Look Up as Chinese")),
                _ => Some(self.lang.say("返回", "Back")),
            },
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
        self.look_for_programs();
        self.setting = true;
    }

    pub fn settings_closed(&mut self) {
        self.setting = false;
    }

    pub fn settings(&self) -> settings::Page {
        let askable = view::Askable {
            ways: self.ways().0,
            first: self.first_way(),
        };
        view::settings_page(&self.kept, self.keeps, &askable, self.lang)
    }

    pub fn changed(&mut self, id: &str, value: &Value) -> Result<(), String> {
        self.set = Some(id.into());
        let done = self.change(id, value);
        self.set = None;
        done
    }

    fn change(&mut self, id: &str, value: &Value) -> Result<(), String> {
        let (what, whose) = id.split_once('.').unwrap_or((id, ""));
        if id == "restart" {
            self.restart();
        } else if let ("get", Some(who)) = (what, Who::of(whose)) {
            let opened = self.desktop.browse(who.keys());
            let text = self.lang.say(
                "没能打开网页，请再试一次",
                "Couldn’t open the website. Try again",
            );
            return opened.then_some(()).ok_or_else(|| text.into());
        } else if self.keeps != Keeps::Yes {
            let text = self.lang.say(
                "现在保存不了设置，请重新打开再试一次",
                "Settings can’t be saved right now. Open them again and try again",
            );
            return Err(text.into());
        } else {
            match (id, value) {
                ("online", Value::On(on)) => self.go_online(*on),
                ("accent", Value::Chosen(accent)) => {
                    let uk = accent == view::UK;
                    self.set_accent(if uk { Accent::Uk } else { Accent::Us });
                }
                ("to", Value::Chosen(to)) => self.set_to(if to == view::JAPANESE {
                    Tongue::Japanese
                } else {
                    Tongue::English
                }),
                ("remember", Value::On(on)) => {
                    self.kept.remember = *on;
                    self.save();
                }
                ("forget", Value::Pressed) => {
                    self.kept.forget_seen();
                    self.save();
                }
                _ => self.change_translating(what, whose, value)?,
            }
        }
        // Who is asked, or whether anybody is, may be another now.
        self.read_anew();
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
    let Page::Word { term, offline, .. } = page else {
        return None;
    };
    let online = found.and_then(|f| f.entry.as_ref());
    let Some(mut entry) = offline.clone() else {
        let mut entry = online.cloned()?;
        if entry.word.trim().is_empty() {
            entry.word.clone_from(&term.text);
        }
        return Some(entry);
    };
    if let Some(online) = online.filter(|o| o.word.eq_ignore_ascii_case(&entry.word)) {
        // The tone is that of the kana: 角 may be another word there.
        if entry.kana == online.kana && entry.tone.is_empty() {
            entry.tone.clone_from(&online.tone);
        }
        for (own, theirs) in [
            (&mut entry.uk, &online.uk),
            (&mut entry.us, &online.us),
            (&mut entry.kana, &online.kana),
        ] {
            if own.is_empty() {
                own.clone_from(theirs);
            }
        }
        // Both say what a Japanese word means, but each has its own names for the parts of speech.
        if entry.tongue == Tongue::Japanese {
            if entry.senses.is_empty() {
                entry.senses.clone_from(&online.senses);
            }
            return Some(entry);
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
pub(crate) fn gist(entry: &Entry, lang: Lang) -> String {
    let sense = |s: &crate::kinds::Sense| format!("{} {}", s.part, s.text).trim().to_string();
    let all: Vec<String> = entry.senses.iter().map(sense).collect();
    view::line(&all.join(lang.say("；", "; ")), view::MOST_GIST)
}

/// The same in a list, where the kana or the pinyin of a word stands nowhere else.
pub(crate) fn brief(entry: &Entry, lang: Lang) -> String {
    let gist = gist(entry, lang);
    let read = match entry.tongue {
        Tongue::Chinese => &entry.pinyin,
        _ => &entry.kana,
    };
    if read.is_empty() || *read == entry.word {
        return gist;
    }
    view::line(&format!("{read} · {gist}"), view::MOST_GIST)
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

/// The way back to the panel for what runs on a thread of its own.
pub struct Teller(Weak<Shared>);

impl Teller {
    /// As [`Panel::told`].
    pub fn tell(&self, number: u32, told: Told) -> bool {
        let Some(shared) = self.0.upgrade() else {
            return false;
        };
        let mut held = shared.lock();
        let wanted = held.as_mut().is_some_and(|p| p.told(number, told));
        shared.changed.notify_all();
        wanted
    }
}

impl Timed {
    /// `make` is given one way back for each program that it may start.
    pub fn new(make: impl FnOnce(Box<dyn Fn() -> Teller + Send>) -> Panel) -> Timed {
        let shared = Arc::new_cyclic(|shared: &Weak<Shared>| {
            let shared = shared.clone();
            let panel = make(Box::new(move || Teller(shared.clone())));
            Shared {
                panel: Mutex::new(Some(panel)),
                changed: Condvar::new(),
            }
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
