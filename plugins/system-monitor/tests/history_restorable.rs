//! What of (10) changes the computer or takes its power away. Only for a virtual machine that can be set back:
//!
//!   set SM_RESTORABLE=1
//!   history_restorable.exe --ignored --test-threads=1 --nocapture <test>
#![cfg(all(windows, feature = "trial"))]

mod made;
mod person;

use std::io::Write;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

use ft_plugin_run::Run;
use made::seen::*;
use made::{told, HOUR, USUAL};
use person::unseen::*;
use person::{only_where_it_can_be_set_back, pause, until, Person, Place, LONG};
use system_monitor::history::said::grouped;
use system_monitor::words;

/// What needs rights this has not: with them the program would not stay in the background (SM-REQ-921). `SM_HELPER` is a
/// folder where somebody who has them does what is written there.
fn powershell(what: &str) {
    let what = format!("$ErrorActionPreference = 'Stop'; {what}");
    if let Some(helper) = std::env::var_os("SM_HELPER") {
        let [next, does, done] =
            ["next.txt", "does.ps1", "done.txt"].map(|n| PathBuf::from(&helper).join(n));
        let _ = std::fs::remove_file(&done);
        std::fs::write(
            &next,
            format!("{what}\nSet-Content '{}' done", done.display()),
        )
        .unwrap();
        std::fs::rename(next, does).unwrap();
        until("it to be done", seconds(90), || done.exists().then_some(()));
        pause(100);
        return;
    }
    let done = Command::new("powershell")
        .args(["-NoProfile", "-Command", &what])
        .status();
    assert!(done.unwrap().success(), "{what}");
}

/// The page of it, once it is read: never locked, whatever happened before.
fn looks(person: &Person) {
    page(person);
    for never in [words::HISTORY_BROKEN, words::HISTORY_NEWER] {
        assert!(!person.finds(&t(never)), "{:#?}", person.things());
    }
}

/// Everything of the last hour, by the parts of its timeline.
fn parts(person: &Person) -> Vec<String> {
    person.presses(&t(words::SPAN_HOUR));
    pause(700);
    let till = words::TIMELINE_PART.with(&["", "", ""]).to_string();
    let till = till.trim().chars().next().unwrap();
    let gap = words::TIMELINE_GAP.with(&["", ""]).to_string();
    let gap = gap.chars().take(2).collect::<String>();
    let marks = [t(words::CLOCK_SET_HERE), t(words::RESTARTED_HERE)];
    let all = person.things().into_iter().map(|x| x.name);
    let is_part = |n: &String| {
        n.starts_with(&gap)
            || marks.iter().any(|m| n.starts_with(m))
            || n.starts_with("20") && n.contains(till)
    };
    all.filter(is_part).collect()
}

/// What is said of a gap begins with this when it is so many days long, and some hours or none.
fn gap_of(days: i64) -> String {
    let days = grouped(days as u64);
    let long = words::DAYS_HOURS.with(&[&days, "|"]).to_string();
    before_first(words::TIMELINE_GAP) + long.split('|').next().unwrap().trim_end()
}

/// So many more there are, and how many went for them.
fn grown(what: &str, before: &All, place: &Place, most: Option<usize>) -> All {
    let after = told(&history(place));
    let went = gone(before, &after);
    let came = after.len() + went - before.len();
    println!("{what}: {came} came, {went} went");
    match most {
        // As many hours as were chosen, but for one at most (SM-REQ-1026, SM-EDGE-1005).
        Some(most) => assert!(went <= came + 60 && after.len() >= most - 60),
        None => assert_eq!(went, 0),
    }
    after
}

/// The clock is another by that much, until this goes.
struct Clock(SystemTime, Instant);

impl Clock {
    fn by(more: i32, what: &str) -> Clock {
        let clock = Clock(SystemTime::now(), Instant::now());
        powershell(&format!(
            "Stop-Service w32time -ErrorAction SilentlyContinue; Set-Date (Get-Date).Add{what}({more}) | Out-Null"
        ));
        clock
    }
}

impl Drop for Clock {
    fn drop(&mut self) {
        let now = self.0 + self.1.elapsed();
        let now = now.duration_since(SystemTime::UNIX_EPOCH).unwrap();
        powershell(&format!(
            "Set-Date ([DateTimeOffset]::FromUnixTimeMilliseconds({}).LocalDateTime) | Out-Null",
            now.as_millis()
        ));
    }
}

/// The range of 720 hours, and as much as is in it, or 24 hours less.
const FULL: u64 = 720 * HOUR;
const LESS: u64 = 696 * HOUR;

fn most(count: u64) -> Option<usize> {
    (count == FULL).then_some(FULL as usize)
}

