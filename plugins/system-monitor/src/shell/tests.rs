//! A person with a keyboard at a window that is not on the screen.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::*;
use crate::between::ToResident;
use crate::disk::tests::Temp;
use crate::disk::{Folder, Step};
use crate::history::talk::Ask;
use crate::running::Process;
use crate::settings::keeper::Keeper;
use crate::settings::store::{Store, FILE, KEPT};
use crate::settings::{Changes, INTERVAL};

pub struct Stage {
    temp: Temp,
    is_full: Arc<AtomicBool>,
    /// What the window said to the other process.
    said: Arc<Mutex<Vec<ToResident>>>,
}

const OWN: Process = Process { id: 7, began: 7 };

impl Stage {
    pub(super) fn new() -> Stage {
        Stage {
            temp: Temp::new(),
            is_full: Arc::default(),
            said: Arc::default(),
        }
    }

    pub fn folder(&self) -> Folder {
        let is_full = self.is_full.clone();
        Folder::with_fault(&self.temp.0, move |step, name| {
            (step == Step::Write && name == FILE && is_full.load(Ordering::Relaxed))
                .then(|| std::io::Error::from_raw_os_error(112))
        })
    }

    pub fn is_full(&self, is: bool) {
        self.is_full.store(is, Ordering::Relaxed);
    }

    /// What it said to the other process since this was last asked, but for what it says of the history.
    pub fn said(&self) -> Vec<ToResident> {
        let is_other = |what: &mut ToResident| !matches!(what, ToResident::History(_));
        self.said.lock().unwrap().extract_if(.., is_other).collect()
    }

    /// The same of the history.
    pub fn said_of_history(&self) -> Vec<Ask> {
        let mut all = self.said.lock().unwrap();
        let of = |what| match what {
            ToResident::History(ask) => Some(ask),
            _ => None,
        };
        let is_it = |what: &mut ToResident| matches!(what, ToResident::History(_));
        all.extract_if(.., is_it).filter_map(of).collect()
    }

    /// The settings as the next start has them.
    pub fn saved(&self) -> Vec<usize> {
        match Store::open(self.folder(), &ITEMS, false).state() {
            // The others are of the page of processes, and are the usual ones here.
            State::Ready(ready) => ready.values[..2].to_vec(),
            other => panic!("{other:?}"),
        }
    }

    pub fn start<'a>(
        &self,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Shell>, &'a mut VisualTestContext) {
        self.start_with(cx, |_| ())
    }

    pub fn start_with<'a>(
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
        let said = self.said.clone();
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
            private: true,
            ours: Arc::new(Ours::new(None, None, None)),
            frame: Some(Frame {
                area: Place::default(),
                maximized: false,
                page: Page::Settings.key().into(),
                columns: Default::default(),
            }),
            way: Way::new(move |what| said.lock().unwrap().push(what)),
            hello: Hello::default(),
        };
        other(&mut start);
        let (shell, cx) = cx.add_window_view(|window, cx| Shell::new(start, window, cx));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (shell, cx)
    }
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

fn until_closed(cx: &mut VisualTestContext) {
    assert!(in_time(|| {
        cx.run_until_parked();
        cx.cx.windows().is_empty()
    }));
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
    // Those two are reached from the settings.
    let is_there = shell.update(cx, |s, _| {
        s.controls.borrow().names().iter().any(|n| *n == name)
    });
    if !is_there && ["page-about", "page-privacy"].contains(&name) {
        press(shell, cx, "page-settings");
    }
    tab_to(shell, cx, name);
    key(cx, "enter");
}

/// A window that is not on the screen has none by itself.
pub fn next_frame(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |s, window, cx| s.reveal(window, cx));
    cx.run_until_parked();
}

