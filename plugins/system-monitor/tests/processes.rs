//! The acceptance of 04 that needs real processes, and somebody who looks at them, with the program as it is built for tests:
//!
//!   cargo test -p system-monitor --features trial --test processes
//!   cargo test -p system-monitor --features trial --test processes -- --ignored   what opens windows, or is much to do
//!
//! Nothing here is copied into the clipboard of the person at this computer: the program writes it to a file instead
//! (`clipboard` in src/trial.rs), and what is tried with a real one is in another window station.
#![cfg(windows)]

mod person;
mod sample;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use person::{has_word, pause, until, Person, Place, LONG};
use sample::{again, Made, Sample};
use serde_json::json;
use system_monitor::clipboard;
use system_monitor::metrics::sys::{card, plug};
use system_monitor::processes::field::{Field, ALL, COLUMNS};
use system_monitor::words::{self, Word};
use windows::core::{w, Owned};
use windows::Win32::Foundation::{HANDLE, HGLOBAL};
use windows::Win32::Security::{
    ImpersonateLoggedOnUser, LogonUserW, RevertToSelf, LOGON32_LOGON_NEW_CREDENTIALS,
    LOGON32_PROVIDER_WINNT50,
};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::UI::Accessibility::{
    UIA_HeaderControlTypeId, UIA_ListItemControlTypeId, UIA_TextControlTypeId,
    UIA_TreeItemControlTypeId,
};
use windows::Win32::UI::WindowsAndMessaging::*;

const ENTER: u16 = 0x0d;
const ESCAPE: u16 = 0x1b;
const END: u16 = 0x23;
const HOME: u16 = 0x24;
const LEFT: u16 = 0x25;
const RIGHT: u16 = 0x27;
const DOWN: u16 = 0x28;
const MENU: u16 = 0x5d;
const PAGE_DOWN: u16 = 0x22;

fn exe() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_system-monitor-plugin"))
}

fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn t(word: Word) -> String {
    word.text().to_string()
}

/// The sample processes, which are this program too.
#[test]
#[ignore = "only for the tests to start"]
fn sample() {
    sample::does();
}

/// The page of processes, shown in this way.
fn open(place: &Place, view: &str, sort: &str, with_all_columns: bool) -> Person {
    let mut items =
        json!({"processes_view": view, "processes_sort": sort, "processes_order": "falling"});
    for field in &COLUMNS[1..] {
        if with_all_columns {
            items[format!("processes_show_{}", field.key())] = json!(true);
        }
    }
    let all = json!({"format": 1, "saved": 1, "items": items});
    place.put("settings.json", all.to_string().as_bytes());
    place.wish("clipboard");
    let person = place.open(exe());
    person.is_the_active_one();
    person.presses(&t(words::PROCESSES));
    until("the list", LONG, || {
        (!rows(&person).is_empty()).then_some(())
    });
    person
}

/// The programs in it have been ended, which takes a moment.
fn removes(folder: &Path) {
    until("end of the folder", LONG, || {
        std::fs::remove_dir_all(folder).ok()
    });
}

/// The rows of the list, and not the fields of what is looked at closer.
fn rows(person: &Person) -> Vec<person::Thing> {
    let its_number = format!("，{} ", t(words::OF_PID));
    let mut rows = person.rows();
    rows.retain(|r| r.name.contains(&its_number));
    rows
}

/// The number of a process whose row is drawn.
fn a_drawn_one(person: &Person) -> u32 {
    let its_number = format!("，{} ", t(words::OF_PID));
    let number = |r: person::Thing| {
        let after = r.name.split(&its_number).nth(1)?;
        after.split('，').next()?.parse().ok()
    };
    rows(person).into_iter().find_map(number).unwrap()
}

/// How a row says its number.
fn number(pid: u32) -> String {
    format!("{} {pid}", t(words::OF_PID))
}

/// The heading of what is looked at closer.
fn title(person: &Person) -> Option<String> {
    let all = person.things().into_iter();
    let mut all = all.skip_while(|t| t.name != words::DETAILS.text());
    all.find(|t| t.kind == UIA_TextControlTypeId || t.kind == UIA_HeaderControlTypeId)
        .map(|t| t.name)
}

fn search_for(person: &Person, text: &str) {
    person.goes_to(&t(words::SEARCH));
    // What was there goes.
    person.key(ESCAPE);
    person.types(text);
}

/// What was copied, all of it: whether it was kept from the history, and the text.
fn copied(place: &Place) -> Vec<(bool, String)> {
    let line = |line: String| {
        let (is_private, units) = line.split_once(' ').unwrap();
        let units = units.split(' ').filter(|u| !u.is_empty());
        let units: Vec<u16> = units.map(|u| u16::from_str_radix(u, 16).unwrap()).collect();
        (is_private == "true", String::from_utf16(&units).unwrap())
    };
    place.said("copied.txt").into_iter().map(line).collect()
}

/// What `act` has copied.
fn copies(place: &Place, act: impl FnOnce()) -> (bool, String) {
    let before = copied(place).len();
    act();
    until("copy", LONG, || {
        let mut all = copied(place);
        (all.len() == before + 1).then(|| all.pop().unwrap())
    })
}

fn presses_in_question(person: &Person, word: Word) {
    until("answer that counts", LONG, || {
        person.presses_last(&t(word));
        pause(300);
        (!person.finds(&words::CANCEL.text())).then_some(())
    });
}

