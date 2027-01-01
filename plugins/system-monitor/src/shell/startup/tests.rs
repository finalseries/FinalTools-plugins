//! A person at the page of what is started when they sign in. What is switched is in a hive and in folders of the test's
//! own: nothing of the computer is read or changed.

use gpui::{px, Entity, TestAppContext, VisualTestContext};

use super::super::processes::tests::{few, open as open_processes, Taken};
use super::super::tests::{
    asks, at, goes_over, in_english, key, next_frame, press, tab_to, until, wait, Stage,
};
use super::super::{controls, Question};
use super::*;
use crate::shell::listed::{Pane, TYPED};
use crate::startup::table::ALL;

const LIST: &str = OfStartup::LIST;
const SEARCH: &str = OfStartup::SEARCH;
const FIELDS: &str = OfStartup::FIELDS;
use crate::disk::tests::Temp;
use crate::disk::Folder;
use crate::startup::records::{Records, FILE};
use crate::startup::switch::Saved;
use crate::startup::sys::{Roots, TEXT};
use crate::startup::table::tests::row;

fn open<'a>(
    stage: &Stage,
    cx: &'a mut TestAppContext,
    with: Option<With>,
) -> (Entity<Shell>, &'a mut VisualTestContext, Taken) {
    let (shell, cx, taken) = open_processes(stage, cx, few());
    shell.update(cx, |s, _| s.startup.with = with);
    press(&shell, cx, "page-startup");
    (shell, cx, taken)
}

fn give(shell: &Entity<Shell>, cx: &mut VisualTestContext, rows: Vec<Row>, records: Option<Told>) {
    let snapshot = Snapshot {
        rows,
        places: Origin::ALL
            .map(|of| (of, Shown::Value(Ok(()))))
            .into_iter()
            .collect(),
        records,
    };
    shell.update(cx, |s, cx| s.show_startup_as(snapshot, cx));
    settle(cx);
}

/// From now on a key is for what is there now.
fn settle(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(55));
}

const KNOWN: Option<Told> = Some(Told::Known { has_unknown: false });

fn three() -> Vec<Row> {
    vec![
        row(Origin::UserRun, "alpha", State::On),
        row(Origin::MachineRun, "beta", State::Off),
        row(Origin::UserFolder, "gamma.lnk", State::Off),
    ]
}

fn chosen(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    shell.update(cx, |s, _| {
        let row = s.startup.page.table.chosen_row()?;
        Some(row.item.name.shown())
    })
}

fn word(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    shell.update(cx, |s, _| s.startup.page.word.to_string())
}

fn next_taken(shell: &Entity<Shell>, cx: &mut VisualTestContext, taken: &Taken) -> String {
    until(shell, cx, |_| !taken.lock().unwrap().is_empty());
    let copied = words::COPIED.text();
    until(shell, cx, |s| {
        s.startup.page.word.starts_with(copied.as_str())
    });
    taken.lock().unwrap().remove(0).0
}

/// Places of the test's own, with `a` in the person's part of the registry.
fn apart(temp: &Temp, stage: &Stage) -> With {
    let with = With {
        roots: Arc::new(Roots::apart(&temp.0)),
        folder: stage.folder(),
        awake: Arc::new(|_| Power::On),
    };
    with.roots
        .plant(&a(), Some((TEXT, &text("one.exe --secret"))));
    with
}

/// How it is spoken of: another may have the same name.
fn said(before: &str) -> String {
    let name = name_of(&a(), &Outside::of("a", LONG));
    format!("{before} {name}")
}

fn a() -> Key {
    Key::new(Origin::UserRun, &[u16::from(b'a')])
}

fn text(of: &str) -> Vec<u8> {
    let units = of.encode_utf16().chain([0]);
    units.flat_map(u16::to_le_bytes).collect()
}

fn until_state(shell: &Entity<Shell>, cx: &mut VisualTestContext, state: State, by_us: bool) {
    until(shell, cx, |s| {
        let row = s.startup.page.table.find(&a());
        !s.startup.is_busy()
            && row.is_some_and(|r| r.item.state == state && r.by_us.is_some() == by_us)
    });
    settle(cx);
}

fn records(folder: &Folder) -> usize {
    match Records::read(folder) {
        Records::Known(book) => book.entries().count(),
        other => panic!("{other:?}"),
    }
}

