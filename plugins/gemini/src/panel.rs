//! The panel: whom a question goes to, what became of it, and the answers that come here.
//!
//! Whom to ask, and which model, is what a person decides from one question to the next, so both are always there. How each is
//! asked is chosen once and kept for each, in the settings; until it is, one whose maker's program is on this computer answers
//! here by that ([`crate::cli`]), and any other in its app or on its page.
//!
//! Nothing is sent before Enter is pressed in the panel, also when it was opened with a question, unless the person set it
//! so: only here can be seen who gets it, and another be chosen. What can be made ready without asking is, meanwhile.
//!
//! Each has a talk of its own. What one was told and answered is never given to another. The talks are kept, so that one can
//! be gone on with after the panel was closed.
//!
//! Where FinalTools has a page for the settings they are there ([`Panel::page`]), and one of these that nobody sees
//! ([`Place::seen`]) has them while there is no panel.

mod kept;
mod looks;
mod page;
mod view;

use ft_plugin_guest::core::protocol::{
    FromPlugin, HttpOutcome, Level, Method, PictureId, RecordOutcome, RequestId, SaveOutcome,
    ToPlugin, MAX_WAIT,
};
use ft_plugin_guest::core::settings::Page;
use ft_plugin_guest::core::ui::Event;
use ft_plugin_guest::Remote;
use lang::{tr, trf, Text};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::api::{self, Turn};
use crate::app::{Step, Why};
use crate::cli::{self, Live, Lost, Offer, Told, Wish};
use crate::offer::question;
use crate::route::{route, web, Route};
use crate::shot::{Asked, Shot};
use crate::who::Who;
use kept::{Kept, Open, Past, Way};
use lang::Spoken;
use screen_pick::Picked;

/// How long another that is chosen has to stay so before its program is started.
const STAY: Duration = Duration::from_millis(250);
/// How often an answer is kept while it is written. What came since is [`Left`] when the panel closes.
const KEEP: Duration = Duration::from_secs(1);
/// What is said of a question that was still being answered then.
const LEFT: Text = Text::new(
    "面板关掉时还没有回答。",
    "The panel was closed before there was an answer.",
);
/// And of one the person stopped.
const STOPPED: Text = Text::new("已停止。", "Stopped.");
const IN_USE: Text = Text::new(
    "没复制成：剪贴板被别的程序占用，再试一次",
    "Couldn’t copy. Another app is using the clipboard. Try again.",
);
/// Seconds after which a plan is asked for again.
const PLAN: u64 = 24 * 60 * 60;
/// Models side by side.
const FRONT: usize = 4;
/// In the place of a model: whichever is on in the app.
const AS_IS: &str = "as-is";
/// In the place of a model or of whom to ask: whichever suits.
const AUTO: &str = "auto";
/// Talks left behind in the middle of an answer that are waited for at once.
const PARKED: usize = 3;
/// Characters of a talk that a program which was not there is told of it.
const CARRIED: usize = 40_000;

/// Asked about what was pointed at when nothing is typed.
const WHAT: Text = Text::new("这是什么？", "What is this?");
/// Pictures a talk has at most, and how long they may be together as they are sent: a service takes no more than 20 MB at
/// once, and with a key all of them go along with each question.
const PICTURES: usize = 6;
const PICTURED: usize = 12 << 20;

/// Said where nothing that is set would be there the next time.
const UNKEPT: Text = Text::new(
    "现在读不到或存不了设置，改了也留不住。请重新打开 FinalTools 再试",
    "Settings can’t be read or saved right now, so changes won’t last. Reopen FinalTools, then try again.",
);

/// Where it is.
pub struct Place {
    pub remote: Remote,
    /// The settings have a page in FinalTools.
    pub apart: bool,
    /// It is the panel, and not only what is behind that page.
    pub seen: bool,
    /// The number the one before gave last: the host may still answer that one.
    pub after: u32,
    /// What that one had, which is newer than the host's record may be.
    pub before: Option<Before>,
}

/// What one of these hands on to the next.
pub struct Before {
    kept: Kept,
    saved: Kept,
    stored: Kept,
    saving: Vec<(RequestId, Kept)>,
}

pub trait Desktop: Send {
    /// Whether there is an app here that takes a question.
    fn installed(&self, who: Who) -> bool;
    /// Whether its maker's program is here.
    fn program(&self, who: Who) -> bool;
    /// Starts that program. [`Panel::told`] hears what comes of it, by `number`, on another thread.
    fn start(&self, number: u32, wish: Wish) -> Box<dyn Live>;
    /// Has the person point at something on the screen. [`Panel::pointed`] hears what, by `number`, on another thread.
    fn point(&self, number: u32) -> Pointing;
    fn copy(&self, text: &str) -> bool;
    fn browse(&self, url: &str) -> bool;
    /// In Unix seconds.
    fn now(&self) -> u64;
    /// When yesterday and this day began here, in the same.
    fn days(&self) -> [u64; 2];
}

/// The person points at something. It is over when this is dropped.
#[derive(Default)]
pub struct Pointing(pub Arc<AtomicBool>);

impl Drop for Pointing {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// A question for the Gemini app, which a thread is to send.
#[derive(Debug, PartialEq, Eq)]
pub struct Question {
    pub number: u32,
    pub text: String,
    /// A word in the name of the model that is to answer; empty for the one that is on there.
    pub model: String,
}

/// What a panel that closed had not given the host to keep, which takes nothing from then on. The next panel does it.
pub struct Left {
    /// What the host has, as it gives it back.
    record: Vec<u8>,
    kept: Kept,
}

struct Asking {
    question: Asked,
    model: String,
    by: By,
    /// What has come of the answer.
    text: String,
    /// It searches the web.
    looking: bool,
}

enum By {
    Key { request: RequestId, key: String },
    Program,
}

impl Asking {
    /// What there is of the answer, if anything, as one that was cut short.
    fn part(&self) -> Option<Turn> {
        let text = self.text.trim();
        (!text.is_empty()).then(|| {
            let question = self.question.text.clone();
            let turn = Turn::plain(question, text.into(), self.model.clone());
            let mut turn = turn.about(&self.question);
            turn.cut = true;
            turn
        })
    }
}

/// A program that runs for one of the talks.
struct Line {
    number: u32,
    live: Box<dyn Live>,
    wish: Wish,
    ready: bool,
    /// It was asked something, and so knows the talk.
    fed: bool,
}

/// What was said with one of them since the panel opened, or since a talk was begun or taken up again.
#[derive(Default)]
struct Talk {
    line: Option<Line>,
    /// The last program ended by itself: another is started only for a question.
    broken: bool,
    /// Its own among all talks, once something was asked in it, where they are kept.
    id: Option<u64>,
    /// Another number whenever there is something else to see from its top: it was begun, or something was asked.
    view: u32,
    /// When it was last kept.
    kept: Option<Instant>,
    asking: Option<Asking>,
    /// The oldest first.
    turns: Vec<Turn>,
    /// So many of them, with the one that is being asked, are from before the person had talks kept again.
    unkept: usize,
    /// Why what the person did last came to nothing.
    trouble: Spoken,
    /// Why the last question that was asked here has no answer. It can come while another thing is looked at, and stays
    /// until it was seen.
    lost: Spoken,
    /// The last question, where nothing at all came of it.
    failed: Option<Asked>,
    /// Another model was chosen since the last question.
    another: bool,
    /// The key that is being typed, while the person changes it.
    draft: Option<String>,
    /// Something came while another was looked at.
    news: bool,
}

impl Talk {
    /// The person goes on: what they have read of what went wrong is over.
    fn go_on(&mut self) {
        self.trouble = Spoken::default();
        // Under a question it says why that has no answer, until another is asked.
        if !self.news && self.failed.is_none() && self.turns.is_empty() {
            self.lost = Spoken::default();
        }
    }