fn made_up(name: &str, count: u64) -> Place {
    // Not where temporary files are: with a clock that is ten years on, Windows clears those away that are older.
    let place = kept(name);
    settings(&place, true, Some(720));
    made::record(&place.data(""), count, USUAL, Some(720 * 60));
    place
}

/// The first automatic check but for its last part: ten years on and ten years back while the window is there, in the
/// background, and while it does not run. Each of them five minutes long, and begun again after that. Between them the clock
/// is right again, which is one more.
#[test]
#[ignore = "only in a virtual machine, takes twelve minutes"]
fn ten_years_take_nothing_away() {
    only_where_it_can_be_set_back();
    let all = [FULL, LESS].map(|count| {
        let of = |how: &str| made_up(&format!("{how}-{count}"), count);
        (count, ["shown", "hidden", "ended"].map(of))
    });
    let read = |place: &Place| told(&history(place));
    for years in [10, -10] {
        let before = all.each_ref().map(|(_, all)| all.each_ref().map(read));
        let shown = all.each_ref().map(|(_, [shown, ..])| {
            let person = opened(shown);
            looks(&person);
            person
        });
        let mut runs: Vec<Run> = all
            .iter()
            .map(|(_, [_, hidden_one, _])| hidden(hidden_one))
            .collect();
        // So that there is something before it that is of the same time that it runs.
        pause(70_000);
        let clock = Clock::by(years, "Years");
        println!("--- {years} years");
        let then = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let then = then.unwrap().as_millis() as i64;
        runs.extend(all.iter().map(|(_, [.., ended])| hidden(ended)));
        pause(300_000);
        for person in &shown {
            let parts = parts(person);
            println!("{parts:#?}");
            assert!(parts
                .iter()
                .any(|p| p.starts_with(&t(words::CLOCK_SET_HERE))));
        }
        shown.into_iter().for_each(|person| {
            person.closes();
        });
        for mut run in runs {
            let resident = run.pid();
            quits(&mut run, resident);
        }
        for ((count, places), before) in all.iter().zip(&before) {
            for (n, (place, before)) in places.iter().zip(before).enumerate() {
                let after = grown(&format!("{count} {n} {years}"), before, place, most(*count));
                assert!(
                    after.last_key_value().unwrap().0 - before.last_key_value().unwrap().0 >= 5
                );
                let person = opened(place);
                looks(&person);
                let parts = parts(&person);
                let is_set = parts
                    .iter()
                    .any(|p| p.starts_with(&t(words::CLOCK_SET_HERE)));
                match n {
                    0 | 1 => assert!(is_set, "{parts:#?}"),
                    // It is a gap as long as the clocks say, or nobody knows how long (SM-EDGE-1001).
                    _ => {
                        let days = (then - before.last_key_value().unwrap().1.at) / 86_400_000;
                        println!("{days} days");
                        let long: Vec<String> = match years {
                            // From the end of the one before to the beginning of the next.
                            10 => (days - 1..=days + 1).map(gap_of).collect(),
                            _ => vec![before_first(words::TIMELINE_GAP) + &t(words::LENGTH_UNSURE)],
                        };
                        let is = |p: &String| long.iter().any(|l| p.starts_with(l));
                        assert!(parts.iter().any(is), "{long:?}: {parts:#?}");
                    }
                }
                person.closes();
                grown("begun again", &after, place, most(*count));
            }
        }
        drop(clock);
    }
}

/// The clock while the computer is off: this leaves what is there for the test after the next start, by when another has set
/// the clock. `SM_PLACE` is the folder of it.
fn kept(name: &str) -> Place {
    let folder = std::env::var_os("SM_PLACE").expect("SM_PLACE");
    Place::that_stays(PathBuf::from(folder).join(name))
}

/// All that has to be there after the next start, on the disk and not only on its way there.
fn on_the_disk() {
    let mut letters = vec!['C'];
    for own in ["SM_PLACE", "SM_DATA"]
        .map(std::env::var)
        .into_iter()
        .flatten()
    {
        let letter = own.chars().next().unwrap().to_ascii_uppercase();
        assert!(own[1..].starts_with(':'), "{own}");
        letters.push(letter);
    }
    letters.sort();
    letters.dedup();
    for letter in letters {
        powershell(&format!("Write-VolumeCache {letter}"));
    }
}

/// Only a folder that a test made has this in it, and only such a one is taken away again.
const MADE: &str = "made-by-the-test-of-the-power.txt";

fn anew(folder: &Path) {
    if folder.exists() {
        assert!(
            folder.join(MADE).exists(),
            "{} is not ours",
            folder.display()
        );
        std::fs::remove_dir_all(folder).unwrap();
    }
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(folder.join(MADE), "").unwrap();
}

