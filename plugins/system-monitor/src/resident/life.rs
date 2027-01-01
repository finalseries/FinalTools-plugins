//! When there is an icon, a window, and a process at all (09). Everything that happens comes to [`Life::take`], one thing
//! after the other, and what is done about it goes through [`Hands`]: so all of it can be tried without Windows.
//!
//! One rule is above the others: as long as there is no window there is an icon, or the program ends. An administrator's
//! has none, and so never stays (SM-REQ-923).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::between::{Hello, KeysNow, Now, ToResident, ToWindow, Tray};
use crate::history::talk::{Ask, Plan, Told};
use crate::keys::{Keys, NotKeys};

/// How long FinalTools may take to say whether the program stays, when its window is gone already, and how long the settings
/// may take to be read then.
const ANSWER: Duration = Duration::from_secs(2);
/// How long the window may take to close when all of the program is to end, of the five seconds there are.
const CLOSES: Duration = Duration::from_secs(4);
/// The same when FinalTools ends it, which gives two.
const QUITS: Duration = Duration::from_millis(1500);
/// Between two tries to make an icon, with a taskbar and without one. That it is made anew Windows says itself.
const AGAIN: Duration = Duration::from_secs(2);
const SELDOM: Duration = Duration::from_secs(10);
/// So long a taskbar may refuse the icon (SM-EDGE-902).
const REFUSED: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Chosen in FinalTools.
    Open,
    /// Chosen in another FinalTools of the same person's.
    Again,
    /// The combination of keys.
    Keys,
    Icon(Press),
    /// What FinalTools keeps running from now on.
    Stays(bool),
    /// From the window of that number.
    Window(u64, ToResident),
    /// Its process is gone.
    Gone(u64),
    /// What the settings say, as they were kept after the window of that number. None when they cannot be read.
    Read(u64, Option<Kept>),
    /// What came of the history.
    History(Told),
    /// Another language was chosen in FinalTools.
    Language,
    /// Windows made the taskbar anew, without icons, or this one was lost.
    Taskbar,
    /// FinalTools ends the program.
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Open,
    Settings,
    End,
}

/// What the settings say to this process.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// None when there are none.
    pub keys: Option<Keys>,
    pub plan: Plan,
}

/// What there is to do it with.
pub trait Hands {
    /// Starts the window of that number. Whether there is one now.
    fn starts(&mut self, number: u64, hello: Hello) -> bool;
    fn says(&mut self, what: ToWindow);
    /// Ends the window's process by force.
    fn kills(&mut self);
    /// Makes the icon, or changes what it says: whether a window is open. None takes it away. Whether it is as it should be.
    fn icon(&mut self, is_open: Option<bool>) -> bool;
    /// It could not be had for so long that nobody waits for it any more.
    fn gives_up(&mut self);
    fn has_taskbar(&self) -> bool;
    /// Asks Windows for the combination, and gives the one before back once it has it. If it does not get it, all is as before.
    fn keys(&mut self, keys: Option<Keys>) -> Result<(), NotKeys>;
    /// To the one that writes the history.
    fn history(&mut self, ask: Ask);
    /// Whether there is a window now that hears of it.
    fn history_is_seen(&mut self, is: bool);
    /// Reads the settings after the window of that number: [`Event::Read`] follows.
    fn reads(&mut self, after: u64);
    /// Tells FinalTools.
    fn stay(&mut self, on: bool);
    fn opened(&mut self);
    fn closed(&mut self);
}

/// The window, from when its process is started until that is gone.
struct Open {
    number: u64,
    /// It was asked to come forward and has not said that it did: that one, and whether to the settings.
    shows: Option<(u64, bool)>,
}

#[derive(Clone, Copy, PartialEq)]
enum End {
    /// Not at all.
    No,
    /// The window has until then.
    By(Instant),
    /// It asks the person.
    Asks,
}

