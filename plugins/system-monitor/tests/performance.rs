//! The acceptance of 06, with a computer that is made up (src/trial/fake.rs) and somebody at the window:
//!
//!   cargo test -p system-monitor --features trial --test performance
//!   cargo test -p system-monitor --features trial --test performance -- --ignored   what takes ten minutes
#![cfg(windows)]

mod person;

use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ft_plugin_run::host::Record;
use person::{has_word, pause, private_working_set, until, Person, Place, Thing, LONG};
use serde_json::{json, Value};
use system_monitor::words::{self, Word};
use windows::Win32::Foundation::{CloseHandle, LPARAM, RECT, WPARAM};
use windows::Win32::System::Threading::{
    GetProcessIoCounters, OpenProcess, IO_COUNTERS, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const TAB: u16 = 0x09;
const ESCAPE: u16 = 0x1b;
const SPACE: u16 = 0x20;
const END: u16 = 0x23;
const HOME: u16 = 0x24;
const LEFT: u16 = 0x25;
const RIGHT: u16 = 0x27;
const DOWN: u16 = 0x28;

const MB: f64 = 1048576.;
const GB: f64 = 1024. * MB;

fn exe() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_system-monitor-plugin"))
}

fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn t(word: Word) -> String {
    word.text().to_string()
}

fn units(name: &str) -> Vec<u16> {
    name.encode_utf16().collect()
}

/// In microseconds since 1970, as the program writes it.
fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    now.as_micros() as u64
}

/// The computer as it is from `began` on.
fn make(place: &Place, mut made: Value, began: u64) {
    made["began"] = json!(began);
    // As a whole, or the program would read half of it.
    place.wish_with("made-up.new", &made.to_string());
    let wishes = place.data("").parent().unwrap().join("wishes");
    std::fs::rename(wishes.join("made-up.new"), wishes.join("made-up.json")).unwrap();
}

/// One of each, which stay as they are.
fn usual() -> Value {
    json!({
        "processors": [[[[0, [0.25]]], [[0, [0.75]]]]],
        "memory": [[0, [0.5]]],
        "battery": [[0, [61]]],
        "disks": [{"name": units("Made disk"), "now": [[0, [0.25, 20. * MB, 5. * MB]]]}],
        "volumes": [{"letter": "C", "on": [0]}],
        "networks": [
            {"name": units("Made network"), "hardware": true, "now": [[0, [3. * MB, 1. * MB]]]},
            {"name": units("Made virtual"), "now": [[0, [2. * MB, 1. * MB]]]},
        ],
        "cards": [{"name": units("Made card"), "now": [[0, [0.5, 4. * GB, 1. * GB]]]}],
    })
}

struct Open {
    range: u32,
    interval: u32,
    size: Option<(i32, i32)>,
}

const OPEN: Open = Open {
    range: 1,
    interval: 1,
    size: None,
};

impl Open {
    /// The page of performance of what was made up before.
    fn open(&self, place: &Place) -> Person {
        let items = json!({"performance_range": self.range, "interval": self.interval});
        let all = json!({"format": 1, "saved": 1, "items": items});
        place.put("settings.json", all.to_string().as_bytes());
        if let Some((width, height)) = self.size {
            let area = json!({"x": 40, "y": 40, "width": width, "height": height});
            let all = json!({"area": area, "maximized": false, "page": "page-settings"});
            place.put("window.json", all.to_string().as_bytes());
        }
        place.wish("clipboard");
        let person = place.open(exe());
        person.is_the_active_one();
        person.presses(&t(words::PERFORMANCE));
        until("the items", LONG, || person.row(&t(words::PROCESSOR)));
        person
    }
}

fn chooses(person: &Person, name: &str) {
    person.presses_row(name);
    until(&format!("“{name}” chosen"), LONG, || {
        (person.row(name)?.chosen == Some(true)).then_some(())
    });
}

/// The words of a value of what is chosen.
fn fact(all: &[Thing], name: &str) -> Option<String> {
    let start = words::IS.with(&[name, ""]).to_string();
    let mut all = all.iter().filter(|t| t.kind == UIA_TextControlTypeId);
    all.find_map(|t| t.name.strip_prefix(&start).map(str::to_owned))
}

/// What is told of the curves, in their order.
fn curves(all: &[Thing]) -> Vec<String> {
    let all = all.iter().filter(|t| t.kind == UIA_ImageControlTypeId);
    all.map(|t| t.name.clone()).collect()
}

/// What was copied, all of it.
fn copied(place: &Place) -> Vec<String> {
    let line = |line: String| {
        let units = line.split(' ').skip(1).filter(|u| !u.is_empty());
        let units: Vec<u16> = units.map(|u| u16::from_str_radix(u, 16).unwrap()).collect();
        String::from_utf16(&units).unwrap()
    };
    place.said("copied.txt").into_iter().map(line).collect()
}

fn copies(place: &Place, act: impl FnOnce()) -> String {
    let before = copied(place).len();
    act();
    until("copy", LONG, || {
        let mut all = copied(place);
        (all.len() == before + 1).then(|| all.pop().unwrap())
    })
}

// --- what was drawn ---

#[derive(Clone, Debug)]
struct Line {
    /// Each from left to right: when, in seconds from when the computer began, and how much.
    runs: Vec<Vec<(f64, f64)>>,
    gaps: Vec<(f64, f64)>,
}

#[derive(Clone, Debug)]
struct Drawn {
    of: String,
    painted: f64,
    /// The time at its right end: that of the update before.
    at: f64,
    top: f64,
    lines: Vec<Line>,
}

/// Everything that was drawn, in order.
fn drawn(place: &Place, began: u64) -> Vec<Drawn> {
    let read = |line: String| {
        let mut parts = line.split('/');
        let at = parts.next()?.parse::<u64>().ok()?;
        let painted = (at as f64 - began as f64) / 1e6;
        let at = painted - parts.next()?.parse::<f64>().ok()? / 1e6;
        let of = parts.next()?.to_owned();
        let long: f64 = parts.next()?.parse().ok()?;
        let top: f64 = parts.next()?.parse().ok()?;
        let pair = |p: &str| {
            let (a, b) = p.split_once(',').unwrap();
            (a.parse::<f64>().unwrap(), b.parse::<f64>().unwrap())
        };
        let when = |x: f64| at - (1. - x) * long;
        let line = |line: &str| {
            let (runs, gaps) = line.split_once('|').unwrap();
            let runs = runs.split(';').filter(|r| !r.is_empty());
            let point = |p: &str| {
                let (x, y) = pair(p);
                (when(x), y * top)
            };
            let gaps = gaps.split(' ').filter(|g| !g.is_empty());
            let gap = |g: &str| {
                let (from, to) = pair(g);
                (when(from), when(to))
            };
            Line {
                runs: runs.map(|r| r.split(' ').map(point).collect()).collect(),
                gaps: gaps.map(gap).collect(),
            }
        };
        let lines = parts.map(line).collect();
        Some(Drawn {
            of,
            painted,
            at,
            top,
            lines,
        })
    };
    let all = place.said("drawn.txt").into_iter();
    // The last may not be written to its end yet.
    all.filter(|l| l.contains('|')).filter_map(read).collect()
}

