//! A person with a keyboard at a window that is not on the screen.

use std::sync::Mutex;

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::*;
use crate::disk::tests::Temp;
use crate::disk::Folder;
use crate::stats::day::Count;
use crate::status::{Appearance, Today};

pub struct Stage {
    temp: Temp,
    /// What the window said to the other process.
    said: Arc<Mutex<Vec<ToResident>>>,
}

/// As it is once the person has agreed.
pub fn agreed(state: State) -> Now {
    Now {
        state,
        stays: Some(true),
        ..Now::default()
    }
}

impl Stage {
    pub fn new() -> Stage {
        Stage {
            temp: Temp::new(),
            said: Arc::default(),
        }
    }

    /// What it said since this was last asked.
    pub fn said(&self) -> Vec<ToResident> {
        let mut all = std::mem::take(&mut *self.said.lock().unwrap());
        // That comes with the second frame, whatever the person does.
        all.retain(|s| *s != ToResident::Seen);
        all
    }

    pub fn start<'a>(
        &self,
        now: Now,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Shell>, &'a mut VisualTestContext) {
        cx.executor().allow_parking();
        cx.update(crate::app::bind);
        let said = self.said.clone();
        let start = Start {
            leaving: Arc::new(Leaving::new(Folder::new(&self.temp.0))),
            mail: Mail::default(),
            look: Look {
                dark: false,
                contrast: None,
                text: 1.,
            },
            build: 26100,
            private: false,
            shown_as: "data".into(),
            frame: None,
            way: Way::new(move |what| said.lock().unwrap().push(what)),
            hello: Hello { behind: false, now },
        };
        let (shell, cx) = cx.add_window_view(|window, cx| Shell::new(start, window, cx));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (shell, cx)
    }
}

fn tell(shell: &Entity<Shell>, cx: &mut VisualTestContext, now: Now) {
    let letter = Letter::Resident(Box::new(ToWindow::Now(now)));
    shell.update_in(cx, |s, window, cx| s.take(letter, window, cx));
    cx.run_until_parked();
}

/// Whether it comes to be so. Other threads and the disk take their time on a computer that is busy with something else:
/// only what never comes is waited for that long.
pub fn in_time(mut is: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(30);
    while !is() {
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

/// Answers come from another thread.
#[track_caller]
pub fn until(shell: &Entity<Shell>, cx: &mut VisualTestContext, is: impl Fn(&Shell) -> bool) {
    let comes = in_time(|| {
        cx.run_until_parked();
        shell.update(cx, |s, _| is(s))
    });
    assert!(comes, "it did not come");
}

pub fn at(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    let at = cx.update(|window, cx| shell.read(cx).controls.borrow().focused(window));
    at.map(|a| a.to_string()).unwrap_or_default()
}

/// Goes there with the keyboard alone.
#[track_caller]
pub fn tab_to(shell: &Entity<Shell>, cx: &mut VisualTestContext, name: &str) {
    for _ in 0..160 {
        if at(shell, cx) == name {
            return;
        }
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
    }
    let (page, all) = shell.update(cx, |s, _| (s.page, s.controls.borrow().names()));
    panic!("the keyboard does not come to {name}: on {page:?} are {all:?}");
}

/// Down and up: a button counts when the key is let go.
pub fn key(cx: &mut VisualTestContext, name: &'static str) {
    cx.simulate_keystrokes(name);
    cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse(name).unwrap(),
    });
    cx.run_until_parked();
}

pub fn press(shell: &Entity<Shell>, cx: &mut VisualTestContext, name: &str) {
    tab_to(shell, cx, name);
    key(cx, "enter");
}