#[gpui::test]
fn how_many_were_found_is_not_said_of_another_page(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, None);
    give(&shell, cx, three(), KNOWN);
    shell.update(cx, |s, cx| {
        s.startup.page.search.update(cx, |f, cx| f.set("alp", cx));
        s.search_in::<OfStartup>(cx);
    });
    press(&shell, cx, "page-about");
    let before = shell.update(cx, |s, _| s.aloud.said().clone());
    cx.executor().advance_clock(TYPED * 2);
    cx.run_until_parked();
    assert_eq!(shell.update(cx, |s, _| s.aloud.said().clone()), before);
}

#[gpui::test]
fn all_can_be_done_with_the_keyboard(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, taken) = open(&stage, cx, None);
    give(&shell, cx, three(), KNOWN);

    key(cx, "ctrl-f");
    assert_eq!(at(&shell, cx), SEARCH);
    cx.simulate_input("GAMMA");
    settle(cx);
    assert_eq!(
        shell.update(cx, |s, _| s.startup.page.table.count()),
        (1, 3)
    );
    key(cx, "escape");
    settle(cx);
    assert_eq!(
        shell.update(cx, |s, _| s.startup.page.table.count()),
        (3, 3)
    );
    key(cx, "down");
    assert_eq!(at(&shell, cx), LIST);
    key(cx, "home");
    assert_eq!(chosen(&shell, cx).as_deref(), Some("alpha"));
    settle(cx);
    key(cx, "ctrl-c");
    let copied = next_taken(&shell, cx, &taken);
    assert!(
        copied.contains("alpha\t启用\t目前用户\t注册表\t"),
        "{copied}"
    );
    assert!(!copied.contains("secret"), "{copied}");

    key(cx, "enter");
    assert_eq!(at(&shell, cx), FIELDS);
    assert_eq!(shell.update(cx, |s, _| s.startup.page.field()), Some(0));
    let command = ALL.iter().position(|f| *f == Field::Command).unwrap();
    for _ in 0..command {
        key(cx, "down");
    }
    assert_eq!(
        shell.update(cx, |s, _| s.startup.page.field()),
        Some(command)
    );
    key(cx, "ctrl-c");
    assert_eq!(word(&shell, cx), words::NOT_COPIED_STARTUP.text().as_str());
    assert!(taken.lock().unwrap().is_empty());
    key(cx, "escape");
    assert_eq!(at(&shell, cx), LIST);
    assert_eq!(shell.update(cx, |s, _| s.startup.page.field()), None);

    key(cx, "shift-f10");
    assert_eq!(at(&shell, cx), "menu-0");
    key(cx, "escape");
    assert_eq!(at(&shell, cx), LIST);

    press(&shell, cx, "startup-title-name");
    let first = shell.update(cx, |s, _| {
        let rows = s.startup.page.table.rows();
        rows[0].row.item.name.shown()
    });
    assert_eq!(first, "gamma.lnk");
}

/// Nor is it said that there are none before that is known (SM-EDGE-710).
#[gpui::test]
fn what_is_not_read_yet_is_not_said_to_be_none(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, None);
    let looks = |cx: &mut VisualTestContext| {
        shell.update(cx, |s, cx| {
            s.startup.page.search.update(cx, |f, cx| f.set("alp", cx));
            s.search_in::<OfStartup>(cx);
        });
        cx.executor().advance_clock(TYPED * 2);
        cx.run_until_parked();
        shell.update(cx, |s, _| s.aloud.said().to_string())
    };
    let is = |said: String, word: words::Word| assert!(said.contains(&*word.text()), "{said}");
    is(looks(cx), words::LOADING);
    let not_read = Shown::Unavailable(crate::source::Lack::Unknown);
    shell.update(cx, |s, _| {
        s.startup.places = vec![(Origin::UserRun, not_read)]
    });
    is(looks(cx), words::STARTUP_NONE_READ);
    let read = Shown::Value(Ok(()));
    shell.update(cx, |s, _| s.startup.places = vec![(Origin::UserRun, read)]);
    is(looks(cx), words::STARTUP_NONE);
}

