//! What becomes of a preview: a machine without a clock, a thread or a file of its own. It is told what happened and when,
//! and says what to do about it. Only the last file chosen counts; what is still heard of one before is not listened to.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::kind::Format;
use crate::location::{extension, visible};
use crate::problems::Problem;
use crate::reason::{Limit, Reason};
use crate::view::{Card, Content, Partial, State, View, Why};
use crate::worker::{path_from_bytes, End, Mark, Said};

/// How long nothing at all may come from the disk or the network.
const SILENCE: Duration = Duration::from_secs(8);
/// How long the decoder may be at work before something shows, and again before more does. What it waits for the disk does
/// not count.
const WORK: Duration = Duration::from_secs(10);
/// Another computer's file nothing was heard of for this long is out of reach. It is looked at more often than that.
const UNHEARD: Duration = Duration::from_secs(9);

/// What the person chose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selected {
    File(PathBuf),
    /// Something that is no file of a disk, with what File Explorer knows of it. Nothing of it is read.
    Item {
        name: String,
        size: Option<u64>,
        modified: Option<u64>,
    },
    /// A file of a kind the person does not want to see, by its name. Nothing of it is read.
    Skipped(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Effect {
    Show(View),
    /// End the worker there is, if any.
    Stop,
    Start {
        run: u64,
        path: OsString,
        /// Bring this one here first.
        fetch: Option<Mark>,
    },
    Watch {
        run: u64,
        path: OsString,
        mark: Mark,
    },
    Unwatch,
    Log(Problem),
}

/// What a look at the file found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    Same,
    Changed,
    Gone,
}

pub(crate) struct Session {
    /// The most memory the worker and what it made may take together.
    budget: u64,
    chosen: Option<Selected>,
    /// The number of that choice.
    choice: u64,
    run: u64,
    phase: Phase,
    view: View,
    found: Option<(OsString, Mark)>,
    /// By its content.
    format: Option<Format>,
    /// Bytes in the parts that came.
    held: u64,
    shown: u64,
    total: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Idle,
    /// The decoder is at work since then, after having worked so long before.
    Working(Instant, Duration),
    /// It waits for data since then, having worked so long before.
    Waiting(Instant, Duration),
    Fetching,
    /// The content is there; its file was heard of then.
    Watching(Instant),
}

impl Session {
    pub fn new(budget: u64) -> Session {
        Session {
            budget,
            chosen: None,
            choice: 0,
            run: 0,
            phase: Phase::Idle,
            view: loading(String::new()),
            found: None,
            format: None,
            held: 0,
            shown: 0,
            total: None,
        }
    }

    pub fn select(&mut self, choice: u64, chosen: Selected, now: Instant) -> Vec<Effect> {
        (self.choice, self.chosen) = (choice, Some(chosen));
        self.begin(None, now)
    }

    /// Looks at the same file again, as it is now. With `fetch` its content is brought here first. The person said so of
    /// what they saw, which was `choice`: if there is another one by now, it was not meant. Nor is another file that took its
    /// name, so what was found goes along; as long as nothing was, there is only to look.
    pub fn again(&mut self, choice: u64, fetch: bool, now: Instant) -> Vec<Effect> {
        if choice != self.choice {
            return Vec::new();
        }
        let seen = self.found.as_ref().map(|(_, mark)| *mark);
        self.begin(seen.filter(|_| fetch), now)
    }

    fn begin(&mut self, fetch: Option<Mark>, now: Instant) -> Vec<Effect> {
        let Some(chosen) = self.chosen.clone() else {
            return Vec::new();
        };
        let run = self.run + 1;
        *self = Session {
            run,
            chosen: self.chosen.take(),
            choice: self.choice,
            ..Session::new(self.budget)
        };
        let mut effects = vec![];
        match chosen {
            Selected::Item {
                name,
                size,
                modified,
            } => self.unread(&name, Why::NoFile, size, modified),
            Selected::Skipped(name) => self.unread(&name, Why::Skipped, None, None),
            Selected::File(path) => {
                let name = path.file_name().unwrap_or(path.as_os_str());
                self.view = loading(visible(&name.to_string_lossy()));
                self.phase = Phase::Working(now, Duration::ZERO);
                let path = path.into_os_string();
                effects.push(Effect::Start { run, path, fetch });
            }
        }
        self.view.choice = self.choice;
        // What is seen changes first, whatever the rest takes.
        effects.splice(0..0, [self.show(), Effect::Stop, Effect::Unwatch]);
        effects
    }

