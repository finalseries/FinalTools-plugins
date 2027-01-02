//! Whether it is recorded, and when there is an icon, a window, and a process at all. Everything that happens comes to
//! [`Life::take`], one thing after the other, and what is done about it goes through [`Hands`]: so all of it can be tried
//! without Windows.
//!
//! Two rules are above the others: what the person has paused is never recorded again by itself, and as long as the program
//! runs there is an icon that says so, or a window in its place (AS-SAFE-08, AS-SAFE-17).

use std::time::{Duration, Instant};

use crate::between::{Hello, ToResident, ToWindow};
use crate::input::deaf::Deaf;
use crate::resident::book::Ask;
use crate::status::{Broken, Now, Problem, Settings, Since, Span, State, Stats, Today};
use crate::store::{bytes, Consent, EndedBy, Failure, File, Job, Kept, Read, Run};

/// How long FinalTools may take to say whether the program stays, when its window is gone already.
const ANSWER: Duration = Duration::from_secs(2);
/// How long it may take to save what there is when the person wants to end it, before they are asked (AS-REQ-213).
const SAVES: Duration = Duration::from_secs(1);
/// Between two more tries while they are.
const SAVES_AGAIN: Duration = Duration::from_secs(15);
/// How long the window may take to close after that, of the five seconds there are, and of the two that FinalTools gives.
const CLOSES: Duration = Duration::from_millis(2500);
const QUITS: Duration = Duration::from_millis(900);
/// Between two tries to make an icon.
const AGAIN: Duration = Duration::from_secs(2);
/// So long there may be none (AS-EDGE-107).
const REFUSED: Duration = Duration::from_secs(30);
/// So long the window may take to be seen, where it is there in the place of the icon.
const SHOWS: Duration = Duration::from_secs(30);
/// How often it is written down how far the program got. So much may be missing at most when it is broken off.
pub const BEAT: Duration = Duration::from_secs(60);
/// Between two tries to keep what could not be kept.
const RETRY: Duration = Duration::from_secs(10);
/// The person is told of a problem that goes on once in so long, in milliseconds.
const TELLS: i64 = 24 * 60 * 60 * 1000;

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Chosen in FinalTools.
    Open,
    /// Chosen in another FinalTools of the same person's.
    Again,
    Icon(Press),
    /// What FinalTools keeps running from now on.
    Stays(bool),
    /// From the window of that number.
    Window(u64, ToResident),
    /// Its process is gone.
    Gone(u64),
    /// What became of that content of the file.
    Written(File, u64, Result<(), Failure>),
    /// Which of the two Windows refuses to tell of. Only said while it is recorded.
    Deaf(Deaf),
    /// How it is with what was recorded, and since when something of it is not saved.
    Stats(Box<Stats>, Since),
    /// What was counted today. Only said while there is a window.
    Today(Option<Box<Today>>),
    /// All was to be saved, and that was not.
    Finished(Option<Span>),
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
    /// What the menu has in its second place, by how things are ([`switch`]).
    Switch(State),
    End,
}

/// What the one button for recording makes of it.
pub fn switch(from: State) -> State {
    match from {
        State::Recording | State::Unable => State::Paused,
        State::NotStarted | State::Paused => State::Recording,
    }
}

/// What the person is told beside the icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    /// The program goes on, and how to end it.
    GoesOn,
    Problem(Problem),
}

/// What the icon says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Face {
    pub state: State,
    pub attention: bool,
}

/// What there is to do it with.
pub trait Hands {
    /// Starts the window of that number. Whether there is one now.
    fn starts(&mut self, number: u64, hello: Hello) -> bool;
    fn says(&mut self, what: ToWindow);
    /// Ends the window's process by force.
    fn kills(&mut self);
    /// Makes the icon, or changes what it says. None takes it away. Whether it is as it should be.
    fn icon(&mut self, face: Option<Face>) -> bool;
    /// Whether the person was told, as far as is known here.
    fn tells(&mut self, notice: Notice) -> bool;
    fn writes(&mut self, job: Job);
    /// Asks it of the one who saves what is recorded.
    fn books(&mut self, ask: Ask);
    /// Whether there is anybody from now on to see what was counted today.
    fn shows(&mut self, is: bool);
    /// Milliseconds since 1970.
    fn clock(&self) -> i64;
    /// Tells FinalTools.
    fn stay(&mut self, on: bool);
    fn opened(&mut self);
    fn closed(&mut self);
}

