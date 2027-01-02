use super::*;
use crate::status::Appearance;

#[derive(Default)]
struct Fake {
    clock: i64,
    no_icon: bool,
    no_window: bool,
    /// Windows does not take what the person is to be told.
    tells_nothing: bool,
    face: Option<Face>,
    started: Vec<Hello>,
    said: Vec<ToWindow>,
    killed: usize,
    told: Vec<Notice>,
    jobs: Vec<(File, u64, String, bool, bool)>,
    /// What was asked of the one who saves.
    books: Vec<Ask>,
    /// Whether anybody is there to see what was counted today.
    shown: Vec<bool>,
    asked: Vec<bool>,
    opened: usize,
    closed: usize,
}

impl Hands for Fake {
    fn starts(&mut self, _: u64, hello: Hello) -> bool {
        self.started.push(hello);
        !self.no_window
    }
    fn says(&mut self, what: ToWindow) {
        self.said.push(what);
    }
    fn kills(&mut self) {
        self.killed += 1;
    }
    fn icon(&mut self, face: Option<Face>) -> bool {
        self.face = face.filter(|_| !self.no_icon);
        face.is_none() || !self.no_icon
    }
    fn tells(&mut self, notice: Notice) -> bool {
        self.told.push(notice);
        !self.tells_nothing
    }
    fn writes(&mut self, job: Job) {
        let text = String::from_utf8(job.bytes).unwrap();
        self.jobs
            .push((job.file, job.number, text, job.sets_aside, job.installs));
    }
    fn books(&mut self, ask: Ask) {
        self.books.push(ask);
    }
    fn shows(&mut self, is: bool) {
        self.shown.push(is);
    }
    fn clock(&self) -> i64 {
        self.clock
    }
    fn stay(&mut self, on: bool) {
        self.asked.push(on);
    }
    fn opened(&mut self) {
        self.opened += 1;
    }
    fn closed(&mut self) {
        self.closed += 1;
    }
}

fn kept(state: State) -> Kept {
    Kept {
        consent: Read::Value(Consent {
            state,
            told_staying: true,
            asked_to_stay: true,
            told_not_saved: None,
            had_stats: false,
        }),
        settings: Read::None,
        run: Read::Value(Run {
            ended: Some(EndedBy::Person),
            ..Run::default()
        }),
        installed: true,
    }
}

fn new_one() -> Kept {
    Kept {
        consent: Read::None,
        settings: Read::None,
        run: Read::None,
        installed: false,
    }
}

struct Trial {
    life: Life<Fake>,
    at: Instant,
    /// What is kept: what was found at the start, and of each file the last content that could be written.
    disk: Kept,
    /// How many were asked of the one who saves, who answers at once. None when that takes long.
    answered: Option<usize>,
    /// What cannot be saved.
    lost: Option<Span>,
}

impl Trial {
    fn with(hands: Fake, kept: Kept, stays: Option<bool>, is_kept: bool) -> Trial {
        let at = Instant::now();
        let login = Some("now".to_owned());
        let life = Life::new(hands, kept.clone(), stays, login, is_kept, at);
        Trial {
            life,
            at,
            disk: kept,
            answered: Some(0),
            lost: None,
        }
    }

    /// With its window.
    fn open(kept: Kept, stays: Option<bool>) -> Trial {
        let mut trial = Trial::with(Fake::default(), kept, stays, false);
        trial.take(Event::Open);
        trial
    }

    /// Without one, as FinalTools starts it with itself.
    fn kept(kept: Kept) -> Trial {
        Trial::with(Fake::default(), kept, Some(true), true)
    }

    fn take(&mut self, event: Event) {
        self.life.take(event, self.at);
        self.answers();
    }

    /// What was asked of the one who saves is done.
    fn answers(&mut self) {
        while let Some(n) = self.answered {
            let Some(ask) = self.life.hands.books.get(n) else {
                break;
            };
            let asks = *ask == Ask::Finish;
            self.answered = Some(n + 1);
            if asks {
                self.life.take(Event::Finished(self.lost), self.at);
            }
        }
    }

    fn says(&mut self, what: ToResident) {
        let number = self.life.windows;
        self.take(Event::Window(number, what));
    }

    /// The person closes the window.
    fn closes(&mut self) {
        self.says(ToResident::Closes);
        self.take(Event::Gone(self.life.windows));
    }

    fn passes(&mut self, time: Duration) {
        let until = self.at + time;
        while let Some(due) = self.life.due().filter(|d| *d <= until) {
            self.life.hands.clock += (due - self.at).as_millis() as i64;
            self.at = due;
            self.life.wait(due);
            self.answers();
        }
        self.life.hands.clock += (until - self.at).as_millis() as i64;
        self.at = until;
    }

    /// The last of each file is kept, or not.
    fn written(&mut self, done: Result<(), Failure>) {
        for file in File::ALL {
            self.writes(file, done);
        }
    }

    /// The same of one file.
    fn writes(&mut self, file: File, done: Result<(), Failure>) {
        let last = self.life.hands.jobs.iter().rfind(|j| j.0 == file);
        if let Some(number) = last.map(|j| j.1) {
            self.writes_one(file, number, done);
        }
    }

    /// What is heard of a content may be late: another may have been asked for since.
    fn writes_one(&mut self, file: File, number: u64, done: Result<(), Failure>) {
        fn of<T: serde::de::DeserializeOwned>(text: &str) -> Read<T> {
            Read::Value(serde_json::from_str(text).unwrap())
        }
        if done.is_ok() {
            let jobs = &self.life.hands.jobs;
            let job = jobs.iter().find(|j| (j.0, j.1) == (file, number)).unwrap();
            match file {
                File::State => self.disk.consent = of(&job.2),
                File::Settings => self.disk.settings = of(&job.2),
                File::Run => self.disk.run = of(&job.2),
            }
            self.disk.installed |= job.4;
        }
        self.take(Event::Written(file, number, done));
    }

    /// Started once more with what is kept, at the same time.
    fn again(&self) -> Trial {
        let hands = Fake {
            clock: self.life.hands.clock,
            ..Fake::default()
        };
        Trial::with(hands, self.disk.clone(), Some(true), true)
    }

    fn last(&self, file: File) -> serde_json::Value {
        let last = self.life.hands.jobs.iter().rfind(|j| j.0 == file).unwrap();
        serde_json::from_str(&last.2).unwrap()
    }

    /// What is found at the next start, when `state` is all that could be kept of that.
    fn next(&self, state: State) -> Kept {
        Kept {
            run: Read::Value(serde_json::from_value(self.last(File::Run)).unwrap()),
            ..kept(state)
        }
    }

    fn state(&self) -> State {
        self.life.now().state
    }

    fn face(&self) -> (State, bool) {
        let face = self.life.hands.face.expect("there is an icon");
        (face.state, face.attention)
    }
}