#[test]
#[ignore = "only in a virtual machine"]
fn it_is_there_before_the_computer_is_off() {
    only_where_it_can_be_set_back();
    for count in [FULL, LESS] {
        let place = kept(&count.to_string());
        settings(&place, true, Some(720));
        made::record(&place.data(""), count, USUAL, Some(720 * 60));
    }
    on_the_disk();
}

#[test]
#[ignore = "only in a virtual machine, takes six minutes"]
fn it_is_there_after_the_computer_was_off() {
    only_where_it_can_be_set_back();
    println!("it is {:?}", SystemTime::now());
    let places = [FULL, LESS].map(|count| (count, kept(&count.to_string())));
    let before = places.each_ref().map(|(_, p)| told(&history(p)));
    let runs = places.each_ref().map(|(_, p)| hidden(p));
    pause(305_000);
    for mut run in runs {
        let resident = run.pid();
        quits(&mut run, resident);
    }
    for ((count, place), before) in places.iter().zip(&before) {
        let after = grown(&count.to_string(), before, place, most(*count));
        assert!(after.last_key_value().unwrap().0 - before.last_key_value().unwrap().0 >= 5);
        let person = opened(place);
        looks(&person);
        println!("{:#?}", parts(&person));
        person.closes();
        grown("begun again", &after, place, most(*count));
    }
    on_the_disk();
}

/// SM-EDGE-1002: less than two minutes are nothing, and from there on it is said. The minutes are as long as they are.
#[test]
#[ignore = "only in a virtual machine, takes nine minutes"]
fn a_minute_is_not_said_and_two_are() {
    only_where_it_can_be_set_back();
    let place = made_up("small", 2 * HOUR);
    let before = told(&history(&place));
    let person = opened(&place);
    looks(&person);
    let began = Instant::now();
    pause(65_000);
    let mark = t(words::CLOCK_SET_HERE);
    let marks = |person: &Person| {
        let all = parts(person);
        println!("{:?} {all:#?}", began.elapsed());
        all.iter().filter(|p| p.starts_with(&mark)).count()
    };
    assert_eq!(marks(&person), 0);
    let mut clocks = Vec::new();
    for (more, what, count) in [
        (1, "Minutes", 0),
        (2, "Minutes", 1),
        (1, "Days", 2),
        (-1, "Days", 3),
    ] {
        clocks.push(Clock::by(more, what));
        pause(125_000);
        assert_eq!(marks(&person), count, "{more} {what}");
    }
    let ran = began.elapsed();
    person.closes();
    let after = grown("all", &before, &place, None);
    let came = after.len() - before.len();
    // What was not a whole minute is one too.
    let whole = ran.as_secs() / 60;
    assert!(
        (whole..=whole + 1).contains(&(came as u64)),
        "{came} in {ran:?}"
    );
    // The first is the one that knows what it was.
    clocks.truncate(1);
}

/// SM-EDGE-1003: what is kept is the same in every zone, and the hour that is there twice can be told apart. `SM_ZONE` is
/// the one that is set at the end.
#[test]
#[ignore = "only in a virtual machine"]
fn the_zone_changes_what_is_said_and_not_what_is_kept() {
    only_where_it_can_be_set_back();
    let zone = std::env::var("SM_ZONE").unwrap();
    struct Back(String);
    impl Drop for Back {
        fn drop(&mut self) {
            powershell(&format!("tzutil /s '{}'", self.0));
        }
    }
    let _back = Back(zone);
    // Whatever it was before, it is another one later on.
    powershell("tzutil /s 'UTC'");
    let place = Place::new("zones");
    settings(&place, false, Some(720));
    // From an hour and a half before Los Angeles has 01:00 again (2026-11-01 09:00 in UTC), and none of it is a gap.
    let off = 1_793_518_200_000 - made::BEGAN;
    made::record_at(&place.data(""), 3 * HOUR, USUAL, Some(720 * 60), |_| off);
    let before = told(&history(&place));
    let person = opened(&place);
    looks(&person);
    let first = parts(&person);
    powershell("tzutil /s 'Pacific Standard Time'");
    pause(2000);
    person.presses(&t(words::SPAN_DAY));
    let there = parts(&person);
    println!("{first:#?}\n{there:#?}");
    assert_ne!(first, there);
    person.presses(&t(words::SPAN_ALL));
    pause(700);
    let all: Vec<String> = person.things().into_iter().map(|x| x.name).collect();
    println!("{all:#?}");
    assert!(!all.iter().any(|x| x.starts_with(&t(words::CLOCK_SET_HERE))));
    // Its last hour begins at 01:00 the second time or later, and what is before that is of the first.
    person.goes_to(
        &all.iter()
            .find(|x| x.starts_with(&t(words::HISTORY_PAST)))
            .unwrap()
            .clone(),
    );
    let at = |person: &Person| {
        let said = t(words::HISTORY_PAST);
        let all = person.things().into_iter().map(|x| x.name);
        all.filter(|x| x.contains("(UTC") && x.contains(&said))
            .collect::<Vec<_>>()
    };
    let mut seen = Vec::new();
    person.key(0x24);
    for _ in 0..170 {
        person.key(0x27);
        pause(40);
        for one in at(&person) {
            if !seen.contains(&one) {
                seen.push(one);
            }
        }
    }
    let with = |sign: &str| seen.iter().filter(|x| x.contains(sign)).count();
    println!(
        "{} with -7, {} with -8, such as {:?}",
        with("(UTC-7:00)"),
        with("(UTC-8:00)"),
        seen.first()
    );
    assert!(with("(UTC-7:00)") >= 50 && with("(UTC-8:00)") >= 50);
    person.closes();
    assert_eq!(told(&history(&place)), before);
}