pub struct Life<H> {
    pub hands: H,
    elevated: bool,
    host: Option<u32>,
    parent: Option<u32>,
    now: Now,
    /// The combination in the settings, as far as is known here. What the window goes by may not be kept yet.
    kept: Option<Keys>,
    /// What the window knows of it.
    told: Now,
    /// Until when FinalTools is waited for, and what it was asked.
    answer: Option<Instant>,
    sent: Option<bool>,
    /// What it was asked and has not answered, in that order, with those that are not waited for any more. It answers one after
    /// the other.
    unanswered: VecDeque<bool>,
    /// Until when the settings are waited for.
    reading: Option<Instant>,
    window: Option<Open>,
    /// It was started for a window, and FinalTools has not said yet that it is to be opened.
    is_new: bool,
    /// How many windows there were, and how often one was to come forward.
    windows: u64,
    shows: u64,
    /// FinalTools takes the window for open.
    is_open: bool,
    /// What the icon says.
    says: Option<bool>,
    /// The next try for the icon, and since when the taskbar refuses it.
    next: Option<Instant>,
    refused: Option<Instant>,
    end: End,
    quits: bool,
    over: bool,
}

impl<H: Hands> Life<H> {
    /// `host` and `parent` are for the window ([`Hello`]), and `stays` is what FinalTools said at the start.
    pub fn new(
        hands: H,
        elevated: bool,
        host: Option<u32>,
        parent: Option<u32>,
        stays: Option<bool>,
    ) -> Life<H> {
        let now = Now {
            stays,
            ..Now::default()
        };
        Life {
            hands,
            elevated,
            host,
            parent,
            now,
            kept: None,
            told: now,
            answer: None,
            sent: None,
            unanswered: VecDeque::new(),
            reading: None,
            window: None,
            is_new: true,
            windows: 0,
            shows: 0,
            is_open: false,
            says: None,
            next: None,
            refused: None,
            end: End::No,
            quits: false,
            over: false,
        }
    }

    /// Without a window, as FinalTools starts it with itself.
    pub fn begin(&mut self, kept: Kept, at: Instant) {
        self.is_new = false;
        self.kept = kept.keys;
        self.chosen(kept.keys);
        self.hands.history(Ask::Plan(kept.plan));
        self.settle(at);
    }

    pub fn is_over(&self) -> bool {
        self.over
    }

    /// When [`Life::wait`] is to be called, if nothing happens before.
    pub fn due(&self) -> Option<Instant> {
        if self.over {
            return None;
        }
        let end = match self.end {
            End::By(at) => Some(at),
            _ => None,
        };
        let all = [self.answer, self.reading, self.next, end];
        all.into_iter().flatten().min()
    }

    pub fn wait(&mut self, at: Instant) {
        if self.answer.is_some_and(|a| a <= at) {
            self.answered(at);
        }
        if self.reading.is_some_and(|r| r <= at) {
            // As if they could not be read. When they are after all, that counts, unless there was another window.
            self.read(self.windows, None);
        }
        if matches!(self.end, End::By(end) if end <= at) {
            if self.quits {
                // No window outlives the program (SM-REQ-911).
                if self.window.is_some() {
                    self.hands.kills();
                }
                self.over = true;
            } else {
                self.hands.kills();
                // Windows says when it is gone.
                self.end = End::By(at + CLOSES);
            }
        }
        self.settle(at);
    }

    pub fn take(&mut self, event: Event, at: Instant) {
        match event {
            Event::Open => {
                self.is_new = false;
                self.is_open = true;
                self.show(false);
            }
            Event::Again | Event::Keys | Event::Icon(Press::Open) => self.show(false),
            Event::Icon(Press::Settings) => self.show(true),
            Event::Icon(Press::End) => self.end_all(at),
            Event::Stays(on) => {
                self.now.stays = Some(on);
                // The first that it can be the answer to. Those before that get none any more. If it is what nobody asked for,
                // that is what became of the oldest.
                let of = self.unanswered.iter().position(|asked| *asked == on);
                let count = of.map_or(1, |of| of + 1).min(self.unanswered.len());
                self.unanswered.drain(..count);
                // Otherwise it was to a question that is not waited for any more.
                if self.unanswered.is_empty() {
                    self.answered(at);
                }
            }
            Event::Window(number, what) => {
                if self.window.as_ref().is_some_and(|w| w.number == number) {
                    self.hear(what, at);
                }
            }
            Event::Gone(number) => {
                if self.window.as_ref().is_some_and(|w| w.number == number) {
                    self.gone(at);
                }
            }
            Event::Read(after, kept) => self.read(after, kept),
            Event::History(told) => self.hands.says(ToWindow::History(told)),
            Event::Language => {
                self.hands.says(ToWindow::Language(lang::tag().into()));
                // The icon says it once more.
                self.says = None;
            }
            Event::Taskbar => {
                if self.now.tray != Tray::Off {
                    (self.now.tray, self.says) = (Tray::Coming, None);
                    (self.next, self.refused) = (Some(at), None);
                }
            }
            // Said once more it gives no more time.
            Event::Quit if self.quits => {}
            Event::Quit => {
                self.quits = true;
                self.hands.says(ToWindow::Quit);
                self.end = End::By(at + QUITS);
            }
        }
        self.settle(at);
    }

