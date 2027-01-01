//! The whole of it, looked at from outside while it is used (docs/system-monitor-m6.md). What records the questions to disks,
//! the rights and the connections runs beside these, and what changes the devices, too: they only use the window, and say
//! when they did what.
//!
//!   whole.exe --ignored --nocapture --test-threads=1 <test>
//!
//! `SM_OUT` is a folder for what it said, `SM_REST` how many seconds each page is left alone, and `SM_AFTER` how many it is at
//! the end.
#![cfg(windows)]

mod asks;
mod person;
mod sample;

use std::io::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use asks::{chooses, exe, open, t, ESCAPE};
use person::unseen::{is_in_the_background, quits};
use person::{pause, until, Person, Place, Thing, LONG};
use sample::Made;
use serde_json::json;
use system_monitor::words;
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::System::SystemInformation::GROUP_AFFINITY;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const ENTER: u16 = 0x0d;

fn seconds_of(name: &str, usual: u64) -> Duration {
    let set = std::env::var(name).ok().and_then(|s| s.parse().ok());
    Duration::from_secs(set.unwrap_or(usual))
}

/// Says when something was, in microseconds since 1970, and keeps it where it can be found while this still runs.
fn mark(what: &str) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let line = format!("{} {what}", now.as_micros());
    println!("{line}");
    if let Some(folder) = std::env::var_os("SM_OUT") {
        let marks = PathBuf::from(folder).join("marks.txt");
        let file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(marks);
        writeln!(file.unwrap(), "{line}").unwrap();
    }
}

/// How far a process may go, as Windows has it: 0x2000 is anybody's, 0x3000 an administrator's.
fn integrity(pid: u32) -> u32 {
    let mut token = HANDLE::default();
    let mut place = [0_u64; 16];
    let mut long = 0;
    // SAFETY: the places are aligned, of the length said, and outlive the calls; the handles are closed once.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).unwrap();
        OpenProcessToken(process, TOKEN_QUERY, &mut token).unwrap();
        let (at, bytes) = (place.as_mut_ptr(), size_of_val(&place) as u32);
        let of = TokenIntegrityLevel;
        GetTokenInformation(token, of, Some(at.cast()), bytes, &mut long).unwrap();
        let sid = (*at.cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        let level = *GetSidSubAuthority(sid, 0);
        CloseHandle(token).unwrap();
        CloseHandle(process).unwrap();
        level
    }
}

/// The page of performance of this computer as it is.
fn performance(place: &Place, range: u32, each: &str) -> Person {
    let items = json!({"performance_range": range, "performance_processors": each, "interval": 1});
    let all = json!({"format": 1, "saved": 1, "items": items});
    place.put("settings.json", all.to_string().as_bytes());
    let person = place.open(exe());
    person.stays_back();
    person.presses(&t(words::PERFORMANCE));
    until("the items", LONG, || person.row(&t(words::PROCESSOR)));
    person
}

fn name_of(row: &Thing) -> String {
    row.name.split('，').next().unwrap().to_owned()
}

/// The words beside the list: what is told of the item that is chosen, and of its curves.
fn beside(person: &Person) -> Vec<String> {
    let all = person.things();
    let last = all
        .iter()
        .rposition(|t| t.kind == UIA_ListItemControlTypeId);
    let all = all[last.map_or(0, |n| n + 1)..].iter();
    let is = |t: &&Thing| {
        [
            UIA_TextControlTypeId,
            UIA_ImageControlTypeId,
            UIA_HeaderControlTypeId,
        ]
        .contains(&t.kind)
    };
    all.filter(is).map(|t| t.name.clone()).collect()
}

fn chooses_item(person: &Person, name: &str) {
    person.presses_row(name);
    until(&format!("“{name}” chosen"), LONG, || {
        (person.row(name)?.chosen == Some(true)).then_some(())
    });
}

/// The page of processes of one that records its history and stays when its window is closed.
fn that_stays(place: &Place) -> Person {
    let items = json!({"processes_view": "list", "processes_sort": "created", "processes_order": "falling", "history": true});
    let all = json!({"format": 1, "saved": 1, "items": items});
    place.put("settings.json", all.to_string().as_bytes());
    place.wish("rights");
    let mut run = place.launch_with(exe(), Some(true));
    run.tell(|h| h.open(None));
    let person = Person::at(run);
    person.stays_back();
    person.presses(&t(words::PROCESSES));
    until("the list", LONG, || {
        (!person.rows().is_empty()).then_some(())
    });
    person
}

/// Nothing that can reach another computer is even loaded.
fn has_nothing_of_the_network(pid: u32) {
    for library in person::modules(pid) {
        let name = library.file_stem().unwrap().to_string_lossy();
        let name = name.to_lowercase();
        assert!(!person::NETWORK.contains(&&*name), "{name}");
    }
}