    /// What was said before `question`, which may have been asked already: then it is asked anew.
    fn before(&self, question: &Asked) -> &[Turn] {
        let again = self.turns.iter().rev();
        let again = again.take_while(|t| question.is_of(t)).count();
        &self.turns[..self.turns.len() - again]
    }

    /// Lets the oldest pictures go where there are too many for `question` to go along with all that was said before it.
    fn make_room(&mut self, question: &Asked) {
        let (before, shot) = (self.before(question).len(), question.shot.as_deref());
        let size = |shot: Option<&Shot>| shot.map_or(0, |shot| shot.coded().len());
        let (mut count, mut long) = (usize::from(shot.is_some()), size(shot));
        for turn in self.turns[..before].iter_mut().rev() {
            count += usize::from(turn.shot.is_some());
            long += size(turn.shot.as_deref());
            if count > PICTURES || long > PICTURED {
                turn.shot = None;
            }
        }
    }
}

pub struct Panel {
    remote: Remote,
    apart: bool,
    seen: bool,
    /// The person looks at the page of the settings, and what it said last.
    page_open: bool,
    page_said: Option<Page>,
    /// The list in the last tree sent to the host. Never keep a copy of the answers.
    shown: Option<view::Sidebar>,
    desktop: Box<dyn Desktop>,
    /// Whose app is here, as [`Who::ALL`] has them.
    apps: [bool; Who::ALL.len()],
    /// Whose program is.
    programs: [bool; Who::ALL.len()],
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
    /// The questions that were taken from the input box, which FinalTools empties for each.
    taken: u32,
    /// The settings are shown.
    setting: bool,
    /// A question on its way to the Gemini app.
    sending: Option<(u32, Step)>,
    /// Why the last one did not get there.
    failed: Option<Why>,
    talks: [Talk; Who::ALL.len()],
    /// Those the person left while they were answered. Each is let go once it was, since it is kept.
    parked: Vec<(Who, Talk)>,
    /// No plan was known when it opened, so whom to ask first can still change until the person does something.
    opening: Opening,
    /// It was opened from what the result list offered ([`crate::offer`]), and its text is not here yet.
    offered: bool,
    /// The text to translate, as long as it is what is in the box: sent once more, it is still to be translated.
    foreign: Option<String>,
    /// The person is pointing at something, by its number.
    pointing: Option<(u32, Pointing)>,
    /// What they pointed at, for the next question.
    shot: Option<Arc<Shot>>,
    /// All that was read there is shown, and not its beginning alone.
    reads_all: bool,
    /// The pictures of the last tree: the host lets go of one that the next does not show.
    pictures: Vec<PictureId>,
}

/// What came since the panel opened.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Opening {
    Nothing,
    /// A text: typed, unless the host says next that the panel was opened with it.
    Text,
    /// What the panel was opened with.
    Brought,
    /// Whom to ask is for the person to change.
    Over,
}

impl Panel {
    pub fn new(
        place: Place,
        desktop: Box<dyn Desktop>,
        record: Option<RecordOutcome>,
        payload: &[u8],
        left: Option<Left>,
    ) -> Panel {
        let Place {
            remote,
            apart,
            seen,
            after,
            before,
        } = place;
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
        let handed = before.is_some();
        keeps |= handed;
        if !seen {
            // The page says so.
        } else if !keeps {
            let text = tr!(
                "读不到之前的设置，这次填的密钥和选择不会保存",
                "Couldn’t read your earlier settings. Keys and choices you enter now won’t be saved."
            );
            remote.notify(text, Level::Warning);
        } else if record == Some(RecordOutcome::Unreadable) {
            remote.notify(
                tr!(
                    "之前的设置已损坏，密钥要重新填",
                    "Your earlier settings were damaged. Enter your keys again."
                ),
                Level::Warning,
            );
        }
        let apps = Who::ALL.map(|who| desktop.installed(who));
        let programs = Who::ALL.map(|who| desktop.program(who));
        let before = before.unwrap_or_else(|| {
            let kept = kept.unwrap_or_else(|| Kept::new(Who::default()));
            Before {
                saved: kept.clone(),
                stored: kept.clone(),
                kept,
                saving: Vec::new(),
            }
        });
        let Before {
            kept,
            saved,
            stored,
            saving,
        } = before;
        let talks = Who::ALL.map(|who| Talk {
            draft: kept.of(who).key.is_empty().then(String::new),
            ..Talk::default()
        });
        let mut panel = Panel {
            apart,
            seen,
            page_open: false,
            page_said: None,
            shown: None,
            apps,
            programs,
            remote,
            desktop,
            text: String::new(),
            saved,
            stored,
            kept,
            saving,
            keeps,
            next: after,
            taken: 0,
            setting: false,
            sending: None,
            failed: None,
            talks,
            parked: Vec::new(),
            opening: Opening::Over,
            offered: false,
            foreign: None,
            pointing: None,
            shot: None,
            reads_all: false,
            pictures: Vec::new(),
        };
        if seen && !panel.kept.last {
            let known = |who: Who| panel.kept.of(who).plan.is_some();
            if panel.kept.first.is_none() && !Who::ALL.into_iter().any(known) {
                panel.opening = Opening::Nothing;
            }
            panel.kept.who = panel.first();
            panel.start_as_set();
        }
        // Unless something else became of the record meanwhile.
        if handed {
            panel.save();
        } else if let Some(left) = left.filter(|left| panel.keeps && left.record == payload) {
            panel.kept.talks = left.kept.talks;
            panel.save();
        }
        if seen {
            looks::send(&panel.remote);
        }
        panel.draw();
        panel
    }

    /// The person pressed Enter on the row that offers to translate, which says who is asked and what for: the text that
    /// comes next is sent at once.
    pub fn translate(&mut self) {
        self.offered = true;
    }