#[test]
fn nothing_is_recorded_before_the_person_agrees() {
    let mut trial = Trial::open(new_one(), Some(false));
    assert!(trial.life.hands.started[0].now.welcome);
    assert_eq!(trial.face(), (State::NotStarted, false));
    assert!(trial.life.hands.jobs.iter().all(|j| j.0 == File::Run));
    trial.says(ToResident::NotNow);
    assert!(!trial.life.now().welcome);
    assert_eq!(trial.state(), State::NotStarted);
    let last = trial.life.hands.jobs.iter().rfind(|j| j.0 == File::State);
    assert!(last.unwrap().4, "it is not asked again");
    assert!(trial.life.hands.asked.is_empty(), "C4");
    // Without having agreed it does not stay.
    trial.closes();
    assert!(trial.life.is_over());
    assert_eq!(trial.last(File::Run)["ended"], "Person");
    assert_eq!(trial.life.hands.face, None);
}

#[test]
fn to_close_the_first_page_is_an_answer_and_to_break_down_is_none() {
    let mut trial = Trial::open(new_one(), Some(false));
    trial.closes();
    assert!(!trial.life.now().welcome && trial.life.is_over());
    assert_eq!(trial.last(File::State)["state"], "NotStarted");
    let mut trial = Trial::open(new_one(), Some(false));
    trial.take(Event::Gone(1));
    assert!(trial.life.now().welcome && trial.life.is_over());
    assert_eq!(trial.last(File::Run)["ended"], serde_json::Value::Null);
}

#[test]
fn who_agrees_has_it_recorded_and_it_stays() {
    let mut trial = Trial::open(new_one(), Some(false));
    trial.says(ToResident::Start { with_host: true });
    assert_eq!(trial.face(), (State::Recording, false));
    assert_eq!(trial.last(File::Settings)["with_host"], true);
    assert_eq!(trial.life.hands.asked, [true]);
    assert!(trial.life.now().asks);
    // Closed before FinalTools has answered: it waits for that.
    trial.closes();
    assert!(!trial.life.is_over());
    trial.take(Event::Stays(true));
    assert!(!trial.life.is_over() && !trial.life.now().asks);
    assert_eq!(trial.life.hands.told, [Notice::GoesOn]);
    assert_eq!(trial.life.hands.closed, 1);
    // Only the first time (AS-REQ-106).
    trial.take(Event::Icon(Press::Open));
    trial.closes();
    assert_eq!(trial.life.hands.told.len(), 1);
    assert_eq!(trial.last(File::State)["told_staying"], true);
}

#[test]
fn a_finaltools_that_does_not_answer_is_not_waited_for() {
    let mut trial = Trial::open(new_one(), Some(false));
    trial.says(ToResident::Start { with_host: false });
    trial.closes();
    trial.passes(ANSWER);
    assert!(trial.life.is_over());
}

#[test]
fn what_the_person_turned_off_in_finaltools_is_not_turned_on_by_itself() {
    let mut trial = Trial::open(kept(State::Paused), Some(false));
    trial.says(ToResident::Continue);
    assert!(trial.life.hands.asked.is_empty());
    trial.says(ToResident::Stay);
    assert_eq!(trial.life.hands.asked, [true]);
    trial.take(Event::Stays(true));
    assert!(trial.life.now().outlives_window());
    // Turned off while there is no window.
    trial.closes();
    assert!(!trial.life.is_over());
    trial.take(Event::Stays(false));
    assert!(trial.life.is_over());
}

#[test]
fn what_is_paused_stays_so_until_the_person_goes_on() {
    let mut trial = Trial::open(kept(State::Recording), Some(true));
    trial.says(ToResident::Pause);
    assert_eq!(trial.face(), (State::Paused, false));
    assert_eq!(trial.last(File::State)["state"], "Paused");
    assert_eq!(trial.last(File::Run)["recorded"], false);
    for event in [
        Event::Open,
        Event::Again,
        Event::Language,
        Event::Taskbar,
        Event::Deaf(Deaf::BOTH),
        Event::Deaf(Deaf::default()),
        Event::Stays(true),
    ] {
        trial.take(event);
        assert_eq!(trial.state(), State::Paused);
    }
    trial.passes(Duration::from_secs(3 * 24 * 3600));
    assert_eq!(trial.state(), State::Paused);
    let again = Trial::kept(kept(State::Paused));
    assert_eq!(again.face(), (State::Paused, false));
    trial.says(ToResident::Continue);
    assert_eq!(trial.state(), State::Recording);
}

/// AS-EDGE-110
#[test]
fn a_state_that_cannot_be_read_is_paused_until_the_person_decides() {
    for consent in [Read::Unread, Read::None] {
        let is_there = consent == Read::Unread;
        let mut trial = Trial::kept(Kept {
            consent,
            ..kept(State::Recording)
        });
        assert_eq!(trial.face(), (State::Paused, true));
        let told = [Notice::Problem(Problem::StateUnread)];
        assert_eq!(trial.life.hands.told, told);
        assert!(!trial.life.hands.jobs.iter().any(|j| j.0 == File::State));
        trial.take(Event::Icon(Press::Switch(State::Recording)));
        assert_eq!(trial.face(), (State::Recording, false));
        let job = trial.life.hands.jobs.iter().rfind(|j| j.0 == File::State);
        assert_eq!(job.unwrap().3, is_there, "what was there is put aside");
        trial.written(Ok(()));
        trial.take(Event::Icon(Press::Switch(State::Paused)));
        let job = trial.life.hands.jobs.iter().rfind(|j| j.0 == File::State);
        assert!(!job.unwrap().3, "and only that");
    }
}

/// AS-EDGE-110: a window that is opened and closed again is no decision, and the next start asks as this one did.
#[test]
fn to_look_at_a_state_that_cannot_be_read_decides_nothing() {
    let mut trial = Trial::open(
        Kept {
            consent: Read::Unread,
            ..kept(State::Recording)
        },
        Some(true),
    );
    trial.closes();
    trial.written(Ok(()));
    assert!(trial.life.hands.told.contains(&Notice::GoesOn));
    assert!(!trial.life.hands.jobs.iter().any(|j| j.0 == File::State));
    assert_eq!(trial.life.now().problems, [Problem::StateUnread]);
    trial.take(Event::Icon(Press::Switch(State::Paused)));
    assert_eq!(trial.last(File::State)["told_staying"], true);
}

/// What the person cannot be told is not written down as told, and not written again and again either.
#[test]
fn a_notice_that_windows_does_not_take_is_no_reason_to_write() {
    let mut consent = kept(State::Recording);
    consent.consent = Read::Value(Consent {
        state: State::Recording,
        told_staying: false,
        asked_to_stay: true,
        told_not_saved: None,
        had_stats: false,
    });
    let mut trial = Trial::open(consent, Some(true));
    trial.life.hands.tells_nothing = true;
    trial.closes();
    for _ in 0..5 {
        trial.written(Ok(()));
    }
    assert!(!trial.life.hands.jobs.iter().any(|j| j.0 == File::State));
    trial.life.hands.tells_nothing = false;
    trial.passes(BEAT);
    assert_eq!(trial.last(File::State)["told_staying"], true);
}

