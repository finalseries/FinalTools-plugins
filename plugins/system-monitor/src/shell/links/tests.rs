//! A person at the page of connections. What is shown is made up: nothing of the computer is read, and the clipboard is the
//! test's own.

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::super::listed::{fate, Fate, Pane};
use super::super::processes::tests::{few, open as open_processes, Taken};
use super::super::tests::{at, in_english, key, press, until, Stage};
use super::*;
use crate::flows::groups::tests::{link as made, now};
use crate::links::table::ALL;
use crate::links::tests::{end, key as tcp, link};
use crate::links::{CONNECTED, LISTENS};
use crate::processes::table::Go;
use crate::processes::tests::id;
use crate::services::tests::{hosted, row};
use crate::source::Lack;

const LIST: &str = OfLinks::LIST;
const FIELDS: &str = OfLinks::FIELDS;

fn open<'a>(
    stage: &Stage,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext, Taken) {
    let (shell, cx, taken) = open_processes(stage, cx, few());
    press(&shell, cx, "page-links");
    (shell, cx, taken)
}

fn give(shell: &Entity<Shell>, cx: &mut VisualTestContext, rows: Vec<Arc<Link>>) {
    give_as(shell, cx, rows, |_| Shown::Value(()));
}

fn give_as(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    rows: Vec<Arc<Link>>,
    shown: fn(Kind) -> Shown<()>,
) {
    let snapshot = Snapshot {
        rows,
        kinds: Kind::ALL.map(|kind| (kind, shown(kind))).into(),
        clock: 9,
    };
    shell.update(cx, |s, cx| s.show_links_as(snapshot, cx));
    settle(cx);
}

fn settle(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(55));
}

fn three() -> Vec<Arc<Link>> {
    vec![
        link("10.0.0.1", Some(CONNECTED), id(2)),
        link("::", Some(LISTENS), id(3)),
        link("127.0.0.1", None, id(4)),
    ]
}

/// The processes of those that are shown.
fn shown(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<u32> {
    let mut all: Vec<u32> = shell.update(cx, |s, _| {
        let rows = s.links.page.table.rows().iter();
        rows.map(|r| r.row.key.owner).collect()
    });
    all.sort_unstable();
    all
}

fn word(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    shell.update(cx, |s, _| s.links.page.word.to_string())
}

fn next_taken(shell: &Entity<Shell>, cx: &mut VisualTestContext, taken: &Taken) -> (String, bool) {
    until(shell, cx, |_| !taken.lock().unwrap().is_empty());
    taken.lock().unwrap().remove(0)
}

/// Chooses that one, and looks at it closer.
fn look(shell: &Entity<Shell>, cx: &mut VisualTestContext, of: u32) {
    shell.update_in(cx, |s, window, cx| {
        let rows = s.links.page.table.rows().clone();
        let row = rows.iter().find(|r| r.row.key.owner == of).unwrap();
        s.open_listed::<OfLinks>(&row.row.key, true, window, cx);
    });
    settle(cx);
    assert_eq!(at(shell, cx), FIELDS);
}

#[gpui::test]
fn it_can_be_said_which_of_them_are_shown(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx);
    give(&shell, cx, three());
    assert_eq!(shown(&shell, cx), [2, 3, 4]);
    for (check, is) in [
        ("links-only-tcp", vec![2, 3]),
        ("links-only-listening", vec![3]),
        ("links-only-connected", vec![2]),
        ("links-only-udp", vec![4]),
        ("links-only-all", vec![2, 3, 4]),
    ] {
        press(&shell, cx, check);
        settle(cx);
        assert_eq!(shown(&shell, cx), is, "{check}");
    }
}

