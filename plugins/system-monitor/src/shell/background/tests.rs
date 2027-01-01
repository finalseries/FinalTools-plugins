use gpui::{Entity, TestAppContext, VisualTestContext};

use super::*;
use crate::between::Hello;
use crate::settings::store::{State, Store};
use crate::settings::{Changes, ITEMS};
use crate::shell::tests::{asks, at, key, press, tab_to, until, wait, Stage};
use crate::shell::{Letter, Start};

const BOTH: With = [true, true, false];

/// F8 and F9, with which no layout of the keyboard writes anything: with a letter one that is installed here may.
const ONE: u8 = 0x77;
const OTHER: u8 = 0x78;

fn m() -> Keys {
    Keys::of(BOTH, u16::from(ONE)).unwrap()
}

fn start<'a>(
    stage: &Stage,
    cx: &'a mut TestAppContext,
    now: Now,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    stage.start_with(cx, |start: &mut Start| {
        start.hello = Hello {
            now,
            ..Hello::default()
        }
    })
}

fn hears(shell: &Entity<Shell>, cx: &mut VisualTestContext, what: ToWindow) {
    shell.update_in(cx, |s, window, cx| {
        s.take(Letter::Resident(what), window, cx)
    });
    cx.run_until_parked();
}

fn pressed(shell: &Entity<Shell>, cx: &mut VisualTestContext, with: With, key: u8) {
    let number = shell.update(cx, |s, _| s.background.choosings);
    pressed_for(shell, cx, number, with, key);
}

fn pressed_for(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    number: u64,
    with: With,
    key: u8,
) {
    let letter = Letter::Pressed(number, key.into(), with, false);
    shell.update_in(cx, |s, window, cx| s.take(letter, window, cx));
    cx.run_until_parked();
}

/// What was said but for what is kept, which comes when it is.
fn said(stage: &Stage) -> Vec<ToResident> {
    let is_other = |s: &ToResident| !matches!(s, ToResident::Kept(_));
    stage.said().into_iter().filter(is_other).collect()
}

fn kept(stage: &Stage) -> usize {
    match Store::open(stage.folder(), &ITEMS, false).state() {
        State::Ready(ready) => ready.values[SHORTCUT],
        other => panic!("{other:?}"),
    }
}

fn word(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    shell.update(cx, |s, _| s.background.of_keys.to_string())
}

fn stays(on: bool) -> Now {
    Now {
        stays: Some(on),
        ..Now::default()
    }
}

#[gpui::test]
fn the_switch_shows_what_there_is_and_not_what_was_pressed(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx, stays(false));
    press(&shell, cx, SWITCH);
    assert_eq!(said(&stage), [ToResident::Stay(1, true)]);
    // Pressed again before there is an answer it is the other way round.
    press(&shell, cx, SWITCH);
    assert_eq!(said(&stage), [ToResident::Stay(2, false)]);
    let asked = |heard, on| Now {
        asked: Some(on),
        heard,
        ..stays(false)
    };
    // What the other process says of the first is not what was pressed last.
    hears(&shell, cx, ToWindow::Now(asked(1, true)));
    press(&shell, cx, SWITCH);
    assert_eq!(said(&stage), [ToResident::Stay(3, true)]);
    hears(&shell, cx, ToWindow::Now(asked(3, true)));
    let heard = |heard| Now {
        heard,
        ..stays(true)
    };
    hears(&shell, cx, ToWindow::Now(heard(3)));
    assert!(shell.update(cx, |s, _| s.background.stays()));
    assert!(shell.update(cx, |s, _| s.background.of_stay.is_empty()));
    // FinalTools could not keep it.
    press(&shell, cx, SWITCH);
    hears(&shell, cx, ToWindow::Now(heard(4)));
    let said = shell.update(cx, |s, _| s.background.of_stay.text());
    assert_eq!(said, words::BACKGROUND_NOT_DONE.text());
}

#[gpui::test]
fn a_finaltools_that_cannot_has_no_switch(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx, Now::default());
    let names = shell.update(cx, |s, _| s.controls.borrow().names());
    assert!(!names.iter().any(|n| n == SWITCH));
    assert!(names.iter().any(|n| n == KEYS_SWITCH));
}

