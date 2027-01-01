//! A person at the window that comes up before the plug-in is removed.

use std::time::Duration;

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::*;
use crate::disk::tests::Temp;
use crate::disk::Step as Doing;
use crate::shell::tests::{in_english, in_time};
use crate::startup::Origin;

type Said = Rc<Cell<Option<bool>>>;

fn open(
    folder: Folder,
    found: Option<All>,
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
        cools: |_| panic!("there is nothing of the temperature here"),
    };
    let (this, cx) = cx.add_window_view(|window, cx| Farewell::new(start, window, cx));
    cx.update(|window, _| window.activate_window());
    if let Some(found) = found {
        this.update(cx, |t, _| t.mail.send(Letter::Found(found, false)));
    }
    cx.run_until_parked();
    (this, cx, said)
}

fn wait(this: &Entity<Farewell>, cx: &mut VisualTestContext) {
    this.update(cx, |t, _| t.is_drawn());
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

fn left(name: &str) -> Left {
    Left {
        origin: Origin::UserRun,
        name: Outside::of(name, LONG),
        is_there: Some(true),
        is_unsure: false,
    }
}

/// Enter at once keeps the data, and does not count before it could be read (SM-REQ-133).
#[gpui::test]
fn enter_keeps_the_data_and_removes(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let folder = Folder::new(temp.0.join("data"));
    let (this, cx, said) = open(folder.clone(), Some(All::default()), cx);
    assert_eq!(at(&this, cx), REMOVE);
    this.update(cx, |t, _| t.is_drawn());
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
    let (this, cx, said) = open(folder, Some(All::default()), cx);
    this.update(cx, |t, _| t.is_drawn());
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
    let (this, cx, said) = open(folder.clone(), Some(All::default()), cx);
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
    let (this, cx, said) = open(folder, None, cx);
    let may = this.update_in(cx, |t, window, cx| t.leaves(window, cx));
    assert!(may);
    assert_eq!(said.get(), Some(false));
}

#[gpui::test]
fn the_data_goes_only_when_that_was_chosen(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let folder = Folder::new(temp.0.join("data"));
    let (this, cx, said) = open(folder.clone(), Some(All::default()), cx);
    go_to(&this, cx, DELETE);
    key(cx, "space");
    assert!(folder.path().exists(), "nothing goes before the last word");
    go_to(&this, cx, REMOVE);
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
        let is_it = step == Doing::Write && name == "window.json";
        is_it.then(|| std::io::Error::from_raw_os_error(5))
    });
    let (this, cx, said) = open(folder, Some(All::default()), cx);
    this.update(cx, |t, _| t.deletes = true);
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

/// What gives the temperature goes first, and nothing else has gone when that fails: the person can have it tried again, do
/// without it, or keep all.
#[gpui::test]
fn the_temperature_goes_first_and_what_is_left_of_it_is_told(cx: &mut TestAppContext) {
    for (way, expected) in [(AGAIN, None), (ANYWAY, Some(true)), (CANCEL, Some(false))] {
        let temp = Temp::new();
        let folder = Folder::new(temp.0.join("data"));
        let (this, cx, said) = open(folder.clone(), None, cx);
        this.update(cx, |t, _| {
            t.cools = |_| Outcome::Refused;
            t.deletes = true;
            t.mail.send(Letter::Found(All::default(), true));
        });
        cx.run_until_parked();
        wait(&this, cx);
        key(cx, "enter");
        let is_left = |cx: &mut VisualTestContext| {
            this.update(cx, |t, _| t.step == Step::HeatLeft(Outcome::Refused))
        };
        until(cx, is_left);
        assert_eq!((said.get(), at(&this, cx)), (None, AGAIN));
        assert!(folder.path().join("settings.json").exists());
        key(cx, "enter");
        assert!(is_left(cx), "it has just come up");
        go_to(&this, cx, way);
        wait(&this, cx);
        this.update(cx, |t, _| t.cools = |_| Outcome::Done);
        key(cx, "enter");
        until(cx, |_| said.get().is_some());
        assert_eq!(said.get(), expected.or(Some(true)), "{way}");
        let is_kept = folder.path().join("settings.json").exists();
        assert_eq!(is_kept, way == CANCEL, "{way}");
    }
}

/// Nobody can agree to what was not said yet.
#[gpui::test]
fn it_waits_for_what_stays_off(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (this, cx, said) = open(Folder::new(temp.0.join("data")), None, cx);
    assert_eq!(at(&this, cx), REMOVE);
    wait(&this, cx);
    key(cx, "enter");
    assert_eq!(said.get(), None);
    let many = (0..1000).map(|n| left(&format!("tool {n}"))).collect();
    let all = All {
        items: many,
        has_more: true,
    };
    this.update(cx, |t, _| t.mail.send(Letter::Found(all, false)));
    cx.run_until_parked();
    key(cx, "enter");
    assert_eq!(said.get(), None, "it has just come up");
    // All of it can be read with the keyboard, from the first to the last.
    let scroll = this.update(cx, |t, _| t.scroll.clone());
    assert!(scroll.max_offset().y > px(1000.));
    key(cx, "end");
    assert_eq!(scroll.offset().y, -scroll.max_offset().y);
    go_to(&this, cx, KEEP);
    assert_ne!(scroll.offset().y, px(0.));
    wait(&this, cx);
    go_to(&this, cx, REMOVE);
    key(cx, "enter");
    assert_eq!(said.get(), Some(true));
}

#[test]
fn what_is_said_of_one_is_what_is_known() {
    let words = |of: &Left| note(of).collect::<Vec<_>>();
    let mut one = left("a");
    assert_eq!(words(&one), []);
    one.is_there = Some(false);
    assert_eq!(words(&one), [words::REMOVE_GONE]);
    (one.is_there, one.is_unsure) = (None, true);
    assert_eq!(words(&one), [words::REMOVE_UNKNOWN, words::REMOVE_UNSURE]);
}

/// What is said of the service, too.
#[gpui::test]
fn it_is_in_english_too(cx: &mut TestAppContext) {
    lang::with(lang::Lang::En, || {
        let temp = Temp::new();
        let (this, cx, _) = open(Folder::new(temp.0.join("data")), None, cx);
        in_english(cx);
        this.update(cx, |t, _| {
            t.mail.send(Letter::Found(All::default(), true));
        });
        cx.run_until_parked();
        let all = in_english(cx);
        assert!(all.contains("along with the PawnIO driver"), "{all}");
        this.update_in(cx, |t, window, cx| {
            t.take(Letter::HeatDone(Outcome::KeptDriver), window, cx);
        });
        let all = in_english(cx);
        let name = "“System Monitor Reading Service”";
        assert_eq!(all.matches(name).count() % 2, 0, "{all}");
        assert!(all.contains(name) && !all.contains("{}"), "{all}");
    });
}