/// SM-REQ-838, 839: an address leaves only by what is for that alone, and then it is kept from the history.
#[gpui::test]
fn an_address_is_copied_only_when_that_is_what_was_asked_for(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, taken) = open(&stage, cx);
    give(&shell, cx, three());
    look(&shell, cx, 2);
    for (n, field) in ALL.into_iter().enumerate() {
        if n > 0 {
            key(cx, "down");
        }
        key(cx, "ctrl-c");
        if field.end(&three()[0]).is_some() {
            assert!(word(&shell, cx).starts_with("没有复制"), "{field:?}");
            assert!(taken.lock().unwrap().is_empty(), "{field:?}");
            continue;
        }
        let (copied, _) = next_taken(&shell, cx, &taken);
        let is_there = copied.contains("10.0.0.1") || copied.contains("192.0.2.1");
        assert!(!is_there, "{field:?}: {copied}");
    }
    key(cx, "escape");
    assert_eq!(at(&shell, cx), LIST);
    settle(cx);
    key(cx, "ctrl-c");
    let (copied, is_private) = next_taken(&shell, cx, &taken);
    assert!(!copied.contains("10.0.0.1") && !copied.contains("192.0.2.1"));
    assert!(copied.contains("443") && !is_private, "{copied}");

    look(&shell, cx, 2);
    press(&shell, cx, "links-closer-remote");
    let copied = next_taken(&shell, cx, &taken);
    assert_eq!(copied, ("192.0.2.1".to_owned(), true));
    until(&shell, cx, |s| {
        *s.links.page.word == words::COPIED_REMOTE.text()
    });

    // One that listens has no other end.
    look(&shell, cx, 3);
    press(&shell, cx, "links-closer-remote");
    assert!(word(&shell, cx).contains("不适用"), "{}", word(&shell, cx));
    assert!(taken.lock().unwrap().is_empty());
}

/// One of the same ports later is another (SM-REQ-828).
#[gpui::test]
fn one_that_is_over_stays_so(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx);
    give(&shell, cx, three());
    look(&shell, cx, 2);
    let fate = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.update(cx, |s, _| s.links.page.closer.as_ref().unwrap().fate)
    };
    // Those of six numbers cannot be read: that says nothing of this one.
    give_as(&shell, cx, three(), |kind| match kind {
        Kind::Tcp6 | Kind::Udp6 => Shown::Unavailable(Lack::Unknown),
        _ => Shown::Value(()),
    });
    assert_eq!(fate(&shell, cx), Fate::Here);
    give_as(&shell, cx, three().split_off(1), |kind| match kind {
        Kind::Tcp4 => Shown::Unavailable(Lack::Unknown),
        _ => Shown::Value(()),
    });
    assert!(matches!(fate(&shell, cx), Fate::Unknown(_)));
    assert!(!word(&shell, cx).contains("已不在清单中"));
    give(&shell, cx, three().split_off(1));
    assert_eq!(fate(&shell, cx), Fate::Gone(9));
    assert!(word(&shell, cx).contains("已不在清单中"));
    give(&shell, cx, three());
    assert_eq!(fate(&shell, cx), Fate::Gone(9));
}

/// SM-REQ-818, 819: which of several services it is nobody can tell, and that is said.
#[gpui::test]
fn the_services_of_its_process_are_told(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx);
    give(&shell, cx, three());
    let services = [
        row("alpha", 4, Some(id(2))),
        row("beta", 4, Some(id(2))),
        row("gamma", 4, Some(id(3))),
    ];
    let hosted = hosted(&services);
    shell.update(cx, |s, cx| s.show_hosted(hosted, cx));
    let notes = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.update(cx, |s, _| {
            let closer = s.links.page.closer.as_ref().unwrap();
            let cell = OfLinks::cell(s, &closer.row, Field::Services, closer.fate);
            let notes = OfLinks::notes(s, &closer.row, closer.fate);
            let names: Vec<_> = cell
                .iter()
                .filter_map(|part| match part {
                    Part::Outside(of) => Some(of.shown()),
                    _ => None,
                })
                .collect();
            (names, notes)
        })
    };
    let several = words::LINK_OF_SEVERAL.text();
    for (of, names, said) in [
        (2, vec!["The alpha", "The beta"], vec![several]),
        (3, vec!["The gamma"], vec![]),
        (4, vec![], vec![]),
    ] {
        look(&shell, cx, of);
        assert_eq!(
            notes(&shell, cx),
            (names.into_iter().map(String::from).collect(), said)
        );
    }
}