    /// The panel closes: what there is of the answers that are still written, where the host does not have it yet.
    pub fn close(&mut self) -> Option<Left> {
        self.shown = None;
        for who in Who::ALL {
            if self.talks[who as usize].asking.is_some() {
                self.remember(who);
            }
        }
        for at in 0..self.parked.len() {
            self.apart(at, Panel::remember);
        }
        (self.keeps && self.kept != self.saved).then(|| Left {
            record: self.saved.record(),
            kept: self.kept.clone(),
        })
    }

    /// What there is for the next of these, where anything is kept, and the last number that was given.
    pub fn hand_on(&self) -> (Option<Before>, u32) {
        let before = self.keeps.then(|| Before {
            kept: self.kept.clone(),
            saved: self.saved.clone(),
            stored: self.stored.clone(),
            saving: self.saving.clone(),
        });
        (before, self.next)
    }

    /// The language is another now.
    pub fn say_again(&mut self) {
        self.draw();
    }

    fn number(&mut self) -> u32 {
        self.next += 1;
        self.next
    }

    fn who(&self) -> Who {
        self.kept.who
    }

    /// Who is chosen when the panel opens, unless it opens as it was left.
    fn first(&self) -> Who {
        self.kept.first.unwrap_or_else(|| self.suits())
    }

    /// Of those the person has a plan with, the first. With none, one they have a key for; or else whoever's program or app
    /// is here is who the person uses.
    fn suits(&self) -> Who {
        let all = || Who::ALL.into_iter();
        let here = |who: &Who| self.programs[*who as usize] || self.apps[*who as usize];
        all()
            .find(|who| self.kept.of(*who).paid() && here(who))
            .or(all().find(|who| self.way(*who) == Way::Here && !self.kept.of(*who).key.is_empty()))
            .or(all().find(|who| self.programs[*who as usize]))
            .or(all().find(here))
            .unwrap_or_default()
    }

    /// The model that is set for `who` as the first, if there still is such a one.
    fn first_model(&self, who: Who) -> Option<String> {
        let set = self.kept.first_model.as_ref();
        let (_, model) = set.filter(|(of, _)| *of == who)?;
        let there = self.offers(who).iter().any(|o| o.id == *model);
        there.then(|| model.clone())
    }

    /// Has the first answer with the model that is set for it, or else the one that suits, whichever it was asked with last.
    fn start_as_set(&mut self) {
        let who = self.first();
        if self.talks[who as usize].asking.is_some() {
            return;
        }
        let model = self.first_model(who);
        if self.way(who) != Way::Here {
            self.kept.of_mut(who).pick = model.unwrap_or_default();
        } else if let Some(model) = model {
            self.kept.of_mut(who).model = model;
        }
    }

    /// Changes whom to ask to the first as it is known now, while that is not for the person to do.
    fn settle_first(&mut self) {
        if !matches!(self.opening, Opening::Nothing | Opening::Brought) {
            return;
        }
        self.kept.who = self.first();
        self.start_as_set();
        // Plans are asked for in the order in which they are taken: the first there is stays.
        if self.kept.of(self.who()).paid() {
            self.opening = Opening::Over;
        }
    }

    /// Whose plans are to be asked for, in the order in which they are taken.
    pub fn unsure(&self) -> Vec<Who> {
        let now = self.desktop.now();
        let all = Who::ALL.into_iter().filter(|who| {
            let there = match who {
                Who::Gemini => self.apps[*who as usize],
                _ => self.programs[*who as usize],
            };
            there && now.abs_diff(self.kept.of(*who).planned) >= PLAN
        });
        all.collect()
    }

    /// What the plan with `who` is; nothing when it could not be seen.
    pub fn learn(&mut self, who: Who, plan: Option<String>) {
        let now = self.desktop.now();
        let own = self.kept.of_mut(who);
        // The Gemini app was not open, which costs nothing to look at again.
        if plan.is_some() || who != Who::Gemini {
            own.planned = now;
        }
        if plan.is_some() {
            own.plan = plan;
        }
        self.settle_first();
        self.tend(STAY);
        self.save();
        self.draw();
    }

    fn talk(&self) -> &Talk {
        &self.talks[self.who() as usize]
    }

    fn talk_mut(&mut self) -> &mut Talk {
        &mut self.talks[self.kept.who as usize]
    }

    fn way(&self, who: Who) -> Way {
        match self.kept.of(who).way {
            Some(way) if way != Way::Program => way,
            _ if self.programs[who as usize] => Way::Program,
            _ => Way::App,
        }
    }

    /// Whether the one that is chosen answers here.
    fn here(&self) -> bool {
        self.way(self.who()) != Way::App
    }

    /// The models that can be chosen for `who` as it is asked now, or none where that is not for here to say.
    fn offers(&self, who: Who) -> Vec<Offer> {
        let own = self.kept.of(who);
        let known = |models: &[(&str, &str)]| {
            let offer = |(id, name): &(&str, &str)| Offer {
                id: (*id).into(),
                name: (*name).into(),
            };
            models.iter().map(offer).collect()
        };
        match self.way(who) {
            Way::App if who == Who::Gemini && self.apps[who as usize] => known(&[
                (AS_IS, tr!("沿用上次的", "Same as last time")),
                ("Helium", "Helium"),
                ("Neon", "Neon"),
                ("Carbon", "Carbon"),
            ]),
            Way::App => Vec::new(),
            Way::Program if !own.offers.is_empty() => own.offers.clone(),
            Way::Program if who == Who::Claude => {
                known(&[("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku")])
            }
            // It would not start with one it does not have.
            Way::Program if who == Who::Grok => Vec::new(),
            _ => {
                let models = who.models().iter();
                let short = |name: &'static str| name.trim_start_matches(who.brand());
                known(&models.map(|m| (m.id, short(m.name))).collect::<Vec<_>>())
            }
        }
    }

    /// The model `who` answers with as it is asked now.
    fn model(&self, who: Who) -> String {
        let own = self.kept.of(who);
        if self.way(who) == Way::Here {
            return own.model.clone();
        }
        let offers = self.offers(who);
        if offers.iter().any(|o| o.id == own.pick) {
            return own.pick.clone();
        }
        self.model_that_suits(who)
    }

    /// The one of [`Panel::offers`] that is taken while the person has chosen none.
    fn model_that_suits(&self, who: Who) -> String {
        let (own, offers) = (self.kept.of(who), self.offers(who));
        if self.way(who) == Way::Here {
            return own.model.clone();
        }
        // Good enough for a question in passing, and quick.
        let quick = offers.iter().find(|o| match who {
            Who::Claude => o.id == "sonnet",
            Who::ChatGpt => o.id.ends_with("-sol"),
            // It comes with the plan.
            Who::Gemini => own.paid() && o.id == "Neon",
            Who::Grok => false,
        });
        let first = quick.or(offers.first());
        first.map(|o| o.id.clone()).unwrap_or_default()
    }

