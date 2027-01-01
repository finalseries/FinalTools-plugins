//! A person at the page of services, and at the names of services beside those of processes. What is shown is made up:
//! nothing of the computer is read.

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::super::going;
use super::super::listed::{Fate, Pane, TYPED};
use super::super::processes::tests::{few, give as give_processes, open as open_processes, Taken};
use super::super::tests::{at, goes_over, in_english, key, press, tab_to, until, wait, Stage};
use super::*;
use crate::metrics::identity::Sequence;
use crate::processes::field::Part;
use crate::processes::tests::id;
use crate::services::hub::Row;
use crate::services::tests::{hosted, other, row};
use crate::source::Lack;

const LIST: &str = OfServices::LIST;
const SEARCH: &str = OfServices::SEARCH;
const FIELDS: &str = OfServices::FIELDS;

fn open<'a>(
    stage: &Stage,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext, Taken) {
    let (shell, cx, taken) = open_processes(stage, cx, few());
    press(&shell, cx, "page-services");
    (shell, cx, taken)
}

fn give(shell: &Entity<Shell>, cx: &mut VisualTestContext, rows: Vec<Row>) {
    give_as(shell, cx, rows, Shown::Value(()));
}

fn give_as(shell: &Entity<Shell>, cx: &mut VisualTestContext, rows: Vec<Row>, states: Shown<()>) {
    let snapshot = Snapshot {
        rows,
        states,
        configs: states,
        refused: 0,
        clock: 9,
    };
    shell.update_in(cx, |s, window, cx| {
        s.show_services_as(snapshot, cx);
        s.arrive(window, cx);
    });
    settle(cx);
}

/// From now on a key is for what is there now.
fn settle(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(55));
}

/// Two in one process, one in another, and one that is stopped.
fn four() -> Vec<Row> {
    vec![
        row("alpha", 4, Some(id(2))),
        row("beta", 4, Some(id(2))),
        row("gamma", 4, Some(id(3))),
        row("delta", 1, None),
    ]
}

fn word(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    shell.update(cx, |s, _| s.services.page.word.to_string())
}

fn names(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.update(cx, |s, _| {
        let rows = s.services.page.table.rows().iter();
        rows.map(|r| r.row.of.name.shown()).collect()
    })
}

fn chosen(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    shell.update(cx, |s, _| {
        let row = s.services.page.table.chosen_row()?;
        Some(row.of.name.shown())
    })
}

fn process_chosen(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<u32> {
    shell.update(cx, |s, _| {
        assert!(s.page == Page::Processes);
        match s.processes.table.chosen()? {
            crate::processes::table::Key::Process(id) => Some(id.pid),
            crate::processes::table::Key::Group(_) => None,
        }
    })
}

fn next_taken(shell: &Entity<Shell>, cx: &mut VisualTestContext, taken: &Taken) -> (String, bool) {
    until(shell, cx, |_| !taken.lock().unwrap().is_empty());
    taken.lock().unwrap().remove(0)
}

fn value(shell: &Entity<Shell>, cx: &mut VisualTestContext, field: Field) -> Vec<Part> {
    shell.update(cx, |s, _| {
        let closer = s.services.page.closer.as_ref().unwrap();
        OfServices::cell(s, &closer.row, field, closer.fate)
    })
}

#[gpui::test]
fn all_can_be_done_with_the_keyboard(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, taken) = open(&stage, cx);
    give(&shell, cx, four());
    assert_eq!(names(&shell, cx), ["alpha", "beta", "delta", "gamma"]);

    key(cx, "ctrl-f");
    assert_eq!(at(&shell, cx), SEARCH);
    cx.simulate_input("GAM");
    settle(cx);
    assert_eq!(names(&shell, cx), ["gamma"]);
    key(cx, "escape");
    settle(cx);
    press(&shell, cx, "services-only-stopped");
    settle(cx);
    assert_eq!(names(&shell, cx), ["delta"]);
    // Only one of the two can be so.
    press(&shell, cx, "services-only-running");
    settle(cx);
    assert_eq!(names(&shell, cx), ["alpha", "beta", "gamma"]);
    press(&shell, cx, "services-only-all");
    settle(cx);

    tab_to(&shell, cx, LIST);
    key(cx, "home");
    settle(cx);
    key(cx, "ctrl-c");
    let (copied, is_private) = next_taken(&shell, cx, &taken);
    assert!(copied.contains("The alpha\t"), "{copied}");
    assert!(!copied.contains("secret") && !is_private, "{copied}");

    key(cx, "enter");
    assert_eq!(at(&shell, cx), FIELDS);
    let command = ALL.iter().position(|f| *f == Field::Command).unwrap();
    for _ in 0..command {
        key(cx, "down");
    }
    key(cx, "ctrl-c");
    assert!(word(&shell, cx).starts_with("没有复制"));
    assert!(taken.lock().unwrap().is_empty());
    key(cx, "escape");
    assert_eq!(at(&shell, cx), LIST);

    key(cx, "shift-f10");
    assert_eq!(at(&shell, cx), "menu-0");
    key(cx, "escape");
    assert_eq!(at(&shell, cx), LIST);

    press(&shell, cx, "services-title-name");
    press(&shell, cx, "services-title-name");
    assert_eq!(names(&shell, cx), ["gamma", "delta", "beta", "alpha"]);
}

