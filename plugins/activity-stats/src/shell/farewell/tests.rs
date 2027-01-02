//! A person at the window that comes up before the plug-in is removed.

use std::time::Duration;

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::*;
use crate::disk::tests::Temp;
use crate::disk::Step as Doing;
use crate::shell::tests::{frames, in_english, in_time};

type Said = Rc<Cell<Option<bool>>>;

fn open(
    folder: Folder,
    cx: &mut TestAppContext,
) -> (Entity<Farewell>, &mut VisualTestContext, Said) {
    cx.executor().allow_parking();
    cx.update(crate::app::bind);
    std::fs::create_dir_all(folder.path()).unwrap();
    std::fs::write(folder.path().join("settings.json"), "x").unwrap();
    std::fs::write(folder.path().join("window.json"), "x").unwrap();
    let said = Said::default();
    let to = said.clone();
    let start = Start {
        folder,
        shown_as: "data".into(),
        look: Look {
            dark: false,
            contrast: None,
            text: 1.,
        },
        mail: Mail::default(),
        answer: Box::new(move |go| to.set(Some(go))),
    };
    let (this, cx) = cx.add_window_view(|window, cx| Farewell::new(start, window, cx));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (this, cx, said)
}

#[track_caller]
fn drawn(this: &Entity<Farewell>, cx: &mut VisualTestContext) {
    frames(cx);
    assert!(this.update(cx, |t, _| t.ready.is_some()));
}

#[track_caller]
fn wait(this: &Entity<Farewell>, cx: &mut VisualTestContext) {
    drawn(this, cx);
    std::thread::sleep(READY + Duration::from_millis(20));
}

fn at(this: &Entity<Farewell>, cx: &mut VisualTestContext) -> &'static str {
    let at = cx.update(|window, cx| this.read(cx).focused(window));
    at.unwrap_or_default()
}

fn key(cx: &mut VisualTestContext, name: &'static str) {
    cx.simulate_keystrokes(name);
    cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse(name).unwrap(),
    });
    cx.run_until_parked();
}

fn go_to(this: &Entity<Farewell>, cx: &mut VisualTestContext, name: &str) {
    for _ in 0..8 {
        if at(this, cx) == name {
            return;
        }
        key(cx, "tab");
    }
    panic!("the keyboard does not come to {name}");
}

#[track_caller]
fn until(cx: &mut VisualTestContext, is: impl Fn(&mut VisualTestContext) -> bool) {
    let comes = in_time(|| {
        cx.run_until_parked();
        is(cx)
    });
    assert!(comes, "it did not come");
}

/// What changes nothing is what Enter does at once, and the other does not count before it could be read.
#[gpui::test]
fn enter_keeps_the_data_and_removes(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let folder = Folder::new(temp.0.join("data"));
    let (this, cx, said) = open(folder.clone(), cx);
    assert_eq!(at(&this, cx), CANCEL);
    go_to(&this, cx, REMOVE);
    assert!(
        this.update(cx, |t, _| t.ready.is_none()),
        "nobody has seen it"
    );
    drawn(&this, cx);
    key(cx, "enter");
    assert_eq!(said.get(), None, "too early");
    wait(&this, cx);
    key(cx, "enter");
    assert_eq!(said.get(), Some(true));
    assert!(cx.cx.windows().is_empty());
    assert!(folder.path().join("settings.json").exists());
}

/// A press that began too early does not count later, whatever else goes down meanwhile.
#[gpui::test]
fn another_key_does_not_make_an_early_press_count(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let folder = Folder::new(temp.0.join("data"));
    let (this, cx, said) = open(folder, cx);
    go_to(&this, cx, REMOVE);
    drawn(&this, cx);
    cx.simulate_keystrokes("enter");
    std::thread::sleep(READY + Duration::from_millis(20));
    cx.simulate_keystrokes("a");
    let up = |name| gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse(name).unwrap(),
    };
    cx.simulate_event(up("a"));
    cx.simulate_event(up("enter"));
    cx.run_until_parked();
    assert_eq!(said.get(), None);
    key(cx, "enter");
    assert_eq!(said.get(), Some(true));
}

#[gpui::test]
fn whoever_thinks_better_of_it_finds_all_as_it_was(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let folder = Folder::new(temp.0.join("data"));
    let (this, cx, said) = open(folder.clone(), cx);
    go_to(&this, cx, DELETE);
    key(cx, "enter");
    assert!(this.update(cx, |t, _| t.deletes));
    cx.simulate_keystrokes("escape");
    assert_eq!(said.get(), Some(false));
    assert!(folder.path().join("settings.json").exists());
}