#[gpui::test]
fn a_combination_is_chosen_when_windows_gives_it(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx, stays(false));
    press(&shell, cx, KEYS_SWITCH);
    assert_eq!(at(&shell, cx), FIELD, "nothing is filled in");
    assert!(shell.update(cx, |s, _| s.background.listens.get().is_some()));
    assert!(said(&stage).is_empty());
    for (with, key, no) in [
        ([false; 3], b'M', No::TooFew),
        ([true, false, false], b'C', No::TooFew),
        ([false, false, true], b'A', No::TooFew),
        (BOTH, 0x7b, No::F12),
        (BOTH, 0x1b, No::Other),
    ] {
        pressed(&shell, cx, with, key);
        let why = words::KEYS_NOT_THESE.with(&[&no.word().text()]);
        assert_eq!(word(&shell, cx), *why);
    }
    assert!(said(&stage).is_empty(), "nobody is asked for those");

    pressed(&shell, cx, BOTH, ONE);
    let ask = |number, keys, anyway| ToResident::Keys {
        number,
        keys,
        anyway,
    };
    assert_eq!(said(&stage), [ask(1, Some(m()), false)]);
    hears(&shell, cx, ToWindow::Keys(1, Err(NotKeys::Taken)));
    assert!(word(&shell, cx).contains(&*words::KEYS_TAKEN.text()));
    assert_eq!(kept(&stage), 0);

    pressed(&shell, cx, BOTH, ONE);
    hears(&shell, cx, ToWindow::Keys(2, Ok(())));
    until(&shell, cx, |s| !s.settings.has_changes());
    assert_eq!(kept(&stage), m().choice());
    assert!(
        !at(&shell, cx).is_empty(),
        "the field is gone, and the keyboard is somewhere"
    );
    said(&stage);

    // Off, which leaves nothing of it.
    press(&shell, cx, KEYS_SWITCH);
    assert_eq!(said(&stage), [ask(3, None, false)]);
    hears(&shell, cx, ToWindow::Keys(3, Ok(())));
    until(&shell, cx, |s| !s.settings.has_changes());
    assert_eq!(kept(&stage), 0);
}

#[gpui::test]
fn two_combinations_in_a_row_are_asked_for_one_after_the_other(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx, stays(false));
    press(&shell, cx, KEYS_SWITCH);
    pressed(&shell, cx, BOTH, ONE);
    pressed(&shell, cx, BOTH, OTHER);
    assert_eq!(said(&stage).len(), 1, "the second waits");
    hears(&shell, cx, ToWindow::Keys(1, Ok(())));
    assert!(matches!(
        said(&stage)[..],
        [ToResident::Keys {
            number: 2,
            keys: Some(_),
            anyway: false,
        }]
    ));
    hears(&shell, cx, ToWindow::Keys(2, Err(NotKeys::Taken)));
    until(&shell, cx, |s| !s.settings.has_changes());
    assert_eq!(
        kept(&stage),
        m().choice(),
        "the one that is had is the one that is kept"
    );
    assert!(said(&stage).is_empty());
}

#[gpui::test]
fn the_other_process_is_told_what_is_kept_and_only_that(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx, stays(false));
    let kept_as = |stage: &Stage| {
        let said = stage.said().into_iter();
        let kept = said.filter(|s| matches!(s, ToResident::Kept(_)));
        kept.collect::<Vec<_>>()
    };
    stage.is_full(true);
    press(&shell, cx, KEYS_SWITCH);
    pressed(&shell, cx, BOTH, ONE);
    hears(&shell, cx, ToWindow::Keys(1, Ok(())));
    until(&shell, cx, |s| s.settings.failure.is_some());
    assert!(kept_as(&stage).is_empty(), "it is not kept");
    stage.is_full(false);
    shell.update(cx, |s, _| {
        let ask = s.settings.save();
        s.keep(ask);
    });
    until(&shell, cx, |s| !s.settings.has_changes());
    assert_eq!(kept_as(&stage), [ToResident::Kept(Some(m()))]);
}