/// There is no way to change one but to start or stop it (SM-REQ-834, C20): the page has no control that is not known here.
#[gpui::test]
fn nothing_is_there_that_changes_a_service(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx);
    give(&shell, cx, four());
    tab_to(&shell, cx, LIST);
    key(cx, "home");
    settle(cx);
    key(cx, "enter");
    let names = shell.update(cx, |s, _| s.controls.borrow().names());
    let own = names.iter().filter(|name| name.starts_with("services"));
    for name in own {
        let name = name
            .strip_prefix("services")
            .unwrap()
            .trim_start_matches('-');
        let name = name.strip_prefix("closer-").unwrap_or(name);
        let known = [
            "",
            "search",
            "fields",
            "only-all",
            "look",
            "only-running",
            "only-stopped",
            "process",
            "place",
            "pause",
            "close",
            "copy",
            // The only one that does, and only after Windows has asked (C20).
            "act",
        ];
        let is_title = name.starts_with("title-");
        assert!(known.contains(&name) || is_title, "{name}");
    }
}

fn to(shell: &Entity<Shell>, cx: &mut VisualTestContext, name: &str) {
    tab_to(shell, cx, LIST);
    key(cx, "home");
    settle(cx);
    let count = shell.update(cx, |s, _| s.services.page.table.all().len());
    for _ in 0..count {
        if chosen(shell, cx).as_deref() == Some(name) {
            return;
        }
        key(cx, "down");
        settle(cx);
    }
    panic!("{name} is not in the list");
}

