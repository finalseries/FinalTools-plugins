use std::collections::BTreeMap;

use super::*;

const M: Keys = keys(b'M');
const N: Keys = keys(b'N');

const PLAN: Plan = Plan {
    on: Some(true),
    keep: Some(9),
};

fn kept(keys: Option<Keys>) -> Option<Kept> {
    Some(Kept { keys, plan: PLAN })
}

const fn keys(letter: u8) -> Keys {
    Keys::first(letter - b'A')
}

/// A Windows that does what it is told to, and a FinalTools that answers when it is asked.
#[derive(Default)]
struct Fake {
    /// The windows there are, each with what it was told.
    open: BTreeMap<u64, Vec<ToWindow>>,
    hellos: Vec<Hello>,
    killed: u32,
    icon: Option<bool>,
    icons_fail: bool,
    no_taskbar: bool,
    keys: Option<Keys>,
    /// Those another program has.
    taken: Vec<Keys>,
    /// After which windows the settings were read.
    reads: Vec<u64>,
    asked: Vec<bool>,
    /// Whether FinalTools takes the window for open.
    is_open: bool,
    /// Windows starts no process.
    starts_none: bool,
    /// What the one that writes the history was told, and whether a window hears of it.
    history: Vec<Ask>,
    is_seen: bool,
}

impl Hands for Fake {
    fn starts(&mut self, number: u64, hello: Hello) -> bool {
        assert!(self.open.is_empty(), "a second window");
        if self.starts_none {
            return false;
        }
        self.open.insert(number, Vec::new());
        self.hellos.push(hello);
        true
    }

    fn says(&mut self, what: ToWindow) {
        if let Some(mut last) = self.open.last_entry() {
            last.get_mut().push(what);
        }
    }

    fn kills(&mut self) {
        self.killed += 1;
    }

    fn icon(&mut self, is_open: Option<bool>) -> bool {
        self.icon = is_open.filter(|_| !self.icons_fail && !self.no_taskbar);
        self.icon == is_open
    }

    fn gives_up(&mut self) {
        assert!(!self.no_taskbar);
    }

    fn has_taskbar(&self) -> bool {
        !self.no_taskbar
    }

    fn keys(&mut self, keys: Option<Keys>) -> Result<(), NotKeys> {
        if keys.is_some_and(|k| self.taken.contains(&k)) {
            return Err(NotKeys::Taken);
        }
        assert!(
            keys.is_none() || keys != self.keys,
            "Windows gives none twice"
        );
        self.keys = keys;
        Ok(())
    }

    fn history(&mut self, ask: Ask) {
        self.history.push(ask);
    }

    fn history_is_seen(&mut self, is: bool) {
        assert_ne!(std::mem::replace(&mut self.is_seen, is), is);
    }

    fn reads(&mut self, after: u64) {
        self.reads.push(after);
    }

    fn stay(&mut self, on: bool) {
        self.asked.push(on);
    }

    fn opened(&mut self) {
        assert!(!std::mem::replace(&mut self.is_open, true));
    }

    fn closed(&mut self) {
        assert!(std::mem::replace(&mut self.is_open, false));
    }
}

struct Case {
    life: Life<Fake>,
    at: Instant,
}

impl Case {
    fn new(elevated: bool, stays: Option<bool>) -> Case {
        let life = Life::new(Fake::default(), elevated, Some(7), Some(7), stays);
        let at = Instant::now();
        Case { life, at }
    }

    /// Opened in FinalTools.
    fn opened(stays: bool) -> Case {
        let mut case = Case::new(false, Some(stays));
        case.open();
        case
    }

    fn open(&mut self) {
        self.life.hands.is_open = true;
        self.take(Event::Open);
    }

    fn take(&mut self, event: Event) {
        self.life.take(event, self.at);
        self.look();
    }

    fn says(&mut self, what: ToResident) {
        self.take(Event::Window(self.life.windows, what));
    }

    /// The window's process ends.
    fn gone(&mut self) {
        let number = self.life.windows;
        self.life.hands.open.clear();
        self.take(Event::Gone(number));
    }