pub(super) fn asks(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Question> {
    shell.update(cx, |s, _| s.asking.as_ref().map(|a| a.question.clone()))
}

pub fn wait(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    drawn(shell, cx);
    std::thread::sleep(READY + Duration::from_millis(20));
}

/// The screen asks for two frames: with the second the first is there.
pub fn frames(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
}

#[track_caller]
pub fn drawn(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    frames(cx);
    assert!(shell.update(cx, |s, _| s
        .asking
        .as_ref()
        .is_some_and(|a| a.ready.is_some())));
}

/// All that a screen reader has of the window in English, of which nothing may be Chinese.
pub fn in_english(cx: &mut VisualTestContext) -> String {
    let tree = words_there(cx);
    let chinese: Vec<_> = tree.lines().filter(|l| lang::has_chinese(l)).collect();
    assert!(chinese.is_empty(), "{chinese:#?}");
    tree
}

/// All that a screen reader could say of the window.
fn words_there(cx: &mut VisualTestContext) -> String {
    cx.simulate_accessibility_activation();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let tree = cx.update(|window, _| window.debug_a11y_tree_json());
    tree.expect("somebody listens")
}

/// Nothing is agreed to by going round with the keyboard, and what was chosen with it goes with the answer (AS-REQ-103).
#[gpui::test]
fn the_first_page_asks_and_takes_either_answer(cx: &mut TestAppContext) {
    let first = Now {
        welcome: true,
        stays: Some(false),
        ..Now::default()
    };
    let stage = Stage::new();
    let (shell, cx) = stage.start(first.clone(), cx);
    let names = shell.update(cx, |s, _| s.controls.borrow().names());
    assert!(!names.iter().any(|n| n == "switch"), "{names:?}");
    (0..30).for_each(|_| key(cx, "tab"));
    assert_eq!(stage.said(), []);
    press(&shell, cx, "start");
    assert_eq!(stage.said(), [ToResident::Start { with_host: false }]);
    press(&shell, cx, "with-host");
    assert_eq!(stage.said(), [], "it is only chosen");
    press(&shell, cx, "start");
    assert_eq!(stage.said(), [ToResident::Start { with_host: true }]);
    press(&shell, cx, "not-now");
    assert_eq!(stage.said(), [ToResident::NotNow]);
    // It can also be read what the program does before that is answered, and that page is then still there.
    press(&shell, cx, "page-privacy");
    press(&shell, cx, "page-overview");
    tab_to(&shell, cx, "start");
    // What was last chosen counts, wherever that was.
    press(&shell, cx, "page-settings");
    press(&shell, cx, "with-host");
    let on = stage.said();
    press(&shell, cx, "page-overview");
    press(&shell, cx, "start");
    let ToResident::WithHost(with_host) = on[0] else {
        panic!("{on:?}");
    };
    assert_eq!(stage.said(), [ToResident::Start { with_host }]);
    let mut now = first;
    now.settings.with_host = with_host;
    tell(&shell, cx, now);
    press(&shell, cx, "page-settings");
    press(&shell, cx, "with-host");
    press(&shell, cx, "page-overview");
    stage.said();
    press(&shell, cx, "start");
    let with_host = !with_host;
    assert_eq!(stage.said(), [ToResident::Start { with_host }]);
}

#[gpui::test]
fn the_state_and_its_button_are_on_every_page(cx: &mut TestAppContext) {
    for (state, does) in [
        (State::NotStarted, ToResident::Continue),
        (State::Recording, ToResident::Pause),
        (State::Paused, ToResident::Continue),
        (State::Unable, ToResident::Pause),
    ] {
        let stage = Stage::new();
        let (shell, cx) = stage.start(agreed(state), cx);
        for page in PAGES {
            press(&shell, cx, page.key());
            assert_eq!(shell.update(cx, |s, _| s.page), page);
            press(&shell, cx, "switch");
            assert_eq!(stage.said(), [does]);
            press(&shell, cx, "end");
            assert_eq!(stage.said(), [ToResident::End]);
        }
    }
}

#[gpui::test]
fn what_is_told_can_be_answered_and_comes_again(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(
        Now {
            problems: vec![Problem::StateUnread, Problem::SettingsUnread],
            broken: Some(Broken {
                from: Some(0),
                to: 60_000,
                recorded: true,
            }),
            stays: Some(false),
            ..agreed(State::Paused)
        },
        cx,
    );
    for (name, says) in [
        ("state-unread-continue", ToResident::Continue),
        ("state-unread-keep-paused", ToResident::Pause),
        ("broken-dismiss", ToResident::Read),
        ("stays-allow", ToResident::Stay),
    ] {
        press(&shell, cx, name);
        assert_eq!(stage.said(), [says], "{name}");
    }
    let keys = |cx: &mut VisualTestContext| {
        shell.update(cx, |s, _| {
            s.notices().iter().map(|n| n.key).collect::<Vec<_>>()
        })
    };
    press(&shell, cx, "settings-unread-dismiss");
    press(&shell, cx, "stays-dismiss");
    assert_eq!(keys(cx), ["state-unread", "broken"]);
    // Once it was over it is something new.
    tell(&shell, cx, agreed(State::Paused));
    assert!(keys(cx).is_empty());
    let now = Now {
        problems: vec![Problem::SettingsUnread],
        ..agreed(State::Paused)
    };
    tell(&shell, cx, now);
    assert_eq!(keys(cx), ["settings-unread"]);
    // So is that it will end with its window.
    for (stays, is_told) in [(false, true), (true, false), (false, true)] {
        let now = Now {
            stays: Some(stays),
            ..agreed(State::Paused)
        };
        tell(&shell, cx, now);
        assert_eq!(keys(cx) == ["stays"], is_told, "{stays}");
        if is_told {
            press(&shell, cx, "stays-dismiss");
            assert!(keys(cx).is_empty());
        }
    }
}

/// Who cannot see the sign hears that it is another one (AS-REQ-139).
#[gpui::test]
fn another_state_is_read_out(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(agreed(State::Recording), cx);
    tell(&shell, cx, agreed(State::Paused));
    let said = shell.update(cx, |s, _| s.aloud.said().to_string());
    let state = words::PAUSED.text();
    assert_eq!(said, words::STATE_IS.with(&[&state]).to_string());
}

#[gpui::test]
fn what_is_over_is_not_left_to_be_read_out(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(agreed(State::Recording), cx);
    // Nothing is read out of its own accord before that.
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    let mut now = agreed(State::Recording);
    now.problems = vec![Problem::StateNotSaved];
    tell(&shell, cx, now);
    let of = words::STATE_NOT_SAVED.text();
    let said = |cx: &mut VisualTestContext| shell.update(cx, |s, _| s.aloud.said().to_string());
    assert!(said(cx).contains(&*of));
    cx.executor().advance_clock(NEWS_STAY * 2);
    cx.run_until_parked();
    assert!(said(cx).contains(&*of));
    tell(&shell, cx, agreed(State::Recording));
    assert_eq!(said(cx), "");
}

#[gpui::test]
fn the_settings_are_asked_for(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(
        Now {
            stays: Some(false),
            ..agreed(State::Recording)
        },
        cx,
    );
    press(&shell, cx, "page-settings");
    for (name, says) in [
        ("with-host", ToResident::WithHost(true)),
        ("allow", ToResident::Stay),
        ("appearance-dark", ToResident::Appearance(Appearance::Dark)),
    ] {
        press(&shell, cx, name);
        assert_eq!(stage.said(), [says], "{name}");
    }
    assert!(
        !shell.update(cx, |s, _| s.colors().dark),
        "not before it is so"
    );
    let mut now = agreed(State::Recording);
    now.settings.appearance = Appearance::Dark;
    tell(&shell, cx, now);
    assert!(shell.update(cx, |s, _| s.colors().dark));
}

fn damaged(copies: &[u64]) -> Now {
    let of = |number: &u64| Copied {
        number: *number,
        made: *number as i64 * 86_400_000,
        days: *number,
        keys: 1,
        clicks: 20,
        used: 3_700,
    };
    let mut now = agreed(State::Unable);
    now.problems = vec![Problem::StatsDamaged];
    now.stats.choice = Some(Choice {
        copies: copies.iter().map(of).collect(),
        failed: false,
    });
    now
}

/// AS-REQ-218, 219, AS-EDGE-209: what there is to choose, and nothing is done before that is confirmed.
#[gpui::test]
fn what_becomes_of_what_cannot_be_used_is_chosen(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(damaged(&[9, 5]), cx);
    let does = |cx: &mut VisualTestContext| {
        shell.update(cx, |s, _| {
            s.notices()
                .iter()
                .flat_map(|n| n.does)
                .copied()
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(does(cx), [Does::UseCopy, Does::StartAnew, Does::Later]);
    press(&shell, cx, "stats-damaged-later");
    assert_eq!(does(cx), [Does::Choose]);
    press(&shell, cx, "stats-damaged-choose");

    press(&shell, cx, "stats-damaged-use-copy");
    let question = |cx: &mut VisualTestContext| asks(&shell, cx);
    assert!(matches!(question(cx), Some(Question::UseCopy(all, 9)) if all.len() == 2));
    assert_eq!(at(&shell, cx), controls::CANCEL);
    key(cx, "enter");
    assert_eq!((question(cx), stage.said()), (None, vec![]));
    press(&shell, cx, "stats-damaged-use-copy");
    press(&shell, cx, "copy-5");
    assert!(matches!(question(cx), Some(Question::UseCopy(_, 5))));
    wait(&shell, cx);
    press(&shell, cx, controls::CONFIRM);
    assert_eq!(stage.said(), [ToResident::Choose(Some(5))]);

    press(&shell, cx, "stats-damaged-start-anew");
    wait(&shell, cx);
    press(&shell, cx, controls::CONFIRM);
    assert_eq!(stage.said(), [ToResident::Choose(None)]);

    // What was to be chosen from is there no more: nor is the question.
    press(&shell, cx, "stats-damaged-start-anew");
    tell(&shell, cx, agreed(State::Recording));
    assert_eq!((question(cx), stage.said()), (None, vec![]));
    tell(&shell, cx, damaged(&[]));
    assert_eq!(does(cx), [Does::StartAnew, Does::Later]);
}

/// AS-REQ-213.
#[gpui::test]
fn who_would_lose_something_is_asked_and_goes_on_by_default(cx: &mut TestAppContext) {
    let leaves = |from| {
        let mut now = agreed(State::Recording);
        now.leaves = Some((from, 120_000));
        now
    };
    let stage = Stage::new();
    // Also where the window comes up for it.
    let (shell, cx) = stage.start(leaves(0), cx);
    for by in ["enter", "escape"] {
        tell(&shell, cx, leaves(0));
        assert_eq!(asks(&shell, cx), Some(Question::Leave((0, 120_000))));
        assert_eq!(at(&shell, cx), controls::CANCEL);
        key(cx, by);
        assert_eq!(asks(&shell, cx), None);
        assert_eq!(stage.said(), [ToResident::Return], "{by}");
        tell(&shell, cx, agreed(State::Recording));
        assert_eq!(asks(&shell, cx), None);
    }
    tell(&shell, cx, leaves(0));
    press(&shell, cx, controls::CONFIRM);
    assert_eq!(stage.said(), [], "too early");
    wait(&shell, cx);
    press(&shell, cx, controls::CONFIRM);
    assert_eq!(stage.said(), [ToResident::Abandon]);
    // It was saved after all.
    tell(&shell, cx, leaves(60_000));
    assert!(asks(&shell, cx).is_some());
    tell(&shell, cx, agreed(State::Recording));
    assert_eq!((asks(&shell, cx), stage.said()), (None, vec![]));
}

#[gpui::test]
fn what_is_told_of_the_statistics_is_answered(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let mut now = agreed(State::Recording);
    now.problems = vec![Problem::StatsNotSaved, Problem::ClockDoubt];
    now.lost = Some((0, 60_000));
    now.stats.kept = Some("kept-1".into());
    now.stats.unsaved = Some(60_000);
    now.stats.why = Some(Failure::Full);
    let (shell, cx) = stage.start(now, cx);
    let all = shell.update(cx, |s, _| {
        let all = s.notices();
        all.iter()
            .map(|n| n.whole().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    });
    for part in [&*words::WHY_FULL.text(), &when(60_000), "data\\kept-1"] {
        assert!(all.contains(part), "{part}: {all}");
    }
    for (name, says) in [
        ("clock-doubt-clock-is-right", ToResident::ClockIsRight),
        ("lost-dismiss", ToResident::ReadLost),
        ("kept-dismiss", ToResident::ReadKept),
    ] {
        press(&shell, cx, name);
        assert_eq!(stage.said(), [says]);
    }
}

/// The answer that changes nothing is where the keyboard is, and the other one does not count at once (AS-SAFE-03).
#[gpui::test]
fn what_is_asked_is_not_done_by_mistake(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(agreed(State::Paused), cx);
    press(&shell, cx, "page-settings");
    for by in ["enter", "escape"] {
        press(&shell, cx, "log-clear");
        assert_eq!(asks(&shell, cx), Some(Question::ClearLog));
        assert_eq!(at(&shell, cx), controls::CANCEL);
        key(cx, by);
        assert_eq!(asks(&shell, cx), None);
        assert_eq!(at(&shell, cx), "log-clear");
    }
    press(&shell, cx, "log-clear");
    drawn(&shell, cx);
    press(&shell, cx, controls::CONFIRM);
    assert_eq!(asks(&shell, cx), Some(Question::ClearLog), "too early");
    wait(&shell, cx);
    press(&shell, cx, controls::CONFIRM);
    assert_eq!(asks(&shell, cx), None);
    // Nothing behind a question is reached meanwhile.
    press(&shell, cx, "log-clear");
    for _ in 0..6 {
        key(cx, "tab");
        let at = at(&shell, cx);
        assert!(
            [controls::CANCEL, controls::CONFIRM].contains(&&*at),
            "{at}"
        );
    }
}

/// All of it is shown before it is copied, and no name of anything of the person's is in it (AS-REQ-126).
#[gpui::test]
fn the_information_for_a_report_is_shown_first(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(
        Now {
            problems: vec![Problem::NoKeyboard, Problem::NoIcon],
            ..agreed(State::Unable)
        },
        cx,
    );
    press(&shell, cx, "page-settings");
    press(&shell, cx, "info-copy");
    until(&shell, cx, |s| s.asking.is_some());
    let Some(Question::CopyInfo(text)) = asks(&shell, cx) else {
        panic!("another question");
    };
    assert!(text.contains("26100") && text.contains("17 7"), "{text}");
    // Each line is known, whatever the account and the computer are called.
    let line = |what: Word, is: &str| words::INFO_LINE.with(&[&what.text(), is]).to_string();
    let (on, off) = (words::ON.text(), words::OFF.text());
    let known = [
        words::INFO_PROGRAM
            .with(&[env!("CARGO_PKG_VERSION"), "26100"])
            .to_string(),
        line(words::INFO_STATE, &words::of_state(State::Unable).text()),
        line(words::INFO_PROBLEMS, "17 7"),
        line(words::WITH_HOST, &off),
        line(words::BACKGROUND, &on),
    ];
    let lines: Vec<_> = text.lines().collect();
    let (own, log) = lines.split_at(known.len());
    assert_eq!(own, known);
    // Other tests of this process may have begun a log.
    let numbers: Vec<_> = log[0]
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .filter(|n| !n.is_empty())
        .collect();
    let is_known = match numbers[..] {
        [files, size] => ["B", "KB", "MB"].iter().any(|unit| {
            let size = format!("{size} {unit}");
            words::INFO_LOG.with(&[files, &size]) == log[0]
        }),
        _ => words::INFO_NO_LOG.text() == log[0],
    };
    assert!(is_known, "{text}");
    assert!(
        log[1..].iter().all(|l| crate::diagnostics::is_line(l)),
        "{text}"
    );
}

/// What was put together in the language that was there before is neither shown nor copied.
#[gpui::test]
fn the_information_is_in_the_language_there_is(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(agreed(State::Recording), cx);
    shell.update_in(cx, |s, window, cx| {
        s.collect_info();
        let old = s.info_by.unwrap();
        s.in_another_language(window, cx);
        s.take(Letter::Info(old, "old".into()), window, cx);
        assert!(s.asking.is_none());
    });
    until(&shell, cx, |s| s.asking.is_some());
    let Some(Question::CopyInfo(text)) = asks(&shell, cx) else {
        panic!("another question");
    };
    assert!(text.contains("26100"), "{text}");
}

/// What comes late neither takes the place of what the person is at, nor says how things were before.
#[gpui::test]
fn an_answer_that_comes_late_changes_nothing(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(agreed(State::Recording), cx);
    until(&shell, cx, |s| s.log.is_some());
    shell.update_in(cx, |s, window, cx| {
        for goes_on in [
            (|s, window, cx| s.ask(Question::ClearLog, window, cx))
                as fn(&mut Shell, &mut Window, &mut Context<Shell>),
            |s, window, cx| s.go(Page::Privacy, window, cx),
        ] {
            s.settle(window, cx);
            s.collect_info();
            let late = s.info_by.unwrap();
            goes_on(s, window, cx);
            let before = s.asking.as_ref().map(|a| a.question.clone());
            s.take(Letter::Info(late, "late".into()), window, cx);
            assert_eq!(s.asking.as_ref().map(|a| a.question.clone()), before);
        }
        s.read_log();
        let late = s.log_by.unwrap();
        s.read_log();
        let now = Summary { files: 1, bytes: 2 };
        s.take(
            Letter::Log(s.log_by.unwrap(), Some(now.clone())),
            window,
            cx,
        );
        let old = Summary { files: 9, bytes: 9 };
        s.take(Letter::Log(late, Some(old)), window, cx);
        assert_eq!(s.log, Some(Some(now)));
    });
}

/// What was done on one page is not there any more on another, for nobody.
#[gpui::test]
fn what_was_done_is_not_read_out_on_another_page(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(agreed(State::Recording), cx);
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    shell.update(cx, |s, cx| {
        s.is_done(words::INFO_COPIED);
        s.read_out(cx);
    });
    let said = |cx: &mut VisualTestContext| shell.update(cx, |s, _| s.aloud.said().to_string());
    assert!(said(cx).contains(&*words::INFO_COPIED.text()));
    cx.executor().advance_clock(NEWS_STAY * 2);
    cx.run_until_parked();
    shell.update_in(cx, |s, window, cx| s.go(Page::Privacy, window, cx));
    assert_eq!(said(cx), "");

    // The same once more is something new, though nobody has dismissed what was said of the one before. Another program only sees
    // that by another text.
    let mut before = String::new();
    for _ in 0..3 {
        shell.update(cx, |s, cx| {
            s.is_done(words::INFO_COPIED);
            s.read_out(cx);
        });
        let now = said(cx);
        assert_eq!(now.trim_end(), &*words::INFO_COPIED.text());
        assert_ne!(now, before);
        before = now;
        cx.executor().advance_clock(NEWS_STAY * 2);
        cx.run_until_parked();
    }

    // What is done by then is not told of either, and how much there is of the log is asked for all the same.
    for (stays, done) in [(false, None), (true, Some(words::LOG_CLEARED.text()))] {
        let found = shell.update_in(cx, |s, window, cx| {
            s.go(Page::Settings, window, cx);
            let number = s.seeks();
            s.clear_by = Some(number);
            if !stays {
                s.go(Page::Privacy, window, cx);
            }
            let before = s.log_by;
            s.take(Letter::LogCleared(number, true), window, cx);
            assert_ne!(s.log_by, before);
            s.done.as_ref().map(|d| d.text())
        });
        assert_eq!(found, done);
    }
}

/// AS-REQ-103: whoever cannot read what is recorded is not asked about it.
#[gpui::test]
fn without_the_first_page_there_is_no_answer_to_it(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let first = Now {
        welcome: true,
        ..Now::default()
    };
    let (shell, cx) = stage.start(first, cx);
    let has = |cx: &mut VisualTestContext, name: &str| {
        cx.run_until_parked();
        let all = shell.update(cx, |s, _| s.controls.borrow().names());
        all.iter().any(|n| *n == name)
    };
    assert!(has(cx, "start") && has(cx, "not-now"));
    shell.update(cx, |s, cx| {
        s.broke(Page::Overview);
        cx.notify();
    });
    assert!(!has(cx, "start") && !has(cx, "switch"));
    shell.update(cx, |s, cx| s.retry_page(Page::Overview, cx));
    assert!(has(cx, "start"));
    // Called from the icon it is there, whatever page was looked at.
    press(&shell, cx, "page-privacy");
    assert!(!has(cx, "start"));
    let show = Letter::Resident(Box::new(ToWindow::Show(1)));
    shell.update_in(cx, |s, window, cx| s.take(show, window, cx));
    assert!(has(cx, "start"));
}

/// Without an icon nobody would know that it goes on: the window stays in the taskbar instead (AS-EDGE-107).
#[gpui::test]
fn the_window_stays_where_there_is_no_icon(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(agreed(State::Recording), cx);
    let closes = |cx: &mut VisualTestContext, now: Now| {
        tell(&shell, cx, now);
        shell.update_in(cx, |s, window, _| s.may_close(window))
    };
    let no_icon = |now: Now| Now {
        problems: vec![Problem::NoIcon],
        ..now
    };
    assert!(closes(cx, agreed(State::Recording)));
    assert_eq!(stage.said(), [ToResident::Closes]);
    assert!(closes(cx, no_icon(agreed(State::NotStarted))));
    assert_eq!(stage.said(), [ToResident::Closes]);
    let now = no_icon(agreed(State::Recording));
    assert_eq!(now.stays, Some(true));
    assert!(!closes(cx, now.clone()), "nothing else says so");
    assert_eq!(stage.said(), []);
    assert!(closes(cx, Now { stays: None, ..now }), "it ends with it");
    assert_eq!(stage.said(), [ToResident::Closes]);
}

/// Text of twice the size in the smallest window: everything is reached, and is in sight when it is (AS-EDGE-116).
#[gpui::test]
fn everything_is_reached_in_a_small_window_with_large_text(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let first = Now {
        welcome: true,
        ..Now::default()
    };
    let (shell, cx) = stage.start(first, cx);
    let (wide, high) = crate::app::LEAST;
    cx.simulate_resize(gpui::size(px(wide), px(high)));
    shell.update_in(cx, |s, window, _| {
        s.look.text = 2.25;
        s.dress(window);
    });
    for page in PAGES {
        press(&shell, cx, page.key());
        let names = shell.update(cx, |s, _| s.controls.borrow().names());
        for name in names
            .iter()
            .filter(|n| *n != "page" && *n != controls::NOTICES)
        {
            tab_to(&shell, cx, name);
            shell.update_in(cx, |s, window, cx| s.reveal(window, cx));
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
            let place = shell.update(cx, |s, _| s.controls.borrow().place_of(name));
            let is_in = place.left() >= px(0.)
                && place.right() <= px(wide)
                && place.top() >= px(0.)
                && place.bottom() <= px(high);
            assert!(is_in, "{page:?} {name}: {place:?}");
        }
    }
}

/// AS-REQ-109, 111: also where there is hardly any room, whether it is recorded is in sight, and what changes that.
#[gpui::test]
fn the_state_is_in_sight_wherever_a_page_was_scrolled_to(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(agreed(State::Recording), cx);
    let (wide, high) = crate::app::LEAST;
    cx.simulate_resize(gpui::size(px(wide), px(high)));
    for (language, text) in [
        (lang::Lang::Zh, 1.),
        (lang::Lang::Zh, 2.25),
        (lang::Lang::En, 2.25),
    ] {
        lang::with(language, || {
            shell.update_in(cx, |s, window, _| {
                s.look.text = text;
                s.dress(window);
            });
            for state in State::ALL {
                tell(&shell, cx, agreed(state));
                for page in PAGES {
                    press(&shell, cx, page.key());
                    shell.update_in(cx, |s, window, cx| s.scroll(|_| px(-1e6), window, cx));
                    cx.run_until_parked();
                    let (at, view) = shell.update(cx, |s, _| {
                        let at = s.controls.borrow().place_of("switch");
                        (at, s.page_scroll.bounds())
                    });
                    let what = format!("{language:?} {text} {state:?} {page:?}: {at:?} {view:?}");
                    assert!(at.top() >= px(0.) && at.bottom() <= view.top(), "{what}");
                    assert!(at.left() >= px(0.) && at.right() <= px(wide), "{what}");
                    assert!(view.size.height >= px(90.), "{what}");
                }
            }
        });
    }
}

/// AS-REQ-315, 320: what was counted today, and of how much time it could not be.
#[gpui::test]
fn the_numbers_of_today_are_on_the_first_page(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(agreed(State::Recording), cx);
    let title = words::DISTANCE_TODAY.text();
    assert!(!words_there(cx).contains(&*title), "nobody knows yet");
    let mut now = agreed(State::Recording);
    let mut today = Today::default();
    for (count, many) in [
        (Count::Keys, 12_345),
        (Count::Left, 1_000),
        (Count::Back, 2),
        (Count::ScrollDown, 60),
        (Count::ScrollUp, 3 * 120),
        (Count::Distance, 1_234_567_000),
    ] {
        today.counts.more(count, many);
    }
    now.today = Some(Box::new(today));
    tell(&shell, cx, now.clone());
    let there = words_there(cx);
    for is in [
        "12,345".into(),
        "1,002".into(),
        words::CLICKS_ARE.with(&["1,000", "0", "0", "2", "0"]),
        words::NOTCHES.with(&["3.5"]),
        words::SCROLLS_ARE.with(&["3", "0.5", "0", "0"]),
        words::KILOMETRES.with(&["1.2"]),
        words::DISTANCE_TODAY.text(),
    ] {
        assert!(there.contains(&*is), "{is}: {there}");
    }
    assert!(!there.contains(&*words::UNHEARD.text()));
    today.no_keyboard = 2;
    now.today = Some(Box::new(today));
    tell(&shell, cx, now);
    let there = words_there(cx);
    assert!(there.contains(&*words::UNHEARD_KEYBOARD.with(&["2"])));
    assert!(there.contains(&*words::UNHEARD_IS.text()) && there.contains("12,345"));
    let none = words::UNHEARD_MOUSE.with(&["0"]);
    assert!(!there.contains(&*none), "{there}");
}

/// AS-REQ-605: what is little is not nothing.
#[test]
fn numbers_are_written_as_they_are() {
    assert_eq!([0, 999, 1000].map(grouped), ["0", "999", "1,000"]);
    assert_eq!(grouped(u64::MAX), "18,446,744,073,709,551,615");
    assert_eq!(
        [0, 1, 12, 120, 1_200_060].map(|n| parts(n, 120)),
        ["0", "<0.1", "0.1", "1", "10,000.5"]
    );
    assert_eq!(distance(40_000), words::METRES.with(&["<0.1"]));
    assert_eq!(distance(999_999_999), words::METRES.with(&["999.9"]));
    assert_eq!(distance(1_000_000_000), words::KILOMETRES.with(&["1"]));
}

#[gpui::test]
fn all_of_it_is_in_english(cx: &mut TestAppContext) {
    lang::with(lang::Lang::En, || {
        let stage = Stage::new();
        let first = Now {
            welcome: true,
            problems: Problem::ALL.into(),
            broken: Some(Broken {
                from: None,
                to: 0,
                recorded: true,
            }),
            ..Now::default()
        };
        let (shell, cx) = stage.start(first, cx);
        assert!(in_english(cx).contains("Before You Start"));
        for state in State::ALL {
            let today = Today {
                no_keyboard: 1,
                no_mouse: 2,
                ..Today::default()
            };
            let now = Now {
                today: Some(Box::new(today)),
                ..agreed(state)
            };
            tell(&shell, cx, now);
            for page in PAGES {
                press(&shell, cx, page.key());
                let all = in_english(cx);
                assert!(all.contains("Status: ") && !all.contains("{}"), "{all}");
            }
        }
        press(&shell, cx, "page-settings");
        press(&shell, cx, "log-clear");
        assert!(in_english(cx).contains("Clear the diagnostic log?"));
        key(cx, "escape");
        for (name, asks) in [
            ("use-copy", "20 clicks, 1 hr 1 min"),
            ("start-anew", "Start over?"),
        ] {
            tell(&shell, cx, damaged(&[9, 1]));
            press(&shell, cx, &format!("stats-damaged-{name}"));
            assert!(in_english(cx).contains(asks), "{name}");
            key(cx, "escape");
        }
        let mut now = agreed(State::Recording);
        now.leaves = Some((0, 60_000));
        tell(&shell, cx, now);
        assert!(in_english(cx).contains("Quit anyway?"));
    });
}

/// The words of what is there go over to another language while it is used.
#[gpui::test]
fn another_language_comes_at_once(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(agreed(State::Paused), cx);
    shell.update_in(cx, |s, window, cx| {
        s.is_done(words::INFO_COPIED);
        s.ask(Question::CopyInfo("中文".into()), window, cx);
    });
    lang::with(lang::Lang::En, || {
        // The letter itself would have all tests of this process in English.
        shell.update_in(cx, |s, window, cx| {
            s.in_another_language(window, cx);
            cx.notify();
        });
        assert_eq!(asks(&shell, cx), None, "its text is in the other one");
        let done = shell.update(cx, |s, _| s.done.as_ref().map(|d| d.text()));
        assert_eq!(done, Some(words::INFO_COPIED.text()));
        in_english(cx);
    });
}