#[gpui::test]
fn one_is_started_or_stopped_only_when_it_can_be(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx);
    let never = other(row("never", 1, None), Start::Disabled, false);
    let stays = other(row("stays", 4, Some(id(3))), Start::Automatic, false);
    let own = row(crate::heat::SERVICE, 4, Some(id(4)));
    let mut all = four();
    all.extend([never, stays, own, row("begins", 2, None)]);
    give(&shell, cx, all.clone());

    // Without the program that does it there is no button in the rows, and the one above says what is missing.
    to(&shell, cx, "alpha");
    press(&shell, cx, "services-act");
    assert!(word(&shell, cx).contains(&*words::ACT_NEEDS_READER.text()));

    shell.update(cx, |s, cx| {
        s.has_acts = true;
        cx.notify();
    });
    settle(cx);
    let why = |shell: &Entity<Shell>, cx: &mut VisualTestContext, name: &str| {
        shell.update(cx, |s, _| {
            let all = s.services.page.table.all();
            let row = all.iter().find(|r| r.of.name.shown() == name).unwrap();
            s.why_not_acted(row).map(|why| why.to_string())
        })
    };
    for (name, word) in [
        ("never", words::SERVICE_DISABLED),
        ("stays", words::SERVICE_STAYS),
        ("begins", words::SERVICE_CHANGES),
        (crate::heat::SERVICE, words::SERVICE_OWN),
    ] {
        assert_eq!(why(&shell, cx, name).as_deref(), Some(&*word.text()));
    }
    for name in ["alpha", "delta"] {
        assert_eq!(why(&shell, cx, name), None, "{name}");
    }

    // No test starts or stops anything: it is as if the person had said no to Windows.
    for (name, word_of) in [
        ("alpha", words::SERVICE_NOT_STOPPED),
        ("delta", words::SERVICE_NOT_STARTED),
    ] {
        to(&shell, cx, name);
        press(&shell, cx, "services-act");
        until(&shell, cx, |s| !s.services.acting);
        let name = Outside::of(&format!("The {name}"), 64).within();
        let refused = word_of.with(&[&name, &words::HEAT_REFUSED.text()]);
        assert_eq!(word(&shell, cx), refused.to_string());
    }
    // The same with a right click or the key for the menu. What was said before is not taken for it.
    shell.update(cx, |s, _| s.services.page.word = Saying::default());
    key(cx, "shift-f10");
    key(cx, "enter");
    until(&shell, cx, |s| !s.services.acting);
    assert!(word(&shell, cx).contains("The delta"));
}

#[gpui::test]
fn what_became_of_it_is_said_by_what_windows_says(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx);
    give(&shell, cx, four());
    let mut said = |stops: bool, how: How| {
        shell.update_in(cx, |s, window, cx| {
            let name = Outside::of("The alpha", 64);
            s.service_done(Came { name, stops, how }, window, cx);
            s.services.page.word.to_string()
        })
    };
    let did = |outcome| How::Did(outcome);
    assert!(said(true, did(Outcome::Done)).starts_with("已停止"));
    assert!(said(false, did(Outcome::Done)).starts_with("已启动"));
    assert!(said(false, did(Outcome::Ended)).contains("自己停止"));
    assert!(said(true, did(Outcome::StillAtIt)).contains("还没有完成"));
    assert!(said(true, did(Outcome::Failed(1234))).contains("1234"));
    assert!(said(true, did(Outcome::Failed(5))).contains(&*words::ACT_DENIED.text()));
    let named = |name: &str| Outside::of(name, 64);
    let few = said(true, How::Needed(vec![named("x"), named("y")]));
    assert!(few.contains("x") && few.contains("y") && !few.contains('2'));
    let many = (0..30).map(|n| named(&format!("s{n}"))).collect();
    let many = said(true, How::Needed(many));
    assert!(
        many.contains("s7") && !many.contains("s8") && many.contains("30"),
        "{many}"
    );
}

#[gpui::test]
fn one_that_goes_is_told_of_and_only_its_names_are_left(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx);
    give(&shell, cx, four());
    tab_to(&shell, cx, LIST);
    key(cx, "home");
    settle(cx);
    key(cx, "enter");
    tab_to(&shell, cx, FIELDS);
    settle(cx);
    let left = four().split_off(1);
    give(&shell, cx, left);
    assert_eq!(chosen(&shell, cx), None);
    assert!(word(&shell, cx).starts_with("选取的服务已移除"));
    let fate = shell.update(cx, |s, _| s.services.page.closer.as_ref().unwrap().fate);
    assert_eq!(fate, Fate::Gone(9));
    let removed = vec![Part::State(Lacking::Removed)];
    for field in ALL {
        let is_name = matches!(field, Field::Display | Field::Name);
        assert_eq!(value(&shell, cx, field) != removed, is_name, "{field:?}");
    }
    // Nor is anything said beside what is not there any more.
    let marks = shell.update(cx, |s, _| {
        let mut row = row("alpha", 4, None);
        let Shown::Value(config) = &mut row.config else {
            unreachable!()
        };
        Arc::make_mut(config).has_trigger = Ok(true);
        [Fate::Here, Fate::Gone(9), Fate::Unknown(Lacking::Removed)]
            .map(|fate| OfServices::beside(s, &row, Field::Start, fate).len())
    });
    assert_eq!(marks, [1, 0, 0]);
    // It is there again, and known by its name (SM-EDGE-806).
    give(&shell, cx, four());
    assert_ne!(value(&shell, cx, Field::State), removed);
    assert_eq!(chosen(&shell, cx), None, "nothing is chosen by itself");
}