pub(super) fn asks(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Question> {
    shell.update(cx, |s, _| s.asking.as_ref().map(|a| a.question.clone()))
}

pub fn wait(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    drawn(shell, cx);
    std::thread::sleep(READY + Duration::from_millis(20));
}

/// There are no frames here: the windows of `tests` have them.
pub fn drawn(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update(cx, |s, _| s.is_drawn(s.asked));
}

/// All that a screen reader has of the window in English, of which nothing may be Chinese.
pub fn in_english(cx: &mut VisualTestContext) -> String {
    in_english_but(cx, &[])
}

/// The same, where others gave these names.
pub fn in_english_but(cx: &mut VisualTestContext, names: &[&str]) -> String {
    cx.simulate_accessibility_activation();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let tree = cx.update(|window, _| window.debug_a11y_tree_json());
    let tree = tree.expect("somebody listens");
    let tree = names.iter().fold(tree, |t, name| t.replace(name, "others"));
    let chinese: Vec<_> = tree.lines().filter(|l| lang::has_chinese(l)).collect();
    assert!(chinese.is_empty(), "{chinese:#?}");
    tree
}

#[gpui::test]
fn the_pages_of_words_are_in_english(cx: &mut TestAppContext) {
    lang::with(lang::Lang::En, || {
        let stage = Stage::new();
        let (shell, cx) = stage.start(cx);
        let settings = in_english(cx);
        let appearance = "it’s used instead. Default: System";
        assert!(settings.contains(appearance), "{settings}");
        let columns = "The command line appears only in the details. Default: ";
        assert!(settings.contains(columns), "{settings}");
        for (page, says) in [
            ("page-privacy", "Nothing is sent"),
            ("page-about", "(Windows build 26100)"),
        ] {
            press(&shell, cx, page);
            let all = in_english(cx);
            assert!(all.contains(says), "{all}");
        }
        press(&shell, cx, "page-settings");
        press(&shell, cx, "reset");
        assert!(in_english(cx).contains("Reset All Settings?"));
    });
}

/// What is there goes over to English while it is used.
pub fn goes_over(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |s, window, cx| s.is_in_another_language(window, cx));
    cx.run_until_parked();
}

#[gpui::test]
fn what_was_said_of_something_goes_over_to_another_language(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(cx);
    let failed = Failure::Full;
    shell.update_in(cx, |s, window, cx| {
        s.tell(Tell::Reset(Err(failed)));
        s.ask(Question::CopyInfo("中文".into()), window, cx);
    });
    lang::with(lang::Lang::En, || {
        goes_over(&shell, cx);
        let done = shell.update(cx, |s, _| s.done.as_ref().map(|d| d.text()));
        assert_eq!(done, Some(words::RESET_FAILED.with(&[&failed.why()])));
        let is_other = |s: &Shell| {
            let asking = s.asking.as_ref().map(|a| &a.question);
            matches!(asking, Some(Question::CopyInfo(text)) if text != "中文")
        };
        until(&shell, cx, is_other);
        // One that was put together before is put together once more.
        shell.update_in(cx, |s, window, cx| {
            s.asking = None;
            s.info_wanted = 1;
            let of = InfoFor::Person(1);
            s.take(Letter::Info(of, lang::Lang::Zh, "中文".into()), window, cx);
            assert!(s.asking.is_none());
        });
        until(&shell, cx, is_other);
    });
}

/// What reads as an administrator: what is asked first, the settings, and what became of it.
#[gpui::test]
fn what_is_said_of_the_reader_goes_over_to_another_language(cx: &mut TestAppContext) {
    use crate::heat::ask::{Outcome, Verb};
    let stage = Stage::new();
    let (shell, cx) = stage.start(cx);
    press(&shell, cx, "page-settings");
    for (verb, outcome, says) in [
        (
            Verb::Install,
            Outcome::Done,
            "CPU temperature is installed.",
        ),
        (
            Verb::Remove,
            Outcome::Service,
            "completely removed. Windows",
        ),
        (Verb::Install, Outcome::Unknown, "Unknown reason."),
        (
            Verb::Install,
            Outcome::NotRestored,
            "remove “System Monitor Reading Service” under",
        ),
    ] {
        shell.update_in(cx, |s, window, cx| {
            s.heat_done(verb, outcome, window, cx);
            let heat = Some(true);
            let is_there = false;
            s.ask(Question::Reader { heat, is_there }, window, cx);
        });
        lang::with(lang::Lang::En, || {
            goes_over(&shell, cx);
            let done = shell.update(cx, |s, _| s.done.as_ref().unwrap().to_string());
            assert!(done.contains(says), "{done}");
            let all = in_english(cx);
            assert!(all.contains("System Monitor Reads as Administrator"));
            shell.update(cx, |s, _| s.asking = None);
            assert!(in_english(cx).contains("Read as Administrator"));
        });
    }
}