/// AS-EDGE-111
#[test]
fn a_pause_that_cannot_be_kept_counts_at_once_and_is_tried_again() {
    let mut trial = Trial::open(kept(State::Recording), Some(true));
    trial.written(Ok(()));
    trial.says(ToResident::Pause);
    trial.written(Err(Failure::Full));
    assert_eq!(trial.face(), (State::Paused, true));
    assert_eq!(
        trial.life.now().problems,
        [Problem::StateNotSaved, Problem::NotSaved]
    );
    let before = trial.life.hands.jobs.len();
    trial.passes(RETRY);
    assert_eq!(trial.life.hands.jobs.len(), before + 2);
    // An answer to what was written before says nothing of it.
    trial.take(Event::Written(File::State, 1, Ok(())));
    assert_eq!(trial.face(), (State::Paused, true));
    trial.written(Ok(()));
    assert_eq!(trial.face(), (State::Paused, false));
    assert!(trial.life.now().problems.is_empty());
}

/// AS-SAFE-08: the disk kept how far it got, and not the pause itself.
#[test]
fn a_pause_that_could_not_be_kept_counts_at_the_next_start_too() {
    let mut trial = Trial::open(kept(State::Recording), Some(true));
    trial.says(ToResident::Pause);
    let mut next = Trial::kept(trial.next(State::Recording));
    assert_eq!(next.face(), (State::Paused, true));
    assert_eq!(next.life.now().problems, [Problem::StateUnread]);
    assert!(!next.life.hands.jobs.iter().any(|j| j.0 == File::State));
    // It is still so when the state can not be read either, and nobody has decided.
    let unread = Kept {
        consent: Read::Unread,
        ..next.next(State::Recording)
    };
    let unread = Trial::kept(unread);
    let after = Trial::kept(unread.next(State::Recording));
    assert_eq!(after.state(), State::Paused);

    next.take(Event::Icon(Press::Switch(State::Recording)));
    let after = Trial::kept(next.next(State::Recording));
    assert_eq!(after.state(), State::Recording);
    // Whoever could not read it once has not paused it by that.
    let unread = Kept {
        consent: Read::Unread,
        ..after.next(State::Recording)
    };
    let unread = Trial::kept(unread);
    let after = Trial::kept(unread.next(State::Recording));
    assert_eq!(after.state(), State::Recording);
}

/// AS-SAFE-08: there may have been a pause in what cannot be read.
#[test]
fn where_a_pause_may_be_lost_it_is_paused_until_the_person_decides() {
    let unread = Kept {
        run: Read::Unread,
        ..kept(State::Recording)
    };
    let first = Trial::kept(unread);
    assert_eq!(first.face(), (State::Paused, true));
    assert_eq!(first.last(File::Run)["paused"], true);
    assert!(first.life.now().broken.unwrap().recorded);
    let mut next = Trial::kept(first.next(State::Recording));
    assert_eq!(next.face(), (State::Paused, true));
    next.take(Event::Icon(Press::Switch(State::Recording)));
    assert_eq!(next.face(), (State::Recording, false));
    let after = Trial::kept(next.next(State::Recording));
    assert_eq!(after.face(), (State::Recording, false));
    // The first time there is none.
    let none = Kept {
        run: Read::None,
        ..kept(State::Recording)
    };
    assert_eq!(Trial::kept(none).face(), (State::Recording, false));
}

/// AS-SAFE-17: a window that never comes does not stand for the icon.
#[test]
fn with_neither_an_icon_nor_a_window_it_does_not_go_on() {
    let hands = || Fake {
        no_icon: true,
        ..Fake::default()
    };
    let mut trial = Trial::with(hands(), kept(State::Recording), Some(true), true);
    trial.passes(REFUSED + Duration::from_secs(1));
    assert_eq!(trial.life.hands.started.len(), 1);
    trial.passes(SHOWS - Duration::from_secs(3));
    assert!(!trial.life.is_over());
    trial.passes(Duration::from_secs(3));
    assert!(trial.life.is_over());
    assert_eq!(trial.life.hands.killed, 1);
    assert_eq!(trial.last(File::Run)["ended"], serde_json::Value::Null);

    let mut trial = Trial::with(hands(), kept(State::Recording), Some(true), true);
    trial.passes(REFUSED + Duration::from_secs(1));
    trial.says(ToResident::Seen);
    trial.passes(SHOWS * 10);
    assert!(!trial.life.is_over());
    // With an icon a window may take as long as it does.
    let mut trial = Trial::open(kept(State::Recording), Some(true));
    trial.passes(SHOWS * 10);
    assert!(!trial.life.is_over());
}

/// AS-REQ-114: that this file cannot be written is not in it, and the person was told all the same.
#[test]
fn what_cannot_be_written_is_told_once_a_day_over_starts_too() {
    let not_saved = Notice::Problem(Problem::NotSaved);
    let told = |of: &Trial| {
        let all = of.life.hands.told.iter();
        all.filter(|n| **n == not_saved).count()
    };
    let fails = |trial: &mut Trial, done| trial.writes(File::Run, done);
    let mut trial = Trial::kept(kept(State::Recording));
    fails(&mut trial, Err(Failure::Denied));
    assert_eq!(told(&trial), 1);
    trial.writes(File::State, Ok(()));
    trial.passes(Duration::from_secs(3600));
    fails(&mut trial, Err(Failure::Denied));
    // Only what was written is found at the next start: the state.
    assert_eq!(trial.disk.run, kept(State::Recording).run);
    let mut again = trial.again();
    fails(&mut again, Err(Failure::Denied));
    assert_eq!(told(&again), 0);
    again.passes(Duration::from_secs(24 * 3600));
    fails(&mut again, Err(Failure::Denied));
    assert_eq!(told(&again), 1);
    // It was over, so it is a new one.
    fails(&mut again, Ok(()));
    assert_eq!(
        again.last(File::State)["told_not_saved"],
        serde_json::Value::Null
    );
    fails(&mut again, Err(Failure::Denied));
    assert_eq!(told(&again), 2);
}

/// What is heard of one content may come when the next is on its way already: what is in the file counts then.
#[test]
fn what_is_kept_of_the_state_is_what_was_written_last() {
    let mut trial = Trial::kept(kept(State::Recording));
    trial.written(Ok(()));
    trial.take(Event::Icon(Press::Switch(State::Paused)));
    let paused = trial.life.slots[File::State as usize].number;
    trial.take(Event::Icon(Press::Switch(State::Recording)));
    trial.writes_one(File::State, paused, Ok(()));
    trial.writes(File::State, Err(Failure::Full));
    let not_saved = Problem::StateNotSaved;
    assert!(trial.life.now().problems.contains(&not_saved));
    assert_eq!(trial.again().state(), State::Paused);
    // The other way round the last one is there, and the one before does not matter.
    trial.passes(RETRY);
    trial.written(Ok(()));
    assert!(!trial.life.now().problems.contains(&not_saved));
    assert_eq!(trial.again().state(), State::Recording);
}