#[gpui::test]
fn a_reset_does_not_wait_for_what_was_chosen_before_it(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx, stays(false));
    press(&shell, cx, KEYS_SWITCH);
    pressed(&shell, cx, BOTH, ONE);
    press(&shell, cx, "reset");
    wait(&shell, cx);
    key(cx, "tab");
    key(cx, "enter");
    until(&shell, cx, |s| s.done.is_some());
    said(&stage);
    hears(&shell, cx, ToWindow::Keys(1, Ok(())));
    assert!(matches!(
        said(&stage)[..],
        [ToResident::Keys {
            number: 2,
            keys: None,
            anyway: true,
        }]
    ));
    hears(&shell, cx, ToWindow::Keys(2, Ok(())));
    assert_eq!(kept(&stage), 0);
    assert!(said(&stage).is_empty());
}

#[gpui::test]
fn the_list_does_the_same_and_the_field_lets_go(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx, stays(false));
    press(&shell, cx, KEYS_SWITCH);
    for leave in ["tab", "shift-tab"] {
        tab_to(&shell, cx, FIELD);
        cx.simulate_keystrokes(leave);
        cx.run_until_parked();
        assert_ne!(at(&shell, cx), FIELD);
        assert!(shell.update(cx, |s, _| s.background.listens.get().is_none()));
    }
    press(&shell, cx, "shortcut-key-43");
    assert!(word(&shell, cx).contains(&*words::KEYS_TOO_FEW.text()));
    press(&shell, cx, "shortcut-with-0");
    press(&shell, cx, "shortcut-with-1");
    press(&shell, cx, "shortcut-key-43");
    assert!(matches!(
        said(&stage)[..],
        [ToResident::Keys { keys: Some(keys), anyway: false, .. }] if keys == m()
    ));
}

#[gpui::test]
fn the_kept_combination_is_asked_for_at_the_start(cx: &mut TestAppContext) {
    let stage = Stage::new();
    Store::open(stage.folder(), &ITEMS, false)
        .save(&Changes::from([(SHORTCUT, m().choice())]), 0)
        .unwrap();
    let (shell, cx) = start(&stage, cx, stays(false));
    assert!(matches!(
        said(&stage)[..],
        [ToResident::Keys { keys: Some(keys), anyway: true, .. }] if keys == m()
    ));
    // It cannot be had, and nothing comes up for that (SM-REQ-933).
    let unusable = Now {
        keys: KeysNow {
            wanted: Some(m()),
            why: Some(NotKeys::Taken),
        },
        ..stays(false)
    };
    hears(&shell, cx, ToWindow::Keys(1, Err(NotKeys::Taken)));
    hears(&shell, cx, ToWindow::Now(unusable));
    assert!(shell.update(cx, |s, _| s.notices().is_empty()));
    press(&shell, cx, "shortcut-retry");
    let said = said(&stage);
    let [ToResident::Keys {
        number,
        anyway: true,
        ..
    }] = said[..]
    else {
        panic!("{said:?}")
    };
    hears(&shell, cx, ToWindow::Keys(number, Ok(())));
    assert!(word(&shell, cx).contains(&*m().word().text()));
    assert_eq!(kept(&stage), m().choice());
}