/// What is put together again is for the question that is there, and never brings one up.
#[gpui::test]
fn information_in_another_language_is_only_for_the_question_it_was_wanted_for(
    cx: &mut TestAppContext,
) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(cx);
    let now = lang::current();
    let text = |s: &Shell| match s.asking.as_ref().map(|a| &a.question) {
        Some(Question::CopyInfo(text)) => Some(text.to_string()),
        _ => None,
    };
    shell.update_in(cx, |s, window, cx| {
        let came = |of, to: &str| Letter::Info(of, now, to.into());
        s.info_wanted = 2;
        // The one before the last time it was wanted.
        s.take(came(InfoFor::Person(1), "1"), window, cx);
        assert_eq!(text(s), None);
        s.take(came(InfoFor::Person(2), "2"), window, cx);
        assert_eq!(text(s).as_deref(), Some("2"));
        let question = |s: &Shell| InfoFor::Question {
            asked: s.asked,
            wanted: s.info_wanted,
        };
        let first = question(s);
        s.take(came(first, "3"), window, cx);
        assert_eq!(text(s).as_deref(), Some("3"));
        // To another language and back again: what was put together first is the older, though it comes last.
        s.info_wanted += 1;
        let second = question(s);
        s.take(came(second, "3b"), window, cx);
        s.take(came(first, "3a"), window, cx);
        assert_eq!(text(s).as_deref(), Some("3b"));
        // Nothing is copied before it is there in the language that was chosen, and not right after that either.
        let could_be_seen = |s: &mut Shell| {
            let asking = s.asking.as_mut().unwrap();
            asking.ready = Instant::now().checked_sub(READY);
            asking.is_ready()
        };
        assert!(could_be_seen(s));
        s.info_in_another_language();
        assert!(!could_be_seen(s));
        s.take(came(question(s), "3c"), window, cx);
        assert!(!s.asking.as_ref().unwrap().is_ready() && could_be_seen(s));
        assert_eq!(text(s).as_deref(), Some("3c"));
        // It is answered before the text comes.
        s.settle(window, cx);
        s.take(came(second, "4"), window, cx);
        assert_eq!(text(s), None);
        // Nor is it for one that came up after that, whatever it asks.
        s.ask(Question::CopyInfo("5".into()), window, cx);
        s.take(came(second, "6"), window, cx);
        assert_eq!(text(s).as_deref(), Some("5"));
        s.settle(window, cx);
        s.ask(Question::Reset, window, cx);
        s.take(came(question(s), "7"), window, cx);
        s.take(came(InfoFor::Person(s.info_wanted), "8"), window, cx);
        assert!(s
            .asking
            .as_ref()
            .is_some_and(|a| a.question == Question::Reset));
    });
}

/// The thread has no language of its own.
#[gpui::test]
fn information_is_all_in_the_language_it_is_said_to_be_in(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(cx);
    lang::with(lang::Lang::En, || {
        shell.update(cx, |s, _| s.wants_info());
        until(&shell, cx, |s| s.asking.is_some());
        let text = shell.update(cx, |s, _| match s.asking.as_ref().map(|a| &a.question) {
            Some(Question::CopyInfo(text)) => text.to_string(),
            _ => String::new(),
        });
        assert!(!text.is_empty() && !lang::has_chinese(&text), "{text}");
    });
}

#[gpui::test]
fn the_keyboard_comes_to_everything_and_back(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(cx);
    for page in PAGES {
        press(&shell, cx, page.key());
        assert_eq!(shell.update(cx, |s, _| s.page), *page);
        let first = at(&shell, cx);
        // What is read comes when it comes, and brings its own, such as the tiles above the processes. A round in which that
        // happened says nothing, there or back: another is made.
        let all =
            |cx: &mut VisualTestContext| shell.update(cx, |s, _| s.controls.borrow().names().len());
        let is_done = (0..20).any(|_| {
            tab_to(&shell, cx, &first);
            let before = all(cx);
            let round = there_and_back(&shell, cx, &first, before);
            if all(cx) != before {
                return false;
            }
            round.unwrap();
            true
        });
        assert!(is_done, "a round in which nothing comes");
    }
}