    fn after(&mut self, wait: Duration) {
        let end = self.at + wait;
        while let Some(due) = self.life.due().filter(|d| *d <= end) {
            self.at = self.at.max(due);
            self.life.wait(self.at);
            self.look();
        }
        self.at = end;
    }

    /// What always holds.
    fn look(&self) {
        let hands = &self.life.hands;
        if self.life.is_over() {
            assert!(hands.icon.is_none() && hands.keys.is_none());
        } else if self.life.elevated {
            assert!(hands.icon.is_none() && !hands.open.is_empty());
        }
        let has_way_in = !hands.open.is_empty() || hands.icon.is_some();
        let waits =
            self.life.answer.is_some() || self.life.now.tray == Tray::Coming || self.life.is_new;
        assert!(has_way_in || self.life.is_over() || waits);
    }

    fn last(&self) -> &ToWindow {
        self.life
            .hands
            .open
            .values()
            .next()
            .unwrap()
            .last()
            .unwrap()
    }

    fn now(&self) -> Now {
        self.life.now
    }
}

#[test]
fn without_the_choice_the_program_ends_with_its_window() {
    for stays in [None, Some(false)] {
        let mut case = Case::new(false, stays);
        case.open();
        assert_eq!(
            case.life.hands.hellos,
            [Hello {
                host: Some(7),
                parent: Some(7),
                now: Now {
                    stays,
                    ..Now::default()
                },
                ..Hello::default()
            }]
        );
        assert!(case.life.hands.icon.is_none() && !case.life.is_over());
        case.gone();
        assert!(case.life.is_over());
    }
}

/// FinalTools may say what stays before it says that there is to be a window.
#[test]
fn the_first_window_comes_whatever_is_said_before_it() {
    for stays in [true, false] {
        let mut case = Case::new(false, Some(!stays));
        case.take(Event::Stays(stays));
        assert!(!case.life.is_over());
        case.open();
        assert_eq!(case.life.hands.hellos.len(), 1);
        case.gone();
        assert_eq!(case.life.is_over(), !stays);
    }
    // Ended before that it ends.
    let mut case = Case::new(false, Some(false));
    case.take(Event::Quit);
    assert!(case.life.is_over());
}

#[test]
fn with_it_the_icon_stays_and_the_window_comes_back() {
    let mut case = Case::opened(true);
    assert_eq!(case.life.hands.icon, Some(true));
    case.gone();
    assert_eq!(case.life.hands.icon, Some(false));
    assert!(!case.life.hands.is_open && !case.life.is_over());
    case.take(Event::Read(1, kept(None)));
    assert!(case.life.due().is_none(), "nothing is waited for");
    assert_eq!(case.life.hands.reads, [1]);
    for (event, to_background) in [
        (Event::Icon(Press::Open), false),
        (Event::Icon(Press::Settings), true),
        (Event::Keys, false),
        (Event::Again, false),
    ] {
        case.take(event);
        let hello = case.life.hands.hellos.last().unwrap();
        assert_eq!(
            (hello.to_background, hello.minimized),
            (to_background, false)
        );
        assert!(case.life.hands.is_open && case.life.hands.icon == Some(true));
        case.gone();
    }
}

#[test]
fn it_is_turned_on_and_off_while_the_window_is_open() {
    let mut case = Case::opened(false);
    case.says(ToResident::Stay(1, true));
    assert_eq!(case.life.hands.asked, [true]);
    let &ToWindow::Now(now) = case.last() else {
        panic!()
    };
    assert_eq!((now.stays, now.asked), (Some(false), Some(true)));
    assert_eq!(case.life.hands.icon, None);
    case.take(Event::Stays(true));
    assert_eq!(case.life.hands.icon, Some(true));
    let &ToWindow::Now(now) = case.last() else {
        panic!()
    };
    assert_eq!(
        (now.stays, now.asked, now.tray),
        (Some(true), None, Tray::There)
    );
    case.take(Event::Stays(false));
    assert_eq!((case.life.hands.icon, case.now().tray), (None, Tray::Off));
    case.gone();
    assert!(case.life.is_over());
}