#[gpui::test]
fn a_reset_turns_all_of_it_off(cx: &mut TestAppContext) {
    let stage = Stage::new();
    Store::open(stage.folder(), &ITEMS, false)
        .save(&Changes::from([(SHORTCUT, m().choice())]), 0)
        .unwrap();
    let now = Now {
        keys: KeysNow {
            wanted: Some(m()),
            why: None,
        },
        ..stays(true)
    };
    let (shell, cx) = start(&stage, cx, now);
    assert!(said(&stage).is_empty(), "the other process has them");
    let reset = |cx: &mut VisualTestContext| {
        press(&shell, cx, "reset");
        wait(&shell, cx);
        key(cx, "tab");
        key(cx, "enter");
    };
    let done =
        |cx: &mut VisualTestContext| shell.update(cx, |s, _| s.done.as_ref().map(|d| d.text()));
    // What cannot be kept changes none of the three (SM-REQ-904).
    stage.is_full(true);
    reset(cx);
    until(&shell, cx, |s| s.done.is_some());
    assert!(said(&stage).is_empty());
    stage.is_full(false);
    shell.update(cx, |s, _| s.done = None);
    reset(cx);
    until(&shell, cx, |s| !s.background.stays());
    let said = said(&stage);
    assert!(said.contains(&ToResident::Stay(1, false)), "{said:?}");
    assert!(
        said.iter()
            .any(|s| matches!(s, ToResident::Keys { keys: None, .. })),
        "{said:?}"
    );
    // All of it is only said to be so when FinalTools has done its part.
    assert_eq!(done(cx), None);
    let heard = |heard, on| Now { heard, ..stays(on) };
    hears(&shell, cx, ToWindow::Now(heard(1, true)));
    assert_eq!(done(cx), Some(words::RESET_BUT_BACKGROUND.text()));
    reset(cx);
    until(&shell, cx, |s| !s.background.stays());
    hears(&shell, cx, ToWindow::Now(heard(2, false)));
    assert_eq!(done(cx), Some(words::RESET_DONE.text()));
    // Where nothing stays there is nothing to wait for.
    shell.update(cx, |s, _| s.done = None);
    reset(cx);
    until(&shell, cx, |s| s.done.is_some());
    assert_eq!(done(cx), Some(words::RESET_DONE.text()));
}

#[gpui::test]
fn a_reset_waits_for_a_background_that_is_being_turned_off(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx, stays(true));
    let reset = |cx: &mut VisualTestContext| {
        press(&shell, cx, "reset");
        wait(&shell, cx);
        key(cx, "tab");
        key(cx, "enter");
        wait(&shell, cx);
    };
    let done =
        |cx: &mut VisualTestContext| shell.update(cx, |s, _| s.done.as_ref().map(|d| d.text()));
    let heard = |heard, on| Now { heard, ..stays(on) };
    press(&shell, cx, SWITCH);
    assert_eq!(said(&stage), [ToResident::Stay(1, false)]);
    // Twice, too.
    for _ in 0..2 {
        reset(cx);
        until(&shell, cx, |s| s.background.is_reset);
        assert_eq!(done(cx), None);
    }
    assert!(said(&stage).is_empty(), "it is asked already");
    hears(&shell, cx, ToWindow::Now(heard(1, true)));
    assert_eq!(done(cx), Some(words::RESET_BUT_BACKGROUND.text()));
    press(&shell, cx, SWITCH);
    reset(cx);
    until(&shell, cx, |s| s.background.is_reset);
    hears(&shell, cx, ToWindow::Now(heard(2, false)));
    assert_eq!(done(cx), Some(words::RESET_DONE.text()));
}

#[gpui::test]
fn what_was_pressed_for_a_choosing_that_is_over_is_nothing(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx, stays(false));
    press(&shell, cx, KEYS_SWITCH);
    let first = shell.update(cx, |s, _| s.background.listens.get()).unwrap();
    shell.update_in(cx, |s, window, cx| s.choose_keys(false, window, cx));
    pressed_for(&shell, cx, first, BOTH, ONE);
    // Nor is it for the next one.
    shell.update_in(cx, |s, window, cx| s.choose_keys(true, window, cx));
    cx.run_until_parked();
    pressed_for(&shell, cx, first, BOTH, ONE);
    assert!(said(&stage).is_empty() && word(&shell, cx).is_empty());
    pressed(&shell, cx, BOTH, ONE);
    assert_eq!(said(&stage).len(), 1);
}

fn with_keys(why: Option<NotKeys>) -> Now {
    Now {
        keys: KeysNow {
            wanted: Some(m()),
            why,
        },
        ..stays(false)
    }
}

fn keep_m(stage: &Stage) {
    Store::open(stage.folder(), &ITEMS, false)
        .save(&Changes::from([(SHORTCUT, m().choice())]), 0)
        .unwrap();
}