/// The window, from when its process is started until that is gone.
struct Open {
    number: u64,
    /// It was asked to come forward and has not said that it did.
    shows: Option<u64>,
    /// It was seen.
    is_seen: bool,
    /// Until when it is waited for that.
    by: Option<Instant>,
}

/// What of a file is kept.
#[derive(Default)]
struct Slot {
    /// The number of the last content.
    number: u64,
    again: Option<Instant>,
    /// What was there could not be read.
    sets_aside: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum End {
    /// Not at all.
    No,
    /// The window has until then.
    By(Instant),
}

/// The person wants to end it, and it is waited for what is not saved yet.
struct Leaves {
    /// No longer than that.
    by: Instant,
    /// They closed the window, and it does not stay without one.
    closed: bool,
}

pub struct Life<H> {
    pub hands: H,
    now: Now,
    /// What the window knows of it.
    told: Now,
    consent: Consent,
    /// What the file has of it, as far as is known, and what is on its way there, by the number.
    kept_consent: Option<Consent>,
    sent_consents: Vec<(u64, Consent)>,
    run: Run,
    /// What was last written of `run.told`.
    kept_told: Vec<(Problem, i64)>,
    slots: [Slot; 3],
    beat: Instant,
    /// Until when FinalTools is waited for.
    answer: Option<Instant>,
    window: Option<Open>,
    /// It was started for a window, and FinalTools has not said yet that it is to be opened.
    is_new: bool,
    /// How many windows there were, and how often one was to come forward.
    windows: u64,
    shows: u64,
    /// The last one went without the person having closed it.
    broke: bool,
    /// FinalTools takes the window for open.
    is_open: bool,
    /// What the icon says, when it is there.
    says: Option<Face>,
    /// The next try for the icon, and since when there is none.
    next: Option<Instant>,
    refused: Option<Instant>,
    /// Whether the one who saves knows that it records, and ever did.
    records: bool,
    has_recorded: bool,
    /// Whether there was a window when that was last said.
    shows_today: bool,
    since: Since,
    leaves: Option<Leaves>,
    /// As long as the person is asked it is tried again then.
    saves_again: Option<Instant>,
    /// The person ended it though something was lost: the next start says nothing of that.
    gave_up: bool,
    end: End,
    over: bool,
}

/// The minute it is of.
pub fn minute(of: i64) -> i64 {
    of.div_euclid(60_000) * 60_000
}

/// What is told of the times the program broke off, when nobody has read of the one before yet: one that has both.
fn with_before(before: Option<Broken>, last: Broken) -> Broken {
    match before {
        Some(before) if before.recorded && last.recorded => Broken {
            from: before.from.zip(last.from).map(|(a, b)| a.min(b)),
            ..last
        },
        // Only of what was recorded may anything be missing.
        Some(before) if before.recorded => before,
        _ => last,
    }
}

/// From the first of both to the last.
fn both(a: Option<Span>, b: Option<Span>) -> Option<Span> {
    match (a, b) {
        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
        (a, b) => a.or(b),
    }
}

impl<H: Hands> Life<H> {
    /// `kept` is what was found, `stays` what FinalTools said at the start, and `login` the person's sign-in. With `is_kept`
    /// it is there without a window.
    pub fn new(
        hands: H,
        kept: Kept,
        stays: Option<bool>,
        login: Option<String>,
        is_kept: bool,
        at: Instant,
    ) -> Life<H> {
        let clock = hands.clock();
        let mut slots: [Slot; 3] = Default::default();
        slots[File::State as usize].sets_aside = kept.consent == Read::Unread;
        slots[File::Settings as usize].sets_aside = kept.settings == Read::Unread;
        slots[File::Run as usize].sets_aside = kept.run == Read::Unread;
        let mut problems = Vec::new();
        let broke_off = kept.broke_off();
        let run_is_unread = kept.run == Read::Unread;
        let run = kept.run.value();
        // A pause that could not be kept where it belongs is there (AS-SAFE-08). Where that cannot be read there may be one.
        let was_paused = run.as_ref().map_or(run_is_unread, |r| r.paused);
        let was_recording =
            matches!(&kept.consent, Read::Value(of) if of.state == State::Recording);
        let consent = match (kept.installed, kept.consent) {
            // Whatever was agreed to before it was removed is asked again (AS-EDGE-113).
            (false, before) => {
                let before = before.value().unwrap_or_default();
                Consent {
                    told_not_saved: before.told_not_saved,
                    had_stats: before.had_stats,
                    ..Consent::default()
                }
            }
            // The two do not say the same: the person is asked, as where nothing can be read.
            (true, Read::Value(of)) if was_paused && was_recording => {
                problems.push(Problem::StateUnread);
                Consent {
                    state: State::Paused,
                    ..of
                }
            }
            (true, Read::Value(of)) => of,
            (true, Read::None | Read::Unread) => {
                problems.push(Problem::StateUnread);
                Consent {
                    state: State::Paused,
                    ..Consent::default()
                }
            }
        };
        let kept_consent = problems
            .is_empty()
            .then_some(consent)
            .filter(|_| kept.installed);
        let settings = match kept.settings {
            Read::Value(of) => of,
            Read::None => Settings::default(),
            Read::Unread => {
                problems.push(Problem::SettingsUnread);
                Settings::default()
            }
        };
        let mut broken = run.as_ref().and_then(|r| r.broken);
        if broke_off {
            let last = Broken {
                from: run.as_ref().map(|r| r.alive),
                to: minute(clock),
                recorded: run.as_ref().map_or(was_recording, |r| r.recorded),
            };
            broken = Some(with_before(broken, last));
        }
        let lost = run.as_ref().and_then(|r| r.lost);
        let mut told = run.map(|r| r.told).unwrap_or_default();
        let not_saved = Problem::NotSaved;
        // Either file may be the older one. The last time counts, if the clock has come to it.
        let times = told.iter().filter(|(p, _)| *p == not_saved);
        let times: Vec<_> = times
            .map(|(_, at)| *at)
            .chain(consent.told_not_saved)
            .collect();
        let last = times.iter().filter(|at| **at <= minute(clock)).max();
        if let Some(at) = last.or(times.iter().max()) {
            told.retain(|(p, _)| *p != not_saved);
            told.push((not_saved, *at));
        }
        // Whether there are these is known by now. Of the others it shows later.
        told.retain(|(p, _)| {
            problems.contains(p) || !matches!(p, Problem::StateUnread | Problem::SettingsUnread)
        });
        let now = Now {
            state: consent.state,
            welcome: !kept.installed,
            problems,
            broken,
            lost,
            stats: Stats::default(),
            today: None,
            leaves: None,
            stays,
            asks: false,
            settings,
        };
        let mut life = Life {
            hands,
            told: now.clone(),
            now,
            consent,
            kept_consent,
            sent_consents: Vec::new(),
            run: Run {
                login,
                paused: was_paused,
                broken,
                lost,
                told,
                ..Run::default()
            },
            kept_told: Vec::new(),
            slots,
            beat: at,
            answer: None,
            window: None,
            is_new: !is_kept,
            windows: 0,
            shows: 0,
            broke: false,
            is_open: false,
            says: None,
            next: Some(at),
            refused: None,
            records: false,
            has_recorded: false,
            shows_today: false,
            since: Since::default(),
            leaves: None,
            saves_again: None,
            gave_up: false,
            end: End::No,
            over: false,
        };
        life.save(File::Run);
        life.settle(at);
        life
    }