/// Afterwards others may run in the same process, or none: they are not its own.
#[gpui::test]
fn one_that_is_over_keeps_the_services_it_had(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx);
    let cell = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.update(cx, |s, _| {
            let closer = s.links.page.closer.as_ref().unwrap();
            let cell = OfLinks::cell(s, &closer.row, Field::Services, closer.fate);
            let notes = OfLinks::notes(s, &closer.row, closer.fate);
            let said = cell.iter().map(|part| match part {
                Part::Outside(of) => of.shown(),
                Part::Own(word) => word.to_string(),
                Part::State(why) => why.whole().to_string(),
                _ => String::new(),
            });
            (said.collect::<String>(), notes.len())
        })
    };
    let host = |shell: &Entity<Shell>, cx: &mut VisualTestContext, names: &[&str]| {
        let rows: Vec<_> = names.iter().map(|n| row(n, 4, Some(id(2)))).collect();
        let hosted = hosted(&rows);
        shell.update(cx, |s, cx| s.show_hosted(hosted, cx));
    };
    // It is over before it was known which these are.
    give(&shell, cx, three());
    look(&shell, cx, 2);
    give(&shell, cx, three().split_off(1));
    host(&shell, cx, &["alpha"]);
    assert_eq!(cell(&shell, cx), (Lacking::Unsure.whole().to_string(), 0));

    give(&shell, cx, three());
    look(&shell, cx, 2);
    host(&shell, cx, &["alpha", "beta"]);
    give(&shell, cx, three());
    let (had, _) = cell(&shell, cx);
    assert!(had.contains("alpha") && had.contains("beta"), "{had}");
    give(&shell, cx, three().split_off(1));
    host(&shell, cx, &["gamma"]);
    assert_eq!(cell(&shell, cx), (had, 1));

    // It is looked at once more, when others run there, and is over before anything else is read.
    give(&shell, cx, three());
    look(&shell, cx, 2);
    host(&shell, cx, &["alpha"]);
    give(&shell, cx, three());
    host(&shell, cx, &["gamma"]);
    look(&shell, cx, 2);
    give(&shell, cx, three().split_off(1));
    let (had, _) = cell(&shell, cx);
    assert!(had.contains("gamma") && !had.contains("alpha"), "{had}");
    // Another one takes its place, by a press or by the keyboard: what is noted is of that one, as it was then.
    give(&shell, cx, three());
    look(&shell, cx, 2);
    for by_keyboard in [false, true] {
        host(&shell, cx, &["alpha"]);
        shell.update(cx, |s, cx| {
            let rows = s.links.page.table.rows().clone();
            let key = |of: u32| {
                let row = rows.iter().find(|r| r.row.key.owner == of);
                row.unwrap().row.key.clone()
            };
            s.press_listed::<OfLinks>(&key(3), cx);
            assert_eq!(s.links.before.as_ref().unwrap().0, key(3));
            match by_keyboard {
                true => s.go_in::<OfLinks>(Go::First, cx),
                false => drop(s.press_listed::<OfLinks>(&key(2), cx)),
            }
            assert_eq!(s.links.before.as_ref().unwrap().0, key(2));
        });
        host(&shell, cx, &["gamma"]);
        give(&shell, cx, three().split_off(1));
        let (had, _) = cell(&shell, cx);
        assert!(had.contains("alpha") && !had.contains("gamma"), "{had}");
        give(&shell, cx, three());
        look(&shell, cx, 2);
    }
    // Nothing of it is left once it is closed.
    press(&shell, cx, "links-closer-close");
    assert!(shell.update(cx, |s, _| s.links.before.is_none()));
}

/// The rows stay while somebody is at them, also those that are over: whoever runs in that process now is not theirs.
#[gpui::test]
fn one_that_is_over_and_still_in_the_list_has_no_services_of_now(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx);
    let host = |shell: &Entity<Shell>, cx: &mut VisualTestContext, names: &[&str]| {
        let rows: Vec<_> = names.iter().map(|n| row(n, 4, Some(id(2)))).collect();
        let hosted = hosted(&rows);
        shell.update(cx, |s, cx| s.show_hosted(hosted, cx));
    };
    let said = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        settle(cx);
        shell.update(cx, |s, cx| {
            let rows = s.links.page.table.rows().clone();
            let of = rows.iter().find(|r| r.row.key.owner == 2).unwrap();
            let beside = OfLinks::beside(s, &of.row, Field::Process, fate(of));
            // What else is below the list is there in any case.
            (of.is_gone, beside.len(), OfLinks::below(s, cx).len())
        })
    };
    give(&shell, cx, three());
    host(&shell, cx, &["alpha"]);
    shell.update(cx, |s, _| {
        let key = s.links.page.table.rows()[0].row.key.clone();
        assert_eq!(key.owner, 2);
        s.links.page.table.press(&key);
        s.links.page.still = Some(Instant::now() + Duration::from_secs(60));
    });
    assert_eq!(said(&shell, cx), (false, 1, 2));
    give(&shell, cx, three().split_off(1));
    host(&shell, cx, &["beta"]);
    assert_eq!(said(&shell, cx), (true, 0, 1));
}