/// SM-REQ-329, 333, 122, 101 and 107: every page and every way to look at it, each left alone for a while, then minimized, and
/// back, and last without its window. It is not known here what comes of it: that is what is recorded outside.
#[test]
#[ignore = "for what is recorded outside meanwhile"]
fn every_page_is_walked() {
    let rest = seconds_of("SM_REST", 3);
    let place = Place::new("walk");
    place.wish("reads");
    let line = sample::of_windows("where.exe");
    let made = Made::of(&line);
    mark("starts");
    let person = that_stays(&place);
    let resident = person.resident;
    mark(&format!("pids {resident} {}", person.pid));
    let own = integrity(std::process::id());
    assert_eq!(integrity(person.pid), own);
    println!("integrity {own:#x}");
    let is_marked = person.finds(&t(words::ADMINISTRATOR_WHY));
    assert_eq!(is_marked, own >= 0x3000, "the mark of an administrator");

    mark("details");
    chooses(&person, made.id());
    person.key(ENTER);
    person.waits_for(&format!("（{}）", made.id()), LONG);
    std::thread::sleep(rest);
    person.key(ESCAPE);
    person.goes_to(&t(words::SEARCH));
    person.key(ESCAPE);
    for view in [words::VIEW_GROUPS, words::VIEW_TREE, words::VIEW_LIST] {
        mark(&format!("processes {}", view.text()));
        person.presses(&t(words::SETTINGS));
        person.presses(&t(view));
        person.presses(&t(words::PROCESSES));
        until("rows", LONG, || (!person.rows().is_empty()).then_some(()));
        std::thread::sleep(rest);
    }
    person.presses(&t(words::PERFORMANCE));
    until("the items", LONG, || person.row(&t(words::PROCESSOR)));
    pause(1500);
    for row in person.rows() {
        let name = name_of(&row);
        mark(&format!("performance {name}"));
        chooses_item(&person, &name);
        std::thread::sleep(rest);
    }
    for page in [words::STARTUP, words::SERVICES, words::LINKS] {
        mark(&format!("page {}", page.text()));
        person.presses(&t(page));
        if page != words::STARTUP {
            until("rows", LONG, || (person.rows().len() > 3).then_some(()));
        }
        std::thread::sleep(rest);
    }
    for page in [
        words::HISTORY_PAGE,
        words::trial::TRIAL,
        words::SETTINGS,
        words::PRIVACY,
        words::ABOUT,
    ] {
        mark(&format!("page {}", page.text()));
        person.presses(&t(page));
        std::thread::sleep(rest);
    }
    let shows = |how: SHOW_WINDOW_CMD, is_minimized: bool| {
        // SAFETY: calls by value.
        unsafe { ShowWindowAsync(person.window, how).ok().unwrap() };
        until("the window as asked for", LONG, || {
            // SAFETY: as above.
            (unsafe { IsIconic(person.window) }.as_bool() == is_minimized).then_some(())
        });
    };
    shows(SW_MINIMIZE, true);
    mark("minimized");
    std::thread::sleep(rest * 2);
    // SAFETY: as above.
    assert!(unsafe { IsIconic(person.window) }.as_bool());
    shows(SW_SHOWNOACTIVATE, false);
    mark("restored");
    person.presses(&t(words::PERFORMANCE));
    mark("left alone");
    std::thread::sleep(seconds_of("SM_AFTER", 0));
    has_nothing_of_the_network(person.pid);
    has_nothing_of_the_network(resident);
    assert!(made.runs(), "it was only looked at");
    // An administrator's ends with its window (SM-REQ-921).
    if own >= 0x3000 {
        mark("closes");
        assert!(person.closes() < Duration::from_secs(5));
    } else {
        let mut run = person.leaves();
        is_in_the_background(resident);
        mark("without its window");
        std::thread::sleep(seconds_of("SM_AFTER", 0));
        is_in_the_background(resident);
        has_nothing_of_the_network(resident);
        mark("closes");
        quits(&mut run, resident);
    }
    mark("ends");
    if let Some(folder) = std::env::var_os("SM_OUT") {
        for name in ["reads.txt", "asks.txt", "rights.txt"] {
            let text = place.said(name).join("\n");
            std::fs::write(PathBuf::from(&folder).join(name), text).unwrap();
        }
    }
}