// --- 1. whoever gets the number next ---

/// SM-REQ-405, 413, 414, 416 to 418, 422.
#[test]
fn whoever_gets_the_number_next_gets_nothing_else_ten_times() {
    let place = Place::new("again");
    let person = open(&place, "tree", "created", false);
    let mut done = 0;
    // On a busy computer others get most of the numbers.
    for _ in 0..40 {
        // Nobody has started it, so that it is among the first.
        let (first, below) = (Made::new(), Made::new());
        let of = first.id();
        let own = number(of);
        let below_it = number(below.id());
        place.wish_with("parents", &format!("{of} 4000000001\n{} {of}", below.id()));
        until("the first", LONG, || {
            let is_open = person.row(&own)?.open == Some(true);
            (is_open && person.row(&below_it).is_some()).then_some(())
        });
        person.presses_row(&own);
        person.key(LEFT);
        until("closed up", LONG, || {
            let row = person.row(&own)?;
            let is_closed = row.open == Some(false) && row.chosen == Some(true);
            (is_closed && person.row(&below_it).is_none()).then_some(())
        });
        person.key(ENTER);
        let heading = until("what is looked at", LONG, || {
            title(&person).filter(|t| t.contains(&format!("（{of}）")))
        });
        first.end();
        below.end();

        // Some other program may get it first.
        let Some(second) = again(&[of], 1, seconds(20)).pop() else {
            continue;
        };
        let below = Made::new();
        let below_it = number(below.id());
        place.wish_with("parents", &format!("{of} 4000000001\n{} {of}", below.id()));
        // As every new one is: open, and not chosen.
        let row = until("the second", LONG, || {
            person.row(&below_it)?;
            person.row(&own)
        });
        assert_eq!((row.open, row.chosen), (Some(true), Some(false)));
        let is_none_chosen = || rows(&person).iter().all(|r| r.chosen == Some(false));
        assert!(is_none_chosen());
        person.waits_for(&words::HAS_ENDED.text()[..9], LONG);
        assert_eq!(title(&person).as_ref(), Some(&heading));
        pause(1100);
        assert!(is_none_chosen());
        assert_eq!(title(&person).as_ref(), Some(&heading));
        assert_eq!(person.row(&own).unwrap().open, Some(true));
        // The first of that name is the window's.
        person.presses_last(&t(words::CLOSE));
        second.end();
        done += 1;
        if done == 10 {
            break;
        }
    }
    assert_eq!(done, 10);
    person.quits();
}

// --- 2. what is copied ---

const COMMAND: &str = "7f3a9c51commandline";
const TITLE: &str = "7f3a9c51windowtitle";
const LOOKED_FOR: &str = "7f3a9c51lookedfor";