/// What is drawn of the item that is chosen now: the last of each of its charts, if all of them are in sight.
fn drawn_now(place: &Place, began: u64, charts: usize) -> Vec<Drawn> {
    let from = (now() - began) as f64 / 1e6;
    until("curves", LONG, || {
        let mut all = drawn(place, began);
        all.retain(|d| d.painted > from);
        let of = all.last()?.of.split(' ').next()?.to_owned();
        let last = |n: usize| {
            let name = format!("{of} {n}");
            all.iter().rfind(|d| d.of == name).cloned()
        };
        (0..charts).map(last).collect()
    })
}

// --- 1. gaps ---

/// SM-REQ-619, 620, 626, 627, SM-SAFE-10, for everything that has a curve.
#[test]
fn where_there_is_no_value_nothing_is_drawn() {
    let place = Place::new("gaps");
    place.wish("draws");
    let times = |value: Value, zero: Value| {
        json!([
            [0, value],
            [20_000, zero],
            [40_000, "none"],
            [60_000, {"once": value}],
            [81_000, value],
        ])
    };
    let mut made = usual();
    let share = times(json!([0.5]), json!([0]));
    made["processors"] = json!([[share, share]]);
    made["memory"] = share.clone();
    let of_disk = [0.25, 20. * MB, 5. * MB];
    made["disks"][0]["now"] = times(json!(of_disk), json!([0, 0, 0]));
    made["networks"][0]["now"] = times(json!([3. * MB, 1. * MB]), json!([0, 0]));
    made["cards"][0]["now"] = times(json!([0.5, 4. * GB, 1. * GB]), json!([0, 0, 0]));
    make(&place, usual(), now());
    let open = Open { range: 10, ..OPEN };
    let person = open.open(&place);
    chooses(&person, "Made network");
    let began = now();
    make(&place, made, began);
    let passed = || (now() - began) as f64 / 1e6;
    let unavailable = t(words::UNAVAILABLE);

    // A true nothing, and that there is nothing to be had, are told apart in the list and beside it.
    let both = |what: &str| {
        let all = person.things();
        let row = |name: &str| {
            let mut rows = all.iter().filter(|t| t.kind == UIA_ListItemControlTypeId);
            rows.any(|r| r.name.contains(name) && r.name.contains(what))
        };
        let is_beside = fact(&all, &t(words::RECEIVED)).is_some_and(|f| f.contains(what));
        row("Made network，") && row("处理器，") && row("Made disk，") && is_beside
    };
    until("nothing", seconds(30), || {
        let all = person.things();
        fact(&all, &t(words::RECEIVED)).filter(|f| f.starts_with("0 KB/s"))
    });
    assert!((20. ..23.).contains(&passed()), "{}", passed());
    until("no value", seconds(30), || both(&unavailable).then_some(()));
    assert!((40. ..43.).contains(&passed()), "{}", passed());
    until("one", seconds(30), || {
        let all = person.things();
        fact(&all, &t(words::RECEIVED)).filter(|f| f.starts_with("3.0 MB/s"))
    });
    // It does not answer from the next time on: not for longer than SM-REQ-325 allows is the last one shown.
    until("no answer", seconds(30), || {
        both(&unavailable).then_some(())
    });
    let late = passed();
    assert!((62. ..68.5).contains(&late), "{late}");
    until("again", seconds(30), || {
        let all = person.things();
        fact(&all, &t(words::RECEIVED)).filter(|f| f.starts_with("3.0 MB/s"))
    });
    pause(12_000);

    let of_share = |most: f64| vec![(vec![most], "%")];
    let rates = |a: f64, b: f64| (vec![a, b], " KB/s");
    let network = || vec![rates(3. * MB, 1. * MB)];
    let size = |most: f64| (vec![most], " KB");
    let mut on_disk = of_share(0.25);
    on_disk.push(rates(20. * MB, 5. * MB));
    let mut on_card = of_share(0.5);
    on_card.extend([size(4. * GB), size(1. * GB)]);
    for (name, charts) in [
        (t(words::PROCESSOR), of_share(0.5)),
        (t(words::MEMORY), vec![(vec![0.5, 0.5], "%")]),
        ("Made disk".to_owned(), on_disk),
        ("Made network".to_owned(), network()),
        (t(words::NETWORK_TOTAL), network()),
        ("Made card".to_owned(), on_card),
    ] {
        chooses(&person, &name);
        pause(300);
        let is = drawn_now(&place, began, charts.len());
        for (n, ((values, unit), drawn)) in charts.iter().zip(&is).enumerate() {
            assert_eq!(drawn.lines.len(), values.len(), "{name}");
            for (value, line) in values.iter().zip(&drawn.lines) {
                assert!(*value <= drawn.top, "{name}");
                is_as_it_was(&format!("{name} {n}"), line, *value, drawn.at);
            }
            // In words the same.
            let said = &curves(&person.things())[n];
            assert_eq!(said.matches(&format!("最低 0{unit}，最高 ")).count(), {
                values.len()
            });
            for gap in said.split("缺口共 ").skip(1) {
                let long: f64 = gap.split(' ').next().unwrap().parse().unwrap();
                assert!((38. ..=44.).contains(&long), "{name}: {said}");
            }
            assert_eq!(said.matches("缺口共 ").count(), values.len(), "{said}");
        }
        println!("{name}: as it was");
    }
    person.quits();
}

/// One line of the first automatic check. A reading stands for the time since the one before it, so that what is at a moment
/// may be up to that much older.
fn is_as_it_was(name: &str, line: &Line, value: f64, at: f64) {
    const LATE: f64 = 1.4;
    let is = |a: f64, b: f64| (a - b).abs() <= value * 0.001;
    let started = |t: f64| match t {
        t if t < 20. => Some(value),
        t if t < 40. => Some(0.),
        t if t < 60. => None,
        t if t < 60. + LATE => Some(value),
        t if t < 81. => None,
        _ => Some(value),
    };
    let shown = format!("{name}: {line:#?}");
    let mut alone = 0;
    for run in &line.runs {
        for (when, y) in run {
            let could = [*when, when - LATE, when + 0.1].map(started);
            assert!(
                could.iter().flatten().any(|v| is(*v, *y)),
                "{when} {y} {shown}"
            );
        }
        let (from, to) = (run[0].0, run[run.len() - 1].0);
        // No line over what has no value.
        for (begins, ends) in [(40. + LATE, 60.), (60. + LATE * 2., 81.)] {
            assert!(to < begins || from >= ends - 0.1, "{shown}");
        }
        if run.len() == 1 {
            alone += 1;
            assert!((60. ..60. + LATE * 2.).contains(&from), "{shown}");
        }
    }
    assert_eq!((line.runs.len(), alone), (3, 1), "{shown}");
    // On the ground all that time. Of two readings in one pixel only one is drawn.
    let ground = line.runs[0].iter().filter(|(_, y)| *y == 0.);
    let mut ground: Vec<f64> = ground.map(|(when, _)| *when).collect();
    ground.insert(0, 20.);
    ground.push(40.);
    let is_whole = ground.windows(2).all(|two| two[1] - two[0] < 2.6);
    assert!(is_whole, "{shown}");
    let gaps = &line.gaps;
    assert_eq!(gaps.len(), 2, "{shown}");
    for ((from, to), (begins, ends)) in gaps.iter().zip([(40., 60.), (60.5, 81.)]) {
        assert!((begins - LATE..=begins + LATE).contains(from), "{shown}");
        assert!((ends - LATE..=ends + LATE).contains(to), "{shown}");
    }
    let end = line.runs[2].last().unwrap().0;
    assert!(at - end < LATE, "{at} {shown}");
}