/// SM-REQ-108: what both processes take of all processors together, and of the memory, at each page and minimized. A screen
/// reader is there all the time, which makes it no less.
#[test]
#[ignore = "for a release build, and nothing beside it"]
fn no_page_takes_more_than_it_may() {
    let long = seconds_of("SM_REST", 60);
    let place = Place::new("takes");
    let person = that_stays(&place);
    // Or each process that is opened would be written down.
    place.unwish("rights");
    let both = [person.pid, person.resident];
    let processors = std::thread::available_parallelism().unwrap().get() as f64;
    let mut worst = Vec::new();
    let mut takes = |what: &str, most: f64| {
        // What is done only as the page comes is not what it takes to be there.
        pause(8000);
        let of_both = || both.map(person::processor_time).iter().sum::<Duration>();
        let (before, began) = (of_both(), Instant::now());
        let mut memory: f64 = 0.;
        while began.elapsed() < long {
            pause(1000);
            memory = memory.max(both.map(person::private_working_set).iter().sum());
        }
        let used = (of_both() - before).as_secs_f64();
        let share = used / began.elapsed().as_secs_f64() / processors * 100.;
        println!("{what}: {share:.2}% of all processors, {memory:.0} MB");
        if share > most || memory > 200. {
            worst.push(what.to_owned());
        }
    };
    for (page, word) in [
        ("processes", words::PROCESSES),
        ("performance", words::PERFORMANCE),
        ("history", words::HISTORY_PAGE),
        ("startup", words::STARTUP),
        ("services", words::SERVICES),
        ("links", words::LINKS),
        ("settings", words::SETTINGS),
    ] {
        person.presses(&t(word));
        takes(page, 2.);
    }
    person.presses(&t(words::PERFORMANCE));
    // SAFETY: a call by value.
    unsafe { ShowWindowAsync(person.window, SW_MINIMIZE).ok().unwrap() };
    takes("minimized", 0.5);
    assert!(worst.is_empty(), "too much: {worst:?}");
    person.quits();
}

/// What was read out since the last time, whether or not anything in the list is another.
fn tells_heard(person: &Person) {
    let said = person.hears();
    if !said.is_empty() {
        mark("read out");
        println!("{said:?}");
    }
}

/// SM-REQ-605 to 613, SM-EDGE-309 to 311, 601, 602: what the page says of the devices, and each time that changes. `SM_STAY`
/// is the item that stays chosen, or else each is looked at; `SM_FOR` is how long.
#[test]
#[ignore = "tells, and proves nothing"]
fn devices_are_told_as_they_come_and_go() {
    let place = Place::new("devices");
    let person = performance(&place, 1, "all");
    let virtual_ones = words::VIRTUAL_COUNT.with(&[""]).replace('）', "");
    pause(3000);
    let button = person.things().into_iter();
    if let Some(button) = button
        .map(|t| t.name)
        .find(|n| n.starts_with(&virtual_ones))
    {
        person.presses(&button);
    }
    let stay = std::env::var("SM_STAY").ok();
    if let Some(name) = &stay {
        chooses_item(&person, name);
    }
    mark("looks");
    let began = Instant::now();
    let states = [
        words::UNAVAILABLE,
        words::READING,
        words::DEVICE_GONE,
        words::NO_HARDWARE,
        words::NO_NETWORK,
        words::NO_CARD,
        words::NO_BATTERY,
        words::NO_DISK,
    ];
    // Numbers are others each second.
    let of = |name: &str| {
        let states = states.iter().filter(|s| name.contains(&*s.text()));
        let states: Vec<_> = states.map(|s| t(*s)).collect();
        format!("{} {states:?}", name.split('，').next().unwrap())
    };
    let mut last = Vec::new();
    while began.elapsed() < seconds_of("SM_FOR", 20) {
        let rows: Vec<String> = person.rows().into_iter().map(|r| r.name).collect();
        let now: Vec<String> = rows.iter().map(|n| of(n)).collect();
        if now != last {
            mark("changed");
            println!("{rows:#?}");
            println!("beside: {:#?}", beside(&person));
            let is_settled = !now.iter().any(|n| n.contains(&*words::READING.text()));
            if stay.is_none() && is_settled {
                for name in rows.iter().map(|n| n.split('，').next().unwrap()) {
                    if person.row(name).is_some_and(|r| r.chosen.is_some()) {
                        chooses_item(&person, name);
                        pause(400);
                        println!("== {name}: {:#?}", beside(&person));
                    }
                }
            }
            last = now;
        }
        tells_heard(&person);
        pause(200);
    }
    println!("at the end: {:#?}", beside(&person));
    tells_heard(&person);
    person.quits();
}