/// Nobody knows then whether one is there, so it stays chosen, and it is not said that there are none (SM-EDGE-801).
#[gpui::test]
fn what_cannot_be_read_is_not_said_to_be_gone(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx);
    let said = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.update(cx, |s, cx| s.search_in::<OfServices>(cx));
        cx.executor().advance_clock(TYPED * 2);
        cx.run_until_parked();
        shell.update(cx, |s, _| s.aloud.said().to_string())
    };
    assert!(said(&shell, cx).contains(&*words::LOADING.text()));
    give(&shell, cx, four());
    tab_to(&shell, cx, LIST);
    key(cx, "home");
    settle(cx);
    let denied = Shown::Unavailable(Lack::Denied);
    give_as(&shell, cx, vec![], denied);
    let is_none = word(&shell, cx).contains("已移除");
    assert!(!is_none, "{}", word(&shell, cx));
    assert!(said(&shell, cx).contains(&*words::SERVICES_NONE_READ.text()));
    give(&shell, cx, four());
    assert_eq!(chosen(&shell, cx).as_deref(), Some("alpha"));
}

#[gpui::test]
fn a_page_that_rests_stays_as_it_is(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx);
    give(&shell, cx, four());
    press(&shell, cx, "services-pause");
    assert!(shell.update(cx, |s, _| s.pace_of_services().is_none()));
    let paused = shell.update(cx, |s, _| s.paused_in::<OfServices>());
    assert!(paused.is_some());
    press(&shell, cx, "services-pause");
    // It is still of the past until there is something new.
    give_as(&shell, cx, vec![], Shown::Reading);
    assert_eq!(names(&shell, cx).len(), 4);
    assert!(shell.update(cx, |s, _| s.paused_in::<OfServices>().is_some()));
    give(&shell, cx, four());
    assert!(shell.update(cx, |s, _| s.paused_in::<OfServices>().is_none()));
}

/// Only what somebody looks at is read (SM-REQ-832).
#[gpui::test]
fn it_is_read_only_where_it_is_shown(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx);
    for (page, is_needed, with_configs) in [
        ("page-services", true, true),
        ("page-processes", true, false),
        ("page-links", true, false),
        ("page-startup", false, false),
        ("page-about", false, false),
    ] {
        press(&shell, cx, page);
        let pace = shell.update(cx, |s, _| s.pace_of_services());
        assert_eq!(pace.is_some(), is_needed, "{page}");
        assert_eq!(pace.is_some_and(|p| p.with_configs), with_configs, "{page}");
    }
}