/// AS-SAFE-08, AS-EDGE-113: the first page comes again where nobody can say whether it was answered. Until it is, what was
/// said before still counts.
#[test]
fn a_pause_outlives_a_first_page_without_an_answer() {
    let mut trial = Trial::kept(kept(State::Recording));
    trial.written(Ok(()));
    trial.take(Event::Icon(Press::Switch(State::Paused)));
    trial.writes(File::State, Err(Failure::Denied));
    trial.writes(File::Run, Ok(()));

    let mut first = Trial::open(
        Kept {
            installed: false,
            ..trial.disk.clone()
        },
        Some(true),
    );
    assert!(first.life.now().welcome);
    first.passes(BEAT);
    first.written(Ok(()));
    // It is gone without an answer, and by then it can be said again.
    assert!(!first.disk.installed);
    let again = Trial::kept(Kept {
        installed: true,
        ..first.disk.clone()
    });
    assert_eq!(again.state(), State::Paused);

    // Nor is it enough that they do not want it now, when that cannot be kept where it belongs.
    first.says(ToResident::NotNow);
    first.writes(File::State, Err(Failure::Denied));
    first.passes(BEAT);
    first.writes(File::Run, Ok(()));
    let again = Trial::kept(Kept {
        installed: true,
        ..first.disk.clone()
    });
    assert_eq!(again.state(), State::Paused);

    first.says(ToResident::Continue);
    first.written(Ok(()));
    assert_eq!(first.again().state(), State::Recording);
}

/// The same where nothing was paused: what was agreed to before is not agreed to any more.
#[test]
fn who_says_no_at_the_first_page_is_not_recorded_by_what_was_said_before() {
    let end = |trial: &mut Trial, by_closing: bool| match by_closing {
        true => trial.closes(),
        false => trial.says(ToResident::NotNow),
    };
    for by_closing in [false, true] {
        let mut first = Trial::open(
            Kept {
                installed: false,
                ..kept(State::Recording)
            },
            Some(true),
        );
        end(&mut first, by_closing);
        first.writes(File::State, Err(Failure::Denied));
        first.writes(File::Run, Ok(()));
        let again = Trial::kept(Kept {
            installed: true,
            ..first.disk.clone()
        });
        assert_eq!(again.state(), State::Paused, "{by_closing}");
    }
}

/// AS-REQ-114: of two times the later one counts, and not one that is still to come.
#[test]
fn what_was_told_last_counts_whichever_file_has_it() {
    const HOUR: i64 = 3_600_000;
    let now = 100 * 24 * HOUR;
    for (in_run, in_state, is_told) in [
        (now - 30 * HOUR, now - HOUR, 0),
        (now - HOUR, now - 30 * HOUR, 0),
        (now - 30 * HOUR, now - 25 * HOUR, 1),
        (now + 30 * HOUR, now - HOUR, 0),
    ] {
        let mut found = kept(State::Recording);
        found.consent = match found.consent {
            Read::Value(of) => Read::Value(Consent {
                told_not_saved: Some(in_state),
                ..of
            }),
            other => other,
        };
        found.run = Read::Value(Run {
            ended: Some(EndedBy::Person),
            told: vec![(Problem::NotSaved, in_run)],
            ..Run::default()
        });
        let hands = Fake {
            clock: now,
            ..Fake::default()
        };
        let mut trial = Trial::with(hands, found, Some(true), true);
        trial.writes(File::Run, Err(Failure::Denied));
        assert_eq!(trial.life.hands.told.len(), is_told, "{in_run} {in_state}");
    }
}

/// AS-REQ-114: nobody has answered the first page, and it is the same problem all the same.
#[test]
fn what_was_told_beside_the_first_page_is_not_told_again() {
    let told = |of: &Trial| of.life.hands.told.len();
    let mut trial = Trial::open(new_one(), Some(true));
    trial.writes(File::Run, Err(Failure::Denied));
    assert_eq!(told(&trial), 1);
    trial.writes(File::State, Ok(()));
    trial.take(Event::Gone(1));
    assert!(!trial.disk.installed);
    let mut again = Trial::open(trial.disk.clone(), Some(true));
    assert!(again.life.now().welcome);
    again.writes(File::Run, Err(Failure::Denied));
    assert_eq!(told(&again), 0);
}

/// AS-EDGE-113: the disk does not say in time what there is.
#[test]
fn where_nothing_can_be_read_the_first_page_is_left_out_only_if_it_was_answered() {
    let trial = Trial::open(Kept::unread(false), Some(true));
    assert!(trial.life.now().welcome);
    assert_eq!(trial.state(), State::NotStarted);
    let trial = Trial::open(Kept::unread(true), Some(true));
    assert!(!trial.life.now().welcome);
    assert_eq!(trial.state(), State::Paused);
}

/// AS-SAFE-17: the window says that it is closed, and its process does not end.
#[test]
fn a_window_that_was_closed_is_none_that_is_seen() {
    let hands = Fake {
        no_icon: true,
        ..Fake::default()
    };
    let mut trial = Trial::with(hands, kept(State::Recording), Some(true), false);
    trial.take(Event::Open);
    trial.says(ToResident::Seen);
    trial.says(ToResident::Closes);
    trial.passes(REFUSED - AGAIN);
    assert!(!trial.life.is_over());
    trial.passes(AGAIN + SHOWS);
    assert!(trial.life.is_over());
    assert_eq!(trial.life.hands.killed, 1);
    // With an icon nothing is hidden, and it has all the time it takes.
    let mut trial = Trial::open(kept(State::Recording), Some(true));
    trial.says(ToResident::Seen);
    trial.says(ToResident::Closes);
    trial.passes(REFUSED + SHOWS);
    assert!(!trial.life.is_over());
}

/// AS-REQ-103: the icon is there before the first page is, and does not stand for it.
#[test]
fn only_the_first_page_has_the_first_answer() {
    let mut trial = Trial::with(Fake::default(), new_one(), Some(false), false);
    trial.take(Event::Icon(Press::Switch(State::Recording)));
    assert_eq!(trial.life.hands.started.len(), 1);
    trial.take(Event::Icon(Press::Switch(State::Recording)));
    assert_eq!(trial.life.hands.said, [ToWindow::Show(1)]);
    trial.says(ToResident::Continue);
    assert_eq!(trial.face(), (State::NotStarted, false));
    assert!(trial.life.now().welcome);
    assert!(trial.life.hands.jobs.iter().all(|j| j.0 == File::Run));
    trial.says(ToResident::Start { with_host: false });
    assert_eq!(trial.face(), (State::Recording, false));
}