// --- 2. nothing is written ---

fn written(pid: u32) -> (u64, u64) {
    let mut all = IO_COUNTERS::default();
    // SAFETY: a structure that outlives the call, and a handle that is closed once.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).unwrap();
        GetProcessIoCounters(process, &mut all).unwrap();
        CloseHandle(process).unwrap();
    }
    (all.WriteOperationCount, all.WriteTransferCount)
}

/// SM-REQ-630, SM-SAFE-02. Windows counts everything a process writes, wherever that is: nothing is, not one byte.
#[test]
#[ignore = "takes ten minutes"]
fn ten_minutes_of_curves_are_written_nowhere() {
    // The count has whatever is written.
    let before = written(std::process::id());
    let place = Place::new("unwritten");
    place.put("some", &[7; 5000]);
    let after = written(std::process::id());
    assert!(
        after.0 > before.0 && after.1 >= before.1 + 5000,
        "{after:?}"
    );

    let mut made = usual();
    // Numbers that nothing else has.
    made["disks"][0]["now"] = json!([[0, [0.37, 7_654_321_098_u64, 6_543_210_987_u64]]]);
    make(&place, made, now());
    // Nobody has it read out meanwhile: the answers to that are written, too. And the source for tests says nothing.
    place.wish("source-hangs");
    let items = json!({"performance_range": 10, "interval": 1});
    let all = json!({"format": 1, "saved": 1, "items": items});
    place.put("settings.json", all.to_string().as_bytes());
    let all = json!({
        "area": {"x": 40, "y": 40, "width": 1040, "height": 720},
        "maximized": false,
        "page": "page-performance",
    });
    place.put("window.json", all.to_string().as_bytes());
    place.wish("clipboard");
    let mut run = place.launch(exe());
    run.tell(|h| h.open(Some(Record::Empty)));
    let resident = run.pid();
    let window = until("window", LONG, || {
        person::windows(resident).first().copied()
    });
    let both = [resident, person::process_of(window)];
    let post = |key: u16| {
        for (message, l) in [(WM_KEYDOWN, 1), (WM_KEYUP, 0xc000_0001_u32 as i32 as isize)] {
            // SAFETY: messages without pointers.
            unsafe { PostMessageW(Some(window), message, WPARAM(key.into()), LPARAM(l)) }.unwrap();
        }
        pause(100);
    };
    // What is noted at the start is by then, and the keyboard is at the list.
    pause(5000);
    let to_the_list = 4;
    (0..to_the_list).for_each(|_| post(TAB));
    let before = both.map(written);
    let end = Instant::now() + seconds(600);
    while Instant::now() < end {
        // Through all of them and back.
        for key in [DOWN, DOWN, DOWN, DOWN, DOWN, HOME] {
            post(key);
            pause(4000);
        }
    }
    let after = both.map(written);
    println!("written in ten minutes: {before:?} to {after:?}");
    assert_eq!(after, before);
    let person = Person::at(run);
    // It was at the page all the time, with one of them chosen. Nothing was pressed since.
    let all = person.things();
    let chosen = |kind| {
        let mut all = all.iter();
        all.find(|t| t.kind == kind && t.chosen == Some(true))
    };
    let page = chosen(UIA_TabItemControlTypeId).unwrap();
    assert!(page.name.contains(&*t(words::PERFORMANCE)), "{page:?}");
    assert!(chosen(UIA_ListItemControlTypeId).is_some());
    assert!(!curves(&all).is_empty());
    chooses(&person, "Made disk");
    let shown = until("its value", LONG, || {
        fact(&person.things(), &t(words::DISK_READ)).filter(|f| f.contains("GB/s"))
    });
    let copied = copies(&place, || person.presses(&t(words::COPY_ITEM)));
    assert!(copied.contains(shown.split(' ').next().unwrap()));
    person.closes();
    let kept = [place.data("log"), place.data("")];
    for file in kept.iter().flat_map(|f| std::fs::read_dir(f).unwrap()) {
        let path = file.unwrap().path();
        let bytes = std::fs::read(&path).unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        for number in ["7654321098", "6543210987", shown.split(' ').next().unwrap()] {
            assert!(!text.contains(number), "{number} in {}", path.display());
        }
    }
}

// --- 3. names, and copying ---