/// Only what says so switches anything: no letter, no Enter, no two presses (SM-REQ-714).
#[gpui::test]
fn no_key_switches_anything(cx: &mut TestAppContext) {
    let (stage, temp) = (Stage::new(), Temp::new());
    let with = apart(&temp, &stage);
    let (shell, cx, _) = open(&stage, cx, Some(with.clone()));
    until_state(&shell, cx, State::On, false);
    tab_to(&shell, cx, LIST);
    key(cx, "home");
    let keys = ('a'..='z').chain('0'..='9').map(|c| c.to_string());
    let others = ["delete", "backspace", "insert", "space", "ctrl-enter"].map(String::from);
    for name in keys.chain(others) {
        cx.simulate_keystrokes(&name);
        cx.run_until_parked();
        assert_eq!(at(&shell, cx), LIST, "{name}");
        assert_eq!(asks(&shell, cx), None, "{name}");
    }
    settle(cx);
    key(cx, "enter");
    assert_eq!(at(&shell, cx), FIELDS, "it is looked at closer");
    assert!(shell.update(cx, |s, _| !s.startup.is_busy()));
    assert_eq!(with.roots.saved(&a()), Ok(Saved::None));
    assert_eq!(records(&with.folder), 0);
}

#[gpui::test]
fn one_is_switched_off_and_on_again(cx: &mut TestAppContext) {
    let (stage, temp) = (Stage::new(), Temp::new());
    let with = apart(&temp, &stage);
    let (shell, cx, _) = open(&stage, cx, Some(with.clone()));
    until_state(&shell, cx, State::On, false);
    press(&shell, cx, "startup-switch");
    assert_eq!(word(&shell, cx), "还没有选取启动项");
    tab_to(&shell, cx, LIST);
    key(cx, "home");
    press(&shell, cx, "startup-switch");
    until_state(&shell, cx, State::Off, true);
    assert!(word(&shell, cx).starts_with(&said("已停用")));
    assert_eq!(chosen(&shell, cx).as_deref(), Some("a"), "it stays chosen");
    assert_eq!(records(&with.folder), 1);

    // Pressed twice in haste, and whatever else was chosen between.
    tab_to(&shell, cx, "startup-switch");
    // As if its word had changed only now, however long it took to come here.
    let changes_now = |s: &Shell| {
        let own = s.startup.page.table.chosen_row().unwrap().clone();
        s.offers(&row(Origin::UserRun, "a", State::On));
        s.startup.changed.borrow_mut().clear();
        s.offers(&own);
        own
    };
    shell.update(cx, |s, _| changes_now(s));
    key(cx, "enter");
    assert!(shell.update(cx, |s, _| !s.startup.is_busy()));
    shell.update(cx, |s, _| {
        let own = changes_now(s);
        s.offers(&row(Origin::UserRun, "another", State::On));
        s.offers(&own);
        assert!(s.is_offered_too_new(&own));
        // The other was chosen before it was known what came of the first, and that one again only afterwards.
        s.startup.changed.borrow_mut().clear();
        let before = row(Origin::UserRun, "a", State::On);
        s.offers(&before);
        s.startup.changed.borrow_mut().clear();
        s.offers(&row(Origin::UserRun, "another", State::On));
        s.offers(&own);
        assert!(s.is_offered_too_new(&own));
    });
    assert!(word(&shell, cx).starts_with(&said("已停用")));
    std::thread::sleep(READY);
    press(&shell, cx, "startup-switch");
    until_state(&shell, cx, State::On, false);
    assert_eq!(asks(&shell, cx), None, "it is as it was then");
    assert!(word(&shell, cx).starts_with(&said("已启用")));
    assert_eq!(with.roots.saved(&a()), Ok(Saved::None));
    assert_eq!(records(&with.folder), 0);
}