/// Tried again once another is the one, the old one would take its place.
#[gpui::test]
fn what_is_not_chosen_any_more_is_not_tried_again(cx: &mut TestAppContext) {
    let stage = Stage::new();
    keep_m(&stage);
    let (shell, cx) = start(&stage, cx, with_keys(Some(NotKeys::Taken)));
    press(&shell, cx, "shortcut-change");
    pressed(&shell, cx, BOTH, OTHER);
    press(&shell, cx, "shortcut-retry");
    assert_eq!(said(&stage).len(), 1, "it waits for the answer");
    hears(&shell, cx, ToWindow::Keys(1, Ok(())));
    until(&shell, cx, |s| !s.settings.has_changes());
    assert!(said(&stage).is_empty());
    // As long as it is the one, it is.
    press(&shell, cx, "shortcut-change");
    pressed(&shell, cx, BOTH, ONE);
    hears(&shell, cx, ToWindow::Keys(2, Ok(())));
    hears(&shell, cx, ToWindow::Now(with_keys(Some(NotKeys::Taken))));
    until(&shell, cx, |s| !s.settings.has_changes());
    said(&stage);
    press(&shell, cx, "shortcut-change");
    pressed(&shell, cx, BOTH, OTHER);
    press(&shell, cx, "shortcut-retry");
    hears(&shell, cx, ToWindow::Keys(3, Err(NotKeys::Taken)));
    let said = said(&stage);
    assert!(
        matches!(said[..], [_, ToResident::Keys { keys: Some(keys), anyway: true, .. }] if keys == m()),
        "{said:?}"
    );
}

#[gpui::test]
fn turned_off_while_another_is_chosen_it_stays_off(cx: &mut TestAppContext) {
    let stage = Stage::new();
    keep_m(&stage);
    let (shell, cx) = start(&stage, cx, with_keys(None));
    press(&shell, cx, "shortcut-change");
    let number = shell.update(cx, |s, _| s.background.choosings);
    press(&shell, cx, KEYS_SWITCH);
    // It was pressed before that, and comes after it.
    pressed_for(&shell, cx, number, BOTH, OTHER);
    hears(&shell, cx, ToWindow::Keys(1, Ok(())));
    until(&shell, cx, |s| !s.settings.has_changes());
    assert!(matches!(
        said(&stage)[..],
        [ToResident::Keys { keys: None, .. }]
    ));
    assert_eq!(kept(&stage), 0);
}

/// The answer to that is not for whoever chooses again meanwhile.
#[gpui::test]
fn one_is_chosen_while_the_last_is_still_being_turned_off(cx: &mut TestAppContext) {
    let stage = Stage::new();
    keep_m(&stage);
    let (shell, cx) = start(&stage, cx, with_keys(None));
    press(&shell, cx, KEYS_SWITCH);
    press(&shell, cx, "shortcut-change");
    let number = shell.update(cx, |s, _| s.background.choosings);
    hears(&shell, cx, ToWindow::Keys(1, Ok(())));
    until(&shell, cx, |s| !s.settings.has_changes());
    assert_eq!(kept(&stage), 0);
    said(&stage);
    pressed_for(&shell, cx, number, BOTH, OTHER);
    assert!(matches!(
        said(&stage)[..],
        [ToResident::Keys { keys: Some(_), .. }]
    ));
}

/// What was taken back does not come with its answer after all.
#[gpui::test]
fn a_choice_that_is_taken_back_is_not_kept(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx, stays(false));
    press(&shell, cx, KEYS_SWITCH);
    pressed(&shell, cx, BOTH, ONE);
    pressed(&shell, cx, BOTH, OTHER);
    assert_eq!(said(&stage).len(), 1, "the second waits");
    shell.update_in(cx, |s, window, cx| s.choose_keys(false, window, cx));
    hears(&shell, cx, ToWindow::Keys(1, Ok(())));
    assert_eq!(kept(&stage), 0);
    assert!(!shell.update(cx, |s, _| s.settings.has_changes()));
    // Windows is to have it back.
    let none = ToResident::Keys {
        number: 2,
        keys: None,
        anyway: true,
    };
    assert_eq!(said(&stage), [none]);
    hears(&shell, cx, ToWindow::Keys(2, Ok(())));
    assert!(said(&stage).is_empty());
    assert!(word(&shell, cx).is_empty());
}