    pub fn is_over(&self) -> bool {
        self.over
    }

    pub fn now(&self) -> &Now {
        &self.now
    }

    /// When [`Life::wait`] is to be called, if nothing happens before.
    pub fn due(&self) -> Option<Instant> {
        if self.over {
            return None;
        }
        let end = match self.end {
            End::By(at) => Some(at),
            End::No => None,
        };
        let again = self.slots.iter().map(|s| s.again);
        let all = [
            self.answer,
            self.leaves.as_ref().map(|l| l.by),
            self.saves_again,
            self.next,
            end,
            self.unseen(),
            Some(self.beat + BEAT),
        ];
        all.into_iter().chain(again).flatten().min()
    }

    /// Until when the window has to be seen, as there is no icon.
    fn unseen(&self) -> Option<Instant> {
        let window = self.window.as_ref().filter(|w| !w.is_seen)?;
        window
            .by
            .filter(|_| self.now.problems.contains(&Problem::NoIcon))
    }

    pub fn wait(&mut self, at: Instant) {
        if self.answer.is_some_and(|a| a <= at) {
            self.answered();
        }
        if self.leaves.as_ref().is_some_and(|l| l.by <= at) {
            // It takes too long. What is known not to be saved by now may be lost.
            self.finished(self.unsaved(), at);
        }
        if self.saves_again.is_some_and(|a| a <= at) {
            self.saves_again = Some(at + SAVES_AGAIN);
            self.hands.books(Ask::Finish);
        }
        if at >= self.beat + BEAT {
            self.beat = at;
            self.save(File::Run);
        }
        for file in File::ALL {
            if self.slots[file as usize].again.is_some_and(|a| a <= at) {
                self.save(file);
            }
        }
        if matches!(self.end, End::By(end) if end <= at) {
            // No window outlives the program.
            if self.window.is_some() {
                self.hands.kills();
            }
            self.over = true;
        }
        self.settle(at);
    }