#[test]
fn a_window_that_closes_before_the_answer_waits_for_it() {
    let mut case = Case::opened(false);
    case.says(ToResident::Stay(1, true));
    case.gone();
    assert!(!case.life.is_over());
    case.take(Event::Stays(true));
    assert_eq!(case.life.hands.icon, Some(false));
    // FinalTools does not answer.
    let mut case = Case::opened(false);
    case.says(ToResident::Stay(1, true));
    case.gone();
    case.after(ANSWER);
    assert!(case.life.is_over());
    // It says no.
    let mut case = Case::opened(false);
    case.says(ToResident::Stay(1, true));
    case.gone();
    case.take(Event::Stays(false));
    assert!(case.life.is_over());
}

#[test]
fn a_window_asked_for_while_the_last_one_closes_comes_up_after_it() {
    let mut case = Case::opened(true);
    case.take(Event::Icon(Press::Settings));
    case.take(Event::Keys);
    case.gone();
    assert_eq!(case.life.hands.hellos.len(), 2);
    assert!(case.life.hands.hellos[1].to_background);
    // One that did come forward is not opened again when it closes.
    case.take(Event::Keys);
    let &ToWindow::Show { number, .. } = case.last() else {
        panic!()
    };
    case.says(ToResident::Shown(number - 1));
    case.says(ToResident::Shown(number));
    case.gone();
    assert_eq!(case.life.hands.hellos.len(), 2);
    assert_eq!(case.life.hands.icon, Some(false));
}

#[test]
fn an_administrators_never_stays() {
    let mut case = Case::new(true, Some(true));
    case.open();
    assert_eq!((case.life.hands.icon, case.now().tray), (None, Tray::Off));
    case.says(ToResident::Keys {
        number: 1,
        keys: Some(M),
        anyway: false,
    });
    assert_eq!(case.life.hands.keys, Some(M), "the keys count as ever");
    case.gone();
    assert!(case.life.is_over());
}

#[test]
fn all_of_it_ends_when_the_person_says_so() {
    // Without a window at once.
    let mut case = Case::opened(true);
    case.gone();
    case.take(Event::Icon(Press::End));
    assert!(case.life.is_over());
    // With one when that is closed.
    let mut case = Case::opened(true);
    case.take(Event::Icon(Press::End));
    assert_eq!(case.last(), &ToWindow::End);
    case.gone();
    assert!(case.life.is_over() && case.life.hands.killed == 0);
    // One that does not close is ended.
    let mut case = Case::opened(true);
    case.take(Event::Icon(Press::End));
    case.after(CLOSES);
    assert_eq!(case.life.hands.killed, 1);
    case.gone();
    assert!(case.life.is_over());
}

#[test]
fn nobody_is_hurried_who_is_asked_about_changes() {
    let mut case = Case::opened(true);
    case.take(Event::Icon(Press::End));
    case.says(ToResident::Asks);
    case.after(Duration::from_secs(600));
    assert_eq!(case.life.hands.killed, 0);
    // It can be brought forward, and is not opened again for that later.
    case.take(Event::Keys);
    assert!(matches!(case.last(), ToWindow::Show { .. }));
    case.says(ToResident::Declined);
    assert_eq!(case.life.hands.icon, Some(true));
    case.gone();
    assert!(!case.life.is_over(), "it was only closed");

    let mut case = Case::opened(true);
    case.take(Event::Icon(Press::End));
    case.says(ToResident::Asks);
    case.take(Event::Keys);
    case.says(ToResident::Goes);
    case.gone();
    assert!(case.life.is_over());
}