    /// Says so of something nobody looks at.
    fn unread(&mut self, name: &str, why: Why, size: Option<u64>, modified: Option<u64>) {
        self.view = loading(visible(name));
        self.view.state = State::Card(Card {
            why,
            size,
            modified,
        });
    }

    pub fn close(&mut self) -> Vec<Effect> {
        *self = Session {
            run: self.run + 1,
            ..Session::new(self.budget)
        };
        vec![Effect::Stop, Effect::Unwatch]
    }

    fn show(&self) -> Effect {
        Effect::Show(self.view.clone())
    }

    fn reads(&self, run: u64) -> bool {
        run == self.run
            && matches!(
                self.phase,
                Phase::Working(..) | Phase::Waiting(..) | Phase::Fetching
            )
    }

    pub fn said(&mut self, run: u64, said: Said, payload: &[u8], now: Instant) -> Vec<Effect> {
        if !self.reads(run) {
            return Vec::new();
        }
        match said {
            Said::Waiting => {
                self.phase = match self.phase {
                    Phase::Working(since, before) => Phase::Waiting(now, before + (now - since)),
                    // To wait on is not to have got anything.
                    Phase::Waiting(..) => self.phase,
                    _ => {
                        self.view.state = State::Loading;
                        self.phase = Phase::Waiting(now, Duration::ZERO);
                        return vec![self.show()];
                    }
                };
            }
            Said::Working => {
                if let Phase::Waiting(_, before) = self.phase {
                    self.phase = Phase::Working(now, before);
                }
            }
            Said::Fetching => {
                self.phase = Phase::Fetching;
                self.view.state = State::Fetching;
                return vec![self.show()];
            }
            Said::Found(mark) => self.found = Some((path_from_bytes(payload), mark)),
            Said::Format(format) => {
                let named = self.extension();
                let other =
                    |f: &Format| named.is_some_and(|e| !f.extensions().contains(&e.as_str()));
                self.view.actual = format.filter(other);
                self.format = format;
            }
            Said::Part { shown, total } => {
                let held = self.held + payload.len() as u64;
                if held > self.budget {
                    return self.too_much(now);
                }
                self.held = held;
                (self.shown, self.total) = (shown, total);
                let content = self.content();
                content.parts.push(Arc::from(payload));
                self.phase = Phase::Working(now, Duration::ZERO);
                return vec![self.show()];
            }
            Said::End(end) => return self.ended(end, now),
        }
        Vec::new()
    }

    fn content(&mut self) -> &mut Content {
        if !matches!(self.view.state, State::Content(_)) {
            self.view.state = State::Content(Content {
                coming: true,
                ..Content::default()
            });
        }
        match &mut self.view.state {
            State::Content(content) => content,
            _ => unreachable!("set above"),
        }
    }

    /// The extension of the file itself, or of the name chosen while no more is known.
    fn extension(&self) -> Option<String> {
        match (&self.found, &self.chosen) {
            (Some((path, _)), _) => extension(PathBuf::from(path).file_name()?),
            (None, Some(Selected::File(path))) => extension(path.file_name()?),
            _ => None,
        }
    }

    fn ended(&mut self, end: End, now: Instant) -> Vec<Effect> {
        let why = match end {
            End::Whole { changed } => return self.content_ended(None, changed, now),
            End::Part { why, changed } => {
                let (shown, total) = (self.shown, self.total);
                return self.content_ended(Some(Partial { shown, total, why }), changed, now);
            }
            End::Failed(reason) => return self.failed(reason, now),
            End::Online => Why::Online,
            End::Elsewhere(target) => Why::Elsewhere(target),
            End::Shortcut => Why::Shortcut,
            End::Folder => Why::Folder,
            End::Empty => Why::Empty,
            End::Unsupported => Why::Unsupported(self.format),
            End::NoSupport => match self.format {
                Some(format) => Why::NoSupport(format),
                None => Why::Unsupported(None),
            },
        };
        self.card(why)
    }