#[gpui::test]
fn one_that_is_another_by_now_is_asked_about(cx: &mut TestAppContext) {
    let (stage, temp) = (Stage::new(), Temp::new());
    let with = apart(&temp, &stage);
    let (shell, cx, _) = open(&stage, cx, Some(with.clone()));
    until_state(&shell, cx, State::On, false);
    tab_to(&shell, cx, LIST);
    key(cx, "home");
    press(&shell, cx, "startup-switch");
    until_state(&shell, cx, State::Off, true);
    let off = with.roots.saved(&a());

    let other = text("other.exe");
    with.roots.plant(&a(), Some((TEXT, &other)));
    // Of the one that was seen before nothing is done.
    std::thread::sleep(READY);
    press(&shell, cx, "startup-switch");
    until(&shell, cx, |s| !s.startup.is_busy());
    assert!(
        word(&shell, cx).starts_with(&said("没有改变")),
        "{}",
        word(&shell, cx)
    );
    assert_eq!(with.roots.saved(&a()), off);

    let is_new = |s: &Shell| {
        let row = s.startup.page.table.find(&a());
        row.is_some_and(|r| r.ask == Some(Ask::Changed))
    };
    until(&shell, cx, is_new);
    settle(cx);
    for with_key in ["enter", "escape"] {
        press(&shell, cx, "startup-switch");
        let Some(Question::Enable(of)) = asks(&shell, cx) else {
            panic!("it is not asked about");
        };
        assert_eq!(of.command.shown(), "other.exe");
        assert_eq!(at(&shell, cx), controls::CANCEL);
        wait(&shell, cx);
        key(cx, with_key);
        assert_eq!(asks(&shell, cx), None);
        assert_eq!(with.roots.saved(&a()), off);
    }
    press(&shell, cx, "startup-switch");
    wait(&shell, cx);
    tab_to(&shell, cx, controls::CONFIRM);
    key(cx, "enter");
    until_state(&shell, cx, State::On, false);
    assert_eq!(records(&with.folder), 0);
}

#[gpui::test]
fn what_is_not_switched_here_says_why(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, None);
    give(&shell, cx, three(), KNOWN);
    tab_to(&shell, cx, LIST);
    key(cx, "home");
    settle(cx);
    key(cx, "down");
    assert_eq!(chosen(&shell, cx).as_deref(), Some("beta"));
    press(&shell, cx, "startup-switch");
    let why = words::LOCKED_MACHINE.text();
    assert_eq!(word(&shell, cx), format!("不能启用：{why}"));

    // With the program in its place that may, Windows asks: no test ever says yes.
    shell.update(cx, |s, _| s.has_acts = true);
    wait(&shell, cx);
    press(&shell, cx, "startup-switch");
    until(&shell, cx, |s| !s.startup.is_busy());
    let now = word(&shell, cx);
    assert!(now.starts_with("没有改变"), "{now}");
    assert!(now.contains(&*words::HEAT_REFUSED.text()));
    shell.update(cx, |s, _| s.has_acts = false);

    // Nothing is switched off that could not be written down.
    give(&shell, cx, three(), Some(Told::Busy));
    tab_to(&shell, cx, LIST);
    key(cx, "home");
    press(&shell, cx, "startup-switch");
    let why = words::LOCKED_RECORDS.text();
    assert_eq!(word(&shell, cx), format!("不能停用：{why}"));
}

#[gpui::test]
fn records_nobody_can_read_are_kept_and_begun_anew(cx: &mut TestAppContext) {
    let (stage, temp) = (Stage::new(), Temp::new());
    let with = apart(&temp, &stage);
    let (shell, cx, _) = open(&stage, cx, Some(with.clone()));
    std::fs::write(with.folder.path().join(FILE), "nothing").unwrap();
    let is_broken = |s: &Shell| matches!(s.startup.records, Some(Told::Broken(_)));
    shell.update(cx, |s, _| s.startup.hub.as_mut().unwrap().hurry());
    shell.update_in(cx, |s, window, cx| s.read_startup(window, cx));
    until(&shell, cx, is_broken);
    settle(cx);
    press(&shell, cx, "startup-begin");
    until(
        &shell,
        cx,
        |s| matches!(&s.startup.kept, Shown::Value(kept) if kept.len() == 1),
    );
    assert!(word(&shell, cx).starts_with("已重新开始记录"));
    until(&shell, cx, |s| s.startup.records == KNOWN);
    assert_eq!(records(&with.folder), 0);

    // An answer from before the last question comes late.
    shell.update(cx, |s, _| {
        s.read_startup_kept();
        s.startup_kept_read(1, Some(vec!["old".into(); 7]));
        assert!(matches!(&s.startup.kept, Shown::Value(kept) if kept.len() == 1));
    });
    press(&shell, cx, "page-settings");
    press(&shell, cx, "records-clear");
    assert_eq!(asks(&shell, cx), Some(Question::ClearRecords));
    wait(&shell, cx);
    tab_to(&shell, cx, controls::CONFIRM);
    key(cx, "enter");
    until(
        &shell,
        cx,
        |s| matches!(&s.startup.kept, Shown::Value(kept) if kept.is_empty()),
    );
}