    /// Those that stand side by side: of a long list the newest of each kind, and the one that is chosen.
    fn front(&self, who: Who) -> Vec<Offer> {
        let mut offers = self.offers(who);
        if offers.len() <= FRONT {
            return offers;
        }
        let kind = |o: &Offer| match who {
            Who::ChatGpt => o.id.rsplit('-').next().unwrap_or_default().to_string(),
            _ => o.id.clone(),
        };
        let (mut kinds, chosen) = (Vec::new(), self.model(who));
        offers.retain(|o| {
            let new = kinds.len() < FRONT && !kinds.contains(&kind(o));
            if new {
                kinds.push(kind(o));
            }
            new || o.id == chosen
        });
        offers
    }

    /// What a person calls a model.
    fn label(&self, who: Who, model: &str) -> String {
        let offers = self.offers(who);
        let known = offers.iter().find(|o| o.id == model).map(|o| &o.name);
        let known = known.map(|name| match who {
            Who::ChatGpt | Who::Grok => format!("{}{name}", who.brand()),
            _ => name.clone(),
        });
        let priced = || who.models().iter().find(|m| m.id == model);
        known
            .or_else(|| priced().map(|m| m.name.trim_start_matches("Claude ").into()))
            .unwrap_or_else(|| if model.is_empty() { who.name() } else { model }.into())
    }

    fn wish(&self, who: Who, wait: Duration) -> Wish {
        Wish {
            who,
            model: self.model(who),
            deep: self.kept.of(who).deep,
            wait,
        }
    }

    /// Has the program ready of the one that is chosen, as it is to answer, and ends those nobody waits for.
    pub fn tend(&mut self, wait: Duration) {
        if !self.seen {
            // The page of the settings asks nobody anything.
            return;
        }
        for who in Who::ALL {
            let wish = self.wish(who, wait);
            let talk = &self.talks[who as usize];
            if talk.asking.is_some() {
                continue;
            }
            let program = who == self.who() && self.way(who) == Way::Program;
            let wanted = program && !talk.broken && self.sending.is_none();
            let same = |l: &Line| (&l.wish.model, l.wish.deep) == (&wish.model, wish.deep);
            if talk.line.as_ref().is_some_and(|l| !wanted || !same(l)) {
                self.talks[who as usize].line = None;
            }
            if wanted && self.talks[who as usize].line.is_none() {
                self.start(wish);
            }
        }
    }

    fn start(&mut self, wish: Wish) {
        let number = self.number();
        let live = self.desktop.start(number, wish.clone());
        let talk = &mut self.talks[wish.who as usize];
        talk.broken = false;
        talk.line = Some(Line {
            number,
            live,
            wish,
            ready: false,
            fed: false,
        });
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
        let mut sidebar_only = false;
        match message {
            ToPlugin::Input { text } => {
                redraw = !self.same_talk_after_edit(&text);
                self.write(text);
            }
            ToPlugin::Event { event } => question = self.event(event),
            ToPlugin::Http { request, outcome } => self.answered(request, outcome, payload),
            ToPlugin::Saved { request, outcome } => {
                // The program's talk shows no key or save status. The ages at the side can still change.
                sidebar_only = outcome == SaveOutcome::Saved
                    && self.way(self.who()) == Way::Program
                    && !self.setting
                    && self.sending.is_none()
                    && self.failed.is_none()
                    && !self.talk().news;
                self.was_saved(request, outcome);
            }
            _ => {}
        }
        if self.sees(self.who()) {
            self.talk_mut().news = false;
        }
        self.tend(STAY);
        self.save();
        if sidebar_only {
            self.refresh_sidebar();
        } else if redraw {
            self.draw();
        }
        question
    }

    /// The host keeps the last tree. In a talk the draft only enables Enter, but editing can also clear a warning.
    fn same_talk_after_edit(&self, text: &str) -> bool {
        let talk = self.talk();
        self.sees(self.who())
            && !(talk.turns.is_empty() && talk.asking.is_none())
            // One that was cut short says what Enter does with the same question.
            && talk.turns.last().is_none_or(|t| !t.cut)
            && self.failed.is_none()
            && self.sending.is_none()
            && talk.trouble.is_empty()
            && !talk.news
            && !self.text.trim().is_empty()
            && !text.trim().is_empty()
            && self.outward(&self.text).is_some() == self.outward(text).is_some()
    }

    fn write(&mut self, text: String) {
        if text != self.text {
            self.opening = match self.opening {
                Opening::Nothing => Opening::Text,
                _ => Opening::Over,
            };
            self.text = text;
            self.foreign.take_if(|foreign| *foreign != self.text.trim());
            // FinalTools empties the box when a question went.
            if !self.text.is_empty() {
                self.talk_mut().go_on();
            }
            if self.sending.is_none() {
                self.failed = None;
            }
        }
    }