#[test]
fn finaltools_ends_it_in_time() {
    let mut case = Case::opened(true);
    case.take(Event::Quit);
    assert_eq!(case.last(), &ToWindow::Quit);
    case.take(Event::Icon(Press::Open));
    case.after(QUITS);
    assert!(case.life.is_over());
    assert_eq!(case.life.hands.killed, 1, "its window does not stay");
    // The person was about to be asked something.
    let mut case = Case::opened(true);
    case.take(Event::Icon(Press::End));
    case.take(Event::Quit);
    case.says(ToResident::Asks);
    case.after(QUITS);
    assert!(case.life.is_over());
    let mut case = Case::opened(true);
    case.gone();
    case.take(Event::Quit);
    assert!(case.life.is_over());
    assert_eq!(case.life.hands.killed, 0);
    // One that goes in time is not ended by force.
    let mut case = Case::opened(true);
    case.take(Event::Quit);
    case.gone();
    case.after(QUITS);
    assert!(case.life.is_over());
    assert_eq!(case.life.hands.killed, 0);
}

#[test]
fn asked_to_end_twice_it_takes_no_longer() {
    let mut case = Case::opened(true);
    case.take(Event::Quit);
    let end = case.life.due();
    case.after(QUITS / 2);
    case.take(Event::Quit);
    assert_eq!(case.life.due(), end);
    case.after(QUITS / 2);
    assert!(case.life.is_over() && case.life.hands.killed == 1);
}

#[test]
fn a_new_taskbar_gets_one_icon() {
    let mut case = Case::opened(true);
    case.gone();
    // It is gone with the old one, and for a while there is none at all.
    case.life.hands.no_taskbar = true;
    case.life.hands.icon = None;
    case.take(Event::Taskbar);
    case.after(Duration::from_secs(120));
    assert_eq!(case.now().tray, Tray::Coming);
    assert!(
        !case.life.is_over() && case.life.hands.hellos.len() == 1,
        "nobody is to blame"
    );
    case.life.hands.no_taskbar = false;
    case.take(Event::Taskbar);
    assert_eq!(
        (case.life.hands.icon, case.now().tray),
        (Some(false), Tray::There)
    );
    // None comes where there was none.
    let mut case = Case::opened(false);
    case.take(Event::Taskbar);
    assert_eq!(case.life.hands.icon, None);
}

#[test]
fn an_icon_that_cannot_be_made_leaves_a_window() {
    let mut case = Case::opened(true);
    case.gone();
    case.life.hands.icons_fail = true;
    case.life.hands.icon = None;
    case.take(Event::Taskbar);
    case.after(REFUSED - Duration::from_secs(1));
    assert_eq!(case.life.hands.hellos.len(), 1);
    case.after(Duration::from_secs(2));
    let hello = case.life.hands.hellos.last().unwrap();
    assert!(hello.minimized && hello.now.tray == Tray::Failed);
    assert_eq!(case.now().stays, Some(true), "it is still what was chosen");
    case.gone();
    assert!(case.life.is_over());

    // With a window open nothing comes up, and it is told.
    let mut case = Case::new(false, Some(true));
    case.life.hands.icons_fail = true;
    case.open();
    case.after(REFUSED);
    assert_eq!(case.life.hands.hellos.len(), 1);
    assert!(matches!(case.last(), ToWindow::Now(now) if now.tray == Tray::Failed));
    assert!(case.life.due().is_none());
    // Another taskbar takes it.
    case.life.hands.icons_fail = false;
    case.take(Event::Taskbar);
    assert_eq!(case.now().tray, Tray::There);
    case.gone();
    assert!(!case.life.is_over());
}