    pub fn take(&mut self, event: Event, at: Instant) {
        match event {
            Event::Open => {
                self.is_new = false;
                self.is_open = true;
                self.show();
            }
            Event::Again | Event::Icon(Press::Open) => self.show(),
            // What is recorded is said before it is, and the answer to that is given there (AS-REQ-103).
            Event::Icon(Press::Switch(_)) if self.now.welcome => self.show(),
            // The menu may have been open while it changed: what it said is what is done.
            Event::Icon(Press::Switch(to)) => self.switch_to(to),
            Event::Icon(Press::End) => self.end_all(at),
            Event::Stays(on) => {
                self.now.stays = Some(on);
                self.answered();
            }
            Event::Window(number, what) => {
                if self.window.as_ref().is_some_and(|w| w.number == number) {
                    self.hear(what, at);
                }
            }
            Event::Gone(number) => {
                if self.window.as_ref().is_some_and(|w| w.number == number) {
                    self.gone();
                }
            }
            Event::Written(file, number, done) => self.written(file, number, done, at),
            // One that comes late says nothing of how it is now.
            Event::Deaf(_) if !self.records => {}
            Event::Deaf(of) => {
                for (is, problem) in [
                    (of.keyboard, Problem::NoKeyboard),
                    (of.mouse, Problem::NoMouse),
                ] {
                    match is {
                        true => self.has(problem),
                        false => self.over_with(problem),
                    }
                }
            }
            Event::Today(today) => self.now.today = today,
            Event::Stats(stats, since) => self.stats(*stats, since),
            Event::Finished(lost) => self.finished(lost, at),
            Event::Language => {
                self.hands.says(ToWindow::Language(lang::tag().into()));
                // The icon says it once more.
                (self.says, self.next) = (None, Some(at));
            }
            Event::Taskbar => {
                (self.says, self.next) = (None, Some(at));
            }
            Event::Quit => self.quit(EndedBy::Host, QUITS, at),
        }
        self.settle(at);
    }

    /// The person signs out or turns the computer off, or that was called off. The process may be gone at any time from now.
    pub fn session(&mut self, ends: bool) {
        // One that is ending already has said by whom.
        if self.end == End::No {
            self.run.ended = ends.then_some(EndedBy::Session);
            if !ends {
                self.run.lost = self.now.lost;
            }
            self.save(File::Run);
        }
    }

    /// The program is about to be gone, and that was not saved: the next start says so (AS-EDGE-203). None when nobody has
    /// said what. `late` is of what was counted and did not come to where it is saved.
    pub fn lost(&mut self, lost: Option<Option<Span>>, late: Option<Span>) {
        let lost = lost.unwrap_or_else(|| self.maybe_lost());
        let lost = both(lost, late);
        let all = both(self.now.lost, lost.filter(|_| !self.gave_up));
        if self.run.lost != all {
            self.run.lost = all;
            self.save(File::Run);
        }
    }

    /// What may be lost as long as nobody has said more: what came last may not have been heard of here, and while it records
    /// there is always something.
    fn maybe_lost(&self) -> Option<Span> {
        let now = minute(self.hands.clock());
        self.unsaved().or(self.records.then_some((now, now)))
    }