#[gpui::test]
fn the_menu_leads_to_the_settings_and_not_away_from_a_question(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx, stays(true));
    press(&shell, cx, Page::About.key());
    let show = |number| ToWindow::Show {
        number,
        to_background: true,
    };
    hears(&shell, cx, show(1));
    assert_eq!(shell.update(cx, |s, _| s.page), Page::Settings);
    assert_eq!(at(&shell, cx), SWITCH);
    press(&shell, cx, Page::Settings.key());
    press(&shell, cx, "reset");
    hears(&shell, cx, show(2));
    assert_eq!(asks(&shell, cx), Some(Question::Reset));
    assert_eq!(at(&shell, cx), crate::shell::controls::CANCEL);
    assert_eq!(said(&stage), [ToResident::Shown(1), ToResident::Shown(2)]);
}

#[gpui::test]
fn the_end_of_all_asks_about_changes_and_takes_no_for_an_answer(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx, stays(true));
    stage.is_full(true);
    press(&shell, cx, "appearance-2");
    until(&shell, cx, |s| s.settings.failure.is_some());
    hears(&shell, cx, ToWindow::End);
    until(&shell, cx, |s| s.asking.is_some());
    assert_eq!(said(&stage), [ToResident::Asks]);
    key(cx, "enter");
    assert_eq!(asks(&shell, cx), None);
    assert_eq!(said(&stage), [ToResident::Declined]);
    // Closed later, that is all it is.
    shell.update_in(cx, |s, window, cx| s.may_close(window, cx));
    until(&shell, cx, |s| s.asking.is_some());
    assert!(said(&stage).is_empty());
    // Asked already as the end comes.
    hears(&shell, cx, ToWindow::End);
    assert_eq!(said(&stage), [ToResident::Asks]);
    wait(&shell, cx);
    key(cx, "tab");
    key(cx, "enter");
    assert_eq!(said(&stage), [ToResident::Goes]);
    assert!(cx.cx.windows().is_empty());
}

#[gpui::test]
fn without_changes_the_end_of_all_asks_nothing(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx, stays(true));
    shell.update_in(cx, |s, window, cx| {
        s.take(Letter::Resident(ToWindow::End), window, cx)
    });
    cx.run_until_parked();
    assert!(cx.cx.windows().is_empty() && said(&stage).is_empty());
}

#[gpui::test]
fn an_icon_that_cannot_be_had_is_told_at_the_top(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let failed = Now {
        tray: Tray::Failed,
        ..stays(true)
    };
    let (shell, cx) = start(&stage, cx, failed);
    let is_told = |cx: &mut VisualTestContext| {
        shell.update(cx, |s, _| s.notices().iter().any(|n| n.key == "tray"))
    };
    assert!(is_told(cx));
    press(&shell, cx, "tray-dismiss");
    assert!(!is_told(cx));
}

#[gpui::test]
fn the_information_says_that_there_are_keys_and_not_which(cx: &mut TestAppContext) {
    let stage = Stage::new();
    Store::open(stage.folder(), &ITEMS, false)
        .save(&Changes::from([(SHORTCUT, m().choice())]), 0)
        .unwrap();
    let now = Now {
        keys: KeysNow {
            wanted: Some(m()),
            why: None,
        },
        ..stays(true)
    };
    let (shell, cx) = start(&stage, cx, now);
    shell.update(cx, |s, _| s.wants_info());
    until(&shell, cx, |s| s.asking.is_some());
    let Some(Question::CopyInfo(text)) = asks(&shell, cx) else {
        panic!()
    };
    let is = words::INFO_SETTING.with(&[&words::SHORTCUT.text(), &words::ON.text()]);
    assert!(text.contains(&*is), "{text}");
    assert!(!text.contains(&*m().word().text()), "{text}");
}