/// From `first` through all of them to `first` again, and the same way back.
fn there_and_back(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    first: &str,
    all: usize,
) -> Result<(), String> {
    let mut seen = vec![first.to_string()];
    loop {
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        let now = at(shell, cx);
        if now == first {
            break;
        }
        if seen.contains(&now) {
            return Err(format!("{now} twice in {seen:?}"));
        }
        seen.push(now);
    }
    if seen.len() != all {
        return Err(format!("{all} are there, not {seen:?}"));
    }
    for name in seen.iter().rev() {
        cx.simulate_keystrokes("shift-tab");
        cx.run_until_parked();
        let now = at(shell, cx);
        if now != *name {
            return Err(format!("back at {now}, not at {name}"));
        }
    }
    Ok(())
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
            wait(&shell, cx);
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
    drawn(&shell, cx);
    key(cx, "enter");
    assert_eq!(asks(&shell, cx), Some(Question::Reset), "too early");
    wait(&shell, cx);
    // Brought to the front again it is as if it had just come up.
    shell.update_in(cx, |s, window, _| s.comes_forward(window));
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
    wait(&shell, cx);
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
    wait(&shell, cx);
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
    until_closed(cx);
    assert_eq!(stage.saved(), [1, 0]);
}

/// A disk that holds the new content back until it is let go of.
fn late_disk(stage: &Stage) -> (std::sync::mpsc::Sender<()>, Folder) {
    let (go, wait) = std::sync::mpsc::channel();
    let wait = std::sync::Mutex::new(wait);
    let folder = Folder::with_fault(&stage.temp.0, move |step, name| {
        if step == Step::Write && name == FILE {
            let _ = wait.lock().unwrap().recv_timeout(Duration::from_secs(20));
        }
        None
    });
    (go, folder)
}

fn start_late<'a>(
    stage: &Stage,
    cx: &'a mut TestAppContext,
) -> (
    std::sync::mpsc::Sender<()>,
    Entity<Shell>,
    &'a mut VisualTestContext,
) {
    let (go, folder) = late_disk(stage);
    let (shell, cx) = stage.start_with(cx, |start| {
        let (to, of) = (start.mail.clone(), folder.clone());
        let keeper = Keeper::start(
            move || Store::open(of, &ITEMS, false),
            move |a| to.send(Letter::Keeper(a)),
        );
        start.ending = Arc::new(Ending::new(folder, keeper, OWN, None));
    });
    shell.update_in(cx, |s, window, cx| {
        s.change(APPEARANCE, 2, window, cx);
        assert!(!s.may_close(window, cx));
        // Nothing would say whether this one was kept.
        s.change(INTERVAL, 1, window, cx);
        assert_eq!(s.settings.value(INTERVAL), 0);
    });
    until(&shell, cx, |s| s.asking.is_some());
    assert_eq!(asks(&shell, cx), Some(Question::Leave(Failure::Late)));
    (go, shell, cx)
}

#[gpui::test]
fn what_is_given_up_while_the_disk_is_late_is_not_kept_after_all(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (go, shell, cx) = start_late(&stage, cx);
    wait(&shell, cx);
    key(cx, "tab");
    assert_eq!(at(&shell, cx), controls::CONFIRM);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        drop(go);
    });
    key(cx, "enter");
    assert!(cx.cx.windows().is_empty());
    assert_eq!(stage.saved(), [0, 0]);
}

#[gpui::test]
fn what_a_late_disk_keeps_after_all_needs_no_answer(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (go, _shell, cx) = start_late(&stage, cx);
    drop(go);
    until_closed(cx);
    assert_eq!(stage.saved(), [2, 0]);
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
    let done = shell
        .update(cx, |s, _| s.done.as_ref().map(|d| d.text()))
        .unwrap();
    assert!(done.contains(r"data\kept\settings-000001.json"), "{done}");
}

#[gpui::test]
fn what_is_new_is_read_out_once_and_again_when_it_happens_again(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start_with(cx, |s| s.before = Before::Badly);
    assert_eq!(shell.update(cx, |s, _| s.aloud.said().clone()), "");
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    let said = shell.update(cx, |s, _| s.aloud.said().clone());
    assert_eq!(said, words::ENDED_BADLY.text());
    press(&shell, cx, "ended-dismiss");
    assert!(shell.update(cx, |s, _| s.notices().is_empty()));

    let tell = |cx: &mut VisualTestContext| {
        shell.update(cx, |s, cx| {
            s.done = None;
            s.read_out(cx);
            s.done = Some(SharedString::from("twice").into());
            s.read_out(cx);
        });
        cx.run_until_parked();
        cx.executor().advance_clock(NEWS_STAY);
        cx.run_until_parked();
        shell.update(cx, |s, _| s.aloud.said().clone())
    };
    let (one, two) = (tell(cx), tell(cx));
    assert!(one != two && one.trim() == two.trim());
}

