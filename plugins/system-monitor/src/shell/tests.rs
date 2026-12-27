//! A person with a keyboard at a window that is not on the screen.

use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::*;
use crate::disk::tests::Temp;
use crate::disk::{Folder, Step};
use crate::running::Process;
use crate::settings::keeper::Keeper;
use crate::settings::store::{Store, FILE, KEPT};
use crate::settings::{Changes, INTERVAL};

struct Stage {
    temp: Temp,
    is_full: Arc<AtomicBool>,
}

const OWN: Process = Process { id: 7, began: 7 };

impl Stage {
    fn new() -> Stage {
        Stage {
            temp: Temp::new(),
            is_full: Arc::default(),
        }
    }

    fn folder(&self) -> Folder {
        let is_full = self.is_full.clone();
        Folder::with_fault(&self.temp.0, move |step, name| {
            (step == Step::Write && name == FILE && is_full.load(Ordering::Relaxed))
                .then(|| std::io::Error::from_raw_os_error(112))
        })
    }

    /// The settings as the next start has them.
    fn saved(&self) -> Vec<usize> {
        match Store::open(self.folder(), &ITEMS, false).state() {
            State::Ready(ready) => ready.values,
            other => panic!("{other:?}"),
        }
    }

    fn start<'a>(&self, cx: &'a mut TestAppContext) -> (Entity<Shell>, &'a mut VisualTestContext) {
        self.start_with(cx, |_| ())
    }

    fn start_with<'a>(
        &self,
        cx: &'a mut TestAppContext,
        other: impl FnOnce(&mut Start),
    ) -> (Entity<Shell>, &'a mut VisualTestContext) {
        cx.executor().allow_parking();
        cx.update(crate::app::bind);
        let mail: Mail<Letter> = Mail::default();
        let (to, of) = (mail.clone(), self.folder());
        let state = Store::open(self.folder(), &ITEMS, false).state();
        let keeper = Keeper::start(
            move || Store::open(of, &ITEMS, false),
            move |a| to.send(Letter::Keeper(a)),
        );
        let ending = Arc::new(Ending::new(self.folder(), keeper, OWN, None));
        ending.mark();
        let mut start = Start {
            settings: Settings::new(&ITEMS, state),
            ending,
            mail,
            before: Before::Well,
            look: Look {
                dark: false,
                contrast: None,
                text: 1.,
            },
            elevated: false,
            build: 26100,
            shown_as: "data".into(),
            frame: Some(Frame {
                area: Place::default(),
                maximized: false,
                page: Page::Settings.key().into(),
            }),
        };
        other(&mut start);
        let (shell, cx) = cx.add_window_view(|window, cx| Shell::new(start, window, cx));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (shell, cx)
    }
}

/// Answers come from another thread.
fn until(shell: &Entity<Shell>, cx: &mut VisualTestContext, is: impl Fn(&Shell) -> bool) {
    for _ in 0..1000 {
        cx.run_until_parked();
        if shell.update(cx, |s, _| is(s)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("it did not come");
}

fn at(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    let at = cx.update(|window, cx| shell.read(cx).controls.borrow().focused(window));
    at.map(|a| a.to_string()).unwrap_or_default()
}

/// Goes there with the keyboard alone.
fn tab_to(shell: &Entity<Shell>, cx: &mut VisualTestContext, name: &str) {
    for _ in 0..60 {
        if at(shell, cx) == name {
            return;
        }
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
    }
    panic!("the keyboard does not come to {name}");
}

/// Down and up: a button counts when the key is let go.
fn key(cx: &mut VisualTestContext, name: &'static str) {
    cx.simulate_keystrokes(name);
    cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse(name).unwrap(),
    });
    cx.run_until_parked();
}

fn press(shell: &Entity<Shell>, cx: &mut VisualTestContext, name: &str) {
    tab_to(shell, cx, name);
    key(cx, "enter");
}

/// A window that is not on the screen has none by itself.
fn next_frame(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |s, window, cx| s.reveal(window, cx));
    cx.run_until_parked();
}