#[test]
fn keys_that_cannot_be_had_leave_the_others() {
    let mut case = Case::opened(true);
    let ask = |case: &mut Case, keys, anyway| {
        case.says(ToResident::Keys {
            number: 9,
            keys,
            anyway,
        });
        let said = case.life.hands.open.values().next().unwrap();
        let done = said.iter().rev().find_map(|m| match m {
            ToWindow::Keys(9, done) => Some(*done),
            _ => None,
        });
        done.unwrap()
    };
    case.life.hands.taken = vec![N];
    assert_eq!(ask(&mut case, Some(N), false), Err(NotKeys::Taken));
    assert_eq!(case.now().keys, KeysNow::default());
    assert_eq!(ask(&mut case, Some(M), false), Ok(()));
    assert_eq!(ask(&mut case, Some(M), false), Ok(()));
    assert_eq!(ask(&mut case, Some(N), false), Err(NotKeys::Taken));
    assert_eq!(
        (case.life.hands.keys, case.now().keys.wanted),
        (Some(M), Some(M))
    );
    // One that is in the settings is the one, and the one before is given back.
    assert_eq!(ask(&mut case, Some(N), true), Err(NotKeys::Taken));
    assert_eq!(case.life.hands.keys, None);
    let unusable = KeysNow {
        wanted: Some(N),
        why: Some(NotKeys::Taken),
    };
    assert_eq!(case.now().keys, unusable);
    assert_eq!(ask(&mut case, Some(N), false), Err(NotKeys::Taken));
    assert_eq!(case.now().keys, unusable);
    case.life.hands.taken.clear();
    assert_eq!(ask(&mut case, Some(N), true), Ok(()));
    assert_eq!(case.now().keys.why, None);
    assert_eq!(ask(&mut case, None, false), Ok(()));
    assert_eq!(case.life.hands.keys, None);
}

#[test]
fn after_changes_that_were_given_up_the_kept_keys_count() {
    let mut case = Case::opened(true);
    case.says(ToResident::Keys {
        number: 1,
        keys: Some(N),
        anyway: false,
    });
    case.gone();
    case.life.hands.taken = vec![M];
    case.take(Event::Read(1, kept(Some(M))));
    assert_eq!(case.life.hands.keys, None, "the one given up is free");
    assert_eq!(case.now().keys.wanted, Some(M));
    case.take(Event::Keys);
    let hello = case.life.hands.hellos.last().unwrap();
    assert_eq!(hello.now.keys.why, Some(NotKeys::Taken));
    // What was read late does not change what the window goes by.
    case.take(Event::Read(1, kept(None)));
    assert_eq!(case.now().keys.wanted, Some(M));
    case.gone();
    assert_eq!(case.life.hands.reads, [1, 2]);
    // Nor what comes of the first reading after the second window.
    case.take(Event::Read(1, kept(None)));
    assert_eq!(case.now().keys.wanted, Some(M));
    // Not read is not that there is none.
    case.take(Event::Read(2, None));
    assert_eq!(case.now().keys.wanted, Some(M));
    // Nor does a window that did not come up have the settings read again.
    case.life.hands.starts_none = true;
    case.take(Event::Icon(Press::Open));
    case.take(Event::Read(2, kept(None)));
    assert_eq!(case.now().keys.wanted, None);
}

/// The settings say what is done for the history, whoever has read them (SM-REQ-1004).
#[test]
fn the_history_goes_by_the_window_and_without_one_by_what_is_kept() {
    let mut case = Case::new(false, Some(true));
    case.life.begin(Kept::default(), case.at);
    assert_eq!(case.life.hands.history, [Ask::Plan(Plan::default())]);
    case.open();
    let look = Ask::Look { again: false };
    case.says(ToResident::History(look.clone()));
    let told = Told::Held(1, Ok(None));
    case.take(Event::History(told.clone()));
    let open = case.life.hands.open.values().next().unwrap();
    assert_eq!(open.last(), Some(&ToWindow::History(told)));
    case.gone();
    assert!(!case.life.hands.is_seen);
    case.take(Event::Read(1, kept(None)));
    assert_eq!(case.life.hands.history[1..], [look, Ask::Plan(PLAN)]);
    // When they cannot be read it is not known whether it is on.
    case.take(Event::Read(1, None));
    assert_eq!(
        case.life.hands.history.last(),
        Some(&Ask::Plan(Plan::default()))
    );
}