/// SM-REQ-815: only if it is still the one that was shown.
#[gpui::test]
fn one_goes_to_its_process_and_nowhere_else(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx);
    give(&shell, cx, four());
    tab_to(&shell, cx, LIST);
    key(cx, "home");
    settle(cx);
    let checked = |shell: &Entity<Shell>, cx: &mut VisualTestContext, result| {
        shell.update_in(cx, |s, window, cx| {
            let number = s.going.expects();
            s.checked(number, result, window, cx);
        });
        cx.run_until_parked();
    };
    checked(&shell, cx, Err(words::PROCESS_NOT_ITS));
    assert_eq!(word(&shell, cx), words::PROCESS_NOT_ITS.text().as_str());
    assert!(shell.update(cx, |s, _| s.page == Page::Services));

    // Something is looked for there, and another view may be on.
    shell.update(cx, |s, cx| {
        let search = s.processes.search_field();
        search.update(cx, |f, cx| f.set("b.exe", cx));
    });
    checked(&shell, cx, Ok(id(3)));
    assert_eq!(process_chosen(&shell, cx), None, "the list is of before");
    give_processes(&shell, cx, few());
    shell.update_in(cx, |s, window, cx| s.arrive(window, cx));
    assert_eq!(process_chosen(&shell, cx), Some(3));

    // It ended meanwhile.
    press(&shell, cx, "page-services");
    checked(&shell, cx, Ok(id(77)));
    give_processes(&shell, cx, few());
    shell.update_in(cx, |s, window, cx| s.arrive(window, cx));
    let word = shell.update(cx, |s, _| s.processes.word.to_string());
    assert_eq!(word, words::PROCESS_NOT_THERE.text().as_str());

    // Whoever went somewhere else meanwhile stays there.
    press(&shell, cx, "page-services");
    let number = shell.update(cx, |s, _| {
        s.services.page.word = words::GOING_TO_PROCESS.into();
        s.going.expects()
    });
    press(&shell, cx, "page-about");
    let is_said = shell.update(cx, |s, _| !s.services.page.word.is_empty());
    assert!(!is_said, "nothing is looked at any more");
    shell.update_in(cx, |s, window, cx| s.checked(number, Ok(id(3)), window, cx));
    assert!(shell.update(cx, |s, _| s.page == Page::About));
}

#[test]
fn it_is_the_same_process_only_when_all_of_it_is() {
    use crate::hosts::{Doubt, Host};
    use crate::metrics::outside::Outside;
    let of = |id| Host::Of(id, Arc::new(Outside::default()));
    assert_eq!(going::is_same(&id(3), &of(id(3))), Ok(()));
    // The same number, given to another.
    let mut other = id(3);
    other.created = Some(9);
    other.sequence = Sequence::Known(9);
    for now in [of(other), of(id(4)), Host::NotRunning, Host::None] {
        assert_eq!(going::is_same(&id(3), &now), Err(words::PROCESS_NOT_ITS));
    }
    for (doubt, word) in [
        (Doubt::Gone, words::PROCESS_NOT_SAME),
        (Doubt::Another, words::PROCESS_NOT_SAME),
        (Doubt::Later, words::PROCESS_NOT_SAME),
        (Doubt::Changing, words::PROCESS_NOT_SURE),
        (Doubt::Unread, words::PROCESS_NOT_SURE),
    ] {
        assert_eq!(going::is_same(&id(3), &Host::Unsure(3, doubt)), Err(word));
    }
}

/// At the page of processes, with these services beside them.
fn beside(shell: &Entity<Shell>, cx: &mut VisualTestContext, rows: &[Row]) {
    press(shell, cx, "page-processes");
    // What was read before they went to the services may be too old by now to be shown.
    give_processes(shell, cx, few());
    let hosted = hosted(rows);
    shell.update(cx, |s, cx| s.show_hosted(hosted, cx));
    super::super::processes::tests::in_order(shell, cx);
}

/// SM-REQ-810, 813, 814: they are beside the process they run in, and are no part of what is found, sorted or copied.
#[gpui::test]
fn they_are_beside_their_process_and_no_part_of_it(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, taken) = open(&stage, cx);
    beside(&shell, cx, &four());
    let of = |shell: &Entity<Shell>, cx: &mut VisualTestContext, id| {
        shell.update(cx, |s, _| {
            let all = s.processes.services_of(&id)?;
            Some(all.iter().map(|of| of.name.shown()).collect::<Vec<_>>())
        })
    };
    assert_eq!(of(&shell, cx, id(2)).unwrap(), ["alpha", "beta"]);
    assert_eq!(of(&shell, cx, id(3)).unwrap(), ["gamma"]);
    assert_eq!(of(&shell, cx, id(4)), None);
    let mut other = id(2);
    other.created = Some(9);
    other.sequence = Sequence::Known(9);
    assert_eq!(of(&shell, cx, other), None, "it has only the number");

    tab_to(&shell, cx, super::super::processes::LIST);
    key(cx, "home");
    key(cx, "down");
    settle(cx);
    key(cx, "ctrl-c");
    let (copied, _) = next_taken(&shell, cx, &taken);
    assert!(
        copied.contains("a.exe") && !copied.contains("alpha"),
        "{copied}"
    );
    key(cx, "ctrl-f");
    cx.simulate_input("alpha");
    settle(cx);
    let found = shell.update(cx, |s, _| s.processes.table.rows().len());
    assert_eq!(found, 0);
}