fn asks(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Question> {
    shell.update(cx, |s, _| s.asking.as_ref().map(|a| a.question.clone()))
}

fn wait() {
    std::thread::sleep(READY + Duration::from_millis(20));
}

#[gpui::test]
fn the_keyboard_comes_to_everything_and_back(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(cx);
    for page in PAGES {
        press(&shell, cx, page.key());
        assert_eq!(shell.update(cx, |s, _| s.page), *page);
        let first = at(&shell, cx);
        let mut seen = vec![first.clone()];
        loop {
            cx.simulate_keystrokes("tab");
            cx.run_until_parked();
            let now = at(&shell, cx);
            if now == first {
                break;
            }
            assert!(!seen.contains(&now), "{now} twice in {seen:?}");
            seen.push(now);
        }
        let all: Vec<_> = shell.update(cx, |s, _| s.controls.borrow().names());
        assert_eq!(seen.len(), all.len(), "{seen:?} of {all:?}");
        for name in seen.iter().rev() {
            cx.simulate_keystrokes("shift-tab");
            cx.run_until_parked();
            assert_eq!(at(&shell, cx), *name);
        }
    }
}

#[gpui::test]
fn enter_and_escape_change_nothing_and_go_back(cx: &mut TestAppContext) {
    let stage = Stage::new();
    Store::open(stage.folder(), &ITEMS, false)
        .save(&Changes::from([(INTERVAL, 2)]), 0)
        .unwrap();
    std::fs::create_dir(stage.temp.0.join(KEPT)).unwrap();
    std::fs::write(stage.temp.0.join(KEPT).join("settings-000001.json"), "x").unwrap();
    let (shell, cx) = stage.start(cx);
    for button in ["reset", "log-clear", "kept-clear"] {
        for with in ["enter", "escape"] {
            press(&shell, cx, button);
            assert!(asks(&shell, cx).is_some(), "{button}");
            assert_eq!(at(&shell, cx), controls::CANCEL);
            wait();
            key(cx, with);
            assert_eq!(asks(&shell, cx), None);
            assert_eq!(at(&shell, cx), button);
        }
    }
    assert_eq!(stage.saved(), [0, 2]);
    assert!(stage
        .temp
        .0
        .join(KEPT)
        .join("settings-000001.json")
        .exists());
}

#[gpui::test]
fn the_keyboard_stays_in_the_question_and_an_early_yes_does_not_count(cx: &mut TestAppContext) {
    let stage = Stage::new();
    Store::open(stage.folder(), &ITEMS, false)
        .save(&Changes::from([(INTERVAL, 2)]), 0)
        .unwrap();
    let (shell, cx) = stage.start(cx);
    press(&shell, cx, "reset");
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    assert_eq!(at(&shell, cx), controls::CONFIRM);
    key(cx, "enter");
    assert_eq!(asks(&shell, cx), Some(Question::Reset), "too early");
    wait();
    // Brought to the front again it is as if it had just come up.
    shell.update_in(cx, |s, window, cx| s.take(Letter::Show, window, cx));
    key(cx, "enter");
    assert_eq!(
        asks(&shell, cx),
        Some(Question::Reset),
        "too early after it came back"
    );
    for expected in [controls::CANCEL, controls::CONFIRM] {
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        assert_eq!(at(&shell, cx), expected);
    }
    wait();
    key(cx, "enter");
    until(&shell, cx, |s| s.settings.value(INTERVAL) == 0);
    assert_eq!(asks(&shell, cx), None);
    assert_eq!(stage.saved(), [0, 0]);
}

#[gpui::test]
fn a_question_longer_than_the_window_shows_its_beginning(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start_with(cx, |start| start.look.text = 2.);
    cx.simulate_resize(gpui::size(px(640.), px(240.)));
    let page = shell.update(cx, |s, _| s.page_scroll.clone());
    tab_to(&shell, cx, "log-clear");
    next_frame(&shell, cx);
    assert!(page.offset().y < px(0.), "the page follows the keyboard");
    press(&shell, cx, "log-clear");
    next_frame(&shell, cx);
    let text = shell.update(cx, |s, _| s.question_scroll.clone());
    assert!(text.max_offset().y > px(0.), "it is longer");
    assert_eq!(text.offset().y, px(0.));
    key(cx, "pagedown");
    assert!(
        text.offset().y < px(0.),
        "the keyboard gets to the rest of it"
    );
}

#[gpui::test]
fn what_cannot_be_kept_is_told_and_asked_about(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(cx);
    stage.is_full.store(true, Ordering::Relaxed);
    press(&shell, cx, "appearance-2");
    assert_eq!(
        shell.update(cx, |s, _| s.settings.value(APPEARANCE)),
        2,
        "at once"
    );
    until(&shell, cx, |s| s.settings.failure.is_some());
    assert!(shell.update(cx, |s, _| s.notices().iter().any(|n| n.key == "unsaved")));
    assert_eq!(stage.saved(), [0, 0]);

    let close =
        |cx: &mut VisualTestContext| shell.update_in(cx, |s, window, cx| s.may_close(window, cx));
    assert!(!close(cx));
    until(&shell, cx, |s| s.asking.is_some());
    assert_eq!(asks(&shell, cx), Some(Question::Leave(Failure::Full)));
    key(cx, "enter");
    assert_eq!(asks(&shell, cx), None);
    assert_eq!(
        shell.update(cx, |s, _| s.settings.value(APPEARANCE)),
        2,
        "back, and it is still there"
    );

    // The button goes with the notice, and the keyboard to the nearest.
    stage.is_full.store(false, Ordering::Relaxed);
    press(&shell, cx, "unsaved-retry");
    until(&shell, cx, |s| s.settings.failure.is_none());
    cx.run_until_parked();
    assert_ne!(at(&shell, cx), "");
    assert_ne!(at(&shell, cx), "unsaved-retry");
    assert_eq!(stage.saved(), [2, 0]);
}

#[gpui::test]
fn given_up_changes_are_gone_and_the_window_with_them(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(cx);
    stage.is_full.store(true, Ordering::Relaxed);
    press(&shell, cx, "appearance-2");
    until(&shell, cx, |s| s.settings.failure.is_some());
    shell.update_in(cx, |s, window, cx| s.may_close(window, cx));
    until(&shell, cx, |s| s.asking.is_some());
    wait();
    stage.is_full.store(false, Ordering::Relaxed);
    key(cx, "tab");
    key(cx, "enter");
    assert!(cx.cx.windows().is_empty());
    assert_eq!(stage.saved(), [0, 0]);
    assert!(Frame::read(&stage.folder()).is_some());
    let marks = stage.folder().names().unwrap();
    assert!(
        !marks.iter().any(|n| n.starts_with(crate::running::PREFIX)),
        "{marks:?}"
    );
}

#[gpui::test]
fn a_change_just_made_is_kept_without_a_question(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(cx);
    shell.update_in(cx, |s, window, cx| {
        s.change(APPEARANCE, 1, window, cx);
        assert!(!s.may_close(window, cx));
    });
    for _ in 0..500 {
        cx.run_until_parked();
        if cx.cx.windows().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(cx.cx.windows().is_empty());
    assert_eq!(stage.saved(), [1, 0]);
}

#[gpui::test]
fn settings_that_cannot_be_read_lock_until_there_is_a_choice(cx: &mut TestAppContext) {
    let stage = Stage::new();
    for choice in [1, 2] {
        let mut store = Store::open(stage.folder(), &ITEMS, false);
        store
            .save(&Changes::from([(APPEARANCE, choice)]), 0)
            .unwrap();
    }
    std::fs::write(stage.temp.0.join(FILE), "{").unwrap();
    let (shell, cx) = stage.start(cx);
    let names = shell.update(cx, |s, _| s.controls.borrow().names());
    assert!(
        !names
            .iter()
            .any(|n| n.starts_with("appearance") || n == "reset"),
        "{names:?}"
    );
    press(&shell, cx, "broken-previous");
    until(&shell, cx, |s| !s.settings.is_locked());
    assert_eq!(shell.update(cx, |s, _| s.settings.value(APPEARANCE)), 1);
    assert!(stage
        .temp
        .0
        .join(KEPT)
        .join("settings-000001.json")
        .exists());
    let done = shell.update(cx, |s, _| s.done.clone()).unwrap();
    assert!(done.contains(r"data\kept\settings-000001.json"), "{done}");
}

#[gpui::test]
fn what_is_new_is_read_out_once_and_again_when_it_happens_again(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start_with(cx, |s| s.before = Before::Badly);
    assert_eq!(shell.update(cx, |s, _| s.said.clone()), "");
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    let said = shell.update(cx, |s, _| s.said.clone());
    assert_eq!(said, words::ENDED_BADLY.text());
    press(&shell, cx, "ended-dismiss");
    assert!(shell.update(cx, |s, _| s.notices().is_empty()));

    let tell = |cx: &mut VisualTestContext| {
        shell.update(cx, |s, cx| {
            s.done = None;
            s.read_out(cx);
            s.done = Some("twice".into());
            s.read_out(cx);
            s.said.clone()
        })
    };
    let (one, two) = (tell(cx), tell(cx));
    assert!(one != two && one.trim() == two.trim());
}

#[gpui::test]
fn an_administrator_opens_no_folder(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start_with(cx, |s| s.elevated = true);
    press(&shell, cx, "log-open");
    let done = shell.update(cx, |s, _| s.done.clone());
    assert_eq!(
        done,
        Some(words::OPEN_FOLDER_ADMINISTRATOR.with(&[r"data\log"]))
    );
}

#[cfg(feature = "trial")]
#[gpui::test]
fn a_page_that_breaks_down_leaves_the_others(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(cx);
    shell.update(cx, |s, cx| {
        s.trial.fails = true;
        cx.notify();
    });
    press(&shell, cx, "page-trial");
    let is_broken =
        |cx: &mut VisualTestContext| shell.update(cx, |s, _| s.broken.contains(&Page::Trial));
    assert!(is_broken(cx));
    press(&shell, cx, "page-retry");
    assert!(is_broken(cx), "it breaks down again, and no more is tried");
    press(&shell, cx, "page-settings");
    press(&shell, cx, "interval-1");
    assert_eq!(shell.update(cx, |s, _| s.settings.value(INTERVAL)), 1);
    press(&shell, cx, "page-trial");
    shell.update(cx, |s, _| s.trial.fails = false);
    press(&shell, cx, "page-retry");
    assert!(!is_broken(cx));
}