/// Listens where the host asks each second whether it is to cut the power, and says when it was asked: then it does it.
fn power_goes(port: u16) {
    let listener = TcpListener::bind(("0.0.0.0", port)).unwrap();
    let _ = listener.accept().unwrap();
    // It waits for nothing more of this, but may look whether it is still there.
    std::mem::forget(listener);
}

/// What this was at, for the test after it. Each line is on the disk before the next thing is done.
struct Log(std::fs::File);

impl Log {
    fn of(place: &Place) -> Log {
        Log(std::fs::File::create(place.data("log.txt")).unwrap())
    }

    fn says(&mut self, what: &str) {
        writeln!(self.0, "{what}").unwrap();
        self.0.sync_all().unwrap();
    }
}

const HOURS: [(&str, u64, u32); 4] = [
    ("records", 3 * HOUR + 20, 168),
    ("trims", 168 * HOUR, 168),
    ("narrows", 2000 * HOUR, 2160),
    ("clears", 2000 * HOUR, 2160),
];

/// The second automatic check with the power: `SM_WHAT` is what it is at. The host cuts it from outside.
#[test]
#[ignore = "only in a virtual machine"]
fn the_power_goes() {
    only_where_it_can_be_set_back();
    let what = std::env::var("SM_WHAT").unwrap();
    let after: u64 = std::env::var("SM_AFTER").unwrap().parse().unwrap();
    let (_, count, hours) = *HOURS.iter().find(|(w, ..)| *w == what).unwrap();
    let folder = PathBuf::from(std::env::var_os("SM_PLACE").unwrap());
    anew(&folder.join(&what));
    if let Some(data) = std::env::var_os("SM_DATA") {
        anew(&PathBuf::from(data).join(&what));
    }
    let place = kept(&what);
    settings(&place, true, Some(hours));
    made::record(&place.data(""), count, USUAL, Some(hours * 60));
    let mut log = Log::of(&place);
    on_the_disk();
    if matches!(what.as_str(), "records" | "trims") {
        let _run = hidden(&place);
        let began = Instant::now();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(after));
            power_goes(9999);
        });
        while began.elapsed() < seconds(240) {
            log.says(&format!("ran {}", began.elapsed().as_secs()));
            pause(200);
        }
        panic!("the power is still there");
    }
    let person = opened(&place);
    let ask = match what.as_str() {
        "clears" => {
            looks(&person);
            person.presses(&t(words::HISTORY_CLEAR));
            words::HISTORY_CLEAR_CONFIRM
        }
        _ => {
            person.presses(&t(words::SETTINGS));
            person.waits_for(&t(words::RECORDS), LONG);
            person.presses(&t(words::KEEP_7));
            words::HISTORY_DELETE_CONFIRM
        }
    };
    let ask = before_first(ask);
    person.waits_for(&ask, LONG);
    pause(1000);
    let name = person
        .things()
        .into_iter()
        .rev()
        .find(|x| x.name.starts_with(&ask));
    let name = name.unwrap().name;
    log.says("asked");
    power_goes(9999);
    std::thread::sleep(Duration::from_millis(after));
    person.presses_last(&name);
    log.says("agreed");
    let began = Instant::now();
    while began.elapsed() < seconds(60) {
        log.says(&format!(
            "{} files after {:?}",
            made::files(&history(&place)).len(),
            began.elapsed()
        ));
    }
    panic!("the power is still there");
}