/// Another program has taken it away.
#[gpui::test]
fn it_is_said_when_the_chosen_one_is_gone(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, None);
    give(&shell, cx, three(), KNOWN);
    tab_to(&shell, cx, LIST);
    key(cx, "home");
    key(cx, "enter");
    shell.update(cx, |s, _| s.startup.page.still = None);
    give(&shell, cx, three()[1..].to_vec(), KNOWN);
    assert_eq!(chosen(&shell, cx), None);
    assert_eq!(shell.update(cx, |s, _| s.startup.page.field()), None);
    assert!(word(&shell, cx).contains("alpha"));
    assert_ne!(at(&shell, cx), "", "the keyboard is somewhere");
}

#[gpui::test]
fn the_smallest_window_with_the_largest_text_has_room_for_all(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, None);
    give(&shell, cx, three(), KNOWN);
    shell.update_in(cx, |s, window, cx| {
        s.look.text = 2.25;
        s.dress(window);
        cx.notify();
    });
    cx.simulate_resize(gpui::size(px(640.), px(480.)));
    let first = three()[0].item.key.clone();
    shell.update_in(cx, |s, window, cx| {
        s.open_listed::<OfStartup>(&first, false, window, cx)
    });
    for name in [
        SEARCH,
        "startup-switch",
        "startup-title-path",
        LIST,
        "startup-closer-switch",
        FIELDS,
    ] {
        tab_to(&shell, cx, name);
        next_frame(&shell, cx);
    }
    let (list, page) = shell.update(cx, |s, _| {
        let list = s.startup.page.list.0.borrow().base_handle.bounds();
        (list, s.page_scroll.clone())
    });
    assert!(page.max_offset().y > px(0.), "it is longer than the window");
    assert!(list.size.height > px(16. * 2.25 * 4.), "{list:?}");
    assert!(list.size.width <= px(640.), "nothing is aside: {list:?}");
}

#[gpui::test]
fn they_are_in_english_too(cx: &mut TestAppContext) {
    lang::with(lang::Lang::En, || {
        let stage = Stage::new();
        let (shell, cx, _) = open(&stage, cx, None);
        give(&shell, cx, three(), KNOWN);
        let all = in_english(cx);
        assert!(all.contains("1 app starts when you sign in"), "{all}");
        tab_to(&shell, cx, LIST);
        key(cx, "home");
        key(cx, "enter");
        in_english(cx);
        give(&shell, cx, three(), Some(Told::Broken(Some("old".into()))));
        let all = in_english(cx);
        let both = "asked each time. After you choose, the oldest saved original is deleted: old";
        assert!(all.contains(both), "{all}");
    });
}

#[gpui::test]
fn what_came_of_it_goes_over_to_another_language(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, None);
    give(&shell, cx, three(), KNOWN);
    for outcome in [
        Outcome::Done,
        Outcome::Unchanged(Why::Gone),
        Outcome::Unsure(Why::NoRecords),
    ] {
        shell.update(cx, |s, cx| {
            let word = s.switched(&a(), false, outcome);
            s.say(word, cx);
        });
        assert!(lang::has_chinese(&word(&shell, cx)));
        lang::with(lang::Lang::En, || {
            goes_over(&shell, cx);
            let word = word(&shell, cx);
            assert!(!word.is_empty() && !lang::has_chinese(&word), "{word}");
        });
    }
}

/// The same of one that is for every account.
#[gpui::test]
fn what_an_administrator_did_goes_over_to_another_language(cx: &mut TestAppContext) {
    use crate::acts::Outcome;
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, None);
    give(&shell, cx, three(), KNOWN);
    for (came, says) in [
        (Outcome::Done, "is off"),
        (Outcome::Refused, "It wasn’t allowed when Windows asked."),
        (Outcome::Failed(5), "Windows doesn’t allow it even"),
        (Outcome::Unknown, "Unknown reason. Check it"),
    ] {
        let key = Key::new(Origin::MachineRun, &[u16::from(b'b')]);
        shell.update_in(cx, |s, window, cx| {
            s.startup_acted(&key, true, came, window, cx);
        });
        assert!(lang::has_chinese(&word(&shell, cx)));
        lang::with(lang::Lang::En, || {
            goes_over(&shell, cx);
            let word = word(&shell, cx);
            assert!(word.contains(says) && !lang::has_chinese(&word), "{word}");
        });
    }
}