    fn card(&mut self, why: Why) -> Vec<Effect> {
        let mark = self.found.as_ref().map(|(_, mark)| mark);
        self.view.state = State::Card(Card {
            size: mark.map(|m| m.size).filter(|_| why != Why::Empty),
            modified: mark.map(|m| m.modified),
            why,
        });
        self.phase = Phase::Idle;
        vec![self.show(), Effect::Stop]
    }

    fn content_ended(
        &mut self,
        partial: Option<Partial>,
        changed: bool,
        now: Instant,
    ) -> Vec<Effect> {
        let why = partial.and_then(|p| p.why);
        let content = self.content();
        (content.partial, content.coming) = (partial, false);
        self.view.changed |= changed;
        self.phase = Phase::Watching(now);
        let mut effects = vec![self.show(), Effect::Stop];
        effects.extend(why.map(|why| self.log(why)));
        if let Some((path, mark)) = self.found.clone() {
            let run = self.run;
            effects.push(Effect::Watch { run, path, mark });
        }
        effects
    }

    /// Nothing more comes, for this reason: what is there already stays.
    fn failed(&mut self, reason: Reason, now: Instant) -> Vec<Effect> {
        if let State::Content(_) = self.view.state {
            let (shown, total, why) = (self.shown, self.total, Some(reason));
            return self.content_ended(Some(Partial { shown, total, why }), false, now);
        }
        let mut effects = self.card(Why::Failed(reason));
        effects.push(self.log(reason));
        effects
    }

    fn log(&self, reason: Reason) -> Effect {
        Effect::Log(Problem {
            extension: self.extension(),
            size: self.found.as_ref().map(|(_, mark)| mark.size),
            reason,
        })
    }

    /// The worker ended without a word: its file broke it.
    pub fn broke(&mut self, run: u64, now: Instant) -> Vec<Effect> {
        if !self.reads(run) {
            return Vec::new();
        }
        self.failed(self.broken(), now)
    }

    fn broken(&self) -> Reason {
        match self.phase {
            Phase::Fetching => Reason::DownloadFailed,
            _ => Reason::Unreadable,
        }
    }

    /// How much memory the worker has in use.
    pub fn uses(&mut self, run: u64, memory: u64, now: Instant) -> Vec<Effect> {
        if !self.reads(run) || memory + self.held <= self.budget {
            return Vec::new();
        }
        self.too_much(now)
    }

    fn too_much(&mut self, now: Instant) -> Vec<Effect> {
        let limit = Limit::Memory(self.budget);
        let size = self.found.as_ref().map_or(0, |(_, mark)| mark.size);
        self.failed(Reason::TooLarge { size, limit }, now)
    }

    pub fn looked(&mut self, run: u64, look: Look, now: Instant) -> Vec<Effect> {
        let Phase::Watching(at) = &mut self.phase else {
            return Vec::new();
        };
        if run != self.run {
            return Vec::new();
        }
        *at = now;
        let was = (self.view.gone, self.view.changed);
        self.view.gone = look == Look::Gone;
        self.view.changed |= look == Look::Changed;
        if was == (self.view.gone, self.view.changed) {
            return Vec::new();
        }
        vec![self.show()]
    }

    /// When [`Session::tick`] has something to say though nothing happens.
    pub fn due(&self) -> Option<Instant> {
        match self.phase {
            Phase::Working(since, before) => Some(since + WORK.saturating_sub(before)),
            Phase::Waiting(since, _) => Some(since + SILENCE),
            Phase::Watching(at) if self.is_network() && !self.view.gone => Some(at + UNHEARD),
            _ => None,
        }
    }

    fn is_network(&self) -> bool {
        self.found.as_ref().is_some_and(|(_, mark)| mark.network)
    }

    pub fn tick(&mut self, now: Instant) -> Vec<Effect> {
        if self.due().is_none_or(|due| now < due) {
            return Vec::new();
        }
        match self.phase {
            Phase::Working(..) => self.failed(Reason::Unreadable, now),
            Phase::Waiting(..) => self.failed(Reason::TimedOut, now),
            _ => {
                self.view.gone = true;
                vec![self.show()]
            }
        }
    }
}