/// SM-REQ-811, SM-EDGE-811: a hundred can be gone through to the last, and each leads to itself.
#[gpui::test]
fn each_of_a_hundred_leads_to_itself(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, taken) = open(&stage, cx);
    let rows: Vec<Row> = (0..100)
        .map(|n| row(&format!("s{n:02}"), 4, Some(id(2))))
        .collect();
    give(&shell, cx, rows.clone());
    press(&shell, cx, "services-only-stopped");
    beside(&shell, cx, &rows);
    tab_to(&shell, cx, super::super::processes::LIST);
    key(cx, "home");
    key(cx, "down");
    settle(cx);
    key(cx, "enter");
    tab_to(&shell, cx, "closer-services");
    key(cx, "end");
    key(cx, "ctrl-c");
    let (copied, _) = next_taken(&shell, cx, &taken);
    assert_eq!(copied, "The s99，服务名称 s99，执行中");
    key(cx, "up");
    key(cx, "enter");
    assert!(shell.update(cx, |s, _| s.page == Page::Services));
    give(&shell, cx, rows);
    assert_eq!(chosen(&shell, cx).as_deref(), Some("s98"));
    assert_eq!(names(&shell, cx).len(), 100, "nothing is left out any more");
    assert_eq!(at(&shell, cx), LIST);
}

/// Another one never takes the place of the one that was chosen: neither is copied nor gone to.
#[gpui::test]
fn no_other_takes_the_place_of_one_that_is_gone(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, taken) = open(&stage, cx);
    beside(&shell, cx, &four());
    tab_to(&shell, cx, super::super::processes::LIST);
    key(cx, "home");
    key(cx, "down");
    settle(cx);
    key(cx, "enter");
    tab_to(&shell, cx, "closer-services");
    key(cx, "end");
    // The chosen one, which is beta, is not in it any more.
    let mut left = four();
    left.remove(1);
    let left = hosted(&left);
    shell.update(cx, |s, cx| s.show_hosted(left, cx));
    settle(cx);
    let word = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.update(cx, |s, _| s.processes.word.to_string())
    };
    key(cx, "ctrl-c");
    assert_eq!(
        word(&shell, cx),
        words::NOT_COPIED_SERVICE_GONE.text().as_str()
    );
    assert!(taken.lock().unwrap().is_empty());
    key(cx, "enter");
    assert_eq!(word(&shell, cx), words::GO_TO_SERVICE_GONE.text().as_str());
    assert!(shell.update(cx, |s, _| s.page == Page::Processes));
    // The person chooses again.
    key(cx, "home");
    key(cx, "ctrl-c");
    let (copied, _) = next_taken(&shell, cx, &taken);
    assert!(copied.contains("alpha"), "{copied}");
}

/// The first is chosen as well, although no key was pressed yet.
#[gpui::test]
fn no_other_takes_the_place_of_the_first_when_that_is_gone(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, taken) = open(&stage, cx);
    beside(&shell, cx, &four());
    tab_to(&shell, cx, super::super::processes::LIST);
    key(cx, "home");
    key(cx, "down");
    settle(cx);
    key(cx, "enter");
    tab_to(&shell, cx, "closer-services");
    let mut left = four();
    left.retain(|row| row.of.name.shown() != "alpha");
    let left = hosted(&left);
    shell.update(cx, |s, cx| s.show_hosted(left, cx));
    settle(cx);
    key(cx, "ctrl-c");
    let word = shell.update(cx, |s, _| s.processes.word.to_string());
    assert_eq!(word, words::NOT_COPIED_SERVICE_GONE.text().as_str());
    assert!(taken.lock().unwrap().is_empty());
}