/// Programs of one name, a listener, and one port of UDP with two at the other end.
fn busy() -> (Vec<Arc<Link>>, Shown<Arc<Now>>) {
    let there = |n: u8| end(&format!("198.51.100.{n}"), 443);
    let here = |port| end("192.0.2.1", port);
    let mut rows = vec![
        made(tcp(false, 2, here(1), Some(there(1))), Some("Slow.exe")),
        made(tcp(false, 3, here(2), Some(there(2))), Some("Fast.exe")),
        made(tcp(false, 4, here(3), Some(there(1))), Some("fast.exe")),
        made(tcp(false, 4, end("0.0.0.0", 8080), None), Some("fast.exe")),
        made(tcp(true, 2, end("0.0.0.0", 5000), None), Some("Slow.exe")),
    ];
    for row in rows.iter_mut().filter(|row| !row.key.is_udp) {
        let is_connected = row.key.remote.is_some();
        let state = if is_connected { CONNECTED } else { LISTENS };
        Arc::make_mut(row).state = Some(state);
    }
    let speeds = now(&[
        (false, 2, here(1), there(1), 2048),
        (false, 3, here(2), there(2), 4096),
        (false, 4, here(3), there(1), 3072),
        (true, 2, here(5000), there(3), 1024),
        (true, 2, here(5000), there(4), 0),
    ]);
    (rows, speeds)
}

/// Each row as it is seen, without the local end and what is the same everywhere.
fn seen(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.update(cx, |s, _| {
        let rows = s.links.page.table.rows().iter();
        let row = |row: &Arc<Link>| {
            let fields = OfLinks::shown(s).iter().take(5);
            let cells = fields.map(|field| {
                let cell = OfLinks::short(s, row, *field, Fate::Here);
                let parts = cell.iter().map(|part| match part {
                    Part::Own(text) => text.to_string(),
                    Part::Outside(text) => text.shown(),
                    _ => "?".into(),
                });
                parts.collect::<String>()
            });
            cells.collect::<Vec<_>>().join(" ")
        };
        rows.map(|of| row(&of.row)).collect()
    })
}

#[gpui::test]
fn the_fastest_are_first_and_those_of_one_program_or_address_together(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx);
    let (rows, speeds) = busy();
    shell.update(cx, |s, _| s.links.speeds = speeds);
    give(&shell, cx, rows);
    assert_eq!(
        seen(&shell, cx),
        [
            "Fast.exe TCP IPv4 198.51.100.2:443 4.0 KB/s 0 KB/s",
            "fast.exe TCP IPv4 198.51.100.1:443 3.0 KB/s 0 KB/s",
            "fast.exe TCP IPv4 在端口 8080 等待 0 KB/s 0 KB/s",
            "Slow.exe TCP IPv4 198.51.100.1:443 2.0 KB/s 0 KB/s",
            "Slow.exe UDP IPv4 端口 5000 1.0 KB/s 0 KB/s",
        ]
    );
    let joined =
        |shell: &Entity<Shell>, cx: &mut VisualTestContext, all: std::ops::Range<usize>| {
            shell.update(cx, |s, _| {
                let rows = s.links.page.table.rows();
                let all: Vec<_> = rows[all].iter().map(|of| &of.row).collect();
                let is_one = all.windows(2).all(|two| OfLinks::is_joined(two[0], two[1]));
                assert!(is_one);
                OfLinks::joined(&all).map(|word| word.to_string())
            })
        };
    let word = "3 个连接　↓ 7.0 KB/s　↑ 0 KB/s";
    assert_eq!(joined(&shell, cx, 0..3).as_deref(), Some(word));
    let head = shell.update(cx, |s, _| (OfLinks::headline(s), OfLinks::remark(s)));
    assert_eq!(head.0, "↓ 10.0 KB/s　↑ 0 KB/s");
    assert!(head.1.starts_with("2 个程序，"), "{}", head.1);

    // What was chosen is another thing by address, and is not said to be gone.
    look(&shell, cx, 3);
    press(&shell, cx, "links-by-address");
    settle(cx);
    assert!(shell.update(cx, |s, _| s.links.page.closer.is_none()));
    assert_eq!(super::tests::word(&shell, cx), "");
    assert_eq!(
        seen(&shell, cx),
        [
            "198.51.100.1 fast.exe TCP :443 3.0 KB/s 0 KB/s",
            "198.51.100.1 Slow.exe TCP :443 2.0 KB/s 0 KB/s",
            "198.51.100.2 Fast.exe TCP :443 4.0 KB/s 0 KB/s",
            "198.51.100.3 Slow.exe UDP :443 1.0 KB/s 0 KB/s",
            "198.51.100.4 Slow.exe UDP :443 0 KB/s 0 KB/s",
        ]
    );
    let word = "2 个连接　↓ 5.0 KB/s　↑ 0 KB/s";
    assert_eq!(joined(&shell, cx, 0..2).as_deref(), Some(word));
    // By another order, and back to the fastest first.
    press(&shell, cx, "links-title-process");
    settle(cx);
    assert!(seen(&shell, cx)[0].contains("Fast.exe"));
    press(&shell, cx, "links-by-program");
    settle(cx);
    assert!(seen(&shell, cx)[0].starts_with("Fast.exe TCP IPv4 198.51.100.2"));
}