    /// The settings were read after the window of that number, or could not be.
    fn read(&mut self, after: u64, kept: Option<Kept>) {
        // One that is open by now has said what it goes by, and after another they are read once more.
        if self.window.is_none() && after == self.windows {
            self.reading = None;
            let plan = kept.map(|k| k.plan).unwrap_or_default();
            self.hands.history(Ask::Plan(plan));
            // If they cannot be read, what was given up is not to count for that.
            self.kept = kept.map_or(self.kept, |k| k.keys);
            if self.kept != self.now.keys.wanted || self.now.keys.why.is_some() {
                self.chosen(self.kept);
            }
        }
    }

    /// FinalTools said what became of the question that is waited for, or takes too long.
    fn answered(&mut self, at: Instant) {
        let sent = self.sent.take();
        match self.now.asked {
            // Something else was chosen since that was asked.
            Some(wanted) if sent != Some(wanted) => self.ask_to_stay(wanted, at),
            _ => (self.answer, self.now.asked) = (None, None),
        }
    }

    fn hear(&mut self, what: ToResident, at: Instant) {
        match what {
            ToResident::Shown(number) => {
                if let Some(window) = &mut self.window {
                    if window.shows.is_some_and(|(n, _)| n == number) {
                        window.shows = None;
                    }
                }
            }
            ToResident::Keys {
                number,
                keys,
                anyway,
            } => {
                let done = self.ask_for(keys, anyway);
                self.hands.says(ToWindow::Keys(number, done));
            }
            ToResident::Kept(keys) => self.kept = keys,
            ToResident::Stay(number, on) => {
                self.now.heard = number;
                if self.now.stays.is_some() {
                    self.now.asked = Some(on);
                    // One question after the other, so that each answer is to the one it is taken for.
                    if self.sent.is_none() {
                        self.ask_to_stay(on, at);
                    }
                }
            }
            ToResident::History(ask) => self.hands.history(ask),
            // FinalTools waits for nobody.
            ToResident::Asks | ToResident::Goes if self.quits => {}
            ToResident::Asks if self.end != End::No => self.end = End::Asks,
            ToResident::Goes if self.end == End::Asks => self.end = End::By(at + CLOSES),
            ToResident::Declined if !self.quits => self.end = End::No,
            ToResident::Asks | ToResident::Goes | ToResident::Declined => {}
        }
    }

    fn ask_to_stay(&mut self, on: bool, at: Instant) {
        (self.sent, self.answer) = (Some(on), Some(at + ANSWER));
        self.unanswered.push_back(on);
        self.hands.stay(on);
    }

    /// One the person chose earlier is the one whether it can be had or not (SM-REQ-933).
    fn chosen(&mut self, keys: Option<Keys>) {
        let _ = self.ask_for(keys, true);
    }

    fn ask_for(&mut self, keys: Option<Keys>, anyway: bool) -> Result<(), NotKeys> {
        let has = self.now.keys;
        let done = match keys == has.wanted && has.why.is_none() {
            true => Ok(()),
            false => self.hands.keys(keys),
        };
        match done {
            Ok(()) => {
                self.now.keys = KeysNow {
                    wanted: keys,
                    why: None,
                }
            }
            Err(why) if anyway => {
                // The one before is not chosen any more, and another program may have it.
                let _ = self.hands.keys(None);
                self.now.keys = KeysNow {
                    wanted: keys,
                    why: Some(why),
                };
            }
            Err(_) => {}
        }
        done
    }

    fn show(&mut self, to_background: bool) {
        if self.quits {
            return;
        }
        let Some(window) = &mut self.window else {
            // On its way out it stays there.
            if self.end == End::No {
                self.start(false, to_background);
            }
            return;
        };
        self.shows += 1;
        let number = self.shows;
        if self.end == End::No {
            let before = window.shows.is_some_and(|(_, to)| to);
            window.shows = Some((number, before || to_background));
        }
        self.hands.says(ToWindow::Show {
            number,
            to_background,
        });
    }