    /// What is not saved, as far as is known here.
    fn unsaved(&self) -> Option<Span> {
        let (since, now) = (minute(self.since.any?), minute(self.hands.clock()));
        Some((since.min(now), since.max(now)))
    }

    fn hear(&mut self, what: ToResident, at: Instant) {
        match what {
            ToResident::Seen => {
                if let Some(window) = &mut self.window {
                    window.is_seen = true;
                }
            }
            ToResident::Shown(number) => {
                if let Some(window) = &mut self.window {
                    window.shows = window.shows.filter(|n| *n != number);
                }
            }
            ToResident::Start { with_host } => {
                if self.now.settings.with_host != with_host {
                    self.now.settings.with_host = with_host;
                    self.save(File::Settings);
                }
                self.switch_to(State::Recording);
            }
            ToResident::NotNow | ToResident::Closes => {
                if what == ToResident::Closes {
                    self.broke = false;
                    // Who goes without an answer does not want to lose anything.
                    self.returns();
                    // Nobody sees it any more, though its process may take long to go.
                    if let Some(window) = &mut self.window {
                        (window.is_seen, window.by) = (false, None);
                    }
                }
                // To somebody who was asked before it is no answer.
                if std::mem::take(&mut self.now.welcome) {
                    // They may have agreed once, and that the file still says so must not count when this cannot be kept in it.
                    self.run.paused = true;
                    self.save(File::State);
                    self.save(File::Run);
                }
            }
            ToResident::Pause => self.switch_to(State::Paused),
            ToResident::Continue if self.now.welcome => self.show(),
            ToResident::Continue => self.switch_to(State::Recording),
            ToResident::Appearance(of) => {
                self.now.settings.appearance = of;
                self.save(File::Settings);
            }
            ToResident::WithHost(on) => {
                self.now.settings.with_host = on;
                self.save(File::Settings);
            }
            ToResident::Stay => self.ask_to_stay(at),
            ToResident::Read => {
                (self.now.broken, self.run.broken) = (None, None);
                self.save(File::Run);
            }
            ToResident::ReadLost => {
                (self.now.lost, self.run.lost) = (None, None);
                self.save(File::Run);
            }
            ToResident::Choose(copy) => self.hands.books(Ask::Choose(copy)),
            ToResident::ReadKept => self.hands.books(Ask::ReadKept),
            ToResident::ClockIsRight => self.hands.books(Ask::ClockIsRight),
            ToResident::Return => self.returns(),
            ToResident::Abandon if self.now.leaves.is_some() => {
                self.gave_up = true;
                self.quit(EndedBy::Person, CLOSES, at);
            }
            ToResident::Abandon => {}
            ToResident::End => self.end_all(at),
        }
    }

    /// The person wants it recorded from now on, or not any more. It counts from here on, whether it can be kept or not
    /// (AS-REQ-111, AS-REQ-113, AS-EDGE-111).
    fn switch_to(&mut self, to: State) {
        if self.end != End::No {
            return;
        }
        // Once the person has decided, it does not matter what could not be read.
        self.over_with(Problem::StateUnread);
        self.now.welcome = false;
        self.consent.state = to;
        self.now.state = self.state();
        // It is not asked again when the person has turned that off since.
        if to == State::Recording && !std::mem::replace(&mut self.consent.asked_to_stay, true) {
            self.wants_to_stay();
        }
        self.save(File::State);
        self.save(File::Run);
    }

    /// What becomes of what the person wants.
    fn state(&self) -> State {
        match self.consent.state {
            State::Recording if self.now.problems.iter().any(|p| p.stops_recording()) => {
                State::Unable
            }
            of => of,
        }
    }

    /// Who saves what is recorded is told when that begins and ends.
    fn records(&mut self) {
        let now = self.state();
        if self.now.state != now {
            self.now.state = now;
            self.save(File::Run);
        }
        let records = now == State::Recording;
        if std::mem::replace(&mut self.records, records) != records {
            self.has_recorded |= records;
            if !records {
                // Nobody asks Windows for it any more. That the person was told of it still counts.
                let refused = [Problem::NoKeyboard, Problem::NoMouse];
                self.now.problems.retain(|p| !refused.contains(p));
            }
            self.hands.books(Ask::Records(records));
        }
    }