    fn event(&mut self, event: Event) -> Option<Question> {
        if !matches!(event, Event::Entered { .. }) {
            self.opening = Opening::Over;
        }
        match event {
            // The panel is opened with a question. Enter in the panel, the first of the actions, sends it.
            Event::Entered { text } => {
                self.write(text);
                if self.opening == Opening::Text {
                    self.opening = Opening::Brought;
                    self.settle_first();
                }
                if std::mem::take(&mut self.offered) {
                    self.foreign = Some(self.text.trim().into());
                    return self.enter();
                }
                if self.kept.at_once {
                    return self.enter();
                }
            }
            Event::Acted { action, .. } => return self.act(&action),
            Event::Clicked { id } => match id.as_str() {
                "unpoint" => self.shot = None,
                "read_all" => self.reads_all = !self.reads_all,
                "get_key" => self.browse(self.who().keys(), false),
                "change_key" => self.talk_mut().draft = Some(String::new()),
                "keep_key" => {
                    self.talk_mut().draft = None;
                    self.talk_mut().go_on();
                }
                "forget_key" => {
                    let who = self.who();
                    self.set_key(who, String::new());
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
                "way" => {
                    let who = self.who();
                    self.go(who, way_of(&option));
                }
                "model" => self.take(&option),
                "first" => self.set_first(&option),
                "first_model" => self.set_first_model(option),
                _ => {}
            },
            Event::Switched { id, on } => match id.as_str() {
                "at_once" => self.kept.at_once = on,
                "deep" => {
                    let who = self.who();
                    self.kept.of_mut(who).deep = on;
                }
                "history" => self.keep_talks(on),
                // Nobody else has it until it is asked about.
                "words" => {
                    if let Some(shot) = self.shot.as_mut().and_then(Arc::get_mut) {
                        shot.with_words = on;
                    }
                }
                _ => {}
            },
            Event::RowClicked { list, row } if list == "talks" => match row.parse() {
                Ok(id) => self.take_up(id),
                Err(_) => return self.act("new"),
            },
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
            "point" => self.point(),
            "unpoint" => self.shot = None,
            "ask" if self.failed.is_some() && self.here() => return self.send_out(),
            "ask" => return self.enter(),
            "out" => return self.send_out(),
            "back" => {
                self.setting = false;
                self.failed = None;
            }
            "settings" => self.setting = true,
            "save_key" => {
                let key = self.talk().draft.clone().unwrap_or_default();
                self.take_key(key.trim());
            }
            "stop" if self.sending.is_some() => self.sending = None,
            "stop" => self.stop(self.who()),
            "web" => self.paste(web(self.who())),
            "next" => {
                let front = self.front(self.who());
                let at = front.iter().position(|o| o.id == self.model(self.who()));
                if let Some(next) = at.and_then(|at| front.get((at + 1) % front.len())) {
                    self.take(&next.id);
                }
            }
            "copy" => {
                let last = self.talk().turns.last();
                let copied = last.is_some_and(|t| self.desktop.copy(&t.answer));
                let (text, level) = if copied {
                    (tr!("已复制回答", "Answer copied"), Level::Info)
                } else {
                    (
                        tr!(
                            "没复制成：剪贴板被别的程序占用，再按一次",
                            "Couldn’t copy. Another app is using the clipboard. Press again."
                        ),
                        Level::Warning,
                    )
                };
                self.remote.notify(text, level);
            }
            "new" if self.sending.is_none() => {
                self.setting = false;
                self.failed = None;
                self.begin(self.who(), None);
            }
            "forget" => {
                let who = self.who();
                self.talk_mut().asking = None;
                if let Some(id) = self.talk().id {
                    self.kept.talks.retain(|t| t.id != id);
                }
                self.begin(who, None);
            }
            _ => {
                let who = action.strip_prefix("who.").and_then(Who::of);
                self.choose(who.unwrap_or(self.who()));
            }
        }
        None
    }

    /// The model that answers from now on. Not while one does.
    fn take(&mut self, model: &str) {
        let who = self.who();
        if self.talk().asking.is_some() || self.sending.is_some() {
            return;
        }
        self.talk_mut().go_on();
        self.failed = None;
        if self.way(who) == Way::Here {
            self.kept.of_mut(who).model = who.model(model).id.into();
        } else if self.offers(who).iter().any(|o| o.id == model) {
            self.kept.of_mut(who).pick = model.into();
        }
        self.talk_mut().another = true;
    }

    /// Puts another talk in the place of the one with `who`: a new one, or one that was kept. The one before is still
    /// waited for if it is being answered, where it can be found again.
    fn begin(&mut self, who: Who, past: Option<Past>) {
        if self.kept.forgets || self.parked.len() >= PARKED {
            self.stop(who);
        }
        let view = self.number();
        let talk = &mut self.talks[who as usize];
        let mut next = Talk {
            draft: talk.draft.take(),
            // One that knows nothing of the talk before is as good as another.
            line: talk.line.take_if(|line| !line.fed),
            broken: talk.broken,
            view,
            ..Talk::default()
        };
        if let Some(past) = past {
            next.id = Some(past.id);
            next.turns = past.turns;
            if let Some(open) = past.open {
                let (question, why) = open.read();
                (next.failed, next.lost) = (Some(question), why);
            }
        }
        let before = std::mem::replace(talk, next);
        if before.asking.is_some() {
            self.parked.push((who, before));
        }
    }

    /// Shows the talk `id`: one that is there, one that was left while it was answered, or one that was kept.
    fn take_up(&mut self, id: u64) {
        if self.sending.is_some() {
            return;
        }
        let is = |talk: &Talk| talk.id == Some(id);
        let who = if let Some(at) = self.talks.iter().position(is) {
            Who::ALL[at]
        } else if let Some(at) = self.parked.iter().position(|(_, talk)| is(talk)) {
            let (who, mut parked) = self.parked.remove(at);
            self.begin(who, None);
            let talk = &mut self.talks[who as usize];
            (parked.draft, parked.view) = (talk.draft.take(), talk.view);
            *talk = parked;
            who
        } else if let Some(past) = self.kept.talks.iter().find(|t| t.id == id) {
            let past = past.clone();
            let who = past.who;
            self.begin(who, Some(past));
            who
        } else {
            return;
        };
        self.setting = false;
        self.failed = None;
        self.choose(who);
    }

    /// Does something to a talk that was left, as if it were still the one with whom it is.
    fn apart(&mut self, at: usize, does: impl FnOnce(&mut Panel, Who)) {
        let (who, mut talk) = self.parked.remove(at);
        std::mem::swap(&mut self.talks[who as usize], &mut talk);
        does(self, who);
        std::mem::swap(&mut self.talks[who as usize], &mut talk);
        if talk.asking.is_some() {
            self.parked.insert(at, (who, talk));
        } else if !talk.lost.is_empty() {
            // Nobody sees it there.
            self.remote.notify(&talk.lost, Level::Warning);
        }
    }

    /// A number no other talk has.
    fn new_id(&self) -> u64 {
        let live = self.talks.iter().chain(self.parked.iter().map(|(_, t)| t));
        let ids = live.filter_map(|t| t.id);
        let ids = ids.chain(self.kept.talks.iter().map(|t| t.id));
        let after = ids.max().map_or(0, |id| id + 1);
        after.max(self.desktop.now())
    }

    /// Waits no more for the answer of `who`. What there is of it stays.
    fn stop(&mut self, who: Who) {
        let talk = &mut self.talks[who as usize];
        let Some(asking) = talk.asking.take() else {
            return;
        };
        talk.line = None;
        if let Some(part) = asking.part() {
            talk.turns.push(part);
        } else {
            talk.lost = STOPPED.into();
            talk.failed = Some(asking.question);
        }
        self.remember(who);
    }

    /// The question that Enter asks once more, with nothing in the input box: one that has no answer or not all of it, and
    /// any other once the person chose another model for it.
    fn again(&self) -> Option<Asked> {
        let talk = self.talk();
        if !self.text.trim().is_empty()
            || self.shot.is_some()
            || talk.asking.is_some()
            || !self.here()
        {
            return None;
        }
        let asked = if talk.failed.is_some() {
            talk.failed.clone()
        } else {
            let model = self.model(self.who());
            let last = talk.turns.last()?;
            let another = talk.another && last.model != model;
            (last.cut || another).then(|| Asked::of(last))
        };
        // Without its picture, which is not kept, it would be about nothing.
        asked.filter(|a| !a.pictured || a.shot.is_some())
    }

    /// Keeps the talk with `who` as it is now, with what there is of an answer, or the question that has none.
    fn remember(&mut self, who: Who) {
        if self.kept.forgets {
            return;
        }
        let (at, new) = (self.desktop.now(), self.new_id());
        let talk = &mut self.talks[who as usize];
        let part = talk.asking.as_ref().and_then(Asking::part);
        let open = match &talk.asking {
            _ if talk.turns.len() < talk.unkept => None,
            Some(_) if part.is_some() => None,
            Some(asking) => Some((&asking.question, LEFT.into())),
            None => talk.failed.as_ref().map(|q| (q, talk.lost.clone())),
        };
        let open = open.map(|(question, why)| Open::new(question.clone(), why));
        let turns = talk.turns.iter().cloned().chain(part);
        let mut turns: Vec<_> = turns.skip(talk.unkept).collect();
        // The pictures are not for keeping.
        turns.iter_mut().for_each(|t| t.shot = None);
        if turns.is_empty() && open.is_none() {
            return;
        }
        let id = *talk.id.get_or_insert(new);
        talk.kept = Some(Instant::now());
        self.kept.remember(Past {
            id,
            who,
            at,
            turns,
            open,
        });
    }

    fn choose(&mut self, who: Who) {
        // One that is on its way to the app is looked after until it is there.
        if self.sending.is_none() && who != self.who() {
            self.kept.who = who;
            self.failed = None;
        }
    }

    /// `option` is a [`Who::id`], or stands for the last one or whoever suits.
    fn set_first(&mut self, option: &str) {
        self.kept.last = option == "last";
        self.kept.first = Who::of(option);
    }

    fn set_first_model(&mut self, option: String) {
        let who = self.first();
        self.kept.first_model = (option != AUTO).then_some((who, option));
        self.start_as_set();
    }

    /// Whether talks are kept from now on. Without that none of those there are is.
    fn keep_talks(&mut self, on: bool) {
        if !on {
            self.parked.clear();
            self.kept.talks.clear();
            self.talks.iter_mut().for_each(|t| t.id = None);
        } else if self.kept.forgets {
            for talk in &mut self.talks {
                talk.unkept = talk.turns.len() + usize::from(talk.asking.is_some());
            }
        }
        self.kept.forgets = !on;
    }

    /// Whether `who` answers that way from now on: not while a question is on its way to the app.
    fn go(&mut self, who: Who, way: Way) -> bool {
        if self.sending.is_some() {
            return false;
        }
        self.kept.of_mut(who).way = Some(way);
        self.failed = None;
        self.talks[who as usize].go_on();
        true
    }

    fn take_key(&mut self, key: &str) {
        let who = self.who();
        let fault = key_fault(who, key);
        self.talk_mut().go_on();
        if fault.is_none() {
            self.set_key(who, key.into());
            self.talk_mut().draft = None;
        }
        self.talk_mut().trouble = fault.unwrap_or_default();
    }

    fn set_key(&mut self, who: Who, key: String) {
        self.kept.of_mut(who).key = key;
        // It may be another account's.
        let parked = self.parked.iter_mut().filter(|(of, _)| *of == who);
        let talks = parked.map(|(_, talk)| talk);
        let talks = talks.chain([&mut self.talks[who as usize]]);
        let past = self.kept.talks.iter_mut().filter(|past| past.who == who);
        let all = talks
            .map(|talk| &mut talk.turns)
            .chain(past.map(|p| &mut p.turns));
        all.flatten().for_each(Turn::forget_steps);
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
            let text = tr!(
                "没有保存成功：下次打开时要重新填密钥和选择",
                "Couldn’t save. You’ll need to enter your keys and choices again next time."
            );
            self.remote.notify(text, Level::Warning);
        }
    }