/// SM-REQ-603, 604, SM-EDGE-308: with each processor of the last group at work, of as many groups as there are.
#[test]
#[ignore = "keeps a group of processors busy"]
fn each_processor_is_told_by_its_group() {
    // SAFETY: calls by value.
    let groups = unsafe { GetActiveProcessorGroupCount() };
    let of = |group: u16| unsafe { GetActiveProcessorCount(group) } as usize;
    let all: usize = (0..groups).map(of).sum();
    let busy = groups - 1;
    // One group has one that is busy, and of several all of the last.
    let many = if groups == 1 { 1 } else { of(busy) };
    let threads: Vec<_> = (0..many)
        .map(|n| {
            std::thread::spawn(move || {
                let to = GROUP_AFFINITY {
                    Mask: 1 << n,
                    Group: busy,
                    ..Default::default()
                };
                // SAFETY: a structure that outlives the call, for this thread itself.
                unsafe { SetThreadGroupAffinity(GetCurrentThread(), &to, None).unwrap() };
                let end = Instant::now() + Duration::from_secs(30);
                while Instant::now() < end {
                    std::hint::spin_loop();
                }
            })
        })
        .collect();
    let place = Place::new("groups");
    let person = performance(&place, 1, "each");
    let began = Instant::now();
    // Each is a row of a list of its own.
    let told = || {
        let names = person.things().into_iter().map(|t| t.name);
        names.filter(|n| n.contains("处理器 ")).collect::<Vec<_>>()
    };
    let read = |n: &String| !n.contains(&*words::READING.text());
    until("numbers", LONG, || {
        let shown = told();
        (!shown.is_empty() && shown.iter().all(read)).then_some(())
    });
    println!("read after {:?}", began.elapsed());
    pause(4000);
    let shown = told();
    println!("{groups} groups, {all} processors: {shown:#?}");
    for group in 0..groups {
        for n in 0..of(group) {
            let name = match groups {
                1 => words::PROCESSOR_NUMBER.with(&[&n.to_string()]),
                _ => words::PROCESSOR_IN_GROUP.with(&[&group.to_string(), &n.to_string()]),
            };
            let found = shown.iter().filter(|s| s.starts_with(&format!("{name}，")));
            let found: Vec<_> = found.collect();
            assert_eq!(found.len(), 1, "{name}: {found:?}");
            let share: f64 = found[0]
                .split('，')
                .find_map(|p| p.strip_suffix('%')?.trim().parse().ok())
                .unwrap_or(0.);
            println!("{name} {share}%");
            let is_busy = group == busy && n < many;
            // The others have the rest of the computer to do.
            assert!(share > 90. || !is_busy, "{name}: {}", found[0]);
        }
    }
    threads.into_iter().for_each(|t| t.join().unwrap());
    person.quits();
}

/// SM-REQ-613, 317: the bytes of the last ten minutes that a curve has, against what Windows counted, are for `look agree`; here
/// it is only said which row is the total and what is in it while `SM_FOR` passes.
#[test]
#[ignore = "tells, and proves nothing"]
fn rates_are_told_each_second() {
    let place = Place::new("rates");
    let person = performance(&place, 1, "all");
    let end = Instant::now() + seconds_of("SM_FOR", 20);
    while Instant::now() < end {
        let rows = person.rows().into_iter().skip(2);
        let rows: Vec<String> = rows.map(|r| r.name).collect();
        mark(&rows.join(" | "));
        pause(1000);
    }
    person.quits();
}

/// SM-REQ-119, 120, 408, 424, SM-EDGE-106: only for one that was started by an administrator.
#[test]
#[ignore = "only as an administrator"]
fn an_administrator_is_told_so_and_opens_no_folder() {
    assert!(integrity(std::process::id()) >= 0x3000);
    let place = Place::new("administrator");
    let made = Made::of(&sample::of_windows("where.exe"));
    let person = open(&place, "list");
    assert!(person.finds(&t(words::ADMINISTRATOR)));
    assert!(person.finds(&t(words::ADMINISTRATOR_WHY)));
    // None of the program's own rights is missing any more. What Windows still refuses is told as that.
    let refused = words::REFUSED.text();
    let refused = refused.split("{}").next().unwrap().to_owned();
    let said: Vec<_> = person.things().into_iter().map(|t| t.name).collect();
    println!(
        "{:#?}",
        said.iter()
            .filter(|n| n.contains(&refused))
            .collect::<Vec<_>>()
    );
    chooses(&person, made.id());
    person.key(ENTER);
    person.waits_for(&format!("（{}）", made.id()), LONG);
    pause(2500);
    println!(
        "{:#?}",
        person
            .things()
            .into_iter()
            .map(|t| t.name)
            .collect::<Vec<_>>()
    );
    person.presses(&t(words::OPEN_PLACE));
    let why = words::OPEN_PLACE_ADMINISTRATOR.text();
    let why = why.split("{}").next().unwrap().to_owned();
    person.waits_for(&why, LONG);
    person.presses(&t(words::SETTINGS));
    person.presses(&t(words::OPEN_FOLDER));
    let why = words::OPEN_FOLDER_ADMINISTRATOR.text();
    let why = why.split("{}").next().unwrap().to_owned();
    person.waits_for(&why, LONG);
    person.presses(&t(words::trial::TRIAL));
    pause(1500);
    println!(
        "{:#?}",
        person
            .things()
            .into_iter()
            .map(|t| t.name)
            .collect::<Vec<_>>()
    );
    person.quits();
}