/// SM-REQ-812: not known is not none.
#[gpui::test]
fn what_is_not_known_of_a_process_is_said(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx);
    beside(&shell, cx, &four());
    assert_eq!(
        shell.update(cx, |s, _| s.why_no_services(&s.processes.hosted)),
        None
    );
    let denied: Shown<Arc<Hosted>> = Shown::Unavailable(Lack::Denied);
    shell.update(cx, |s, cx| s.show_hosted(denied, cx));
    let why = shell.update(cx, |s, _| s.why_no_services(&s.processes.hosted));
    assert!(why.unwrap().contains("拒绝"));
    wait(&shell, cx);
}

#[gpui::test]
fn they_are_in_english_too(cx: &mut TestAppContext) {
    lang::with(lang::Lang::En, || {
        let stage = Stage::new();
        let (shell, cx, _) = open(&stage, cx);
        give(&shell, cx, four());
        let all = in_english(cx);
        assert!(all.contains("3 services are running"), "{all}");
        tab_to(&shell, cx, LIST);
        key(cx, "home");
        key(cx, "enter");
        in_english(cx);
        give_as(
            &shell,
            cx,
            Vec::new(),
            Shown::Unavailable(Lack::Administrator),
        );
        let all = in_english(cx);
        let why = "Service list: Unavailable (needs administrator rights)";
        assert!(all.contains(why), "{all}");
    });
}

#[gpui::test]
fn what_became_of_it_goes_over_to_another_language(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx);
    give(&shell, cx, four());
    let outcomes = [
        Outcome::Done,
        Outcome::Ended,
        Outcome::StillAtIt,
        Outcome::Unknown,
        Outcome::Refused,
        Outcome::NotDone,
        Outcome::Failed(1053),
        Outcome::Failed(1234),
    ];
    let needed = (0..30).map(|n| Outside::of(&format!("s{n}"), 64)).collect();
    let hows = outcomes.map(How::Did).into_iter();
    for how in hows.chain([How::Needed(needed)]) {
        shell.update_in(cx, |s, window, cx| {
            let name = Outside::of("The alpha", 64);
            let stops = true;
            s.service_done(Came { name, stops, how }, window, cx);
        });
        assert!(lang::has_chinese(&word(&shell, cx)));
        lang::with(lang::Lang::En, || {
            goes_over(&shell, cx);
            let word = word(&shell, cx);
            assert!(word.contains("The alpha"), "{word}");
            assert!(!lang::has_chinese(&word), "{word}");
        });
    }
}

#[gpui::test]
fn what_can_be_done_to_them_is_in_english_too(cx: &mut TestAppContext) {
    lang::with(lang::Lang::En, || {
        let stage = Stage::new();
        let (shell, cx, _) = open(&stage, cx);
        give(&shell, cx, four());
        to(&shell, cx, "alpha");
        press(&shell, cx, "services-act");
        let said = word(&shell, cx).replace(['\u{2068}', '\u{2069}'], "");
        let why = "The alpha wasn’t stopped. Turn on “Read as Administrator” in Settings first";
        assert_eq!(said, why);
        shell.update(cx, |s, cx| {
            s.has_acts = true;
            cx.notify();
        });
        settle(cx);
        let all = in_english(cx);
        assert!(all.contains("Windows asks you again"), "{all}");
        press(&shell, cx, "services-act");
        until(&shell, cx, |s| !s.services.acting);
        let said = word(&shell, cx).replace(['\u{2068}', '\u{2069}'], "");
        let why = "The alpha wasn’t stopped. It wasn’t allowed when Windows asked";
        assert_eq!(said, why);
    });
}