    fn enter(&mut self) -> Option<Question> {
        let text = self.text.trim().to_string();
        let asked = match &self.shot {
            Some(shot) if text.is_empty() => Asked::new(WHAT.s().into(), Some(shot.clone())),
            None if text.is_empty() => self.again()?,
            shot => Asked::new(text, shot.clone()),
        };
        // Pasted here instead of the field for it, it would be told to somebody.
        if self.is_key(&asked.text) {
            self.talk_mut().trouble = Text::new(
                "输入框里像是一个密钥，没有发送：先把它删掉",
                "This looks like an API key, so it wasn’t sent. Delete it first.",
            )
            .into();
            return None;
        }
        let text = self.meant(asked.text);
        if self.here() {
            self.ask(Asked { text, ..asked });
            return None;
        }
        // It would be asked about nothing.
        if asked.shot.is_some() {
            return None;
        }
        self.carry(text)
    }

    /// Has the person point at something on the screen, in the place of what they pointed at before.
    fn point(&mut self) {
        if self.pointing.is_none() && self.sending.is_none() {
            let number = self.number();
            self.pointing = Some((number, self.desktop.point(number)));
        }
    }

    /// What was pointed at; none when the person wanted nothing after all.
    pub fn pointed(&mut self, number: u32, picked: io::Result<Option<Picked>>) {
        if self.pointing.as_ref().is_none_or(|(of, _)| *of != number) {
            return;
        }
        self.pointing = None;
        match picked {
            Ok(Some(picked)) => {
                self.talk_mut().go_on();
                self.shot = Some(Arc::new(Shot::new(number, picked)));
                self.reads_all = false;
                self.setting = false;
                self.failed = None;
                // An app and a page take a text alone.
                if let Some(who) = self.sighted().filter(|_| !self.here()) {
                    self.choose(who);
                }
            }
            Ok(None) => {}
            Err(_) => {
                self.talk_mut().trouble = Text::new(
                    "没能截到屏幕上的画面，请再试一次",
                    "Couldn’t take a picture of the screen. Try again.",
                )
                .into();
            }
        }
        self.tend(STAY);
        self.save();
        self.draw();
    }

    /// The first who answers here, and so can be shown something: one the person has a plan with, if any.
    fn sighted(&self) -> Option<Who> {
        let here = |who: &Who| match self.way(*who) {
            Way::App => false,
            Way::Program => true,
            Way::Here => !self.kept.of(*who).key.is_empty(),
        };
        let all: Vec<_> = Who::ALL.into_iter().filter(here).collect();
        let paid = all.iter().find(|who| self.kept.of(**who).paid());
        paid.or(all.first()).copied()
    }

    /// The question that would be taken to the app or the page with `text` in the input box: not one about what they cannot
    /// be shown.
    fn outward<'a>(&'a self, text: &'a str) -> Option<&'a str> {
        if self.shot.is_some() {
            return None;
        }
        let text = text.trim();
        let talk = self.talk();
        let last = talk.asking.as_ref().map(|a| &a.question);
        let last = last.or(talk.failed.as_ref());
        let last = last.map(|a| (a.text.as_str(), a.pictured));
        let turn = talk.turns.last();
        let last = last.or(turn.map(|t| (t.question.as_str(), t.pictured)));
        // An earlier FinalTools leaves what was asked in the box.
        if !text.is_empty() && last.is_none_or(|(last, _)| last != text) {
            return Some(text);
        }
        last.filter(|(_, pictured)| !pictured).map(|(last, _)| last)
    }