#[test]
#[ignore = "only in a virtual machine"]
fn it_is_whole_after_the_power_went() {
    only_where_it_can_be_set_back();
    let what = std::env::var("SM_WHAT").unwrap();
    let (_, count, hours) = *HOURS.iter().find(|(w, ..)| *w == what).unwrap();
    let place = kept(&what);
    let log = std::fs::read(place.data("log.txt")).unwrap();
    let log = String::from_utf8_lossy(&log).replace('\0', "");
    let last = log.lines().last().unwrap_or_default().to_owned();
    let left = told(&history(&place));
    let made: All = {
        let other = Place::new("again");
        made::record(&other.data(""), count, USUAL, Some(hours * 60));
        told(&history(&other))
    };
    let went = gone(&made, &left) as u64;
    let new = left.keys().filter(|p| **p >= count).count() as u64;
    println!("RESULT {what}: {new} came, {went} of {count} went, at the end {last:?}");
    match what.as_str() {
        "records" | "trims" => {
            let ran: u64 = last.strip_prefix("ran ").unwrap().parse().unwrap();
            assert!(new + 2 >= ran / 60, "more than two minutes are lost");
            assert!(went <= (count + new).saturating_sub(u64::from(hours) * 60));
        }
        "narrows" => {
            assert!(went <= count - 168 * HOUR + new);
            // Each of those that were to stay did, and is what it was.
            for (at, own) in made.iter().rev().take((168 * HOUR - new) as usize) {
                assert_eq!(left.get(at), Some(own), "the one at {at}");
            }
        }
        _ => {}
    }
    // It is there to be looked at, and goes on.
    let person = opened(&place);
    if left.is_empty() {
        person.presses(&t(words::HISTORY_PAGE));
        person.waits_for(&t(words::HISTORY_NONE), LONG);
    } else {
        looks(&person);
        println!("{:?}", parts(&person).last());
    }
    assert!(!person.finds(&t(words::HISTORY_BROKEN)));
    person.closes();
    let after = told(&history(&place));
    assert!(gone(&left, &after) <= 1);
}

/// A folder that is made for one test and goes with it. One that is there already is somebody else's.
struct Own(PathBuf);