    fn stats(&mut self, mut stats: Stats, since: Since) {
        self.since = since;
        let problems = std::mem::take(&mut stats.problems);
        for problem in Problem::ALL.into_iter().filter(|p| p.is_of_stats()) {
            if problems.contains(&problem) {
                self.has(problem);
            } else if problem == Problem::StatsNotSaved && !stats.saved {
                // Whether it can be saved by now nobody knows.
                self.now.problems.retain(|p| *p != problem);
            } else {
                self.over_with(problem);
            }
        }
        if stats.had && !std::mem::replace(&mut self.consent.had_stats, true) && !self.now.welcome {
            self.keeps_consent();
        }
        // It may be that all of it can be saved after all.
        if self.now.leaves.is_some() && stats.unsaved.is_none() {
            self.hands.books(Ask::Finish);
        }
        self.now.stats = stats;
    }

    fn wants_to_stay(&mut self) {
        if self.now.stays == Some(false) {
            self.now.asks = true;
        }
    }

    fn ask_to_stay(&mut self, at: Instant) {
        self.wants_to_stay();
        self.sends_ask(at);
    }

    fn sends_ask(&mut self, at: Instant) {
        if self.now.asks && self.answer.is_none() {
            self.answer = Some(at + ANSWER);
            self.hands.stay(true);
        }
    }

    /// FinalTools said what became of it, or takes too long.
    fn answered(&mut self) {
        (self.answer, self.now.asks) = (None, false);
    }

    fn has(&mut self, problem: Problem) {
        if !self.now.problems.contains(&problem) {
            self.now.problems.push(problem);
            self.now.problems.sort();
        }
    }

    /// It is known not to be there: when it comes again it is a new one, and told of.
    fn over_with(&mut self, problem: Problem) {
        self.now.problems.retain(|p| *p != problem);
        self.run.told.retain(|(p, _)| *p != problem);
    }

    /// Has the file written with how things are now.
    fn save(&mut self, file: File) {
        let content = match file {
            File::State => {
                let mut consent = self.consent;
                if self.now.welcome {
                    consent.state = State::NotStarted;
                }
                let number = self.slots[file as usize].number + 1;
                self.sent_consents.push((number, consent));
                bytes(&consent)
            }
            File::Settings => bytes(&self.now.settings),
            File::Run => {
                // What came after that is gone when it is broken off.
                let now = minute(self.hands.clock());
                self.run.alive = self
                    .since
                    .totals
                    .map_or(now, |since| minute(since).min(now));
                self.run.recorded =
                    self.now.state == State::Recording || self.since.totals.is_some();
                // As long as the state could not be read, or the person has not started it since the first page came, nobody
                // has decided, and what they had said before still counts.
                if !self.now.problems.contains(&Problem::StateUnread) {
                    self.run.paused = match self.consent.state {
                        State::NotStarted => self.run.paused,
                        of => of == State::Paused,
                    };
                }
                self.kept_told.clone_from(&self.run.told);
                bytes(&self.run)
            }
        };
        let slot = &mut self.slots[file as usize];
        slot.number += 1;
        slot.again = None;
        self.hands.writes(Job {
            file,
            number: slot.number,
            bytes: content,
            sets_aside: slot.sets_aside,
            installs: file == File::State && !self.now.welcome,
        });
    }

    fn written(&mut self, file: File, number: u64, done: Result<(), Failure>, at: Instant) {
        if file == File::State {
            let sent = self.sent_consents.iter().find(|(n, _)| *n == number);
            if let Some((_, consent)) = sent.filter(|_| done.is_ok()) {
                self.kept_consent = Some(*consent);
            }
            // Those before it that nobody heard of were left out for it.
            self.sent_consents.retain(|(n, _)| *n > number);
        }
        let slot = &mut self.slots[file as usize];
        // Another is on its way, and says how it is.
        if slot.number != number {
            return;
        }
        match done {
            Ok(()) => {
                slot.sets_aside = false;
                self.over_with(file.problem());
                // When it comes again it is a new one.
                if file == File::Run && self.consent.told_not_saved.take().is_some() {
                    self.keeps_consent();
                }
                if file == File::Settings {
                    self.over_with(Problem::SettingsUnread);
                }
            }
            Err(_) => {
                slot.again = Some(at + RETRY);
                // Of the person's own nothing is missing when it is only that they were told.
                let is_kept = self.kept_consent.is_some_and(|k| {
                    Consent {
                        told_not_saved: k.told_not_saved,
                        had_stats: k.had_stats,
                        ..self.consent
                    } == k
                });
                if file != File::State || !is_kept {
                    self.has(file.problem());
                }
            }
        }
    }