/// SM-REQ-633 to 636, SM-EDGE-612, 614, SM-SAFE-11 and 12.
#[test]
fn names_are_texts_and_nothing_of_the_person_is_copied() {
    let samples = [
        ("notepad.exe", "notepad.exe"),
        ("a\u{202e}gpj.exe", "含 1 个记号：a[U+202E]gpj.exe"),
        ("שלום.exe", "שלום.exe"),
        ("title ", "含 1 个记号：title[U+0020]"),
        (" title", "含 1 个记号：[U+0020]title"),
        ("one two", "one two"),
        ("one  two", "含 2 个记号：one[U+0020][U+0020]two"),
        ("一\u{3000}二", "一\u{3000}二"),
        ("一\u{3000}", "含 1 个记号：一[U+3000]"),
        (" ", "含 1 个记号：[U+0020]"),
        ("\u{200b}", "含 1 个记号：[U+200B]"),
        ("in\u{200b}side", "含 1 个记号：in[U+200B]side"),
        ("", "（空白）"),
        ("无法取得", "原文：无法取得"),
        ("0%", "原文：0%"),
        ("[U+202E]", "原文：[U+202E]"),
        (
            "x <b>b</b> [a](https://a.b) %s {0}\r\n&& calc",
            "含 2 个记号：x <b>b</b> [a](https://a.b) %s {0}[U+000D][U+000A]&& calc",
        ),
    ];
    let place = Place::new("names");
    // As the example of the specification has them, and not those of whoever runs this, which may be in any text here. With
    // the real ones it is done in `tests/processes.rs`.
    let (computer, account) = ("LAB-PC", "PC-USER");
    place.wish_with(
        "names",
        "only\ncomputer LAB-PC\naccount PC-USER\naccount QA-AB\naccount AB-CD\naccount other-account",
    );
    let hidden = [
        (format!("x {computer} y"), "x <电脑名称> y", 1),
        (format!("x {account} y"), "x <账号名称> y", 1),
        ("x other-account y".into(), "x <账号名称> y", 1),
        ("x 192.0.2.7 y".into(), "x <IP 地址> y", 1),
        ("x 2001:db8::7 y".into(), "x <IP 地址> y", 1),
        ("LAB-PC-USER".into(), "LAB-<账号名称>", 1),
        ("QA-AB-CD".into(), "<账号名称>-CD", 1),
        ("LAB-PCIe Guest".into(), "LAB-PCIe Guest", 0),
        ("del /q *.*".into(), "del /q *.*", 0),
    ];
    let mut names: Vec<String> = samples.iter().map(|(name, _)| name.to_string()).collect();
    names.extend(hidden.iter().map(|(name, _, _)| name.clone()));
    let device = |name: &String, now: Value| json!({"name": units(name), "now": [[0, now]]});
    let mut made = usual();
    let disk = |name| device(name, json!([0.25, 20. * MB, 5. * MB]));
    made["disks"] = names.iter().map(disk).collect();
    let network = |name| {
        let mut network = device(name, json!([3. * MB, 1. * MB]));
        network["hardware"] = json!(true);
        network
    };
    made["networks"] = names.iter().map(network).collect();
    let card = |name| device(name, json!([0.5, 4. * GB, 1. * GB]));
    made["cards"] = names.iter().map(card).collect();
    make(&place, made, now());
    let person = OPEN.open(&place);
    until("all of them", LONG, || {
        let rows = person.rows();
        let is_ready = rows.iter().all(|r| !r.name.contains(&t(words::READING)));
        (rows.len() == names.len() * 3 + 4 && is_ready).then_some(())
    });
    // Or a press would bring the keyboard there.
    person.stays_back();
    let rows = person.rows();
    let count = names.len();
    // Behind the processors and the memory, and what is before the next.
    let groups = [
        (2, "25%"),
        (2 + count + 1, "收 3.0 MB/s 发 1.0 MB/s"),
        (3 + count * 2, "50%"),
    ];
    let title = |all: &[Thing]| {
        let is = |t: &&Thing| t.kind == UIA_TextControlTypeId || t.kind == UIA_HeaderControlTypeId;
        let copy = all.iter().position(|t| t.name == words::COPY_ITEM.text())?;
        all[..copy].iter().rev().find(is).map(|t| t.name.clone())
    };
    for (from, value) in groups {
        for (n, (name, row)) in names.iter().zip(&rows[from..]).enumerate() {
            let spoken = samples.get(n).map(|(_, spoken)| *spoken);
            let spoken = spoken.unwrap_or(name);
            let said: String = row.name.split_whitespace().collect::<Vec<_>>().join(" ");
            let name: Vec<_> = spoken.split_whitespace().collect();
            // Before it is which one it is, and behind it at once what it does.
            let (before, after) = said.split_once(&format!("{}，", name.join(" "))).unwrap();
            assert!(before.is_empty() || before.ends_with('，'), "{said}");
            assert!(after.starts_with(value), "{said}");
        }
    }
    // With the keyboard, which is quicker than to look for each.
    person.goes_to(&t(words::ITEMS));
    person.key(HOME);
    person.key(DOWN);
    let steps = rows.len() - 2;
    for step in 0..steps {
        // The window comes to the front when that of the test before is closed. Then the keyboard stays at what was pressed.
        person.goes_to(&t(words::ITEMS));
        person.key(DOWN);
        let at = step + 2;
        let Some((from, _)) = groups.iter().rev().find(|(from, _)| at >= *from) else {
            continue;
        };
        let n = at - from;
        let Some(name) = names.get(n) else { continue };
        let spoken = samples.get(n).map_or(name.as_str(), |(_, spoken)| *spoken);
        until(&format!("{name:?} as the title of row {at}"), LONG, || {
            let of = title(&person.things())?;
            // Before it is which one of its kind it is.
            let is_it = of == spoken || of.ends_with(&format!("，{spoken}"));
            is_it.then_some(())
        });
        // The curves are told of without it.
        for said in curves(&person.things()) {
            assert!(said.contains("没有缺口"), "{said}");
        }
        let text = copies(&place, || person.presses(&t(words::COPY_ITEM)));
        let first = text.split("\r\n").next().unwrap();
        let mut replaced = 0;
        match n.checked_sub(samples.len()) {
            Some(n) => {
                assert_eq!(first, hidden[n].1);
                replaced = hidden[n].2;
            }
            None => {
                let shown = spoken.rsplit_once("记号：").map_or(spoken, |s| s.1);
                assert_eq!(first, shown.trim_start_matches("原文："));
            }
        }
        for never in [computer, account] {
            assert!(!has_word(&text, never), "{text}");
        }
        for missing in ["\u{202e}", "192.0.2.7", "2001:db8::7", "other-account"] {
            assert!(!text.contains(missing), "{text}");
        }
        if replaced > 0 {
            person.waits_for(&words::COPIED_REPLACED.with(&[&replaced.to_string()]), LONG);
        }
    }
    // Another program has the clipboard.
    place.wish("clipboard-busy");
    let before = copied(&place).len();
    person.presses(&t(words::COPY_ITEM));
    person.waits_for(&t(words::NOT_COPIED), seconds(2));
    assert_eq!(copied(&place).len(), before);
    place.wish_with("breaks", "an error");
    until("mistakes", LONG, || {
        (!place.said("broke.txt").is_empty()).then_some(())
    });
    person.closes();
    for file in std::fs::read_dir(place.data("log")).unwrap() {
        let bytes = std::fs::read(file.unwrap().path()).unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        for name in names.iter().filter(|n| n.len() > 9) {
            assert!(!text.contains(&**name), "{name}");
        }
        assert!(!has_word(&text, computer), "{text}");
        for never in ["192.0.2.7", "2001:db8::7", "other-account"] {
            assert!(!text.contains(never), "{never}");
        }
    }
}

// --- the keyboard ---

/// With the keyboard alone, to what begins with this name.
fn tabs_to(person: &Person, name: &str) {
    // In a list it is at the row that is chosen.
    let is_list = |t: &Thing| t.kind == UIA_ListItemControlTypeId && *name == *words::ITEMS.text();
    for _ in 0..25 {
        let all = person.things();
        let mut all = all.iter().filter(|t| t.focused);
        if all.any(|t| t.name.starts_with(name) || is_list(t)) {
            return;
        }
        person.key(TAB);
    }
    panic!(
        "the keyboard does not come to {name}: {:#?}",
        person.things()
    );
}

/// SM-REQ-637, 625, SM-EDGE-613: all of it with the keyboard alone, in the smallest window, with text of either size.
#[test]
fn everything_is_done_with_the_keyboard_alone() {
    for wish in ["", "text-200"] {
        let place = Place::new(&format!("keys{wish}"));
        if !wish.is_empty() {
            place.wish(wish);
        }
        let mut made = usual();
        made["disks"][0]["now"] = json!([
            [0, [0.25, 20. * MB, 5. * MB]],
            [4000, "asleep"],
            [7000, [0.75, 10. * MB, 0]],
        ]);
        make(&place, made.clone(), now());
        let person = Open {
            size: Some((640, 480)),
            ..OPEN
        }
        .open(&place);
        make(&place, made, now());
        let goes_on = |name: &str| tabs_to(&person, name);
        // It came up behind the others. From here on there is only the keyboard.
        person.has_the_keyboard();
        person.goes_to(&t(words::PERFORMANCE));
        let chosen = || person.rows().into_iter().find(|r| r.chosen == Some(true));
        goes_on(&t(words::ITEMS));
        person.key(DOWN);
        person.key(DOWN);
        until("the disk", LONG, || {
            chosen().filter(|r| r.name.contains("，Made disk，"))
        });
        // The interfaces that are no hardware.
        let button = words::VIRTUAL_COUNT.with(&["1"]);
        goes_on(&button);
        assert!(person.row("Made virtual").is_none());
        person.key(SPACE);
        until("the virtual", LONG, || person.row("Made virtual"));
        goes_on(&t(words::COPY_ITEM));
        let text = copies(&place, || person.key(SPACE));
        assert!(text.starts_with("Made disk\r\n"), "{text}");
        person.waits_to_hear(&words::COPIED.text(), LONG);

        until("it is awake", LONG, || {
            fact(&person.things(), &t(words::ACTIVE)).filter(|f| f.starts_with("75%"))
        });
        pause(2000);
        goes_on(&t(words::ACTIVE));
        person.hears();
        person.key(LEFT);
        person.waits_to_hear("现在：75%", LONG);
        let mut all = Vec::new();
        for _ in 0..12 {
            person.key(LEFT);
            pause(60);
            all.push(person.hears());
        }
        let all = all.join("\n");
        assert!(all.contains("：没有数值（无法取得：设备休眠中）"), "{all}");
        assert!(all.contains(" 秒前：25%"), "{all}");
        person.key(RIGHT);
        person.key(ESCAPE);
        goes_on(&t(words::DISK_CURVE));
        person.key(LEFT);
        person.waits_to_hear("读取：10.0 MB/s", LONG);

        // The other range, and each of the processors.
        goes_on(&t(words::ITEMS));
        person.key(HOME);
        goes_on(&t(words::RANGE_1_SHORT));
        person.key(TAB);
        person.waits_at(&t(words::RANGE_10_SHORT));
        person.key(SPACE);
        person.waits_for(&words::RANGE_IS.with(&["10 分钟"]), LONG);
        goes_on(&t(words::EACH_ALL));
        person.key(TAB);
        person.key(SPACE);
        until("each", LONG, || person.finds("处理器 1，").then_some(()));
        person.quits();
    }
}