#[test]
fn what_was_given_up_does_not_count_when_the_settings_cannot_be_read() {
    let chooses = |case: &mut Case, keys| {
        case.says(ToResident::Keys {
            number: 1,
            keys: Some(keys),
            anyway: false,
        })
    };
    let mut case = Case::new(false, Some(true));
    let kept = Kept {
        keys: Some(M),
        ..Kept::default()
    };
    case.life.begin(kept, case.at);
    case.open();
    chooses(&mut case, N);
    case.gone();
    assert_eq!(case.life.hands.keys, Some(N));
    case.take(Event::Read(1, None));
    assert_eq!(
        (case.life.hands.keys, case.now().keys.wanted),
        (Some(M), Some(M))
    );
    // One that was kept by the window is the one.
    case.take(Event::Keys);
    chooses(&mut case, N);
    case.says(ToResident::Kept(Some(N)));
    case.gone();
    case.take(Event::Read(2, None));
    assert_eq!(
        (case.life.hands.keys, case.now().keys.wanted),
        (Some(N), Some(N))
    );
}

/// The window was asked for once more as it closed, and there cannot be another one.
#[test]
fn what_was_given_up_does_not_count_when_no_other_window_comes_up() {
    let mut case = Case::opened(true);
    case.says(ToResident::Keys {
        number: 1,
        keys: Some(N),
        anyway: false,
    });
    case.take(Event::Icon(Press::Open));
    case.life.hands.starts_none = true;
    case.gone();
    assert_eq!(case.life.hands.reads, [1]);
    case.take(Event::Read(1, None));
    assert_eq!(
        (case.life.hands.keys, case.life.hands.icon),
        (None, Some(false))
    );
}

#[test]
fn the_settings_are_read_only_for_a_program_that_may_stay() {
    for (elevated, stays) in [(false, None), (false, Some(false)), (true, Some(true))] {
        let mut case = Case::new(elevated, stays);
        case.open();
        case.gone();
        assert!(case.life.is_over() && case.life.hands.reads.is_empty());
    }
    // FinalTools has not answered yet.
    let mut case = Case::opened(false);
    case.says(ToResident::Stay(1, true));
    case.gone();
    assert_eq!(case.life.hands.reads, [1]);
}

#[test]
fn each_choice_to_stay_is_asked_after_the_answer_to_the_one_before() {
    let mut case = Case::opened(false);
    for (number, on) in [(1, true), (2, false), (3, true), (4, false)] {
        case.says(ToResident::Stay(number, on));
    }
    assert_eq!(case.life.hands.asked, [true]);
    assert_eq!((case.now().asked, case.now().heard), (Some(false), 4));
    case.take(Event::Stays(true));
    assert_eq!(case.life.hands.asked, [true, false]);
    assert_eq!(
        case.now().asked,
        Some(false),
        "the last one is not answered yet"
    );
    case.take(Event::Stays(false));
    assert_eq!((case.now().stays, case.now().asked), (Some(false), None));
    assert_eq!(case.life.hands.asked.len(), 2);

    // No answer comes to the first, and then it comes late.
    let mut case = Case::opened(true);
    case.says(ToResident::Stay(1, false));
    case.says(ToResident::Stay(2, true));
    case.after(ANSWER);
    assert_eq!(case.life.hands.asked, [false, true]);
    case.take(Event::Stays(false));
    assert_eq!(case.now().asked, Some(true));
    case.take(Event::Stays(true));
    assert_eq!((case.now().stays, case.now().asked), (Some(true), None));
    // Nobody answers at all.
    case.says(ToResident::Stay(3, false));
    case.after(ANSWER);
    assert_eq!((case.now().stays, case.now().asked), (Some(true), None));
    // That answer comes as nothing is asked, and the next one refuses what was asked after it.
    case.take(Event::Stays(true));
    case.says(ToResident::Stay(4, false));
    assert_eq!(case.now().asked, Some(false));
    case.take(Event::Stays(true));
    assert_eq!((case.now().stays, case.now().asked), (Some(true), None));
}