/// AS-REQ-201: no file says more of when something was than the minute.
#[test]
fn no_time_that_is_kept_has_seconds() {
    let hands = Fake {
        clock: 1_798_450_205_999,
        ..Fake::default()
    };
    let run = Run {
        alive: 60_000,
        recorded: true,
        ..Run::default()
    };
    let mut trial = Trial::with(
        hands,
        Kept {
            run: Read::Value(run),
            ..kept(State::Recording)
        },
        Some(true),
        true,
    );
    trial.take(Event::Deaf(NO_KEYBOARD));
    let run = trial.last(File::Run);
    assert!(run["alive"].as_i64().unwrap() > 0 && run["broken"]["to"].as_i64().unwrap() > 0);
    assert_eq!(run["told"][0][0], "NoKeyboard");
    fn whole(of: &serde_json::Value) -> bool {
        match of {
            serde_json::Value::Number(n) => n.as_i64().unwrap() % 60_000 == 0,
            serde_json::Value::Array(all) => all.iter().all(whole),
            serde_json::Value::Object(all) => all
                .iter()
                .filter(|(k, _)| *k != "version")
                .all(|(_, v)| whole(v)),
            _ => true,
        }
    }
    assert!(whole(&run), "{run}");
}

/// AS-REQ-114
#[test]
fn the_person_is_told_of_a_problem_once_a_day() {
    let mut trial = Trial::kept(kept(State::Recording));
    let fails = |trial: &mut Trial, n: u64| {
        for _ in 0..n {
            trial.passes(RETRY);
            trial.writes(File::Run, Err(Failure::Full));
        }
    };
    trial.writes(File::Run, Err(Failure::Full));
    trial.writes(File::State, Ok(()));
    let told = Notice::Problem(Problem::NotSaved);
    assert_eq!(trial.life.hands.told, [told]);
    fails(&mut trial, 60);
    assert_eq!(trial.life.hands.told, [told]);
    // Ended and started once more with no more than what could be written, it is the same problem.
    assert_eq!(trial.disk.run, kept(State::Recording).run);
    let mut again = trial.again();
    again.writes(File::Run, Err(Failure::Full));
    assert!(again.life.hands.told.is_empty());
    // Nor is it forgotten for that it took a moment to show. Once it is known to be over, it is.
    again.passes(RETRY);
    again.written(Ok(()));
    assert!(again.life.run.told.is_empty());
    assert!(again.last(File::Run)["told"].as_array().unwrap().is_empty());
    again.passes(BEAT);
    again.written(Err(Failure::Full));
    assert_eq!(again.life.hands.told, [told]);
    fails(&mut trial, 24 * 360);
    assert_eq!(trial.life.hands.told, [told, told]);
    // Once it is over and comes again it is a new one.
    trial.written(Ok(()));
    assert_eq!(trial.face(), (State::Recording, false));
    trial.passes(BEAT);
    trial.written(Err(Failure::Denied));
    assert_eq!(trial.life.hands.told.len(), 3);
}

const NO_KEYBOARD: Deaf = Deaf {
    keyboard: true,
    mouse: false,
};

/// AS-REQ-321: it is said which of the two it is, and all else is recorded on.
#[test]
fn what_windows_refuses_is_told_and_all_else_goes_on() {
    let mut trial = Trial::kept(kept(State::Recording));
    trial.take(Event::Deaf(NO_KEYBOARD));
    assert_eq!(trial.face(), (State::Recording, true));
    assert_eq!(trial.life.now().problems, [Problem::NoKeyboard]);
    assert_eq!(trial.last(File::Run)["recorded"], true);
    let keyboard = Notice::Problem(Problem::NoKeyboard);
    assert_eq!(trial.life.hands.told, [keyboard]);
    trial.take(Event::Deaf(Deaf::BOTH));
    let mouse = Notice::Problem(Problem::NoMouse);
    assert_eq!(trial.life.hands.told, [keyboard, mouse]);
    // While it is paused nobody asks Windows for it, and what was on its way says nothing.
    trial.take(Event::Icon(Press::Switch(switch(State::Recording))));
    assert_eq!(trial.face(), (State::Paused, false));
    trial.take(Event::Deaf(Deaf::BOTH));
    assert_eq!(trial.face(), (State::Paused, false));
    // It is the same as before, of which the person was told.
    trial.take(Event::Icon(Press::Switch(State::Recording)));
    trial.take(Event::Deaf(Deaf::BOTH));
    assert_eq!(trial.face(), (State::Recording, true));
    assert_eq!(trial.life.hands.told.len(), 2);
    trial.take(Event::Deaf(Deaf::default()));
    assert_eq!(trial.face(), (State::Recording, false));
    trial.take(Event::Deaf(NO_KEYBOARD));
    assert_eq!(trial.life.hands.told.len(), 3, "a new one");
    assert_eq!(
        trial.life.hands.books,
        [true, false, true].map(Ask::Records)
    );
}

/// What was counted today is asked for only while somebody can see it.
#[test]
fn the_numbers_of_today_are_for_the_window() {
    let mut trial = Trial::kept(kept(State::Recording));
    trial.passes(BEAT);
    assert!(trial.life.hands.shown.is_empty());
    trial.take(Event::Open);
    assert_eq!(trial.life.hands.shown, [true]);
    let today = Today {
        no_mouse: 3,
        ..Today::default()
    };
    let today = Some(Box::new(today));
    trial.take(Event::Today(today.clone()));
    let last = trial.life.hands.said.last();
    assert!(
        matches!(last, Some(ToWindow::Now(now)) if now.today == today),
        "{last:?}"
    );
    trial.take(Event::Gone(1));
    assert_eq!(trial.life.hands.shown, [true, false]);
}

/// AS-EDGE-107
#[test]
fn with_no_icon_the_window_takes_its_place() {
    let hands = Fake {
        no_icon: true,
        ..Fake::default()
    };
    let mut trial = Trial::with(hands, kept(State::Recording), Some(true), true);
    trial.passes(Duration::from_secs(29));
    assert!(trial.life.hands.started.is_empty());
    trial.passes(Duration::from_secs(1));
    let hello = trial.life.hands.started.last().unwrap();
    assert!(hello.behind && hello.now.problems == [Problem::NoIcon]);
    // The taskbar comes back.
    trial.life.hands.no_icon = false;
    trial.take(Event::Taskbar);
    assert_eq!(trial.face(), (State::Recording, false));
    trial.closes();
    assert!(!trial.life.is_over());
    assert_eq!(trial.life.hands.started.len(), 1);
}

#[test]
fn a_window_that_breaks_down_with_no_icon_is_not_started_for_ever() {
    let hands = Fake {
        no_icon: true,
        ..Fake::default()
    };
    let mut trial = Trial::with(hands, kept(State::Recording), Some(true), true);
    trial.passes(REFUSED);
    trial.take(Event::Gone(1));
    assert!(trial.life.is_over());
    assert_eq!(trial.last(File::Run)["ended"], serde_json::Value::Null);
}