fn loading(name: String) -> View {
    View {
        choice: 0,
        name,
        state: State::Loading,
        actual: None,
        changed: false,
        gone: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::Action;
    use crate::worker::path_to_bytes;
    use std::ffi::OsStr;

    const PATH: &str = r"\\?\C:\a\b.jpg";

    /// A session and the time.
    struct Test {
        session: Session,
        now: Instant,
    }

    impl Test {
        fn new() -> Test {
            let session = Session::new(1_000);
            let now = Instant::now();
            Test { session, now }
        }

        fn select(path: &str) -> Test {
            let mut test = Test::new();
            test.choose(path);
            test
        }

        fn choose(&mut self, path: &str) -> Vec<Effect> {
            let choice = self.session.choice + 1;
            let file = Selected::File(path.into());
            self.session.select(choice, file, self.now)
        }

        fn found(network: bool) -> Test {
            let mut test = Test::select(PATH);
            let mark = Mark {
                size: 7,
                network,
                ..Mark::default()
            };
            let path = path_to_bytes(OsStr::new(PATH));
            let run = test.session.run;
            test.session.said(run, Said::Found(mark), &path, test.now);
            test
        }

        fn say(&mut self, said: Said) -> Vec<Effect> {
            self.session.said(self.session.run, said, b"part", self.now)
        }

        fn part(&mut self) -> Vec<Effect> {
            let total = Some(9);
            self.say(Said::Part { shown: 4, total })
        }

        fn pass(&mut self, seconds: f32) -> Vec<Effect> {
            self.now += Duration::from_secs_f32(seconds);
            self.session.tick(self.now)
        }

        fn why(&self) -> Option<Why> {
            match &self.session.view.state {
                State::Card(card) => Some(card.why.clone()),
                _ => None,
            }
        }

        fn partial(&self) -> Option<Partial> {
            match &self.session.view.state {
                State::Content(content) => content.partial,
                _ => None,
            }
        }
    }

    fn failed(reason: Reason) -> Option<Why> {
        Some(Why::Failed(reason))
    }

    #[test]
    fn a_file_is_loading_before_anything_is_started() {
        let mut test = Test::new();
        let effects = test.choose(PATH);
        let kinds: Vec<_> = effects.iter().map(std::mem::discriminant).collect();
        assert!(matches!(&effects[0], Effect::Show(v) if v.state == State::Loading));
        assert_eq!(kinds.len(), 4);
        assert!(matches!(&effects[3], Effect::Start { run: 1, .. }));
    }

    #[test]
    fn what_is_said_of_one_file_is_not_done_to_the_next() {
        let mut test = Test::select(PATH);
        let old = test.session.view.choice;
        test.choose(r"\\?\C:\a\other.jpg");
        assert_eq!(test.session.again(old, true, test.now), []);
        let new = test.session.view.choice;
        let effects = test.session.again(new, true, test.now);
        let fetches = |e: &Effect| matches!(e, Effect::Start { fetch: Some(_), .. });
        assert!(!effects.iter().any(fetches), "nothing was seen of it yet");
        let mark = Mark {
            size: 7,
            ..Mark::default()
        };
        test.say(Said::Found(mark));
        test.say(Said::End(End::Online));
        let effects = test.session.again(new, true, test.now);
        let this = |e: &Effect| matches!(e, Effect::Start { fetch, .. } if *fetch == Some(mark));
        assert!(effects.iter().any(this));
        // It is the same choice still.
        assert_eq!(test.session.view.choice, new);
    }

    #[test]
    fn content_over_the_budget_is_not_kept_however_fast_it_comes() {
        let mut test = Test::found(false);
        for _ in 0..250 {
            test.part();
        }
        assert_eq!(test.partial(), None);
        let effects = test.part();
        assert!(effects.contains(&Effect::Stop));
        let why = test.partial().and_then(|p| p.why);
        assert!(matches!(why, Some(Reason::TooLarge { .. })), "{why:?}");
        test.say(Said::End(End::Whole { changed: false }));
        let State::Content(content) = &test.session.view.state else {
            panic!()
        };
        assert_eq!(content.parts.len(), 250);
        assert!(content.partial.is_some());
    }

    #[test]
    fn eight_seconds_without_data_are_too_long_and_seven_are_not() {
        let mut test = Test::found(true);
        for _ in 0..10 {
            test.say(Said::Waiting);
            assert_eq!(test.pass(7.0), []);
            test.say(Said::Working);
        }
        test.say(Said::Waiting);
        // Said again, with nothing got in between.
        test.pass(5.0);
        test.say(Said::Waiting);
        test.pass(2.9);
        assert_eq!(test.why(), None);
        let effects = test.pass(0.2);
        assert_eq!(test.why(), failed(Reason::TimedOut));
        assert!(effects.contains(&Effect::Stop));
        assert_eq!(
            test.session.view.action().map(|a| a.0),
            Some(Action::Reload)
        );
    }

    #[test]
    fn ten_seconds_of_work_are_too_long_and_waiting_is_none_of_it() {
        let mut test = Test::found(false);
        for _ in 0..3 {
            assert_eq!(test.pass(3.0), []);
            test.say(Said::Waiting);
            assert_eq!(test.pass(7.0), []);
            test.say(Said::Working);
        }
        assert_eq!(test.pass(0.9), []);
        let effects = test.pass(0.2);
        assert_eq!(test.why(), failed(Reason::Unreadable));
        assert!(effects.contains(&Effect::Stop));
        // What is still heard of it changes nothing.
        assert_eq!(test.part(), []);
        assert_eq!(test.pass(60.0), []);
    }

    #[test]
    fn what_is_there_stays_when_the_rest_fails() {
        for reason in [Reason::TimedOut, Reason::Disconnected, Reason::Unreadable] {
            let mut test = Test::found(false);
            test.part();
            match reason {
                Reason::TimedOut => {
                    test.say(Said::Waiting);
                    test.pass(8.0);
                }
                Reason::Unreadable => {
                    test.session.broke(test.session.run, test.now);
                }
                reason => {
                    let why = Some(reason);
                    let changed = false;
                    test.say(Said::End(End::Part { why, changed }));
                }
            }
            let (shown, total, why) = (4, Some(9), Some(reason));
            assert_eq!(test.partial(), Some(Partial { shown, total, why }));
            assert_eq!(
                test.session.view.action().map(|a| a.0),
                Some(Action::Reload)
            );
        }
    }

    #[test]
    fn nothing_is_heard_of_a_file_that_is_not_the_last() {
        let mut test = Test::found(false);
        let old = test.session.run;
        test.choose(r"C:\a\c.png");
        let now = test.now;
        let part = Said::Part {
            shown: 1,
            total: None,
        };
        let end = Said::End(End::Failed(Reason::Damaged));
        assert_eq!(test.session.said(old, part, b"old", now), []);
        assert_eq!(test.session.said(old, end, b"", now), []);
        assert_eq!(test.session.broke(old, now), []);
        assert_eq!(test.session.looked(old, Look::Gone, now), []);
        assert_eq!(test.session.uses(old, u64::MAX / 2, now), []);
        let view = &test.session.view;
        assert_eq!(
            (view.name.as_str(), &view.state),
            ("c.png", &State::Loading)
        );
        assert!(!view.changed && !view.gone);
        test.session.close();
        assert_eq!(test.session.due(), None);
        assert_eq!(test.session.begin(None, now), [], "nothing is chosen");
    }

    #[test]
    fn a_download_takes_as_long_as_it_takes() {
        let mut test = Test::found(false);
        test.say(Said::End(End::Online));
        assert_eq!(test.why(), Some(Why::Online));
        test.session.begin(Some(Mark::default()), test.now);
        test.say(Said::Waiting);
        test.say(Said::Fetching);
        assert_eq!(test.session.view.state, State::Fetching);
        assert_eq!(test.pass(3_600.0), []);
        test.say(Said::Waiting);
        assert_eq!(test.session.view.state, State::Loading);
        assert!(!test.pass(8.0).is_empty(), "the clock runs again");
        // One that breaks meanwhile.
        test.session.begin(Some(Mark::default()), test.now);
        test.say(Said::Fetching);
        test.session.broke(test.session.run, test.now);
        assert_eq!(test.why(), failed(Reason::DownloadFailed));
        assert_eq!(test.session.view.action(), Some((Action::Fetch, "重试")));
    }

    #[test]
    fn memory_counts_with_what_came_of_it() {
        let mut test = Test::found(false);
        let run = test.session.run;
        assert_eq!(test.session.uses(run, 1_000, test.now), []);
        test.session.uses(run, 1_001, test.now);
        let limit = Limit::Memory(1_000);
        assert_eq!(test.why(), failed(Reason::TooLarge { size: 7, limit }));
        let mut test = Test::found(false);
        test.part();
        assert_eq!(test.session.uses(1, 996, test.now), []);
        test.session.uses(1, 997, test.now);
        assert!(test.partial().is_some());
    }

    #[test]
    fn a_shown_file_is_watched() {
        let mut test = Test::found(false);
        test.part();
        let effects = test.say(Said::End(End::Whole { changed: false }));
        assert!(matches!(effects.last(), Some(Effect::Watch { run: 1, .. })));
        let now = test.now;
        assert_eq!(test.session.looked(1, Look::Same, now), []);
        assert_eq!(test.session.looked(1, Look::Gone, now).len(), 1);
        assert!(test.session.view.gone);
        assert_eq!(test.session.looked(1, Look::Gone, now), []);
        // Back, and another one since.
        test.session.looked(1, Look::Changed, now);
        test.session.looked(1, Look::Same, now);
        assert!(test.session.view.changed && !test.session.view.gone);
        assert_eq!(test.pass(3_600.0), [], "a disk here answers in any case");
    }

    #[test]
    fn a_share_that_is_not_heard_of_is_gone_within_ten_seconds() {
        let mut test = Test::found(true);
        test.part();
        test.say(Said::End(End::Whole { changed: false }));
        assert_eq!(test.pass(8.0), []);
        test.session.looked(1, Look::Same, test.now);
        assert_eq!(test.pass(8.0), []);
        assert_eq!(test.pass(1.0).len(), 1);
        assert!(test.session.view.gone);
        assert_eq!(test.session.due(), None);
        assert_eq!(test.session.looked(1, Look::Same, test.now).len(), 1);
    }

    #[test]
    fn the_real_format_is_said_when_the_name_says_another() {
        for (format, actual) in [
            (Some(Format::Jpeg), None),
            (Some(Format::Png), Some(Format::Png)),
            (None, None),
        ] {
            let mut test = Test::found(false);
            test.say(Said::Format(format));
            test.say(Said::End(End::Unsupported));
            assert_eq!(test.session.view.actual, actual);
            assert_eq!(test.why(), Some(Why::Unsupported(format)));
        }
    }

    #[test]
    fn what_is_no_file_is_a_card_and_no_more() {
        let mut test = Test::new();
        let item = Selected::Item {
            name: "photo\u{202E}gpj.exe".into(),
            size: Some(5),
            modified: None,
        };
        let effects = test.session.select(1, item, test.now);
        assert!(!effects.iter().any(|e| matches!(e, Effect::Start { .. })));
        assert_eq!(test.why(), Some(Why::NoFile));
        assert_eq!(test.session.view.name, "photo[U+202E]gpj.exe");
        assert_eq!(test.session.due(), None);
    }

    #[test]
    fn of_a_skipped_file_only_the_name_is_seen_and_what_was_there_is_gone() {
        let mut test = Test::found(false);
        let effects = test
            .session
            .select(2, Selected::Skipped("a.mp4".into()), test.now);
        assert!(!effects.iter().any(|e| matches!(e, Effect::Start { .. })));
        assert!(effects.contains(&Effect::Stop) && effects.contains(&Effect::Unwatch));
        assert_eq!(test.why(), Some(Why::Skipped));
        assert_eq!(test.session.view.name, "a.mp4");
        assert_eq!(test.session.view.action(), None);
    }

    #[test]
    fn only_failures_are_written_down() {
        let mut test = Test::found(false);
        let effects = test.say(Said::End(End::Failed(Reason::InUse)));
        let problem = Problem {
            extension: Some("jpg".into()),
            size: Some(7),
            reason: Reason::InUse,
        };
        assert_eq!(effects.last(), Some(&Effect::Log(problem)));
        let mut test = Test::found(false);
        let effects = test.say(Said::End(End::Unsupported));
        assert!(!effects.iter().any(|e| matches!(e, Effect::Log(_))));
    }
}