#[gpui::test]
fn an_administrator_opens_no_folder(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start_with(cx, |s| s.elevated = true);
    press(&shell, cx, "log-open");
    let done = shell.update(cx, |s, _| s.done.as_ref().map(|d| d.text()));
    let told = words::OPEN_FOLDER_ADMINISTRATOR.with(&[r"data\log"]);
    assert_eq!(done.as_ref(), Some(&told));

    // Read away and done again, it is read out again.
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    let first = shell.update(cx, |s, _| s.aloud.said().clone());
    assert_eq!(first, told);
    press(&shell, cx, "done-dismiss");
    press(&shell, cx, "log-open");
    let second = shell.update(cx, |s, _| s.aloud.said().clone());
    assert!(second != first && told == second.trim(), "{second:?}");
}

/// Two notices without a button, in a window that is too small for them.
#[gpui::test]
fn the_keyboard_gets_to_all_that_is_told(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let odd = r#"{"format":1,"items":{"appearance":"odd","interval":"odd"}}"#;
    std::fs::write(stage.temp.0.join(FILE), odd).unwrap();
    let (shell, cx) = stage.start_with(cx, |start| start.look.text = 2.);
    cx.simulate_resize(gpui::size(px(640.), px(240.)));
    next_frame(&shell, cx);
    next_frame(&shell, cx);
    let (notices, page) =
        shell.update(cx, |s, _| (s.notices_scroll.clone(), s.page_scroll.clone()));
    assert!(notices.max_offset().y > px(0.), "they do not fit");
    tab_to(&shell, cx, controls::NOTICES);
    key(cx, "end");
    assert_eq!(notices.offset().y, -notices.max_offset().y);
    assert_eq!(page.offset().y, px(0.));
    key(cx, "home");
    assert_eq!(notices.offset().y, px(0.));
    tab_to(&shell, cx, Page::Settings.key());
    key(cx, "end");
    assert_eq!(notices.offset().y, px(0.));
    assert!(page.offset().y < px(0.));
}

#[gpui::test]
fn what_is_not_known_is_not_said_to_be_nothing(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(cx);
    until(&shell, cx, |s| s.log == Shown::Unavailable(Lack::Unknown));
    press(&shell, cx, "log-clear");
    wait(&shell, cx);
    key(cx, "tab");
    key(cx, "enter");
    until(&shell, cx, |s| s.done.is_some());
    let done = shell
        .update(cx, |s, _| s.done.as_ref().map(|d| d.text()))
        .unwrap();
    let late = words::LOG_NOT_CLEARED.with(&[&words::WHY_LATE.text()]);
    assert_eq!(done, late, "it is not said to be cleared");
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
    for _ in 0..3 {
        cx.executor().advance_clock(NEWS_STAY);
        cx.run_until_parked();
    }
    assert_eq!(shell.update(cx, |s, _| s.aloud.said().clone()), "");
}

/// SM-REQ-114, 529: what became of a big group and that nothing is chosen any more come at the same time.
#[gpui::test]
fn what_comes_at_once_is_all_read_out(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(cx);
    cx.run_until_parked();
    let say = |all: &[&str], cx: &mut VisualTestContext| {
        shell.update(cx, |s, cx| {
            for word in all {
                s.say(SharedString::from(word.to_string()), cx);
            }
        });
        let said = shell.update(cx, |s, _| s.aloud.said().to_string());
        cx.run_until_parked();
        cx.executor().advance_clock(NEWS_STAY);
        cx.run_until_parked();
        said
    };
    assert_eq!(say(&["one", "two", "two"], cx), "one two");
    // They were drawn, and are not read out again; the same once more is new.
    assert_eq!(say(&["three"], cx), "three");
    assert_eq!(say(&["three"], cx), "three ");
    // So are two of them.
    assert_eq!(say(&["one", "two"], cx), "one two");
    assert_eq!(say(&["one", "two"], cx), "one two ");
    assert_eq!(say(&["one", "two"], cx), "one two");
}