    fn show(&mut self) {
        // Nor when it is about to end.
        if self.end != End::No || self.leaves.as_ref().is_some_and(|l| !l.closed) {
            return;
        }
        let Some(window) = &mut self.window else {
            return self.start(false);
        };
        self.shows += 1;
        window.shows = Some(self.shows);
        self.hands.says(ToWindow::Show(self.shows));
    }

    fn start(&mut self, behind: bool) {
        let number = self.windows + 1;
        self.told = self.now.clone();
        let hello = Hello {
            behind,
            now: self.now.clone(),
        };
        // Who wants to see it again does not want to end it.
        self.leaves = None;
        if self.hands.starts(number, hello) {
            (self.windows, self.broke) = (number, true);
            self.window = Some(Open {
                number,
                shows: None,
                is_seen: false,
                by: None,
            });
            if !std::mem::replace(&mut self.is_open, true) {
                self.hands.opened();
            }
        } else if self.now.problems.contains(&Problem::NoIcon) {
            // Neither the one nor the other: nothing would say that it records.
            self.over = true;
        } else if self.now.leaves.take().is_some() {
            self.saves_again = None;
            // Nobody can be asked. The next start says what was lost.
            self.ends(EndedBy::Person);
            self.over = true;
        }
    }

    fn gone(&mut self) {
        let shows = self.window.take().and_then(|w| w.shows);
        self.returns();
        // It was asked for as the window was closing already.
        if shows.is_some() && self.end == End::No {
            self.start(false);
        }
    }

    /// The person ends all of it, and is asked nothing (AS-REQ-107), but when something would be lost by that (AS-REQ-213).
    fn end_all(&mut self, at: Instant) {
        if self.now.leaves.is_some() {
            return self.show();
        }
        self.leaves(false, at);
    }

    /// Has all saved before it ends.
    fn leaves(&mut self, closed: bool, at: Instant) {
        if self.end != End::No || !self.has_recorded {
            return self.quit(EndedBy::Person, CLOSES, at);
        }
        match &mut self.leaves {
            // Who has closed the window may end it in the menu as well.
            Some(of) => of.closed &= closed,
            None => {
                let by = at + SAVES;
                self.leaves = Some(Leaves { by, closed });
                self.hands.books(Ask::Finish);
            }
        }
    }

    /// The person goes on.
    fn returns(&mut self) {
        self.saves_again = None;
        if self.now.leaves.take().is_some() {
            self.hands.books(Ask::GoesOn);
        }
    }

    fn finished(&mut self, lost: Option<Span>, at: Instant) {
        let waited = self.leaves.take().is_some();
        if self.end != End::No || !waited && self.now.leaves.is_none() {
            return;
        }
        self.now.leaves = lost;
        match lost {
            None => self.quit(EndedBy::Person, CLOSES, at),
            Some(_) if waited => {
                self.saves_again = Some(at + SAVES_AGAIN);
                self.show();
            }
            Some(_) => {}
        }
    }

    /// Said once more it gives no more time.
    fn quit(&mut self, by: EndedBy, limit: Duration, at: Instant) {
        let by_then = at + limit;
        self.end = match self.end {
            End::No => {
                (self.leaves, self.now.leaves, self.saves_again) = (None, None, None);
                if by == EndedBy::Host && self.has_recorded {
                    // While the window closes.
                    self.hands.books(Ask::Finish);
                    // The disk may take too long for that and for saying so later. When it is saved this is taken back.
                    self.run.lost = both(self.now.lost, self.maybe_lost());
                }
                self.ends(by);
                self.hands.says(ToWindow::Quit);
                End::By(by_then)
            }
            End::By(before) => End::By(before.min(by_then)),
        };
    }

    /// That it ended as it should is written down.
    fn ends(&mut self, by: EndedBy) {
        self.run.ended = Some(by);
        self.save(File::Run);
    }