    /// What is asked where `text` is sent.
    fn meant(&self, text: String) -> String {
        if self.foreign.as_ref() == Some(&text) {
            question(&text)
        } else {
            text
        }
    }

    /// Takes a question to the app or the page of the one that is chosen, which goes on being asked as it is.
    fn send_out(&mut self) -> Option<Question> {
        let text = self.outward(&self.text)?.to_string();
        if self.is_key(&text) {
            return None;
        }
        self.carry(self.meant(text))
    }

    fn carry(&mut self, text: String) -> Option<Question> {
        self.opening = Opening::Over;
        let who = self.who();
        match route(who, self.apps[who as usize], &text) {
            Route::Drive if self.sending.is_some() => {}
            Route::Drive => {
                self.failed = None;
                let number = self.number();
                self.sending = Some((number, Step::Opening));
                let mut model = self.model(who);
                if self.here() || model == AS_IS {
                    model.clear();
                }
                return Some(Question {
                    number,
                    text,
                    model,
                });
            }
            Route::Link(link) => self.browse(&link, true),
            Route::Paste(page) => {
                if self.desktop.copy(&text) {
                    self.browse(page, true);
                } else {
                    self.talk_mut().trouble = IN_USE.into();
                }
            }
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
            self.talk_mut().trouble = Text::new(
                "没能打开应用或网页，请再试一次",
                "Couldn’t open the app or website. Try again.",
            )
            .into();
        } else if close {
            self.remote.close();
        }
    }

    /// Copies the question and opens the page, whatever else there is to send it with.
    fn paste(&mut self, page: &str) {
        let text = self.text.trim();
        if text.is_empty() || self.shot.is_some() {
            return;
        }
        if self.desktop.copy(&self.meant(text.into())) {
            self.browse(page, true);
        } else {
            self.talk_mut().trouble = IN_USE.into();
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
            Ok(()) => {
                self.shown = None;
                self.remote.close();
            }
            Err(why) => {
                self.apps[Who::Gemini as usize] = why != Why::NotInstalled;
                self.failed = Some(why);
                self.draw();
            }
        }
    }

    fn ask(&mut self, question: Asked) {
        let who = self.who();
        let (way, model) = (self.way(who), self.model(who));
        let key = self.kept.of(who).key.clone();
        // Without a key the panel is asking for one.
        if self.talk().asking.is_some() || way == Way::Here && key.is_empty() {
            return;
        }
        self.setting = false;
        // The box keeps what was asked, and Enter in it once more would be paid for once more. Another model is a reason to.
        let last = self.talk().turns.last();
        let last = last.filter(|t| question.is_of(t));
        let again = last.is_some();
        if last.is_some_and(|t| !t.cut && t.model == model) {
            self.talk_mut().trouble = Text::new(
                    "输入框里还是刚才的问题：改成要追问的话再按 Enter，或换一个模型重新问",
                    "This is the question you just asked. Type a follow-up and press Enter, or choose another model to ask it again."
                ).into();
            return;
        }
        let talk = self.talk_mut();
        talk.make_room(&question);
        talk.trouble = Spoken::default();
        talk.lost = Spoken::default();
        talk.failed = None;
        talk.another = false;
        let by = if way == Way::Here {
            let (before, shot) = (talk.before(&question), question.shot.as_deref());
            let body = api::request(who, &model, before, &question.text, shot);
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
            By::Key { request, key }
        } else {
            // It would remember the answer that is not wanted.
            talk.line.take_if(|line| again && line.fed);
            self.tend(Duration::ZERO);
            if self.talk().line.is_none() {
                self.start(self.wish(who, Duration::ZERO));
            }
            let talk = self.talk_mut();
            let text = match &question.shot {
                Some(shot) => shot.asked(&question.text),
                None => question.text.clone(),
            };
            let text = match &talk.line {
                Some(line) if line.fed => text,
                _ => carried(talk.before(&question), &text),
            };
            if let Some(line) = &mut talk.line {
                line.fed = true;
                line.live.ask(text, question.shot.clone());
            }
            By::Program
        };
        self.taken += 1;
        // The next question is about the same thing without it: who answers still knows it.
        self.shot = None;
        self.opening = Opening::Over;
        let view = self.number();
        let talk = self.talk_mut();
        talk.unkept = talk.unkept.min(talk.turns.len());
        // The host shows a talk from its last question on. A new one is another thing.
        if talk.turns.is_empty() {
            talk.view = view;
        }
        talk.asking = Some(Asking {
            question,
            model,
            by,
            text: String::new(),
            looking: false,
        });
        self.remember(who);
        // Its first words are kept at once.
        self.talk_mut().kept = None;
    }

    fn answered(&mut self, request: RequestId, outcome: HttpOutcome, body: &[u8]) {
        let mine = |talk: &Talk| {
            let by = talk.asking.as_ref().map(|a| &a.by);
            matches!(by, Some(By::Key { request: r, .. }) if *r == request)
        };
        if let Some(at) = self.talks.iter().position(mine) {
            self.replied(Who::ALL[at], outcome, body);
        } else if let Some(at) = self.parked.iter().position(|(_, talk)| mine(talk)) {
            self.apart(at, |panel, who| panel.replied(who, outcome, body));
        }
        // Or one that was not waited for.
    }

    /// The answer of `who`, who was asked with a key.
    fn replied(&mut self, who: Who, outcome: HttpOutcome, body: &[u8]) {
        let Some(asked) = self.talks[who as usize].asking.take() else {
            return;
        };
        let turn = match outcome {
            HttpOutcome::Response { status, .. } => {
                api::answer(who, &asked.model, &asked.question.text, status, body)
                    .map(|turn| turn.about(&asked.question))
            }
            HttpOutcome::TooLarge => {
                Err(Text::new("回答太大了，收不下", "The answer was too large to receive.").into())
            }
            _ => Err(Spoken::of(|| {
                trf!(
                "连不上 {}，或等了五分钟还没有回答：检查网络后再问",
                "Couldn’t connect to {}, or it didn’t answer within five minutes. Check your internet connection, then ask again.",
                who.name()
            )
            })),
        };
        let own = &self.kept.of(who).key;
        let key_changed = !matches!(&asked.by, By::Key { key, .. } if key == own);
        let turn = turn.map(|mut turn| {
            if key_changed {
                turn.forget_steps();
            }
            turn
        });
        self.settle(who, turn, Some(asked.question));
    }

    /// What came of the question `who` was asked; `asked` is that where there is nothing else of it.
    fn settle(&mut self, who: Who, turn: Result<Turn, Spoken>, asked: Option<Asked>) {
        let news = !self.sees(who);
        let talk = &mut self.talks[who as usize];
        talk.news = news;
        match turn {
            Ok(turn) => talk.turns.push(turn),
            Err(why) => {
                talk.lost = why;
                talk.failed = asked;
                // Nothing was said that is not kept.
                if talk.failed.is_none() {
                    return;
                }
            }
        }
        self.remember(who);
    }