// --- what is said ---

/// SM-REQ-640, 601, 602, 616, SM-EDGE-601 to 603.
#[test]
fn values_are_not_read_out_and_what_is_removed_is_once() {
    let place = Place::new("said");
    let mut made = usual();
    let every: Vec<Value> = (0..200)
        .map(|n| {
            let share = f64::from(n % 7) / 10. + 0.1;
            json!([n * 1000, [share, share * 10. * MB, share * MB]])
        })
        .collect();
    let disk = |now: Value| json!({"name": units("Same name"), "now": now});
    made["disks"] = json!([disk(json!(every)), disk(json!(every))]);
    made["networks"][0]["now"] = json!(every);
    make(&place, made.clone(), now());
    let person = OPEN.open(&place);
    let first = |n: u32| format!("Same name（{n}）");
    until("both", LONG, || person.row(&first(2)));
    chooses(&person, &first(1));
    // What is said in the three places is of one reading.
    for _ in 0..10 {
        let all = person.things();
        let row = all
            .iter()
            .find(|r| r.chosen == Some(true) && r.name.contains(&first(1)));
        let row = row.unwrap().name.split_once(&format!("{}，", first(1)));
        let row = row.unwrap().1.split(" · ").next().unwrap().to_owned();
        let beside = fact(&all, &t(words::ACTIVE)).unwrap();
        assert!(beside.starts_with(&row), "{row} {beside}");
        pause(170);
    }
    let renamed = person.renamed();
    pause(1500);
    person.hears();
    renamed.lock().unwrap().clear();
    pause(8000);
    assert_eq!(person.hears(), "");
    let told = std::mem::take(&mut *renamed.lock().unwrap());
    let is_quiet =
        |t: &person::Told| ![UIA_ListItemControlTypeId, UIA_ImageControlTypeId].contains(&t.kind);
    assert!(told.iter().all(is_quiet), "{told:?}");

    // The chosen one is taken away.
    made["disks"][0]["now"] = json!([[0, "away"]]);
    let began = Instant::now();
    make(&place, made.clone(), now());
    person.waits_to_hear(&words::DEVICE_GONE.text(), seconds(10));
    println!("gone after {:?}", began.elapsed());
    let gone = until("its row", LONG, || {
        person.row(&first(1)).filter(|r| r.chosen == Some(true))
    });
    assert!(gone.name.contains(&*words::DEVICE_GONE.text()), "{gone:?}");
    pause(4000);
    assert_eq!(person.hears(), "", "it is said once");
    // A third of the same name is another, and gets no number that was somebody's.
    let mut third = made["disks"].as_array().unwrap().clone();
    third.push(disk(json!([[0, [0.9, 0, 0]]])));
    made["disks"] = json!(third);
    make(&place, made.clone(), now());
    until("the third", seconds(15), || person.row(&first(3)));
    assert!(person.row(&first(1)).unwrap().chosen == Some(true));
    chooses(&person, &first(3));
    until("the first is gone", LONG, || {
        person.row(&first(1)).is_none().then_some(())
    });
    let said = &curves(&person.things())[0];
    assert!(said.contains("最低 90%，最高 90%"), "{said}");
    // The same interface goes on.
    chooses(&person, "Made network");
    let mut without = made.clone();
    without["networks"][0]["now"] = json!([[0, "away"]]);
    make(&place, without, now());
    until("the network is gone", seconds(10), || {
        person
            .row("Made network")?
            .name
            .contains(&*words::DEVICE_GONE.text())
            .then_some(())
    });
    // SM-EDGE-608: what is left is no hardware, and that is not nothing.
    let total = person.row(&t(words::NETWORK_TOTAL)).unwrap();
    assert!(
        total.name.contains(&*words::NO_HARDWARE.text()),
        "{total:?}"
    );
    make(&place, made, now());
    until("the network is back", seconds(10), || {
        let is_gone = person
            .row("Made network")?
            .name
            .contains(&*words::DEVICE_GONE.text());
        (!is_gone).then_some(())
    });
    until("its curve goes on with a gap", LONG, || {
        curves(&person.things())[0]
            .contains("缺口共 ")
            .then_some(())
    });
    person.quits();
}

/// SM-REQ-613 to 615.
#[test]
fn little_nothing_and_no_value_are_told_apart() {
    let place = Place::new("values");
    let alone = json!({"processors": [[[[0, [0]]]]], "memory": [[0, "reading"]]});
    make(&place, alone.clone(), now());
    let person = OPEN.open(&place);
    for (word, class) in [
        (words::NO_CARD, words::CARD),
        (words::NO_BATTERY, words::BATTERY),
        (words::NO_NETWORK, words::NETWORK),
    ] {
        person.waits_for(&word.text(), LONG);
        assert!(person.row(&t(class)).is_none());
    }
    let mut made = usual();
    let rates = [512., 1536., 0., 50.];
    let shares = [0., 0.004, 0.006, 0.996];
    let disk = |n: usize| {
        let now = json!([[0, [shares[n], rates[n], 0]]]);
        json!({"name": units(&format!("Disk {n}")), "now": now})
    };
    made["disks"] = (0..4).map(disk).collect();
    let network = |n: usize| {
        let now = json!([[0, [rates[n], 0]]]);
        json!({"name": units(&format!("Net {n}")), "hardware": true, "now": now})
    };
    made["networks"] = (2..4).map(network).collect();
    made["cards"][0]["now"] = json!([[0, "denied"]]);
    made["memory"] = json!([[0, "none"]]);
    make(&place, made, now());
    let less = words::LESS_THAN.with(&["1%"]);
    for (n, share) in ["0%", &less, &less, "100%"].into_iter().enumerate() {
        let name = format!("Disk {n}");
        until(&name, LONG, || {
            person
                .row(&name)?
                .name
                .contains(&format!("{name}，{share} · "))
                .then_some(())
        });
    }
    for (n, read) in ["小于 1 KB/s", "1.5 KB/s", "0 KB/s", "小于 1 KB/s"]
        .iter()
        .enumerate()
    {
        chooses(&person, &format!("Disk {n}"));
        until(read, LONG, || {
            fact(&person.things(), &t(words::DISK_READ)).filter(|f| f == read)
        });
    }
    for (n, read) in [(2, "0 KB/s（0 Kbps）"), (3, "小于 1 KB/s（小于 1 Kbps）")] {
        chooses(&person, &format!("Net {n}"));
        until(read, LONG, || {
            fact(&person.things(), &t(words::RECEIVED)).filter(|f| f == read)
        });
    }
    // Why there is none, and what else there is of it goes on.
    chooses(&person, "Made card");
    until("why", LONG, || {
        fact(&person.things(), &t(words::USAGE)).filter(|f| f.starts_with("无法取得："))
    });
    person.quits();
}