/// SM-REQ-114: what became of something is there for its time, although the page that broke down with it is tried again at once.
#[gpui::test]
fn trying_a_page_again_takes_no_other_news_away(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(cx);
    cx.run_until_parked();
    shell.update(cx, |s, cx| {
        s.say(SharedString::from("done"), cx);
        s.broke(Page::About);
    });
    cx.run_until_parked();
    let said = |cx: &mut VisualTestContext| shell.update(cx, |s, _| s.aloud.said().to_string());
    let both = said(cx);
    let broken = words::PAGE_FAILED.with(&[&Page::About.name().text()]);
    assert!(
        both.starts_with("done ") && both.contains(&*broken),
        "{both}"
    );
    shell.update(cx, |s, cx| s.retry_page(Page::About, cx));
    cx.run_until_parked();
    assert_eq!(said(cx), both);
    cx.executor()
        .advance_clock(NEWS_STAY - Duration::from_millis(1));
    cx.run_until_parked();
    assert_eq!(said(cx), both);
    cx.executor().advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    assert_eq!(said(cx), "");
}

/// SM-REQ-114, 529: a screen reader is told that there is something new, and asks for it a little later.
#[gpui::test]
fn what_comes_right_after_news_waits_for_them(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(cx);
    cx.run_until_parked();
    let say = |word: &str, cx: &mut VisualTestContext| {
        shell.update(cx, |s, cx| s.say(SharedString::from(word.to_owned()), cx));
        cx.run_until_parked();
        shell.update(cx, |s, _| s.aloud.said().to_string())
    };
    let after = |time: Duration, cx: &mut VisualTestContext| {
        cx.executor().advance_clock(time);
        cx.run_until_parked();
        shell.update(cx, |s, _| s.aloud.said().to_string())
    };
    let least = Duration::from_millis(1);
    assert_eq!(say("one", cx), "one");
    assert_eq!(say("two", cx), "one");
    assert_eq!(say("three", cx), "one");
    assert_eq!(say("three", cx), "one");
    assert_eq!(after(NEWS_STAY - least, cx), "one");
    assert_eq!(after(least, cx), "two three");
    // Those are news as well, and the same once more is new.
    assert_eq!(say("two three", cx), "two three");
    assert_eq!(after(NEWS_STAY, cx), "two three ");
    assert_eq!(after(NEWS_STAY, cx), "two three ");
    // Of where the person is only the last is read out after them, and then nothing holds it up.
    let moves = |value: &str, cx: &mut VisualTestContext| {
        shell.update(cx, |s, cx| {
            s.read_aloud(value);
            cx.notify();
        });
        cx.run_until_parked();
        shell.update(cx, |s, _| s.aloud.said().to_string())
    };
    assert_eq!(say("done", cx), "done");
    for value in ["1", "2", "3"] {
        assert_eq!(moves(value, cx), "done");
    }
    assert_eq!(after(NEWS_STAY, cx), "3");
    for value in ["4", "5"] {
        assert_eq!(moves(value, cx), value);
    }
}

#[test]
fn a_press_counts_by_when_it_began_itself() {
    let key = |name: &'static str| gpui::Keystroke::parse(name).unwrap();
    let down = |name: &'static str| gpui::KeyDownEvent {
        keystroke: key(name),
        is_held: false,
        prefer_character_input: false,
    };
    let up = |name: &'static str| gpui::KeyUpEvent {
        keystroke: key(name),
    };
    let pointer_down = |button| gpui::MouseDownEvent {
        button,
        ..Default::default()
    };
    let pointer_up = |button| gpui::MouseUpEvent {
        button,
        ..Default::default()
    };
    let (left, right) = (gpui::MouseButton::Left, gpui::MouseButton::Right);
    let mut armed = Armed::default();
    // Held since before, and all else goes down once it counts.
    armed.pointer_down(&pointer_down(left), false);
    armed.pointer_down(&pointer_down(right), true);
    armed.key_down(&down("a"), true);
    armed.key_down(&down("enter"), true);
    armed.pointer_up(&pointer_up(left));
    assert!(!armed.take());
    armed.key_up(&up("a"));
    assert!(!armed.take());
    armed.key_up(&up("enter"));
    assert!(armed.take() && !armed.take(), "it counts once");
    armed.key_down(
        &gpui::KeyDownEvent {
            is_held: true,
            ..down("space")
        },
        true,
    );
    armed.key_up(&up("space"));
    assert!(!armed.take());
    // Both keys at once: the early one goes up first.
    armed.key_down(&down("enter"), false);
    armed.key_down(&down("space"), true);
    armed.key_up(&up("enter"));
    assert!(!armed.take());
    armed.key_up(&up("space"));
    assert!(armed.take());
    armed.pointer_down(&pointer_down(left), true);
    armed.pointer_up(&pointer_up(left));
    assert!(armed.take());
}