    /// What follows from how things are now.
    fn settle(&mut self, at: Instant) {
        if self.end == End::No {
            self.records();
        }
        self.sends_ask(at);
        self.over |= self.end != End::No && self.window.is_none();
        if !self.over && self.unseen().is_some_and(|by| by <= at) {
            // Nothing says that it records, and nobody knows whether anything will (AS-SAFE-17). The next start tells of it.
            self.hands.kills();
            self.over = true;
        }
        if !self.over {
            self.try_icon(at);
            self.tell();
        }
        if self.window.is_none() && !self.over {
            self.without_window(at);
        }
        if self.over {
            self.hands.icon(None);
            return;
        }
        let shows = self.window.is_some();
        if std::mem::replace(&mut self.shows_today, shows) != shows {
            self.hands.shows(shows);
        }
        if let Some(window) = &mut self.window {
            window.by.get_or_insert(at + SHOWS);
        }
        if self.window.is_some() && self.told != self.now {
            self.told = self.now.clone();
            self.hands.says(ToWindow::Now(self.now.clone()));
        }
    }

    fn without_window(&mut self, at: Instant) {
        if !self.now.outlives_window() {
            // Not before FinalTools has said what became of the last question, or that there is to be a window.
            if self.answer.is_none() && !self.is_new {
                self.over_without_window(at);
            }
            return;
        }
        if self.now.problems.contains(&Problem::NoIcon) {
            return match self.broke {
                true => self.over_without_window(at),
                false => self.start(true),
            };
        }
        if std::mem::take(&mut self.is_open) {
            self.hands.closed();
        }
        // With no icon yet there is no place to say it at.
        if !self.consent.told_staying && self.says.is_some() && self.windows > 0 {
            // Kept only once it is so: what became of the file brings this here again.
            if self.hands.tells(Notice::GoesOn) {
                self.consent.told_staying = true;
                self.keeps_consent();
            }
        }
    }

    /// What could not be read stays as it is until the person has decided, and then this is kept with that.
    fn keeps_consent(&mut self) {
        // One that could not be written is tried again in a moment anyway.
        let waits = self.slots[File::State as usize].again.is_some();
        if !waits && !self.now.problems.contains(&Problem::StateUnread) {
            self.save(File::State);
        }
    }

    /// When the window broke down the next start says so, as the person did not end it (AS-REQ-129).
    fn over_without_window(&mut self, at: Instant) {
        if self.broke {
            self.over = true;
            return;
        }
        self.leaves(true, at);
        self.over |= self.end != End::No;
    }

    fn try_icon(&mut self, at: Instant) {
        let face = Face {
            state: self.now.state,
            attention: self.now.needs_attention(),
        };
        if self.says == Some(face) || self.says.is_none() && self.next.is_some_and(|n| n > at) {
            return;
        }
        if self.hands.icon(Some(face)) {
            (self.says, self.next, self.refused) = (Some(face), None, None);
            return self.over_with(Problem::NoIcon);
        }
        let since = *self.refused.get_or_insert(at);
        (self.says, self.next) = (None, Some(at + AGAIN));
        if at >= since + REFUSED {
            self.has(Problem::NoIcon);
        }
    }

    /// Has the person told of each problem once, as long as it goes on (AS-REQ-114).
    fn tell(&mut self) {
        let clock = minute(self.hands.clock());
        let problems = &self.now.problems;
        if self.says.is_some() {
            let needs = problems.iter().copied().filter(|p| p.needs_attention());
            for problem in needs.collect::<Vec<_>>() {
                let of = self.run.told.iter().position(|(p, _)| *p == problem);
                // A clock that was set back says nothing of how long ago it was.
                let is_known =
                    of.is_some_and(|n| (0..TELLS).contains(&(clock - self.run.told[n].1)));
                if !is_known && self.hands.tells(Notice::Problem(problem)) {
                    self.run.told.retain(|(p, _)| *p != problem);
                    self.run.told.push((problem, clock));
                    // The file that has the others is the one that cannot be written. So this one is in that of the state at
                    // once, where the next start finds it.
                    if problem == Problem::NotSaved {
                        self.consent.told_not_saved = Some(clock);
                        self.keeps_consent();
                    }
                }
            }
        }
        if self.run.told != self.kept_told {
            // One that could not be written is tried again in a moment anyway.
            if self.slots[File::Run as usize].again.is_none() {
                self.save(File::Run);
            }
        }
    }
}

#[cfg(test)]
mod tests;