/// SM-REQ-602: what is chosen is there in 300 ms, with its curves.
#[test]
fn what_is_chosen_is_there_at_once() {
    let place = Place::new("quick");
    place.wish("draws");
    let began = now();
    make(&place, usual(), began);
    let person = OPEN.open(&place);
    until("the card", LONG, || person.row("Made card"));
    person.has_the_keyboard();
    person.goes_to(&t(words::ITEMS));
    let of = |d: &Drawn| d.of.split(' ').next().unwrap().to_owned();
    let mut worst: f64 = 0.;
    for round in 0..3 {
        person.key(HOME);
        pause(300);
        // The battery, which is the last, has no curve.
        for step in 0..5 {
            let last = of(drawn(&place, began).last().unwrap());
            let from = (now() - began) as f64 / 1e6;
            person.post(WM_KEYDOWN, DOWN.into(), 1);
            let at = until("another", LONG, || {
                let all = drawn(&place, began);
                all.iter()
                    .find(|d| d.painted > from && of(d) != last)
                    .map(|d| d.painted)
            });
            let took = (at - from) * 1000.;
            println!("{round} {step}: drawn after {took:.0} ms");
            worst = worst.max(took);
            person.post(WM_KEYUP, DOWN.into(), 0);
            pause(200);
        }
    }
    assert!(worst < 300., "{worst}");
    person.quits();
}

/// SM-REQ-628, 631.
#[test]
fn curves_move_with_each_update_and_begin_anew_with_the_window() {
    let place = Place::new("still");
    place.wish("draws");
    let began = now();
    make(&place, usual(), began);
    let open = Open {
        interval: 5,
        ..OPEN
    };
    let person = open.open(&place);
    pause(7000);
    let from = (now() - began) as f64 / 1e6;
    pause(20_500);
    let mut times: Vec<f64> = drawn(&place, began).iter().map(|d| d.painted).collect();
    times.retain(|at| *at > from);
    // What comes with one update is drawn within a moment, and then nothing is until the next.
    let mut updates: Vec<(f64, f64)> = Vec::new();
    for at in times {
        match updates.last_mut() {
            Some(last) if at - last.0 < 1.5 => last.1 = at,
            _ => updates.push((at, at)),
        }
    }
    println!("{updates:?}");
    assert!((4..=5).contains(&updates.len()), "{updates:?}");
    let apart = updates.windows(2).map(|two| two[1].0 - two[0].0);
    assert!(
        apart.clone().all(|a| (4.0..6.0).contains(&a)),
        "{updates:?}"
    );
    // Where nobody sees them they are not drawn at all.
    let is_still = |what: &str| {
        pause(1000);
        let before = drawn(&place, began).len();
        pause(10_500);
        assert_eq!(drawn(&place, began).len(), before, "{what}");
    };
    show(&person, SW_MINIMIZE);
    is_still("minimized");
    show(&person, SW_SHOWNOACTIVATE);
    person.presses(&t(words::SETTINGS));
    is_still("another page");
    person.presses(&t(words::PERFORMANCE));
    chooses(&person, "Made disk");
    person.closes();

    let person = open.open(&place);
    let rows = person.rows();
    let chosen = rows.iter().find(|r| r.chosen == Some(true)).unwrap();
    assert!(chosen.name.starts_with(&t(words::PROCESSOR)), "{chosen:?}");
    // The other one was open for much longer.
    let long = until("how long it was recorded", LONG, || {
        let said = curves(&person.things()).first()?.clone();
        let long = said.split("已记录 ").nth(1)?.split(' ').next()?;
        long.parse::<u32>().ok()
    });
    assert!(long < 15, "{long}");
    person.quits();
}

/// The accounts of others who run these tests may be called anything.
#[test]
fn what_stands_for_a_name_is_not_the_name() {
    let text = "x <IP 地址> y %USERPROFILE%\\a.exe <电脑名称>";
    for name in ["ip", "IP", "userprofile"] {
        assert!(!has_word(text, name), "{name}");
        assert!(has_word(&format!("{text} {name}-1"), name), "{name}");
        assert!(!has_word(&format!("{text} {name}1"), name), "{name}");
    }
}

/// Every word of the page is in the language for tests.
#[test]
fn in_the_language_for_tests_every_word_of_the_page_is_marked() {
    let place = Place::new("pseudo-page");
    place.wish("pseudo");
    make(&place, usual(), now());
    let person = place.open(exe());
    let tab = until("the page", LONG, || {
        let mut all = person.things().into_iter();
        all.find(|t| t.kind == UIA_TabItemControlTypeId && t.name.contains(&*t_of_page()))
    });
    person.presses(&tab.name);
    until("the card", LONG, || person.finds("Made card").then_some(()));
    for _ in 0..7 {
        for thing in person.things() {
            let is_page = [
                UIA_TextControlTypeId,
                UIA_ListItemControlTypeId,
                UIA_ImageControlTypeId,
                UIA_RadioButtonControlTypeId,
                UIA_ButtonControlTypeId,
                UIA_ListControlTypeId,
            ];
            let of_windows = ["最小化", "最大化", "关闭", "Minimize", "Maximize", "Close"];
            let name = &thing.name;
            if !is_page.contains(&thing.kind) || of_windows.contains(&&**name) {
                continue;
            }
            // Of a name alone nothing is ours.
            if name.is_empty() || name.starts_with("Made ") {
                continue;
            }
            assert!(name.contains('［') && name.contains('］'), "{thing:?}");
        }
        person.key(DOWN);
        pause(150);
    }
    person.quits();
}

fn t_of_page() -> String {
    t(words::PERFORMANCE)
}

// --- ten minutes ---

fn show(person: &Person, how: SHOW_WINDOW_CMD) {
    // SAFETY: calls by value.
    unsafe { ShowWindow(person.window, how).ok().unwrap_or(()) };
}

/// The keyboard goes to that chart of the item, which brings it into sight in a small window, too.
fn drawn_at(person: &Person, place: &Place, began: u64, chart: usize, name: Word) -> Drawn {
    tabs_to(person, &format!("{}，", name.text()));
    pause(300);
    let from = (now() - began) as f64 / 1e6;
    until("the curve", LONG, || {
        let mut all = drawn(place, began);
        all.retain(|d| d.painted > from && d.of.ends_with(&format!(" {chart}")));
        all.pop()
    })
}