impl Own {
    fn new(path: PathBuf) -> Own {
        std::fs::create_dir(&path).unwrap();
        Own(path)
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// SM-REQ-1042: the disk is full, with the window there and in the background. It is the disk of the data that is filled:
/// that of `SM_DATA`, or of `SM_PLACE`.
#[test]
#[ignore = "only in a virtual machine, takes nine minutes"]
fn a_full_disk_stops_it_and_takes_nothing() {
    only_where_it_can_be_set_back();
    let places = ["shown", "unseen"].map(|n| {
        let place = kept(&format!("full-{n}"));
        settings(&place, true, Some(720));
        made::record(&place.data(""), 100 * HOUR, USUAL, Some(720 * 60));
        place
    });
    let before = places.each_ref().map(|p| told(&history(p)));
    let person = opened(&places[0]);
    looks(&person);
    let run = hidden(&places[1]);
    person.waits_for(&t(words::RECORDS), LONG);
    // So that what is missing begins with the full disk, and not with when this did not run.
    for (place, before) in places.iter().zip(&before) {
        until("the first", seconds(125), || {
            (told(&history(place)).len() > before.len()).then_some(())
        });
    }
    let before = places.each_ref().map(|p| told(&history(p)));
    let data = places.each_ref().map(|p| p.data(""));
    let disk = |of: &Path| of.components().next().unwrap().as_os_str().to_owned();
    assert_eq!(disk(&data[0]), disk(&data[1]));
    let of = ["SM_DATA", "SM_PLACE"]
        .into_iter()
        .find_map(std::env::var_os);
    let full = PathBuf::from(of.unwrap()).join("full");
    assert_eq!(disk(&full), disk(&data[0]));
    // What was made stays, and only what comes after it is made: nothing is written twice.
    let mut next = [0_u32; 7];
    let mut fills = || {
        // The large ones have no bytes on the disk of the host: they are only said to be there.
        for (n, size) in [30_u32, 26, 22, 18, 15, 13, 12].into_iter().enumerate() {
            loop {
                let one = full.join(format!("{n}-{}", next[n]));
                // At the very end there is not even room for its name.
                let Ok(file) = std::fs::File::create_new(&one) else {
                    break;
                };
                if file.set_len(1 << size).is_err() {
                    drop(file);
                    let _ = std::fs::remove_file(one);
                    break;
                }
                next[n] += 1;
            }
        }
    };
    let free = Own::new(full.clone());
    fills();
    let began = Instant::now();
    let why = before_first(words::STOP_FAILED);
    let mut told_at = None;
    while began.elapsed() < seconds(300) {
        // Whatever Windows frees meanwhile is taken as well.
        fills();
        if told_at.is_none() && person.finds(&why) {
            told_at = Some(began.elapsed());
            println!(
                "said after {told_at:?}: {:?}",
                person
                    .things()
                    .iter()
                    .find(|x| x.name.contains(&why))
                    .map(|x| &x.name)
            );
            assert!(!person.things().iter().any(|x| x.name == t(words::RECORDS)));
        }
        if told_at.is_none() {
            pause(300);
        } else {
            pause(3000);
        }
    }
    assert!(told_at.is_some_and(|t| t < seconds(66)));
    for (place, before) in places.iter().zip(&before) {
        assert_eq!(gone(before, &told(&history(place))), 0);
    }
    let resident = run.pid();
    is_in_the_background(resident);
    // Nothing was said without a window, and it is once there is one.
    let mut run = run;
    run.tell(|h| h.open(None));
    let mut other = Person::at(run);
    other.stays_back();
    let notice = before_first(words::HISTORY_STOPPED_NOTICE);
    other.waits_for(&notice, LONG);
    drop(free);
    person.waits_without(&why, seconds(125));
    other.waits_without(&notice, seconds(125));
    pause(65_000);
    for (person, (place, before)) in [&person, &other]
        .into_iter()
        .zip(places.iter().zip(&before))
    {
        looks(person);
        println!("{:#?}", parts(person));
        person.waits_for(&t(words::WHY_NOT_SAVED), LONG);
        assert!(grown("full", before, place, None).len() > before.len());
    }
    person.closes();
    quits(other.run(), resident);
}

/// SM-EDGE-1004: `SM_SLEEP` is what has the computer sleep. Somebody wakes it.
#[test]
#[ignore = "only in a virtual machine"]
fn a_sleep_is_a_gap() {
    only_where_it_can_be_set_back();
    let place = made_up("slept", 2 * HOUR);
    let before = told(&history(&place));
    let person = opened(&place);
    looks(&person);
    pause(130_000);
    let mut last = SystemTime::now();
    powershell(&std::env::var("SM_SLEEP").unwrap());
    let slept = until("the sleep", seconds(3000), || {
        pause(100);
        let gone = last.elapsed().unwrap_or_default();
        last = SystemTime::now();
        (gone > seconds(30)).then_some(gone)
    });
    let woke = Instant::now();
    let had = told(&history(&place)).len();
    until("the next", seconds(121), || {
        (told(&history(&place)).len() > had).then_some(())
    });
    println!("slept {slept:?}, the next after {:?}", woke.elapsed());
    pause(61_000);
    let parts = parts(&person);
    println!("{parts:#?}");
    assert!(parts.iter().any(|p| p.contains(&t(words::WHY_SLEPT))));
    person.closes();
    let after = grown("slept", &before, &place, None);
    for (at, own) in after.range(2 * HOUR..) {
        println!("{at}: {} s, {} before", own.seconds, own.before);
        assert!(own.seconds <= 60);
    }
}

/// SM-EDGE-1006: `SM_DATA` is on another disk than Windows, and `SM_PLACE` is not. Nothing is written there for this alone, and what waits goes
/// there once another program uses it. What waits at the end is not kept.
#[test]
#[ignore = "only in a virtual machine, takes six minutes"]
fn another_disk_is_written_to_with_others_only() {
    only_where_it_can_be_set_back();
    let place = kept("elsewhere");
    settings(&place, true, Some(720));
    made::record(&place.data(""), 2 * HOUR, USUAL, Some(720 * 60));
    let letter = place.data("").to_str().unwrap()[..1].to_owned();
    powershell(&format!("Write-VolumeCache {letter}"));
    let person = opened(&place);
    looks(&person);
    // How many the page says are waiting. Nothing is read of the disk meanwhile: Windows would write down there when that was,
    // and whoever does it is another program too.
    let waits = before_first(words::RECORDS_WAIT);
    let waiting = || {
        let all = person.things().into_iter().map(|x| x.name);
        let said = all.filter_map(|n| n.strip_prefix(&waits).map(str::to_owned));
        said.filter_map(|n| n.split(' ').next()?.parse::<usize>().ok())
            .max()
            .unwrap_or_default()
    };
    let moved = || {
        let of = format!(
            "(Get-CimInstance Win32_PerfRawData_PerfDisk_PhysicalDisk | ? Name -like '* {letter}:*').DiskBytesPersec"
        );
        let mut told = Command::new("powershell");
        let told = told.args(["-NoProfile", "-Command", &of]).output().unwrap();
        let told = String::from_utf8_lossy(&told.stdout);
        told.trim().parse::<u64>().unwrap()
    };
    // Windows itself may use it now and then, and what waited is written then.
    let (mut bytes, mut count) = (moved(), 0);
    let began = Instant::now();
    while count < 3 {
        assert!(began.elapsed() < seconds(1200), "it is never left alone");
        pause(2000);
        let (now, more) = (waiting(), moved());
        if now != count || more != bytes {
            println!("{:?}: {now} wait, {} bytes", began.elapsed(), more - bytes);
        }
        (count, bytes) = (now, more);
    }
    let before = told(&history(&place));
    // Another program writes there.
    let other = Own::new(place.data("").parent().unwrap().join("other"));
    let mut file = std::fs::File::create_new(other.0.join("written")).unwrap();
    let used = Instant::now();
    let came = until("what waited", seconds(60), || {
        file.write_all(&[7; 100_000]).unwrap();
        file.sync_all().unwrap();
        pause(1000);
        let came = told(&history(&place)).len() - before.len();
        (came > 0).then_some(came)
    });
    println!("{came} came after {:?}", used.elapsed());
    assert!(came >= 3);
    until("it to be said", LONG, || (waiting() == 0).then_some(()));
    let after = grown("used", &before, &place, None);
    assert!(after.range(2 * HOUR + 1..).all(|(_, m)| m.before == 0));
    // From then on it is left alone again, and what waits at the end is not kept. Nothing is read of it before the end, which
    // would be a use of it as well.
    until("it to wait again", seconds(900), || {
        pause(2000);
        (waiting() > 0).then_some(())
    });
    let (left, bytes) = (SystemTime::now(), moved());
    println!("{:?}: {} wait", began.elapsed(), waiting());
    person.closes();
    println!("the end: {} bytes", moved() - bytes);
    let written = std::fs::read_dir(history(&place)).unwrap();
    let written = written.map(|f| f.unwrap().metadata().unwrap().modified().unwrap());
    assert!(written.max().unwrap() < left, "it was used for the end");
}

/// SM-REQ-1037: `SM_PLACE` is where every account may read, and the folder of the data is made by the program itself. Another
/// account tries to read it afterwards.
#[test]
#[ignore = "only in a virtual machine"]
fn it_is_recorded_where_others_may_read() {
    only_where_it_can_be_set_back();
    let place = kept("second");
    assert!(!place.data("").exists());
    let person = opened(&place);
    person.presses(&t(words::SETTINGS));
    person.presses_last(&t(words::HISTORY_ON));
    until("the first", seconds(125), || {
        (!told(&history(&place)).is_empty()).then_some(())
    });
    person.closes();
}

/// SM-REQ-1012 and SM-EDGE-1010: two sticks of the same name with the same letter are two of them, and one that is there
/// again is the same as before. The host puts the first in at 9995, the second at 9994, and takes out what is there at 9993.
#[test]
#[ignore = "only in a virtual machine, takes nine minutes"]
fn two_sticks_of_the_same_name_are_two() {
    only_where_it_can_be_set_back();
    let place = kept("sticks");
    settings(&place, true, Some(720));
    let gone = t(words::IS_NOT_THERE);
    /// Only a stick of this test has it.
    const OURS: &str = r"T:\sm-history-test";
    // The disks in the list of the history.
    let disks = |person: &Person| -> Vec<String> {
        let names = person.things().into_iter().map(|x| x.name);
        let mut all: Vec<_> = names.filter(|n| n.contains("QEMU")).collect();
        all.sort();
        all.dedup();
        println!("{all:#?}");
        all
    };
    let there = |letter: bool| {
        until("the stick", LONG * 3, || {
            pause(500);
            (PathBuf::from("T:\\").exists() == letter).then_some(())
        });
    };
    let used = |place: &Place, more: usize| {
        let had = told(&history(place)).len();
        until("so many more", seconds(200), || {
            for n in 0..20 {
                // Never made here: it is only where the number of the disk was looked at.
                let _ = std::fs::write(format!("{OURS}\\{n}"), vec![n; 400_000]);
            }
            pause(700);
            (told(&history(place)).len() >= had + more).then_some(())
        });
    };
    // The host asks again after a while, so this listens no longer than it has to.
    let asks = |port| {
        let listener = TcpListener::bind(("0.0.0.0", port)).unwrap();
        let _ = listener.accept().unwrap();
        pause(2500);
    };
    let takes_out = || {
        powershell("Write-VolumeCache T");
        asks(9993);
        there(false);
    };
    let puts_in = |port| {
        asks(port);
        let number = if port == 9995 {
            "SMTEST0001"
        } else {
            "SMTEST0002"
        };
        // The first time there is nothing on it yet.
        let what = "$d = $null; for ($i = 0; $i -lt 100 -and -not $d; $i++) { Start-Sleep -Milliseconds 300; \
             $d = Get-Disk | ? { $_.BusType -eq 'USB' -and $_.SerialNumber -like 'SMTEST*' } }; Start-Sleep 3; \
             $d = @(Get-Disk | ? { $_.BusType -eq 'USB' -and $_.SerialNumber -like 'SMTEST*' }); \
             if ($d.Count -ne 1 -or ([string]$d[0].SerialNumber).Trim() -ne 'NUMBER') { throw \"not the one stick: $($d.SerialNumber)\" }; $d = $d[0]; \
             $p = $d | Get-Partition -ErrorAction SilentlyContinue; \
             $v = $p | Get-Volume -ErrorAction SilentlyContinue; \
             if ($v.FileSystemType -ne 'NTFS') { \
             Set-Content C:\\smtest\\stick.txt \"select disk $($d.Number)`nclean`ncreate partition primary`nformat fs=ntfs quick label=SAME`nassign letter=T\"; \
             diskpart /s C:\\smtest\\stick.txt; if ($LASTEXITCODE) { throw 'diskpart' } } \
             elseif ($p.DriveLetter -ne 'T') { $p | Set-Partition -NewDriveLetter T }";
        // Before anything of it is changed it is certain which one it is.
        let what = what.replace("NUMBER", number);
        // Nothing is written to another disk that has the letter.
        powershell(&format!(
            "{what}; $of = (Get-Partition -DriveLetter T | Get-Disk).SerialNumber; if (([string]$of).Trim() -ne '{number}') {{ throw $of }}; \
             New-Item -ItemType Directory -Force {OURS}"
        ));
        there(true);
        assert!(Path::new(OURS).exists(), "it is not the stick of the test");
    };
    puts_in(9995);
    let person = opened(&place);
    used(&place, 2);
    page(&person);
    let first = disks(&person);
    person.closes();
    let person = opened(&place);
    used(&place, 2);
    page(&person);
    assert_eq!(disks(&person).len(), first.len(), "it is the same one");
    takes_out();
    puts_in(9994);
    used(&place, 2);
    let second = disks(&person);
    assert_eq!(second.len(), first.len() + 1);
    let is_gone = |all: &[String]| -> Vec<String> {
        let gone = all.iter().filter(|n| n.contains(&gone)).cloned();
        gone.collect()
    };
    let the_first = is_gone(&second);
    assert_eq!(the_first.len(), 1);
    takes_out();
    // The first again: that one goes on, and the second is not there.
    puts_in(9995);
    used(&place, 2);
    let third = disks(&person);
    assert_eq!(third.len(), first.len() + 1);
    let the_second = is_gone(&third);
    assert_eq!(the_second.len(), 1);
    // The one that is not there is the other one now: both have a name, and the first has its own again.
    assert_ne!(the_first, the_second);
    let there = |all: &[String]| -> Vec<String> {
        let there = all.iter().filter(|n| !n.contains(&gone)).cloned();
        there.collect()
    };
    assert_eq!(there(&third), there(&first));
    takes_out();
    person.closes();
    // Nothing of what the sticks are known by.
    for file in made::files(&history(&place)) {
        let all = std::fs::read(file).unwrap();
        for number in ["SMTEST0001", "SMTEST0002"] {
            let wide: Vec<u8> = number.encode_utf16().flat_map(u16::to_le_bytes).collect();
            assert!(!all.windows(number.len()).any(|w| w == number.as_bytes()));
            assert!(!all.windows(wide.len()).any(|w| w == wide));
        }
    }
}

/// SM-REQ-1005: the same history with either rights. This is run with one, with the other, and with the first again;
/// `SM_WHAT=clears` clears all of it at the end.
#[test]
#[ignore = "only in a virtual machine, takes two minutes"]
fn it_goes_on_with_other_rights() {
    only_where_it_can_be_set_back();
    let place = kept("rights");
    if !place.data("settings.json").exists() {
        settings(&place, true, Some(720));
    }
    let before = told(&history(&place));
    let person = opened(&place);
    until("the next", seconds(125), || {
        (told(&history(&place)).len() > before.len()).then_some(())
    });
    looks(&person);
    println!("{:#?}", parts(&person));
    if std::env::var("SM_WHAT").is_ok_and(|w| w == "clears") {
        person.presses(&t(words::HISTORY_CLEAR));
        agrees(&person, &before_first(words::HISTORY_CLEAR_CONFIRM));
        until("nothing", seconds(5), || {
            made::files(&history(&place)).is_empty().then_some(())
        });
        println!("all is cleared");
    } else {
        grown("rights", &before, &place, None);
    }
    person.closes();
}