    fn start(&mut self, minimized: bool, to_background: bool) {
        let number = self.windows + 1;
        // It is said once the icon knows of the window, and until then the window knows of nothing else.
        self.told = self.now;
        let hello = Hello {
            host: self.host,
            parent: self.parent,
            minimized,
            to_background,
            now: self.now,
        };
        if self.hands.starts(number, hello) {
            self.reading = None;
            self.hands.history_is_seen(true);
            self.windows = number;
            self.window = Some(Open {
                number,
                shows: None,
            });
            if !std::mem::replace(&mut self.is_open, true) {
                self.hands.opened();
            }
        } else if self.now.tray == Tray::Failed {
            // Neither the one nor the other.
            self.over = true;
        }
    }

    fn gone(&mut self, at: Instant) {
        let shows = self.window.take().and_then(|w| w.shows);
        self.hands.history_is_seen(false);
        // Or it is over now, and nobody needs them.
        let may_stay = self.now.stays == Some(true) || self.answer.is_some();
        if self.end != End::No {
            return;
        }
        if let Some((_, to_background)) = shows {
            // It was asked for as the window was closing already.
            self.start(false, to_background);
        }
        if self.window.is_none() && may_stay && !self.elevated {
            // What was not kept is not to count either.
            self.hands.reads(self.windows);
            self.reading = Some(at + ANSWER);
        }
    }

    /// The person ends all of it. Nobody is asked, unless there is something that cannot be kept.
    fn end_all(&mut self, at: Instant) {
        if self.quits {
            return;
        }
        if self.end == End::No {
            self.end = End::By(at + CLOSES);
        }
        if self.window.is_some() {
            self.hands.says(ToWindow::End);
        }
    }

    /// What follows from how things are now.
    fn settle(&mut self, at: Instant) {
        let stays = self.now.stays == Some(true) && !self.elevated;
        let is_ending = self.end != End::No;
        self.over |= is_ending && self.window.is_none();
        if !self.over {
            self.try_icon(stays, at);
        }
        if self.window.is_none() && !self.over {
            if self.now.tray == Tray::Failed && stays {
                // Closed after that it ends, for there is no other way in (SM-EDGE-902).
                match self.is_open {
                    true => self.over = true,
                    false => self.start(true, false),
                }
            } else if stays {
                if std::mem::take(&mut self.is_open) {
                    self.hands.closed();
                }
            } else {
                // Not before FinalTools has said what became of the last choice, or that there is to be a window.
                self.over = self.answer.is_none() && !self.is_new;
            }
        }
        if self.over {
            self.hands.icon(None);
            let _ = self.hands.keys(None);
            return;
        }
        if self.window.is_some() && self.told != self.now {
            self.told = self.now;
            self.hands.says(ToWindow::Now(self.now));
        }
    }

    fn try_icon(&mut self, wanted: bool, at: Instant) {
        if !wanted {
            if std::mem::take(&mut self.now.tray) != Tray::Off {
                self.hands.icon(None);
            }
            (self.says, self.next, self.refused) = (None, None, None);
            return;
        }
        let is_open = self.window.is_some();
        let is_due = match self.now.tray {
            Tray::Off => true,
            Tray::There => self.says != Some(is_open),
            // Until there is another taskbar, or it is chosen anew.
            Tray::Failed => false,
            Tray::Coming => self.next.is_some_and(|n| n <= at),
        };
        if !is_due {
            return;
        }
        if self.hands.icon(Some(is_open)) {
            (self.now.tray, self.says) = (Tray::There, Some(is_open));
            (self.next, self.refused) = (None, None);
            return;
        }
        self.says = None;
        let has_taskbar = self.hands.has_taskbar();
        // Without one it is nobody's fault, and there will be one again.
        let since = has_taskbar.then(|| self.refused.unwrap_or(at));
        self.refused = since;
        if since.is_some_and(|s| at >= s + REFUSED) {
            self.hands.gives_up();
            (self.now.tray, self.next) = (Tray::Failed, None);
        } else {
            self.now.tray = Tray::Coming;
            self.next = Some(at + if has_taskbar { AGAIN } else { SELDOM });
        }
    }
}

#[cfg(test)]
mod tests;