#[test]
fn it_ends_without_a_question_and_in_time() {
    let mut trial = Trial::open(kept(State::Recording), Some(true));
    trial.says(ToResident::End);
    assert_eq!(trial.last(File::Run)["ended"], "Person");
    assert_eq!(trial.life.hands.said.last(), Some(&ToWindow::Quit));
    assert!(!trial.life.is_over());
    // Nothing brings it back.
    trial.take(Event::Again);
    trial.says(ToResident::Pause);
    assert_eq!(trial.state(), State::Recording);
    // FinalTools ends it meanwhile, and gives less time.
    trial.take(Event::Quit);
    assert_eq!(trial.last(File::Run)["ended"], "Person");
    trial.passes(QUITS);
    assert!(trial.life.is_over());
    assert_eq!(trial.life.hands.killed, 1);

    let mut trial = Trial::kept(kept(State::Recording));
    trial.take(Event::Quit);
    assert!(trial.life.is_over());
    assert_eq!(trial.last(File::Run)["ended"], "Host");
}

#[test]
fn the_end_of_the_session_is_none_that_is_told_of() {
    let mut trial = Trial::kept(kept(State::Recording));
    trial.life.session(true);
    assert_eq!(trial.last(File::Run)["ended"], "Session");
    trial.life.session(false);
    assert_eq!(trial.last(File::Run)["ended"], serde_json::Value::Null);
}

/// AS-REQ-129
#[test]
fn what_was_broken_off_is_told_with_what_may_be_missing() {
    let run = Run {
        login: Some("now".into()),
        alive: 120_000,
        ended: None,
        recorded: true,
        ..Run::default()
    };
    let hands = || Fake {
        clock: 500_000,
        ..Fake::default()
    };
    let of = |run| Kept {
        run,
        ..kept(State::Recording)
    };
    let mut trial = Trial::with(hands(), of(Read::Value(run)), Some(true), true);
    let broken = trial.life.now().broken.unwrap();
    assert_eq!((broken.from, broken.to), (Some(120_000), 480_000));
    assert!(broken.recorded);
    // To the minute, and no more than that is written.
    assert_eq!(trial.last(File::Run)["alive"], 480_000);
    trial.take(Event::Open);
    trial.says(ToResident::Read);
    assert_eq!(trial.life.now().broken, None);
    let trial = Trial::with(hands(), of(Read::Unread), Some(true), true);
    assert_eq!(trial.life.now().broken.unwrap().from, None);
    let trial = Trial::with(hands(), new_one(), Some(true), false);
    assert_eq!(trial.life.now().broken, None);
}

/// AS-REQ-129: nobody may look at it for days.
#[test]
fn what_was_broken_off_is_told_until_somebody_has_read_it() {
    let at = |clock, run: Run| {
        let hands = Fake {
            clock,
            ..Fake::default()
        };
        let kept = Kept {
            run: Read::Value(run),
            ..kept(State::Recording)
        };
        Trial::with(hands, kept, Some(true), true)
    };
    let run = |of: &Trial| -> Run { serde_json::from_value(of.last(File::Run)).unwrap() };
    let broken = |from, to| {
        Some(Broken {
            from: Some(from),
            to,
            recorded: true,
        })
    };
    let first = Run {
        alive: 60_000,
        recorded: true,
        ..Run::default()
    };
    let mut trial = at(180_000, first);
    trial.take(Event::Quit);
    assert_eq!(trial.last(File::Run)["ended"], "Host");
    // It ended as it should since, and was broken off once more after that.
    let trial = at(600_000, run(&trial));
    assert_eq!(trial.life.now().broken, broken(60_000, 180_000));
    let mut trial = at(1_200_000, run(&trial));
    assert_eq!(trial.life.now().broken, broken(60_000, 1_200_000));
    // While it was paused nothing is missing.
    trial.take(Event::Icon(Press::Switch(State::Paused)));
    let mut trial = at(2_400_000, run(&trial));
    assert_eq!(trial.life.now().broken, broken(60_000, 1_200_000));
    trial.take(Event::Open);
    trial.says(ToResident::Read);
    trial.take(Event::Quit);
    assert_eq!(at(3_000_000, run(&trial)).life.now().broken, None);
}

#[test]
fn how_far_it_got_is_written_every_minute() {
    let mut trial = Trial::kept(kept(State::Recording));
    let before = trial.life.hands.jobs.len();
    trial.passes(Duration::from_secs(600));
    assert_eq!(trial.life.hands.jobs.len(), before + 10);
    assert_eq!(trial.last(File::Run)["alive"], 600_000);
}

#[test]
fn a_window_that_closed_as_it_was_called_comes_again() {
    let mut trial = Trial::open(kept(State::Recording), Some(true));
    trial.take(Event::Again);
    trial.closes();
    assert_eq!(trial.life.hands.started.len(), 2);
    trial.take(Event::Again);
    trial.says(ToResident::Shown(2));
    trial.closes();
    assert_eq!(trial.life.hands.started.len(), 2);
}

#[test]
fn settings_that_cannot_be_read_are_as_at_the_first_and_recording_goes_on() {
    let mut trial = Trial::kept(Kept {
        settings: Read::Unread,
        ..kept(State::Recording)
    });
    assert_eq!(trial.face(), (State::Recording, false));
    assert_eq!(trial.life.now().problems, [Problem::SettingsUnread]);
    trial.take(Event::Open);
    trial.says(ToResident::Appearance(Appearance::Dark));
    let job = trial
        .life
        .hands
        .jobs
        .iter()
        .rfind(|j| j.0 == File::Settings);
    assert!(job.unwrap().3);
    trial.written(Ok(()));
    assert!(trial.life.now().problems.is_empty());
    assert_eq!(trial.last(File::Settings)["appearance"], "Dark");
}

/// From the one who saves, with these problems.
fn of_stats(problems: &[Problem]) -> Stats {
    Stats {
        problems: problems.to_vec(),
        had: true,
        ..Stats::default()
    }
}

fn says_stats(trial: &mut Trial, stats: Stats, since: Option<i64>) {
    let since = Since {
        totals: since,
        any: since,
    };
    trial.take(Event::Stats(Box::new(stats), since));
}

/// AS-REQ-218: as long as what was recorded cannot be used nothing is, and the person's choice stays what it is.
#[test]
fn nothing_is_recorded_while_what_there_is_cannot_be_used() {
    for problem in Problem::ALL.into_iter().filter(|p| p.stops_recording()) {
        let mut trial = Trial::kept(kept(State::Recording));
        assert_eq!(trial.life.hands.books, [Ask::Records(true)]);
        let [on, off] =
            [&[problem][..], &[]].map(|of| Event::Stats(Box::new(of_stats(of)), Since::default()));
        trial.take(on);
        assert_eq!(trial.face(), (State::Unable, true), "{problem:?}");
        assert_eq!(trial.life.hands.told, [Notice::Problem(problem)]);
        assert_eq!(trial.last(File::Run)["recorded"], false);
        assert_eq!(trial.life.hands.books.last(), Some(&Ask::Records(false)));
        // To pause it is possible, and to go on with it makes nothing better.
        trial.take(Event::Icon(Press::Switch(State::Paused)));
        assert_eq!(trial.state(), State::Paused);
        trial.take(Event::Icon(Press::Switch(State::Recording)));
        assert_eq!(trial.state(), State::Unable);
        assert_eq!(trial.life.hands.books.len(), 2);
        trial.take(off);
        assert_eq!(trial.face(), (State::Recording, false), "{problem:?}");
        assert_eq!(trial.life.hands.books.last(), Some(&Ask::Records(true)));
    }
}