#[test]
fn answers_that_come_late_are_not_taken_for_the_one_that_is_waited_for() {
    let mut case = Case::opened(false);
    for (number, on) in [(1, true), (2, false)] {
        case.says(ToResident::Stay(number, on));
        case.after(ANSWER);
    }
    case.says(ToResident::Stay(3, true));
    case.gone();
    for (on, asked) in [(true, Some(true)), (false, Some(true)), (true, None)] {
        case.take(Event::Stays(on));
        assert_eq!((case.now().stays, case.now().asked), (Some(on), asked));
        assert!(!case.life.is_over());
    }
    // One that never comes is not waited for either: the next that can only be a later one's tells.
    let mut case = Case::opened(false);
    case.says(ToResident::Stay(1, true));
    case.after(ANSWER);
    case.says(ToResident::Stay(2, false));
    case.take(Event::Stays(false));
    assert_eq!(case.now().asked, None);
}

#[test]
fn settings_that_are_not_read_in_time_do_not_hold_what_was_given_up() {
    let mut case = Case::new(false, Some(true));
    case.life.begin(kept(Some(M)).unwrap(), case.at);
    case.open();
    case.says(ToResident::Keys {
        number: 1,
        keys: Some(N),
        anyway: false,
    });
    case.gone();
    assert_eq!(case.life.hands.keys, Some(N));
    case.after(ANSWER);
    assert_eq!(case.life.hands.keys, Some(M));
    // They are what they are when they come, but not once there was another window.
    case.take(Event::Read(1, kept(Some(N))));
    assert_eq!(case.life.hands.keys, Some(N));
    case.take(Event::Keys);
    case.take(Event::Read(1, kept(None)));
    case.gone();
    case.take(Event::Read(1, kept(None)));
    assert_eq!(case.life.hands.keys, Some(N));
}

#[test]
fn started_with_finaltools_it_has_an_icon_and_no_window() {
    let mut case = Case::new(false, Some(true));
    case.life.begin(
        Kept {
            keys: Some(M),
            ..Kept::default()
        },
        case.at,
    );
    case.look();
    assert_eq!(
        (case.life.hands.icon, case.life.hands.keys),
        (Some(false), Some(M))
    );
    assert!(case.life.hands.hellos.is_empty() && !case.life.is_over());
    // Turned off in FinalTools itself.
    case.take(Event::Stays(false));
    assert!(case.life.is_over());
}

/// SM-EDGE-912, and the fourth of the automatic checks of 09: after each step there is a way in or no program.
#[test]
fn whatever_happens_there_is_a_way_in_or_no_program() {
    // The same numbers each time.
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = |of: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % of
    };
    for _ in 0..500 {
        let mut case = Case::opened(false);
        for _ in 0..100 {
            if case.life.is_over() {
                case = Case::opened(next(2) == 0);
            }
            let is_open = !case.life.hands.open.is_empty();
            match next(12) {
                0 | 1 if is_open => {
                    let on = next(2) == 0;
                    case.says(ToResident::Stay(1, on));
                    if next(4) > 0 {
                        case.take(Event::Stays(on));
                    }
                }
                2 | 3 if is_open => case.gone(),
                4 => case.take(Event::Icon(Press::Open)),
                5 => case.take(Event::Keys),
                6 => {
                    case.life.hands.no_taskbar ^= true;
                    if !case.life.hands.no_taskbar {
                        case.life.hands.icon = None;
                        case.take(Event::Taskbar);
                    }
                }
                7 => case.life.hands.icons_fail ^= true,
                8 if next(4) == 0 => case.take(Event::Icon(Press::End)),
                9 => {
                    if let Some((number, _)) = case.life.window.as_ref().and_then(|w| w.shows) {
                        case.says(ToResident::Shown(number));
                    }
                }
                _ => case.after(Duration::from_secs(next(90))),
            }
            // The process of a window that was ended is gone soon.
            if case.life.end != End::No && is_open {
                case.after(CLOSES);
                case.gone();
            }
            case.after(Duration::from_secs(5));
        }
        let hands = &case.life.hands;
        assert!(hands.open.len() <= 1);
    }
}