    /// What came of program `number`. Whether it is still wanted.
    pub fn told(&mut self, number: u32, told: Told) -> bool {
        let runs = |talk: &Talk| talk.line.as_ref().is_some_and(|l| l.number == number);
        // Words do not change who is answering or has news. Keeping them can change the list.
        let background = matches!(told, Told::Words(_)) && !runs(self.talk());
        if let Some(at) = self.talks.iter().position(runs) {
            self.program_told(Who::ALL[at], told);
        } else if let Some(at) = self.parked.iter().position(|(_, talk)| runs(talk)) {
            self.apart(at, |panel, who| panel.program_told(who, told));
        } else {
            return false;
        }
        self.tend(STAY);
        self.save();
        if background {
            self.refresh_sidebar();
        } else {
            self.draw();
        }
        self.talks.iter().any(runs) || self.parked.iter().any(|(_, talk)| runs(talk))
    }

    fn program_told(&mut self, who: Who, told: Told) {
        let talk = &mut self.talks[who as usize];
        match told {
            Told::Ready(offers) => {
                if let Some(line) = &mut talk.line {
                    line.ready = true;
                }
                if !offers.is_empty() {
                    self.kept.of_mut(who).offers = offers;
                }
            }
            Told::Looking => {
                if let Some(asking) = &mut talk.asking {
                    asking.looking = true;
                }
            }
            Told::Words(words) => {
                if let Some(asking) = &mut talk.asking {
                    asking.looking = false;
                    asking.text.push_str(&words);
                }
                // The panel can be closed at any moment.
                if talk.kept.is_none_or(|at| at.elapsed() >= KEEP) {
                    self.remember(who);
                }
            }
            Told::Done | Told::Cut => {
                if let Some(asking) = talk.asking.take() {
                    let turn = asking.part().map(|mut turn| {
                        turn.cut = told == Told::Cut;
                        turn
                    });
                    let none = || {
                        Spoken::of(|| {
                            trf!(
                                "{} 没有写出回答：换个说法再问",
                                "{} didn’t write an answer. Ask again in different words.",
                                who.name()
                            )
                        })
                    };
                    self.settle(who, turn.ok_or_else(none), Some(asking.question));
                }
            }
            Told::Lost(why) => self.lose(who, why),
        }
    }

    /// The program of `who` is gone.
    fn lose(&mut self, who: Who, why: Lost) {
        let talk = &mut self.talks[who as usize];
        let ready = talk.line.take().is_some_and(|l| l.ready);
        talk.broken = true;
        if why == Lost::SignedOut {
            // Another may be the first from now on. It is asked again the next time.
            let own = self.kept.of_mut(who);
            (own.plan, own.planned) = (Some(String::new()), 0);
        }
        if !ready && matches!(why, Lost::Ended | Lost::Said(_)) {
            // It may have been for a model it does not have any more: the next is started without one.
            self.kept.of_mut(who).offers.clear();
        }
        let talk = &mut self.talks[who as usize];
        let asking = talk.asking.take();
        // One that nobody asked, and that did answer once, is started again when it is.
        if asking.is_none() && ready {
            return;
        }
        let part = asking.as_ref().and_then(Asking::part);
        let nothing = asking.filter(|_| part.is_none()).map(|a| a.question);
        if let Some(part) = part {
            talk.turns.push(part);
            self.remember(who);
        }
        self.settle(who, Err(Spoken::of(|| lost(who, &why))), nothing);
    }
}

/// By the id of its option.
fn way_of(option: &str) -> Way {
    match option {
        "here" => Way::Here,
        "program" => Way::Program,
        _ => Way::App,
    }
}

/// Why `key` cannot be one for `who`.
fn key_fault(who: Who, key: &str) -> Option<Spoken> {
    match Who::of_key(key) {
        Some(other) if other != who => Some(Spoken::of(|| trf!(
            "这是 {}；这里要填 {}",
            "This looks like your {}. Enter your {} here instead.",
            other.key_name(),
            who.key_name()
        ))),
        _ if api::key_ok(key) => None,
        _ => Some(Text::new(
            "这不像一个密钥：不能有空格和中文，至少 8 个字符",
            "This doesn’t look like an API key. A key has at least 8 characters, no spaces, and only English letters, numbers, and symbols."
        ).into()),
    }
}

/// Why the program of `who` gave no answer, and what to do about it.
fn lost(who: Who, why: &Lost) -> String {
    let program = cli::name(who);
    match why {
        Lost::SignedOut => trf!(
            "{program} 还没有登录：在终端运行 {} 登录一次，再回来问",
            "You’re not signed in to {program}. Run {} in Terminal to sign in, then ask again.",
            cli::command(who).unwrap_or_default()
        ),
        Lost::Spent => trf!(
            "{} 的额度暂时用完了：等它恢复，或按 ← → 换一家",
            "You’ve reached your {} usage limit for now. Wait until it resets, or press ← → to ask another AI.",
            who.name()
        ),
        Lost::Ended => trf!(
            "{program} 没能启动，或中途退出了：把它更新到最新版再问",
            "{program} couldn’t start or quit unexpectedly. Update it to the latest version, then ask again."
        ),
        Lost::Silent => trf!(
            "等了很久，{program} 都没有反应：检查网络后再问",
            "{program} isn’t responding. Check your internet connection, then ask again."
        ),
        Lost::Tools => trf!(
            "{program}：它想用你接的其他工具，已经停止；换个说法再问",
            "{program} tried to use another tool you’ve connected, so it was stopped. Ask again in different words."
        ),
        Lost::Said(words) if words.is_empty() => {
            trf!(
                "{program} 出错了，没有说明原因：再问一次",
                "{program} had a problem and didn’t say why. Ask again."
            )
        }
        Lost::Said(words) => trf!("{program}：{words}", "{program}: {words}"),
    }
}

/// `question` for a program that was not there for what was said before: the latest of it, as far as there is room.
fn carried(before: &[Turn], question: &str) -> String {
    let mut left = CARRIED;
    let mut said = Vec::new();
    for turn in before.iter().rev() {
        let unseen = if turn.pictured { api::UNSEEN } else { "" };
        let (question, answer) = (&turn.question, &turn.answer);
        let one = format!("[User]\n{unseen}{question}\n\n[You]\n{answer}\n\n");
        let long = one.chars().count();
        if long > left {
            break;
        }
        left -= long;
        said.push(one);
    }
    if said.is_empty() {
        return question.into();
    }
    said.reverse();
    format!(
        "Our conversation so far:\n\n{}Go on with it. My next message:\n\n{question}",
        said.concat()
    )
}

#[cfg(test)]
mod tests;