/// AS-REQ-211: what cannot be saved is recorded on, and told of once in 24 hours.
#[test]
fn what_cannot_be_saved_is_told_and_recorded_on() {
    let mut trial = Trial::kept(kept(State::Recording));
    for problem in [Problem::StatsNotSaved, Problem::StatsChanged] {
        trial.life.hands.told.clear();
        says_stats(&mut trial, of_stats(&[problem]), Some(0));
        assert_eq!(trial.face(), (State::Recording, true));
        says_stats(&mut trial, of_stats(&[problem]), Some(0));
        trial.passes(Duration::from_secs(23 * 3600));
        assert_eq!(trial.life.hands.told, [Notice::Problem(problem)]);
        trial.passes(Duration::from_secs(2 * 3600));
        assert_eq!(trial.life.hands.told.len(), 2);
        says_stats(&mut trial, of_stats(&[]), None);
        assert_eq!(trial.face(), (State::Recording, false));
    }
    assert_eq!(trial.life.hands.books, [Ask::Records(true)]);
}

/// What came after the last save is what may be missing when it is broken off (AS-REQ-129).
#[test]
fn what_is_not_saved_yet_may_be_missing() {
    let mut trial = Trial::kept(kept(State::Recording));
    trial.life.hands.clock = 10 * 60_000;
    let since = 3 * 60_000 + 5;
    says_stats(&mut trial, of_stats(&[]), Some(since));
    trial.passes(BEAT);
    assert_eq!(trial.last(File::Run)["alive"], 3 * 60_000);
    trial.take(Event::Icon(Press::Switch(State::Paused)));
    assert_eq!(trial.last(File::Run)["recorded"], true, "it is not saved");
    trial.written(Ok(()));
    let broken = trial.again().life.now().broken.unwrap();
    assert_eq!((broken.from, broken.recorded), (Some(3 * 60_000), true));
    says_stats(&mut trial, of_stats(&[]), None);
    trial.passes(BEAT);
    assert_eq!(trial.last(File::Run)["alive"], 12 * 60_000);
    assert_eq!(trial.last(File::Run)["recorded"], false);
}

/// AS-EDGE-208: that there was something is known at the next start, also when the plug-in was installed anew.
#[test]
fn that_something_was_recorded_is_kept() {
    let mut trial = Trial::kept(kept(State::Recording));
    says_stats(&mut trial, of_stats(&[]), None);
    assert_eq!(trial.last(File::State)["had_stats"], true);
    trial.written(Ok(()));
    let count = trial.life.hands.jobs.len();
    says_stats(&mut trial, of_stats(&[]), Some(1));
    assert_eq!(trial.life.hands.jobs.len(), count, "only once");
    let mut trial = Trial::open(
        Kept {
            installed: false,
            ..trial.disk.clone()
        },
        Some(true),
    );
    assert!(trial.life.now().welcome);
    trial.says(ToResident::Start { with_host: false });
    assert_eq!(trial.last(File::State)["had_stats"], true);
}

/// AS-REQ-213: whoever ends it is asked only when something would be lost, and to go on is always possible.
#[test]
fn who_ends_it_is_asked_when_something_would_be_lost() {
    let lost = Some((60_000, 120_000));
    for has_window in [true, false] {
        let begin = || {
            let mut trial = match has_window {
                true => Trial::open(kept(State::Recording), Some(true)),
                false => Trial::kept(kept(State::Recording)),
            };
            trial.lost = lost;
            trial.take(Event::Icon(Press::End));
            // The window comes up for it where there is none.
            assert_eq!(trial.life.hands.started.len(), 1);
            assert_eq!(trial.life.now().leaves, lost);
            assert!(!trial.life.is_over() && trial.life.due().is_some());
            assert!(!trial.life.hands.said.contains(&ToWindow::Quit));
            trial
        };
        let mut trial = begin();
        trial.says(ToResident::Return);
        assert_eq!(trial.life.now().leaves, None);
        assert_eq!(trial.face().0, State::Recording);
        assert_eq!(trial.last(File::Run)["ended"], serde_json::Value::Null);
        // To close the window is to go on as well.
        trial.take(Event::Icon(Press::End));
        assert_eq!(trial.life.now().leaves, lost);
        trial.closes();
        assert_eq!(trial.life.now().leaves, None);
        assert!(!trial.life.is_over());

        let mut trial = begin();
        trial.says(ToResident::Abandon);
        assert_eq!(trial.last(File::Run)["ended"], "Person");
        assert!(trial.life.hands.said.contains(&ToWindow::Quit));
        trial.take(Event::Gone(1));
        assert!(trial.life.is_over());
        // Who was asked is not told of it once more.
        trial.life.lost(Some(lost), None);
        assert_eq!(trial.last(File::Run)["lost"], serde_json::Value::Null);

        // It can be saved after all: then there is nothing to ask.
        let mut trial = begin();
        trial.lost = None;
        says_stats(&mut trial, of_stats(&[]), None);
        assert_eq!(trial.last(File::Run)["ended"], "Person");
    }
}

/// As long as the question is there it is tried again, and no longer: the single keys have their time.
#[test]
fn it_is_tried_again_while_the_person_is_asked() {
    let asks = |trial: &Trial, what: Ask| {
        let books = trial.life.hands.books.iter();
        books.filter(|a| **a == what).count()
    };
    let begin = || {
        let mut trial = Trial::open(kept(State::Recording), Some(true));
        trial.lost = Some((60_000, 120_000));
        trial.take(Event::Icon(Press::End));
        trial.passes(SAVES_AGAIN * 2);
        assert_eq!(asks(&trial, Ask::Finish), 3);
        trial
    };
    let mut trial = begin();
    trial.says(ToResident::Return);
    assert_eq!(trial.life.hands.books.last(), Some(&Ask::GoesOn));
    trial.passes(SAVES_AGAIN * 4);
    assert_eq!(asks(&trial, Ask::Finish), 3);
    assert_eq!(asks(&trial, Ask::GoesOn), 1);

    let mut trial = begin();
    trial.lost = None;
    trial.passes(SAVES_AGAIN);
    assert_eq!(trial.last(File::Run)["ended"], "Person");
}