/// SM-REQ-617, 618, 622 to 624, SM-EDGE-610: whatever the window did meanwhile, no peak is missing, and none is made.
#[test]
#[ignore = "takes eleven minutes"]
fn peaks_and_gaps_are_there_after_ten_minutes_elsewhere() {
    let place = Place::new("peaks");
    place.wish("draws");
    // Ten seconds of each thirty.
    let wave: Vec<Value> = (0..30)
        .flat_map(|n| {
            let from = n * 30_000;
            [
                json!([from, [0.05]]),
                json!([from + 10_000, [1]]),
                json!([from + 20_000, [0.05]]),
            ]
        })
        .collect();
    let once = |rest: f64| {
        let peak = 10. * GB;
        json!([
            [0, [0.05, rest, 0]],
            [25_000, {"once": [0.05, peak, 0]}],
            [26_500, [0.05, rest, 0]],
            [40_000, "none"],
            [41_100, [0.05, rest, 0]],
        ])
    };
    let mut made = usual();
    made["processors"] = json!([[wave]]);
    made["disks"] = json!([
        {"name": units("Still disk"), "now": once(0.)},
        {"name": units("Slow disk"), "now": once(10. * 1024.)},
    ]);
    make(&place, usual(), now());
    let person = Open {
        range: 10,
        size: Some((640, 480)),
        ..OPEN
    }
    .open(&place);
    person.has_the_keyboard();
    let began = now();
    make(&place, made, began);
    let passed = || (now() - began) as f64 / 1e6;
    let wait_to = |at: f64| pause(((at - passed()).max(0.) * 1000.) as u64);
    let has_peak = || {
        for name in ["Still disk", "Slow disk"] {
            chooses(&person, name);
            let used = drawn_at(&person, &place, began, 0, words::ACTIVE);
            let rates = drawn_at(&person, &place, began, 1, words::DISK_CURVE);
            assert_eq!(used.top, 1.);
            let read = &rates.lines[0];
            let most = read.runs.iter().flatten().map(|p| p.1).fold(0., f64::max);
            assert!((most / (10. * GB) - 1.).abs() < 1e-3, "{most}");
            assert!(rates.top >= most && rates.top < most * 3., "{}", rates.top);
            assert!(
                read.gaps.iter().any(|g| g.0 < 41.5 && g.1 > 39.),
                "{read:?}"
            );
            let top = words::TOP_IS.with(&["10.0 GB/s"]);
            assert!(curves(&person.things())[1].ends_with(&*top));
        }
    };
    wait_to(50.);
    has_peak();
    person.presses(&t(words::PROCESSES));
    wait_to(290.);
    show(&person, SW_MINIMIZE);
    wait_to(530.);
    show(&person, SW_SHOWNOACTIVATE);
    person.presses(&t(words::PERFORMANCE));
    until("the items", LONG, || person.row("Slow disk"));
    chooses(&person, &t(words::PROCESSOR));
    let of = drawn_at(&person, &place, began, 0, words::USAGE);
    let line = &of.lines[0];
    let own: Vec<_> = line.gaps.iter().filter(|g| g.1 > 2.).collect();
    assert!(own.is_empty(), "{own:?}");
    for n in 0..17 {
        let (from, to) = (f64::from(n) * 30. + 10., f64::from(n) * 30. + 21.);
        let mut all = line.runs.iter().flatten();
        let peak = all.find(|p| (from..to).contains(&p.0) && p.1 > 0.99);
        assert!(peak.is_some(), "no peak at {from}: {line:?}");
    }
    // The other range begins nothing anew.
    person.presses(&t(words::RANGE_1_SHORT));
    let short = drawn_at(&person, &place, began, 0, words::USAGE);
    assert!(short.lines[0].runs[0][0].0 < short.at - 58.);
    person.presses(&t(words::RANGE_10_SHORT));
    let whole = drawn_at(&person, &place, began, 0, words::USAGE);
    assert!(whole.lines[0].runs.iter().flatten().any(|p| p.0 < 5.));
    has_peak();
    // It goes out at the left, and with the next reading the axis is as it was.
    wait_to(630.);
    for (name, top) in [("Still disk", 100. * 1024.), ("Slow disk", 100. * 1024.)] {
        chooses(&person, name);
        let used = drawn_at(&person, &place, began, 0, words::ACTIVE);
        let rates = drawn_at(&person, &place, began, 1, words::DISK_CURVE);
        assert_eq!((used.top, rates.top), (1., top), "{name}");
        let said = &curves(&person.things())[1];
        assert!(
            said.ends_with(&*words::TOP_IS.with(&["100 KB/s"])),
            "{said}"
        );
    }
    person.quits();
}

/// SM-EDGE-606.
#[test]
#[ignore = "takes eight minutes"]
fn another_rate_changes_nothing_that_was_and_makes_no_gap() {
    let place = Place::new("rates");
    place.wish("draws");
    make(&place, usual(), now());
    let person = Open {
        range: 10,
        interval: 2,
        size: None,
    }
    .open(&place);
    let began = now();
    chooses(&person, "Made network");
    let interval = |n: u32| {
        person.presses(&t(words::SETTINGS));
        let every = match n {
            1 => words::INTERVAL_1,
            2 => words::INTERVAL_2,
            _ => words::INTERVAL_5,
        };
        person.presses(&t(every));
        person.presses(&t(words::PERFORMANCE));
    };
    pause(300_000);
    let times = |d: &Drawn| -> Vec<f64> {
        let line = &d.lines[0];
        assert!(line.gaps.is_empty(), "{line:?}");
        assert_eq!(line.runs.len(), 1);
        line.runs[0].iter().map(|p| p.0).collect()
    };
    let mut before = times(&drawn_now(&place, began, 1)[0]);
    for n in [1, 2, 5] {
        interval(n);
        pause(60_000);
        let now = times(&drawn_now(&place, began, 1)[0]);
        // Several in one pixel are drawn as one, so that the last of them may be another.
        for t in &before[1..before.len() - 1] {
            assert!(now.iter().any(|now| (now - t).abs() < 1.5), "{t}");
        }
        before = now;
        // Where each has a place of its own.
        person.presses(&t(words::RANGE_1_SHORT));
        pause(300);
        let now = times(&drawn_now(&place, began, 1)[0]);
        person.presses(&t(words::RANGE_10_SHORT));
        let last = &now[now.len() - 11..];
        let mean = (last[10] - last[0]) / 10.;
        println!("every {n} s: {mean:.3} s");
        assert!((mean / f64::from(n) - 1.).abs() < 0.1, "{n}: {mean}");
    }
    person.quits();
}