/// SM-REQ-431 to 438: every usual copy there is, in all three ways to show the page.
#[test]
fn nothing_of_the_person_is_copied_but_the_command_line_that_was_asked_for() {
    let place = Place::new("copies");
    // In the person's own folder, wherever the one for what is temporary is.
    let own = PathBuf::from(std::env::var_os("USERPROFILE").unwrap()).join(r"AppData\Local\Temp");
    let folder = own.join(format!("sm-copies-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let computer = std::env::var("COMPUTERNAME").unwrap();
    let account = std::env::var("USERNAME").unwrap();
    // In a file's name, which is of others: how this computer is called, somebody's address, and a mark.
    let program = folder.join(format!("a\u{202e}b {computer} 192.0.2.7 x.exe"));
    std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
    // Two, so that there is a group.
    let does = format!("windows={TITLE}");
    let samples = [(); 2].map(|()| Sample::with(&program, &does, &[COMMAND]));
    let pid = samples[0].id();
    let person = open(&place, "groups", "name", true);

    let is_clean = |text: &str| {
        // What stands for a name may have the letters of one.
        let low = text.replace("%USERPROFILE%", "").to_lowercase();
        for never in [COMMAND, TITLE, "192.0.2.7", "\u{202e}"] {
            assert!(!low.contains(&never.to_lowercase()), "{never} in {text}");
        }
        for name in [&computer, &account] {
            assert!(!has_word(text, name), "{name} in {text}");
        }
    };
    search_for(&person, &pid.to_string());
    let own = number(pid);
    person.waits_for(&own, LONG);
    // What it is, and what there is of its file and its window, comes a little later.
    person.waits_for(TITLE, LONG);
    let members = words::BESIDE.with(&[&words::MEMBERS.with(&["2"])]);
    // Of each card only where there are several, and only of those there are.
    let cards = plug::cards().expect("the cards").into_iter();
    let cards = cards.filter(|c| !card::is_software(c).expect("which it is"));
    let cards = match cards.count() {
        1 => 0,
        many => many,
    };
    let has = |f: &Field| match f {
        Field::OfCard(n) => usize::from(*n) < cards,
        _ => true,
    };
    for (view, rows) in [
        (words::VIEW_GROUPS, vec![members.to_string(), own.clone()]),
        (words::VIEW_LIST, vec![own.clone()]),
        (words::VIEW_TREE, vec![own.clone()]),
    ] {
        person.presses(&t(view));
        for row in rows {
            person.presses_row(&row);
            let menu = |word: &str| {
                person.key(MENU);
                person.presses(word);
            };
            let (is_private, text) = copies(&place, || menu(&t(words::COPY_ROW)));
            assert!(!is_private);
            is_clean(&text);
            let lines: Vec<Vec<&str>> = text
                .split("\r\n")
                .map(|l| l.split('\t').collect())
                .collect();
            assert_eq!(lines.len(), 2, "{text}");
            let fields: Vec<_> = COLUMNS
                .iter()
                .filter(|f| !f.is_private())
                .filter(|f| has(f))
                .collect();
            let count = fields.len();
            assert_eq!((lines[0].len(), lines[1].len()), (count, count), "{text}");
            let mut name = "a[U+202E]b <电脑名称> <IP 地址> x.exe".to_owned();
            if row != own {
                name.push_str(&members);
            }
            assert_eq!(lines[1][0], name);
            for (n, field) in fields.into_iter().enumerate() {
                assert_eq!(lines[0][n], t(field.name()));
                let word = words::COPY_CELL.with(&[&field.name().text()]);
                let (_, text) = copies(&place, || menu(&word));
                is_clean(&text);
                if *field == Field::Name {
                    assert_eq!(text, name);
                }
                if *field == Field::Path && row == own {
                    assert!(text.starts_with("%USERPROFILE%\\"), "{text}");
                    assert!(text.ends_with(&format!("\\{name}")), "{text}");
                }
            }
        }
    }

    // One field at a time, with the keyboard alone.
    person.key(ENTER);
    let all: Vec<_> = ALL.into_iter().filter(has).collect();
    let count = all.len();
    for (n, field) in all.into_iter().enumerate() {
        let name = words::IS.with(&[&field.name().text(), ""]);
        until("field", LONG, || {
            let mut fields = person.rows().into_iter();
            fields.find(|t| t.chosen == Some(true) && t.name.starts_with(&*name))
        });
        let press = || person.presses(&t(words::COPY_FIELD));
        if field.is_private() {
            let before = copied(&place).len();
            press();
            let why = match field {
                Field::Command => words::NOT_COPIED_COMMAND.text(),
                _ => words::NOT_COPIED_PRIVATE.with(&[&field.name().text()]),
            };
            person.waits_for(&why, LONG);
            assert_eq!(copied(&place).len(), before);
        } else {
            is_clean(&copies(&place, press).1);
        }
        if n + 1 < count {
            person.goes_to(&t(words::DETAILS));
            person.key(DOWN);
        }
    }

    // Another program has the clipboard.
    place.wish("clipboard-busy");
    let before = copied(&place).len();
    person.goes_to(&t(words::DETAILS));
    person.key(HOME);
    person.presses(&t(words::COPY_FIELD));
    person.waits_for(&t(words::NOT_COPIED), seconds(2));
    // The mark in its path has it asked about first.
    person.presses(&t(words::COPY_COMMAND));
    presses_in_question(&person, words::COPY_ORIGINAL);
    person.waits_for(&t(words::NOT_COPIED), seconds(2));
    assert_eq!(copied(&place).len(), before);
    place.unwish("clipboard-busy");

    // To know what is the person's own no library is loaded that could send it anywhere (tests/host.rs has the list).
    for library in person::modules(person.pid) {
        let name = library
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .to_lowercase();
        assert!(!person::NETWORK.contains(&&*name), "{name}");
    }

    // What is looked for is nowhere, and an error is made on the way.
    search_for(&person, LOOKED_FOR);
    person.waits_for(&t(words::NONE_FOUND), LONG);
    place.wish_with("breaks", "an error");
    until("mistakes", LONG, || {
        (!place.said("broke.txt").is_empty()).then_some(())
    });
    person.presses(&t(words::ABOUT));
    person.presses(&t(words::INFO_COPY));
    person.waits_for(&words::INFO_ASK.text(), LONG);
    let info = person.things().into_iter();
    let info = info.filter(|t| t.name == words::INFO_TEXT.text());
    let mut written: String = info.map(|t| t.value).collect();
    assert!(written.contains("panic at="), "{written}");
    person.key(ESCAPE);
    person.closes();
    let kept = [place.data("log"), place.data("")];
    for file in kept.iter().flat_map(|f| std::fs::read_dir(f).unwrap()) {
        let bytes = std::fs::read(file.unwrap().path()).unwrap_or_default();
        written.push_str(&String::from_utf8_lossy(&bytes));
    }
    is_clean(&written);
    assert!(!written.to_lowercase().contains(LOOKED_FOR));
    drop(samples);
    removes(&folder);
}

/// SM-REQ-431, 432, 434 and SM-EDGE-408: with the longest one that Windows makes a process with.
#[test]
fn a_command_line_is_copied_unit_by_unit() {
    let place = Place::new("commands");
    let person = open(&place, "list", "created", false);
    let root = std::env::var("SystemRoot").unwrap();
    let plain = format!("\"{root}\\System32\\where.exe\" /x \"a b\" 你好 --pass=\"1 2\"");
    let odd = format!("{root}\\System32\\where.exe one\r\ntwo\u{202e}three");
    let mut long = format!("{root}\\System32\\where.exe ");
    let more = 32_766 - long.encode_utf16().count();
    long.extend(std::iter::repeat_n('a', more));
    let look = |line: &str| {
        let made = Made::of(line);
        search_for(&person, &made.id().to_string());
        person.presses_row(&number(made.id()));
        person.key(ENTER);
        person.waits_for(&format!("（{}）", made.id()), LONG);
        // What it was started with comes a little later.
        until("the command line", LONG, || {
            let mut all = person.things().into_iter();
            all.any(|t| t.name == words::COPY_COMMAND.text())
                .then_some(())
        });
        made
    };
    let made = look(&plain);
    let copy = || person.presses(&t(words::COPY_COMMAND));
    assert_eq!(copies(&place, copy), (true, plain.clone()));
    person.waits_for(&t(words::COMMAND_COPIED), LONG);
    made.end();

    let made = look(&long);
    let began = Instant::now();
    assert!(person.reacts_within(500));
    assert_eq!(copies(&place, copy), (true, long.clone()));
    println!("32,766 units copied in {:?}", began.elapsed());
    for key in [END, HOME, DOWN, PAGE_DOWN] {
        person.key(key);
        assert!(person.reacts_within(500), "{key:x}");
    }
    made.end();

    let made = look(&odd);
    let ask = || {
        copy();
        person.waits_for(&words::COPY_COMMAND_MARKS.with(&["3"]), LONG);
    };
    let before = copied(&place).len();
    ask();
    // Enter takes nothing (SM-SAFE-03).
    pause(600);
    person.key(ENTER);
    person.waits_without(&t(words::COPY_ORIGINAL), LONG);
    assert_eq!(copied(&place).len(), before);
    ask();
    let marked = odd
        .replace('\r', "[U+000D]")
        .replace('\n', "[U+000A]")
        .replace('\u{202e}', "[U+202E]");
    let answer = || presses_in_question(&person, words::COPY_MARKED);
    assert_eq!(copies(&place, answer), (true, marked));
    ask();
    // It is gone while the person thinks.
    made.end();
    pause(1500);
    let answer = || presses_in_question(&person, words::COPY_ORIGINAL);
    assert_eq!(copies(&place, answer), (true, odd.clone()));
    person.quits();
}

// --- 3. texts of others ---

/// The texts of "外部文字" as names, titles and command lines, each with what a screen reader is to have of it: in each way
/// to show the page, beside what else is in the row, in what is looked at closer, and in the question.
#[test]
fn texts_of_others_are_that_and_leave_what_is_beside_them() {
    let place = Place::new("others");
    let folder = std::env::temp_dir().join(format!("sm-names-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let root = std::env::var("SystemRoot").unwrap();
    let program = PathBuf::from(root).join("System32\\where.exe");
    let names = [
        ("a\u{202e}gpj.exe", "含 1 个记号：a[U+202E]gpj.exe"),
        ("שלום.exe", "שלום.exe"),
        ("one  two.exe", "含 2 个记号：one[U+0020][U+0020]two.exe"),
        ("一\u{3000}二.exe", "一\u{3000}二.exe"),
        ("in\u{200b}side.exe", "含 1 个记号：in[U+200B]side.exe"),
        ("无法取得.exe", "原文：无法取得.exe"),
        ("[U+202E].exe", "原文：[U+202E].exe"),
        ("%s {0} &amp; [a](b).exe", "%s {0} &amp; [a](b).exe"),
        ("已结束（2 个进程）.exe", "已结束（2 个进程）.exe"),
    ];
    let titles = [
        ("无法取得", "原文：无法取得"),
        ("读取中", "原文：读取中"),
        ("0", "原文：0"),
        (" title ", "含 2 个记号：[U+0020]title[U+0020]"),
        (
            "x <b>b</b> [a](https://a.b) %s {0}\r\n&& calc",
            "含 2 个记号：x <b>b</b> [a](https://a.b) %s {0}[U+000D][U+000A]&& calc",
        ),
        ("tab\tand", "含 1 个记号：tab[U+0009]and"),
    ];
    let named: Vec<(Vec<Made>, &str)> = names
        .iter()
        .map(|(name, said)| {
            let path = folder.join(name);
            std::fs::copy(&program, &path).unwrap();
            let line = format!("\"{}\" x\n", path.display());
            (vec![Made::of(&line), Made::of(&line)], *said)
        })
        .collect();
    let titled: Vec<(Sample, &str)> = titles
        .iter()
        .map(|(title, said)| (Sample::new(&format!("windows={title}")), *said))
        .collect();
    let person = open(&place, "groups", "name", true);

    let said_of = |field: Field, what: &str| format!("{} {what}", t(field.name()));
    let own_place = |person: &Person, pid: u32| {
        // Its folder is known a little later than the process is.
        until("the path", LONG, || {
            person.row(&number(pid)).filter(|r| {
                r.name
                    .contains(&*folder.file_name().unwrap().to_string_lossy())
            })
        })
    };
    let members = words::BESIDE.with(&[&words::MEMBERS.with(&["2"])]);
    for (made, said) in &named {
        let pid = made[0].id();
        search_for(&person, &pid.to_string());
        for view in [words::VIEW_GROUPS, words::VIEW_LIST, words::VIEW_TREE] {
            person.presses(&t(view));
            let row = own_place(&person, pid);
            // What its file says it is, then the name, and the number is all of the next.
            let own = format!(" {said}，{}，", number(pid));
            let (about, _) = row.name.split_once(&own).unwrap_or_else(|| {
                panic!("{own}: {}", row.name);
            });
            let is_said = said_of(Field::Description, about);
            assert!(row.name.contains(&format!("，{is_said}，")), "{}", row.name);
            if view == words::VIEW_GROUPS {
                let start = format!("{said}{members}，");
                let rows = rows(&person);
                assert!(
                    rows.iter().any(|r| r.name.starts_with(&start)),
                    "{start}: {rows:#?}"
                );
            }
        }
        person.presses_row(&number(pid));
        person.key(ENTER);
        person.waits_for(&words::IS.with(&[&words::OF_NAME.text(), said]), LONG);
        let next = words::IS.with(&[&words::OF_PID.text(), &pid.to_string()]);
        assert!(person.things().iter().any(|t| t.name == *next));
        person.presses(&t(words::COPY_COMMAND));
        // Among the words of the question it is what is drawn, by itself.
        let shown = said.rsplit_once("记号：").map_or(*said, |s| s.1);
        let shown = shown.trim_start_matches("原文：");
        let name = format!("\u{2068}{shown}\u{2069}（{pid}）");
        person.waits_for(&words::COPY_COMMAND_ASK.with(&[&name]), LONG);
        person.presses(&t(words::CANCEL));
    }
    for (sample, said) in &titled {
        search_for(&person, &sample.id().to_string());
        let row = until("the title", LONG, || {
            let row = person.row(&number(sample.id()))?;
            row.name
                .contains(&said_of(Field::Title, said))
                .then_some(row)
        });
        let beside = format!("，{}，{} ", said_of(Field::Title, said), t(words::OF_PATH));
        assert!(row.name.contains(&beside), "{beside}: {}", row.name);
    }
    person.quits();
    drop(named);
    removes(&folder);
}

// --- 4. many of them ---

/// SM-EDGE-405 to 407.
#[test]
fn a_tree_of_two_hundred_levels_can_be_walked_to_its_end() {
    let place = Place::new("deep");
    let person = open(&place, "tree", "created", false);
    let mut chain: Vec<Made> = (0..200).map(|_| Made::new()).collect();
    let ids: Vec<u32> = chain.iter().map(Made::id).collect();
    let mut parents = format!("{} 4000000001\n", ids[0]);
    for pair in ids.windows(2) {
        parents.push_str(&format!("{} {}\n", pair[1], pair[0]));
    }
    // And three that have started one another.
    let round: Vec<Made> = (0..3).map(|_| Made::new()).collect();
    for n in 0..3 {
        let (own, parent) = (round[n].id(), round[(n + 1) % 3].id());
        parents.push_str(&format!("{own} {parent}\n"));
    }
    place.wish_with("parents", &parents);
    until("the chain", LONG, || {
        let below = person.row(&number(ids[1]))?;
        below
            .name
            .contains(&*words::LEVEL_IS.with(&["2"]))
            .then_some(())
    });
    for made in &round {
        let row = until("the circle", LONG, || person.row(&number(made.id())));
        let level = words::LEVEL_IS.with(&["1"]);
        assert!(row.name.contains(&*level), "{}", row.name);
    }
    person.presses_row(&number(ids[0]));
    for (n, id) in ids.iter().enumerate().skip(1) {
        person.key(DOWN);
        // Each is looked at: that none is left out. All of what is there would take too long to read every time.
        if n % 20 == 0 || n == 199 {
            let row = until("the next", LONG, || {
                person.row(&number(*id)).filter(|r| r.chosen == Some(true))
            });
            let level = words::LEVEL_IS.with(&[&(n + 1).to_string()]);
            assert!(row.name.contains(&*level), "{}", row.name);
            assert!(person.reacts_within(500));
        }
    }
    person.key(ENTER);
    person.waits_for(&format!("（{}）", ids[199]), LONG);

    // Without the one in the middle, what was below it is on top, and the same is chosen.
    person.presses_row(&number(ids[199]));
    chain.remove(150).end();
    until("on top", LONG, || {
        let row = person.row(&number(ids[199]))?;
        let is_so = row.name.contains(&*words::LEVEL_IS.with(&["49"]));
        (is_so && row.chosen == Some(true)).then_some(())
    });
    person.quits();
}

/// SM-EDGE-404: what a person does is seen within half a second.
#[test]
#[ignore = "makes 2,000 processes"]
fn two_thousand_of_one_program_do_not_hold_the_person_up() {
    let place = Place::new("many");
    let _made: Vec<Made> = (0..2000).map(|_| Made::new()).collect();
    let person = open(&place, "groups", "private", false);
    // Bringing the window to the front can take Windows two seconds, which are not the plug-in's. The keys are given to the window
    // wherever it is.
    person.stays_back();
    let members = words::BESIDE.with(&[&words::MEMBERS.with(&["2000"])]);
    search_for(&person, "where");
    until("the group", LONG, || person.row(&members));
    let mut worst = Duration::ZERO;
    let mut does = |what: &str, act: &dyn Fn(), is_seen: &dyn Fn() -> bool| {
        let began = Instant::now();
        act();
        assert!(person.reacts_within(500), "{what}");
        let reacted = began.elapsed();
        until(what, LONG, || is_seen().then_some(()));
        let done = began.elapsed();
        println!("{what}: reacts in {reacted:?}, done and read back in {done:?}");
        assert!(done < Duration::from_millis(500), "{what}: {done:?}");
        worst = worst.max(done);
        // A key right after the rows changed is for those that were there before (SM-REQ-414).
        pause(100);
    };
    let chosen = || rows(&person).into_iter().find(|r| r.chosen == Some(true));
    for round in 0..3 {
        println!("round {round}");
        // The keyboard is at the list when a row was chosen.
        person.presses_row(&number(a_drawn_one(&person)));
        does(
            "to the first",
            &|| person.post(WM_KEYDOWN, HOME.into(), 1),
            &|| chosen().is_some_and(|r| r.name.contains(&*members)),
        );
        // One that is chosen already would only be given the keyboard, and the window be brought to the front for it.
        person.key(DOWN);
        until("another", LONG, || {
            chosen().filter(|r| !r.name.contains(&*members))
        });
        does(
            "the group is chosen",
            &|| person.presses_row(&members),
            &|| chosen().is_some_and(|r| r.name.contains(&*members)),
        );
        does(
            "closed",
            &|| person.post(WM_KEYDOWN, LEFT.into(), 1),
            &|| rows(&person).len() < 5,
        );
        does(
            "opened",
            &|| person.post(WM_KEYDOWN, RIGHT.into(), 1),
            &|| rows(&person).len() > 5,
        );
        does(
            "to the last",
            &|| person.post(WM_KEYDOWN, END.into(), 1),
            &|| chosen().is_some_and(|r| !r.name.contains(&*members)),
        );
        for view in [words::VIEW_LIST, words::VIEW_TREE, words::VIEW_GROUPS] {
            does(&t(view), &|| person.presses(&t(view)), &|| {
                let all = person.things();
                all.iter()
                    .any(|x| x.name == view.text() && x.chosen == Some(true))
            });
        }
    }
    // What is chosen and where the list is stay as they are while new values come.
    person.presses(&t(words::VIEW_LIST));
    person.presses_row(&number(a_drawn_one(&person)));
    let was = chosen().map(|r| r.name.split('，').nth(1).unwrap().to_owned());
    pause(5000);
    assert_eq!(
        chosen().map(|r| r.name.split('，').nth(1).unwrap().to_owned()),
        was
    );
    println!("the longest until it was done and read back: {worst:?}");
    person.quits();
}

// --- 5. nobody looks ---

/// SM-REQ-108, 325, 618: while the page cannot be seen nothing of any process is read, and what is old by then is not shown
/// again. What the curves are of is read every five seconds.
#[test]
fn nothing_is_read_while_nobody_can_see_it() {
    let place = Place::new("unseen");
    place.wish("reads");
    let person = open(&place, "list", "created", false);
    let of = |names: &[&str]| {
        let all = place.said("reads.txt").into_iter();
        let is = |line: &String| {
            let mut words = line.split(' ').skip(1);
            words.next().is_some_and(|w| names.contains(&w)) && words.next() == Some("begins")
        };
        all.filter(is).count()
    };
    let of_page = || of(&["processes", "titles", "details", "files"]);
    let of_curves = || of(&["processors"]);
    until("some", LONG, || (of_page() > 2).then_some(()));
    let rests = |what: &str| {
        // What was asked already comes to its end, which takes a busy computer some seconds with all of the details.
        until("the end of what was asked", LONG, || {
            let before = of_page();
            pause(1500);
            (of_page() == before).then_some(())
        });
        let (before, others) = (of_page(), of_curves());
        pause(6000);
        assert_eq!(of_page(), before, "{what}");
        assert!((1..=2).contains(&(of_curves() - others)), "{what}");
        before
    };
    let goes_on = |before: usize| {
        until("again", seconds(3), || (of_page() > before).then_some(()));
    };
    // SAFETY: calls by value.
    let show = |how| unsafe { ShowWindow(person.window, how).ok().unwrap_or(()) };
    show(SW_MINIMIZE);
    let before = rests("minimized");
    show(SW_SHOWNOACTIVATE);
    goes_on(before);
    person.presses(&t(words::SETTINGS));
    let before = rests("another page");
    person.presses(&t(words::PROCESSES));
    goes_on(before);
    person.presses(&t(words::PAUSE));
    person.waits_for(&words::PAUSED.text()[..9], LONG);
    let before = rests("paused");
    // It does not begin by itself when the page comes back.
    person.presses(&t(words::SETTINGS));
    person.presses(&t(words::PROCESSES));
    assert_eq!(rests("still paused"), before);
    assert!(person.finds(&words::PAUSED.text()[..9]));
    person.presses(&t(words::GO_ON));
    goes_on(before);

    // Longer than a value is good for: none of them comes back.
    let sample = Made::new();
    person.waits_for(&number(sample.id()), LONG);
    show(SW_MINIMIZE);
    pause(7000);
    place.wish("processes-hangs");
    show(SW_SHOWNOACTIVATE);
    until("the rows are gone", seconds(1), || {
        rows(&person).is_empty().then_some(())
    });
    assert!(person.finds(&t(words::LOADING)));
    place.unwish("processes-hangs");
    person.waits_for(&number(sample.id()), LONG);
    person.quits();
}

// --- 6. what a screen reader is told ---

/// SM-REQ-440: the values change all the time, and whoever has them read out hears of it only when they ask.
#[test]
fn nothing_is_read_out_while_the_person_does_nothing() {
    let place = Place::new("quiet");
    let busy = Sample::new("busy=1");
    let own = number(busy.id());
    for view in ["groups", "list", "tree"] {
        let person = open(&place, view, "name", false);
        search_for(&person, &busy.id().to_string());
        person.presses_row(&own);
        let renamed = person.renamed();
        // What was found is said when nobody types any more.
        pause(1500);
        person.hears();
        renamed.lock().unwrap().clear();
        let name = |t: person::Thing| t.name;
        let watch = |what: &str, now: &dyn Fn() -> Option<String>| {
            let mut all = std::collections::HashSet::new();
            let end = Instant::now() + seconds(8);
            while Instant::now() < end {
                all.insert(now().unwrap());
                pause(200);
            }
            // Whoever asks has what is so now.
            assert!(all.len() > 1, "{view}, {what}: {all:?}");
            assert_eq!(person.hears(), "", "{view}, {what}");
            let told = std::mem::take(&mut *renamed.lock().unwrap());
            let of_rows = [UIA_TreeItemControlTypeId, UIA_ListItemControlTypeId];
            let told = told.iter().filter(|t| of_rows.contains(&t.kind)).count();
            assert_eq!(told, 0, "{view}, {what}");
        };
        watch("the row", &|| person.row(&own).map(name));
        if view == "groups" {
            person.key(ENTER);
            person.waits_for(&format!("（{}）", busy.id()), LONG);
            person.goes_to(&t(words::DETAILS));
            for _ in 0..3 {
                person.key(DOWN);
            }
            pause(1500);
            person.hears();
            renamed.lock().unwrap().clear();
            let field = words::IS.with(&[&words::OF_PROCESSOR.text(), ""]);
            let field = |t: &person::Thing| t.chosen == Some(true) && t.name.starts_with(&*field);
            watch("the field", &|| {
                person.things().into_iter().find(field).map(name)
            });
        }
        person.quits();
    }
}

/// Its place among the others and how many there are change by themselves, which is no reason to say the row again.
#[test]
fn nothing_is_read_out_when_the_row_comes_to_another_place() {
    let place = Place::new("place");
    let still = Made::new();
    let own = number(still.id());
    // As groups the new ones would be one with it.
    for view in ["list", "tree"] {
        let person = open(&place, view, "created", false);
        search_for(&person, &still.id().to_string());
        person.presses_row(&own);
        search_for(&person, "");
        person.presses_row(&own);
        let renamed = person.renamed();
        pause(1500);
        person.hears();
        renamed.lock().unwrap().clear();
        let before = person.row(&own).unwrap().place;
        assert!(before.0 > 0 && before.1 >= before.0, "{before:?}");
        let above: Vec<Made> = (0..3).map(|_| Made::new()).collect();
        // Rows keep their places for three seconds after what the person did. Whoever asks has where it is now.
        let now_at = t(words::NOW_AT);
        let now_at = now_at.split("{}").next().unwrap();
        let now = until("another place", LONG, || {
            person.row(&own).filter(|r| r.name.contains(now_at))
        });
        assert_eq!((now.place, now.chosen), (before, Some(true)));
        // The others are of as many as there are now.
        let has_number = t(words::OF_PID);
        until("the others by the new count", LONG, || {
            let things = person.things();
            let (at, others): (Vec<_>, Vec<_>) = things
                .iter()
                .filter(|t| t.place.0 > 0 && t.name.contains(&has_number))
                .partition(|t| t.name.contains(&own));
            let count = at.first()?.name.rsplit("共 ").next()?.to_owned();
            let is_so = |t: &&person::Thing| count.starts_with(&format!("{} ", t.place.1));
            (!others.is_empty() && others.iter().all(is_so)).then_some(())
        });
        // What is told comes a little later.
        pause(1500);
        let told = std::mem::take(&mut *renamed.lock().unwrap());
        // What the keyboard is not at is not read out.
        let told: Vec<_> = told.iter().filter(|t| t.name.contains(&own)).collect();
        assert!(told.is_empty(), "{view}: {told:?}");
        assert_eq!(person.hears(), "", "{view}");
        // When the keyboard has left, it is the place of now again.
        person.goes_to(&t(words::SEARCH));
        until("its place", LONG, || {
            let row = person.row(&own)?;
            (row.place.0 != before.0 && !row.name.contains(now_at)).then_some(())
        });
        drop(above);
        person.quits();
    }
}

// --- 7. the place of a file ---

/// SM-REQ-424, with Windows' own file manager: its window is asked what is marked in it, and closed again.
#[test]
#[ignore = "opens a window of the file manager"]
fn the_place_of_a_file_is_shown_with_the_file_marked() {
    let place = Place::new("place");
    let folder = std::env::temp_dir().join(format!("sm-place, a & b {}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let root = std::env::var("SystemRoot").unwrap();
    let file = folder.join("one, two (3) %TEMP% & 'x'.exe");
    std::fs::copy(format!("{root}\\System32\\where.exe"), &file).unwrap();
    std::fs::write(folder.join("another.txt"), "").unwrap();
    let made = Made::of(&format!("\"{}\"", file.display()));
    let person = open(&place, "list", "name", false);
    search_for(&person, &made.id().to_string());
    person.presses_row(&number(made.id()));
    person.key(ENTER);
    person.presses(&t(words::OPEN_PLACE));
    let ask = "[Console]::OutputEncoding = [Text.Encoding]::UTF8
        foreach ($w in (New-Object -ComObject Shell.Application).Windows()) {
            if ($w.Document.Folder.Self.Path -eq $env:PLACE) {
                foreach ($i in $w.Document.SelectedItems()) { $i.Path }
                if ($w.Document.SelectedItems().Count) { $w.Quit() }
            }
        }";
    let marked = until("the marked file", LONG, || {
        let done = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", ask])
            .env("PLACE", &folder)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&done.stdout).trim().to_owned();
        (!said.is_empty()).then_some(said)
    });
    assert_eq!(marked, file.display().to_string());

    // The process is still there, and the file is not where it was.
    std::fs::rename(&file, folder.join("moved.exe")).unwrap();
    person.presses(&t(words::OPEN_PLACE));
    person.waits_for(&t(words::OPEN_PLACE_GONE), LONG);
    person.quits();
    made.end();
    removes(&folder);
}

// --- 8. a real clipboard ---

/// What is in the clipboard in this format.
///
/// SAFETY: the clipboard is open on this thread.
unsafe fn units_of(format: u32) -> Option<Vec<u16>> {
    // SAFETY: by the above; the memory is read as long as it is locked.
    unsafe {
        let all = HGLOBAL(GetClipboardData(format).ok()?.0);
        let (at, long) = (GlobalLock(all).cast::<u16>(), GlobalSize(all) / 2);
        if at.is_null() {
            return None;
        }
        let mut units = std::slice::from_raw_parts(at, long).to_vec();
        let _ = GlobalUnlock(all);
        if format == 13 {
            units.truncate(units.iter().position(|u| *u == 0)?);
        }
        Some(units)
    }
}

/// What is in the clipboard as text, and which of the formats that keep it from others.
fn in_clipboard() -> (Option<Vec<u16>>, Vec<Option<u32>>) {
    // SAFETY: the clipboard is open on this thread meanwhile.
    unsafe {
        until("clipboard", LONG, || OpenClipboard(None).ok());
        let marks = clipboard::PRIVATE.iter().map(|name| {
            let of = units_of(RegisterClipboardFormatW(*name))?;
            Some(u32::from(of[0]) | u32::from(of[1]) << 16)
        });
        let all = (units_of(13), marks.collect());
        CloseClipboard().unwrap();
        all
    }
}

/// SM-REQ-431, 433 and SM-EDGE-408, 410, with a clipboard that nobody else has: every window station has its own. Only an
/// administrator may name a new one. Without a name it is called after the sign-in, and so this has one of its own: that is
/// for other computers only, which nothing here asks anything of, and nobody looks at who it says it is.
#[test]
fn a_real_clipboard_has_all_of_it_and_is_told_to_keep_it_to_itself() {
    const NAME: &str = "a_real_clipboard_has_all_of_it_and_is_told_to_keep_it_to_itself";
    if std::env::var_os("OWN_STATION").is_none() {
        let done = std::process::Command::new(std::env::current_exe().unwrap())
            .args([NAME, "--exact", "--nocapture"])
            .env("OWN_STATION", "1")
            .status();
        assert!(done.unwrap().success());
        return;
    }
    // SAFETY: calls whose arguments outlive them. The station and the desktop are there until the process ends.
    unsafe {
        let was = GetProcessWindowStation().unwrap();
        let station = {
            let (mut token, only_new) = (HANDLE::default(), 1);
            let (kind, by) = (LOGON32_LOGON_NEW_CREDENTIALS, LOGON32_PROVIDER_WINNT50);
            LogonUserW(w!("nobody"), w!("."), w!(""), kind, by, &mut token).unwrap();
            let _token = Owned::new(token);
            ImpersonateLoggedOnUser(token).unwrap();
            let station = CreateWindowStationW(None, only_new, 0x37f, None);
            RevertToSelf().unwrap();
            station.unwrap()
        };
        SetProcessWindowStation(station).unwrap();
        let access = 0x1ff;
        let desktop = CreateDesktopW(w!("own"), None, None, Default::default(), access, None);
        SetThreadDesktop(desktop.unwrap()).unwrap();
        assert_ne!(GetProcessWindowStation().unwrap(), was);
    }
    let units = |text: &str| text.encode_utf16().collect::<Vec<_>>();
    let plain = units("known text");
    // SAFETY: a call by value.
    assert_eq!(unsafe { GetClipboardSequenceNumber() }, 0, "it is new");
    let mut odd = units("one\r\ntwo\u{202e}三 😀  ");
    odd.push(0xd800);
    let long: Vec<u16> = (0..32_766).map(|n| 0x4e00 + n % 20_000).collect();
    clipboard::copy(&plain).unwrap();
    assert_eq!(in_clipboard(), (Some(plain.clone()), vec![None; 3]));
    for text in [&odd, &long] {
        clipboard::copy_private(text).unwrap();
        // Zero is no: neither to the history nor to the other devices.
        assert_eq!(in_clipboard(), (Some(text.clone()), vec![Some(0); 3]));
    }
    // The marks do not stay for the next one.
    clipboard::copy(&plain).unwrap();
    assert_eq!(in_clipboard(), (Some(plain.clone()), vec![None; 3]));

    // Another program has it and does not let go.
    let (to, held) = std::sync::mpsc::channel();
    let (let_go, waits) = std::sync::mpsc::channel::<()>();
    let other = std::thread::spawn(move || {
        // SAFETY: calls by value.
        unsafe { OpenClipboard(None) }.unwrap();
        to.send(()).unwrap();
        let _ = waits.recv();
        // SAFETY: as above.
        unsafe { CloseClipboard() }.unwrap();
    });
    held.recv().unwrap();
    for copy in [clipboard::copy, clipboard::copy_private] {
        let began = Instant::now();
        assert!(copy(&odd).is_err());
        println!("given up after {:?}", began.elapsed());
        assert!(began.elapsed() < seconds(2));
    }
    let_go.send(()).unwrap();
    other.join().unwrap();
    assert_eq!(in_clipboard(), (Some(plain), vec![None; 3]));
}