/// AS-REQ-213: the single keys wait for up to an hour, and are lost as well when nobody can save them in time.
#[test]
fn single_keys_that_are_not_saved_are_asked_about() {
    let mut trial = Trial::kept(kept(State::Recording));
    trial.life.hands.clock = 50 * 60_000;
    let since = Since {
        totals: None,
        any: Some(60_000),
    };
    trial.take(Event::Stats(Box::new(of_stats(&[])), since));
    trial.passes(BEAT);
    let alive = trial.last(File::Run)["alive"].as_i64().unwrap();
    assert!(alive >= 50 * 60_000, "{alive}: all else is there");
    trial.answered = None;
    trial.take(Event::Icon(Press::End));
    trial.passes(SAVES);
    let (from, to) = trial.life.now().leaves.expect("it is asked");
    assert!(from == 60_000 && to >= 50 * 60_000);
    assert!(!trial.life.is_over());

    let mut trial = Trial::kept(kept(State::Recording));
    trial.life.hands.clock = 50 * 60_000;
    trial.take(Event::Stats(Box::new(of_stats(&[])), since));
    trial.life.lost(None, None);
    let run = trial.last(File::Run);
    assert_eq!(run["lost"], serde_json::json!([60_000, 50 * 60_000]));
}

#[test]
fn the_one_who_saves_is_not_waited_for_for_long() {
    // With nothing recorded there is nothing to wait for.
    let mut trial = Trial::kept(kept(State::Paused));
    trial.answered = None;
    trial.take(Event::Icon(Press::End));
    assert!(trial.life.is_over());

    for (since, is_asked) in [(None, false), (Some(60_000), true)] {
        let mut trial = Trial::kept(kept(State::Recording));
        trial.life.hands.clock = 180_000;
        says_stats(&mut trial, of_stats(&[]), since);
        trial.answered = None;
        trial.take(Event::Icon(Press::End));
        // Nor is it asked twice by somebody who cannot wait.
        trial.take(Event::Icon(Press::End));
        let asks = trial.life.hands.books.iter();
        assert_eq!(asks.filter(|a| **a == Ask::Finish).count(), 1);
        trial.take(Event::Icon(Press::Open));
        assert!(trial.life.hands.started.is_empty() && !trial.life.is_over());
        trial.passes(SAVES);
        assert_eq!(trial.life.is_over(), !is_asked);
        let leaves = is_asked.then_some((60_000, 180_000));
        assert_eq!(trial.life.now().leaves, leaves);
    }
}

/// The same where it does not stay without its window.
#[test]
fn to_close_the_window_asks_as_well_where_that_ends_it() {
    let mut trial = Trial::open(kept(State::Recording), Some(false));
    trial.lost = Some((0, 60_000));
    trial.closes();
    assert!(!trial.life.is_over());
    assert_eq!(trial.life.hands.started.len(), 2, "to ask it");
    assert!(trial.life.hands.started[1].now.leaves.is_some());
    trial.lost = None;
    trial.says(ToResident::Return);
    trial.closes();
    assert!(trial.life.is_over());
    assert_eq!(trial.last(File::Run)["ended"], "Person");

    // Who opens it again meanwhile does not want to end it.
    let mut trial = Trial::open(kept(State::Recording), Some(false));
    trial.answered = None;
    trial.closes();
    trial.take(Event::Open);
    assert_eq!(trial.life.hands.started.len(), 2);
    trial.take(Event::Finished(None));
    trial.passes(SAVES * 2);
    assert!(!trial.life.is_over());

    // Without a window nobody can be asked: the next start says it.
    let mut trial = Trial::kept(kept(State::Recording));
    trial.lost = Some((0, 60_000));
    trial.life.hands.no_window = true;
    trial.take(Event::Icon(Press::End));
    assert!(trial.life.is_over());
    trial.life.lost(Some(trial.lost), None);
    trial.written(Ok(()));
    let mut next = trial.again();
    assert_eq!(next.life.now().lost, trial.lost);
    assert_eq!(next.life.now().broken, None);
    next.take(Event::Icon(Press::Open));
    next.says(ToResident::ReadLost);
    assert_eq!(next.life.now().lost, None);
    assert_eq!(next.last(File::Run)["lost"], serde_json::Value::Null);
}

/// AS-EDGE-203: FinalTools and Windows ask nobody, and what was lost is told at the next start.
#[test]
fn what_is_lost_when_others_end_it_is_told_later() {
    let mut trial = Trial::open(kept(State::Recording), Some(true));
    trial.lost = Some((60_000, 120_000));
    trial.take(Event::Quit);
    assert_eq!(trial.life.hands.books.last(), Some(&Ask::Finish));
    assert_eq!(trial.life.now().leaves, None);
    assert_eq!(trial.last(File::Run)["ended"], "Host");
    trial.life.lost(Some(trial.lost), None);
    trial.written(Ok(()));
    let mut next = trial.again();
    assert_eq!(next.life.now().lost, trial.lost);
    // Both are told when it happens again.
    next.life.lost(Some(Some((180_000, 240_000))), None);
    next.life.session(true);
    let run = next.last(File::Run);
    assert_eq!(run["lost"], serde_json::json!([60_000, 240_000]));
    assert_eq!(run["ended"], "Session");
    // Called off: it goes on, and nothing is lost by that.
    next.life.session(false);
    let run = next.last(File::Run);
    assert_eq!(run["lost"], serde_json::json!([60_000, 120_000]));
    assert_eq!(run["ended"], serde_json::Value::Null);

    // All is saved that came there, but not all did.
    next.life.lost(Some(None), Some((240_000, 300_000)));
    let run = next.last(File::Run);
    assert_eq!(run["lost"], serde_json::json!([60_000, 300_000]));

    // Nobody has said what was saved.
    let mut trial = Trial::kept(kept(State::Recording));
    trial.life.hands.clock = 300_000;
    says_stats(&mut trial, of_stats(&[]), Some(60_001));
    trial.life.lost(None, None);
    let run = trial.last(File::Run);
    assert_eq!(run["lost"], serde_json::json!([60_000, 300_000]));

    // Nor is it known here that there was anything.
    let mut trial = Trial::kept(kept(State::Recording));
    trial.life.hands.clock = 300_001;
    trial.take(Event::Quit);
    // It is said at once, for when nothing can be said later, and taken back when all is saved.
    let all = serde_json::json!([300_000, 300_000]);
    assert_eq!(trial.last(File::Run)["lost"], all);
    trial.life.lost(None, None);
    assert_eq!(trial.last(File::Run)["lost"], all);
    trial.life.lost(Some(None), None);
    assert_eq!(trial.last(File::Run)["lost"], serde_json::Value::Null);
    assert_eq!(trial.last(File::Run)["ended"], "Host");
}

#[test]
fn what_the_person_chooses_goes_to_the_one_who_saves() {
    let mut trial = Trial::open(kept(State::Recording), Some(true));
    trial.life.hands.books.clear();
    trial.answered = Some(0);
    for what in [
        ToResident::Choose(Some(3)),
        ToResident::Choose(None),
        ToResident::ReadKept,
        ToResident::ClockIsRight,
        ToResident::Abandon,
    ] {
        trial.says(what);
    }
    let asked = [
        Ask::Choose(Some(3)),
        Ask::Choose(None),
        Ask::ReadKept,
        Ask::ClockIsRight,
    ];
    assert_eq!(trial.life.hands.books, asked);
    assert!(!trial.life.is_over(), "nobody was asked");
}