#[gpui::test]
fn without_an_administrator_no_speed_is_made_up(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx);
    let (rows, _) = busy();
    give(&shell, cx, rows);
    let all = seen(&shell, cx);
    // By their names, as none is known to be faster.
    assert_eq!(
        all[0],
        "fast.exe TCP IPv4 在端口 8080 等待 \u{2014} \u{2014}"
    );
    assert!(all[4].starts_with("Slow.exe"), "{all:?}");
    shell.update(cx, |s, _| {
        assert_eq!(OfLinks::headline(s), words::LINKS_HEADLINE.with(&["2"]));
        assert_eq!(OfLinks::remark(s), words::LINKS_REMARK.text());
        let row = &s.links.page.table.rows()[0].row;
        assert!(!OfLinks::is_said(row, Field::Received));
        // Why it is not known is in full where it is looked at closer.
        let cell = OfLinks::cell(s, row, Field::Received, Fate::Here);
        let why = Lacking::Unavailable(Lack::Administrator);
        assert!(matches!(&cell[..], [Part::State(of)] if *of == why));
    });
    press(&shell, cx, "links-by-address");
    settle(cx);
    assert_eq!(seen(&shell, cx).len(), 3, "of UDP nobody knows an address");
}

#[test]
fn numbers_are_shown_as_numbers() {
    use crate::shell::listed::Column;
    assert!(Field::Pid.is_number() && !Field::Process.is_number());
    let of_services = crate::services::table::Field::Pid;
    assert!(of_services.is_number());
}

/// Never that there are none before that is known (SM-EDGE-801, 802).
#[gpui::test]
fn none_are_said_to_be_there_only_when_that_is_so(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx);
    let count = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.update(cx, |s, _| s.count_in::<OfLinks>())
    };
    assert_eq!(count(&shell, cx), words::LOADING.text());
    give_as(&shell, cx, vec![], |kind| match kind {
        Kind::Udp6 => Shown::Unavailable(Lack::Unknown),
        _ => Shown::Value(()),
    });
    assert_eq!(count(&shell, cx), words::LINKS_NONE_READ.text());
    give(&shell, cx, vec![]);
    assert_eq!(count(&shell, cx), words::LINKS_NONE.text());
    give(&shell, cx, three());
    assert_eq!(count(&shell, cx), words::LINKS_COUNT.with(&["3"]));
}

#[gpui::test]
fn they_are_in_english_too(cx: &mut TestAppContext) {
    lang::with(lang::Lang::En, || {
        let stage = Stage::new();
        let (shell, cx, _) = open(&stage, cx);
        give(&shell, cx, three());
        let all = in_english(cx);
        assert!(all.contains("3 connections"), "{all}");
        look(&shell, cx, 2);
        in_english(cx);
        key(cx, "ctrl-c");
        in_english(cx);
    });
}

#[gpui::test]
fn how_fast_they_are_is_in_english_too(cx: &mut TestAppContext) {
    lang::with(lang::Lang::En, || {
        let stage = Stage::new();
        let (shell, cx, _) = open(&stage, cx);
        let (rows, speeds) = busy();
        shell.update(cx, |s, _| s.links.speeds = speeds);
        give(&shell, cx, rows);
        in_english(cx);
        let said = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
            shell.update(cx, |s, _| {
                let rows = s.links.page.table.rows();
                let all: Vec<_> = rows[0..2].iter().map(|of| &of.row).collect();
                let joined = OfLinks::joined(&all).unwrap();
                let (head, remark) = (OfLinks::headline(s), OfLinks::remark(s));
                [joined, head, remark].map(|word| word.replace('\u{2003}', "  "))
            })
        };
        let all = said(&shell, cx);
        assert_eq!(all[0], "2 connections  ↓ 7.0 KB/s  ↑ 0 KB/s");
        assert_eq!(all[1], "↓ 10.0 KB/s  ↑ 0 KB/s");
        assert!(all[2].starts_with("2 apps, the busiest first. Shows only"));
        press(&shell, cx, "links-by-address");
        settle(cx);
        in_english(cx);
        assert!(said(&shell, cx)[2].starts_with("4 addresses, the busiest first. "));
    });
}