#[gpui::test]
fn the_button_to_cancel_and_the_cross_are_the_same(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let folder = Folder::new(temp.0.join("data"));
    let (this, cx, said) = open(folder, cx);
    let may = this.update_in(cx, |t, window, cx| t.leaves(window, cx));
    assert!(may);
    assert_eq!(said.get(), Some(false));
}

#[gpui::test]
fn the_data_goes_only_when_that_was_chosen(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let folder = Folder::new(temp.0.join("data"));
    let (this, cx, said) = open(folder.clone(), cx);
    go_to(&this, cx, DELETE);
    key(cx, "space");
    go_to(&this, cx, REMOVE);
    wait(&this, cx);
    key(cx, "enter");
    assert_eq!(this.update(cx, |t, _| t.step.clone()), Step::Sure);
    assert_eq!((said.get(), at(&this, cx)), (None, CANCEL));
    go_to(&this, cx, SURE);
    key(cx, "enter");
    // It has just come up.
    assert_eq!(this.update(cx, |t, _| t.step.clone()), Step::Sure);
    assert_eq!(said.get(), None);
    assert!(folder.path().exists());
    wait(&this, cx);
    key(cx, "enter");
    until(cx, |_| said.get().is_some());
    assert_eq!(said.get(), Some(true));
    assert!(!folder.path().exists());
}

#[gpui::test]
fn what_is_left_is_told_before_it_goes(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let folder = Folder::with_fault(temp.0.join("data"), |step, name| {
        let is_it = step == Doing::Remove && name == "window.json";
        is_it.then(|| std::io::Error::from_raw_os_error(5))
    });
    let (this, cx, said) = open(folder, cx);
    this.update(cx, |t, _| (t.deletes, t.step) = (true, Step::Sure));
    go_to(&this, cx, SURE);
    wait(&this, cx);
    key(cx, "enter");
    until(cx, |cx| {
        this.update(cx, |t, _| matches!(t.step, Step::Left(_)))
    });
    let step = this.update(cx, |t, _| t.step.clone());
    let left = crate::own_data::Left {
        names: vec!["window.json".into()],
        is_unsure: false,
    };
    assert_eq!(step, Step::Left(left));
    assert_eq!((said.get(), at(&this, cx)), (None, DONE));
    key(cx, "enter");
    assert_eq!(said.get(), Some(true));
}

/// The second question is as good as the first for whoever thinks better of it.
#[gpui::test]
fn the_second_question_can_be_cancelled(cx: &mut TestAppContext) {
    for by in ["escape", "enter"] {
        let temp = Temp::new();
        let folder = Folder::new(temp.0.join("data"));
        let (this, cx, said) = open(folder.clone(), cx);
        this.update(cx, |t, _| t.deletes = true);
        go_to(&this, cx, REMOVE);
        wait(&this, cx);
        key(cx, "enter");
        assert_eq!((said.get(), at(&this, cx)), (None, CANCEL));
        match by {
            // It is gone before the key is let go.
            "escape" => cx.simulate_keystrokes(by),
            _ => key(cx, by),
        }
        assert_eq!(said.get(), Some(false));
        assert!(folder.path().join("settings.json").exists());
    }
}

#[test]
fn a_name_can_not_play_tricks() {
    assert_eq!(shown("state.json"), "state.json");
    assert_eq!(shown("a\u{202e}b\nc"), "a\u{fffd}b\u{fffd}c");
    assert_eq!(shown(&"计".repeat(500)).chars().count(), 201);
}

#[gpui::test]
fn it_is_in_english_too(cx: &mut TestAppContext) {
    lang::with(lang::Lang::En, || {
        let temp = Temp::new();
        let (this, cx, _) = open(Folder::new(temp.0.join("data")), cx);
        let left = crate::own_data::Left {
            names: vec!["window.json".into()],
            is_unsure: true,
        };
        for (step, says) in [
            (Step::Asking, "but it asks you about recording first"),
            (Step::Sure, "Permanently delete your data?"),
            (Step::Left(left), "there may be more"),
        ] {
            this.update(cx, |t, _| t.step = step);
            let all = in_english(cx);
            assert!(all.contains(says) && !all.contains("{}"), "{all}");
        }
    });
}