/// SM-REQ-1015: the curves have nothing of the history and the history nothing of them, whatever is done with either.
#[test]
#[ignore = "takes three minutes"]
fn the_history_and_the_curves_leave_each_other_alone() {
    let place = Place::new("both");
    place.wish("draws");
    let wave: Vec<Value> = (0..200)
        .map(|n| json!([n * 5000, [0.1 + f64::from(n % 8) / 10.]]))
        .collect();
    let mut made = usual();
    made["processors"] = json!([[wave]]);
    let began = now();
    make(&place, made, began);
    let person = Open { range: 10, ..OPEN }.open(&place);
    pause(40_000);
    let line = || drawn_now(&place, began, 1)[0].lines[0].clone();
    let before = line();
    let switches = |to: Word| {
        person.presses(&t(words::SETTINGS));
        person.waits_for(&t(words::KEEP_7), LONG);
        // The title bar has a button of that name as well.
        person.presses_last(&t(to));
    };
    switches(words::HISTORY_ON);
    let file = place.data(r"history\minutes-0000000000.bin");
    let recorded = until("the first", seconds(125), || std::fs::read(&file).ok());
    person.presses(&t(words::PERFORMANCE));
    for range in [words::RANGE_1_SHORT, words::RANGE_10_SHORT] {
        person.presses(&t(range));
        pause(300);
    }
    assert!(recorded == std::fs::read(&file).unwrap());
    person.presses(&t(words::HISTORY_PAGE));
    for span in [words::SPAN_HOUR, words::SPAN_ALL] {
        person.presses(&t(span));
        pause(300);
    }
    person.presses(&t(words::HISTORY_CLEAR));
    let ask = words::HISTORY_CLEAR_CONFIRM.with(&["|"]).to_string();
    let ask = ask.split('|').next().unwrap().to_owned();
    person.waits_for(&ask, LONG);
    pause(800);
    let all = person.things();
    let name = all.iter().rev().find(|x| x.name.starts_with(&ask)).unwrap();
    person.presses_last(&name.name);
    until("nothing", LONG, || (!file.exists()).then_some(()));
    switches(words::HISTORY_OFF);
    person.presses(&t(words::PERFORMANCE));
    until("the items", LONG, || person.row(&t(words::PROCESSOR)));
    let after = line();
    assert!(before.gaps.iter().chain(&after.gaps).all(|g| g.1 < 3.));
    let points = |line: &Line| line.runs.iter().flatten().copied().collect::<Vec<_>>();
    let (before, after) = (points(&before), points(&after));
    println!("{} before, {} after", before.len(), after.len());
    // On another page there is one every five seconds.
    assert!(before.len() > 30 && after.len() > before.len() + 15);
    // Several in one pixel are drawn as one, so one may be found where the one beside it was; and each value stays for five
    // seconds.
    for (at, value) in &before[1..before.len() - 1] {
        let is_it = |p: &&(f64, f64)| (p.0 - at).abs() < 1.5 && (p.1 - value).abs() < 0.01;
        assert!(after.iter().any(|p| is_it(&p)), "{at}: {value}, {after:?}");
    }
    person.quits();
}

/// SM-EDGE-609.
#[test]
#[ignore = "takes eleven minutes"]
fn a_very_large_computer_can_be_looked_at() {
    let place = Place::new("large");
    let share = |n: usize| json!([[0, [n as f64 / 300.]], [30_000, [0.9]], [31_000, [0.1]]]);
    let group = |from: usize| -> Value { (from..from + 64).map(share).collect() };
    let mut made = usual();
    made["every"] = json!(35_000);
    made["processors"] = (0..4).map(|n| group(n * 64)).collect();
    let disk = |n: usize| {
        let name = units(&format!("Disk number {n:02}"));
        json!({"name": name, "now": [[0, [0.3, 5. * MB, MB]], [9000, "none"], [12_000, [0.1, MB, 0]]]})
    };
    made["disks"] = (0..32).map(disk).collect();
    let network = |n: usize| {
        let name = units(&format!("Interface number {n:02}"));
        json!({"name": name, "hardware": n.is_multiple_of(2), "now": [[0, [MB, 0]], [7000, [3. * MB, MB]]]})
    };
    made["networks"] = (0..64).map(network).collect();
    make(&place, made, now());
    let person = Open { range: 10, ..OPEN }.open(&place);
    person.presses(&words::VIRTUAL_COUNT.with(&["32"]));
    until("all", LONG, || {
        (person.rows().len() == 2 + 32 + 65 + 2).then_some(())
    });
    pause(600_000);

    let mut worst = Duration::ZERO;
    let mut most: f64 = 0.;
    let mut does = |what: &str, act: &dyn Fn(), is_done: &dyn Fn() -> bool| {
        let began = Instant::now();
        act();
        until(what, LONG, || is_done().then_some(()));
        let took = began.elapsed();
        let used = memory_of(&person);
        println!("{what}: {took:?}, {used:.0} MB");
        most = most.max(used);
        assert!(took < Duration::from_millis(500), "{what}: {took:?}");
        worst = worst.max(took);
    };
    let post = |key: u16| person.post(WM_KEYDOWN, key.into(), 1);
    // The curves that were painted, and when.
    let painted = |from: u64| -> (Vec<(u64, String)>, u64) {
        let (all, end) = place.said_from("drawn.txt", from);
        // The last may not be written to its end yet.
        let all = all.into_iter().filter(|line| line.contains('|'));
        let each = all.filter_map(|line| {
            let mut parts = line.split('/');
            Some((parts.next()?.parse().ok()?, parts.nth(1)?.to_owned()))
        });
        (each.collect(), end)
    };
    // Each that is in sight is painted once a second: one that was not in the last two seconds has come into it.
    let others = || {
        let from = now();
        let (all, end) = painted(0);
        let before = all.into_iter().filter(|(at, _)| at + 2_000_000 > from);
        let before: HashSet<String> = before.map(|(_, of)| of).collect();
        let painted = &painted;
        move || painted(end).0.iter().any(|(_, of)| !before.contains(of))
    };
    place.wish("draws");
    person.presses(&t(words::EACH_ONE));
    until("each", LONG, || {
        person.finds("群组 3 处理器 63").then_some(())
    });
    let seats = |t: &Thing| t.name.starts_with("群组 ") && t.kind == UIA_ListItemControlTypeId;
    assert_eq!(person.things().iter().filter(|t| seats(t)).count(), 256);
    person.goes_to(&t(words::EACH_ONE));
    for (what, key) in [("to the last", END), ("to the first", HOME)] {
        pause(2500);
        does(what, &|| post(key), &others());
    }
    // The wheel, over the curves.
    for _ in 0..6 {
        pause(2500);
        let wheel = (-360i32 << 16) as u32 as usize;
        let turn = || person.post(WM_MOUSEWHEEL, wheel, wheel_at(&person));
        does("scrolled", &turn, &others());
    }
    person.goes_to(&t(words::ITEMS));
    for _ in 0..12 {
        pause(2500);
        does("the next item", &|| post(DOWN), &others());
    }
    pause(2500);
    does("the first item", &|| post(HOME), &others());
    for page in [words::PROCESSES, words::SETTINGS, words::PERFORMANCE] {
        let name = t(page);
        person.goes_to(&name);
        pause(2500);
        let press = || {
            post(SPACE);
            person.post(WM_KEYUP, SPACE.into(), 0);
        };
        let is_there = others();
        let is_chosen = || {
            let mut all = person.things().into_iter();
            all.any(|t| t.kind == UIA_PaneControlTypeId && t.name == name)
        };
        match page == words::PERFORMANCE {
            true => does(&name, &press, &is_there),
            false => does(&name, &press, &is_chosen),
        }
    }
    let most = most.max(memory_of(&person));
    println!("the longest: {worst:?}; memory: {most:.0} MB");
    assert!(most <= 200., "{most}");
    person.quits();
}

/// Of both processes.
fn memory_of(person: &Person) -> f64 {
    private_working_set(person.pid) + private_working_set(person.resident)
}

/// A place over what is chosen, on the screen.
fn wheel_at(person: &Person) -> isize {
    let mut at = RECT::default();
    // SAFETY: a structure that outlives the call.
    unsafe { GetWindowRect(person.window, &mut at).unwrap() };
    let (x, y) = (
        at.left + (at.right - at.left) * 2 / 3,
        (at.top + at.bottom) / 2,
    );
    ((y << 16) | (x & 0xffff)) as isize
}
