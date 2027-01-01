//! The acceptance of 07 with what Windows itself starts, over several times of signing in: what one run left is there for the
//! next. Only for a virtual machine that can be set back, and none of it begins anywhere else:
//!
//!   set SM_RESTORABLE=1
//!   set SM_PLACE=<a folder that stays>
//!   set SM_STEPS=off Tool|see|on Tool      what is to be done at the page, one thing after the other
//!   signing_in.exe --ignored --test-threads=1 --nocapture the_steps
//!
//! Whoever runs it looks at what it prints, and at what Windows has by then (docs/system-monitor-m7.md).
#![cfg(windows)]

mod person;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use person::{only_where_it_can_be_set_back, pause, Person, Place, LONG};
use system_monitor::disk::Folder;
use system_monitor::metrics::sys::device::Power;
use system_monitor::startup::change::{switch_off, switch_on, Outcome, Real, Seen};
use system_monitor::startup::item::{self, Awake};
use system_monitor::startup::records::Records;
use system_monitor::startup::switch::Switch;
use system_monitor::startup::sys::Roots;
use system_monitor::startup::{tasks, Key, Origin};
use system_monitor::words::{self, Word};

fn t(word: Word) -> String {
    word.text().to_string()
}

fn exe() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_system-monitor-plugin"))
}

fn place() -> Place {
    only_where_it_can_be_set_back();
    let place = Place::that_stays(PathBuf::from(std::env::var_os("SM_PLACE").unwrap()));
    place.takes_windows_own();
    place
}

/// Finds it first, as only the rows in sight are there.
fn chooses(person: &Person, name: &str) {
    let parts = name.split(|c: char| !c.is_ascii_alphanumeric());
    let longest = parts.max_by_key(|w| w.len()).unwrap();
    person.searches(&t(words::STARTUP_SEARCH), longest);
    person.presses_row(name);
    person.waits_for(&words::IS_CHOSEN.with(&[&format!("\u{2068}{name}")]), LONG);
}

fn switches(person: &Person, name: &str, word: Word, heard: &str) {
    chooses(person, name);
    // A button that has just got another word does not count yet.
    pause(600);
    let began = Instant::now();
    person.presses(&t(word));
    person.waits_to_hear(heard, LONG);
    println!("{heard} {name} after {:?}", began.elapsed());
}

fn step(place: &Place, person: &Person, step: &str) {
    let (what, of) = step.split_once(' ').unwrap_or((step, ""));
    match what {
        "off" => switches(person, of, words::SWITCH_OFF, "已停用"),
        "on" => switches(person, of, words::SWITCH_ON, "已启用"),
        "choose" => chooses(person, of),
        "clear" => {
            person.goes_to(&t(words::STARTUP_SEARCH));
            person.key(0x1b);
        }
        "press" => person.presses(of),
        "try" => person.tries_to_press(of),
        "wait" => pause(of.parse().unwrap()),
        "expect" => person.waits_for(of, LONG),
        "without" => person.waits_without(of, LONG),
        "hear" => person.waits_to_hear(of, LONG),
        "wish" => place.wish(of),
        "unwish" => place.unwish(of),
        "see" => {
            for row in person.rows() {
                println!("row: {}", row.name);
            }
        }
        "all" => {
            for thing in person.things().iter().filter(|t| !t.name.is_empty()) {
                println!("{} | {} | {}", thing.name, thing.about, thing.value);
            }
        }
        // Another program, while the page is open.
        "run" => {
            let done = Command::new("powershell.exe")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", of])
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&done.stdout);
            println!("run: {} {}", done.status, said.trim());
        }
        other => panic!("{other}"),
    }
}

#[test]
#[ignore = "only in a virtual machine"]
fn the_steps() {
    let place = place();
    let steps = std::env::var("SM_STEPS").unwrap();
    let person = place.open(exe());
    person.stays_back();
    person.presses(&t(words::STARTUP));
    person.waits_for(&t(words::STARTUP_SEARCH), LONG);
    pause(1000);
    for of in steps.split('|') {
        println!("> {of}");
        step(&place, &person, of);
    }
    person.closes();
    told(&place);
}

/// What there is on the disk now of each that this program has switched off.
fn told(place: &Place) {
    let roots = Roots::of_windows();
    match Records::read(&Folder::new(place.data(""))) {
        Records::Known(book) => {
            for entry in book.entries() {
                let saved = roots.saved(&entry.key).unwrap();
                let name = String::from_utf16_lossy(&entry.key.name);
                let counts = book.by_us(&entry.key, &saved).is_some();
                println!("record: {:?} {name} counts {counts}", entry.key.origin);
            }
        }
        other => println!("record: {other:?}"),
    }
}

fn cut() -> Key {
    Key::new(Origin::UserRun, &"Cut".encode_utf16().collect::<Vec<_>>())
}

/// SM-EDGE-701 where it is the power that goes: it is cut from outside while this switches one off and on by the very steps
/// the page takes, so that it is in the middle of them, or has just said that it is done. `Cut` is made before.
#[test]
#[ignore = "only in a virtual machine"]
fn it_is_switched_until_the_power_goes() {
    let place = place();
    let (roots, folder) = (Roots::of_windows(), Folder::new(place.data("")));
    std::fs::create_dir_all(folder.path()).unwrap();
    let awake: Awake = Arc::new(|_| Power::On);
    let mut world = Real {
        roots: &roots,
        folder: &folder,
        awake: &awake,
    };
    let log = PathBuf::from(std::env::var_os("SM_LOG").unwrap());
    let mut log = std::fs::File::create(log).unwrap();
    let end = Instant::now() + Duration::from_secs(120);
    let mut count = 0;
    while Instant::now() < end {
        let what = item::now(&roots, &awake, &cut()).unwrap().expect("Cut");
        let seen = Seen {
            key: cut(),
            what,
            saved: roots.saved(&cut()).unwrap(),
        };
        let goes_off = seen.saved.switch() == Switch::On;
        writeln!(log, "{count} {}", if goes_off { "off" } else { "on" }).unwrap();
        log.sync_all().unwrap();
        let outcome = match goes_off {
            true => switch_off(&mut world, &seen),
            false => switch_on(&mut world, &seen, None),
        };
        assert_eq!(outcome, Outcome::Done);
        // From here on it is as the person was told.
        writeln!(log, "{count} {}", if goes_off { "is off" } else { "is on" }).unwrap();
        log.sync_all().unwrap();
        pause(count * 7 % 40);
        count += 1;
    }
    panic!("the power is still there after {count}");
}

/// Then it is one of the two, and the page says the same. What was said to be done before the power went is.
#[test]
#[ignore = "only in a virtual machine"]
fn it_is_one_of_two_after_the_power_went() {
    let place = place();
    let roots = Roots::of_windows();
    let saved = roots.saved(&cut()).unwrap();
    let Records::Known(book) = Records::read(&Folder::new(place.data(""))) else {
        panic!("the records cannot be read");
    };
    let is_off = match saved.switch() {
        Switch::On => false,
        Switch::Off => true,
        other => panic!("{other:?}: {saved:?}"),
    };
    let (is_there, counts) = (
        book.find(&cut()).is_some(),
        book.by_us(&cut(), &saved).is_some(),
    );
    println!("off {is_off}, a record {is_there}, which counts {counts}");
    assert_eq!(is_off, counts);
    let log = std::fs::read(std::env::var_os("SM_LOG").unwrap()).unwrap();
    let log = String::from_utf8_lossy(&log);
    let last = log.trim_matches(['\0', '\n']).lines().last().unwrap();
    println!("last: {last}");
    if last.contains(" is ") {
        assert_eq!(is_off, last.ends_with(" off"));
    }
    let person = place.open(exe());
    person.stays_back();
    person.presses(&t(words::STARTUP));
    chooses(&person, "Cut");
    match is_off {
        true => person.waits_for(&words::BY_US.text(), LONG),
        false => person.waits_without(&words::BY_US.text(), LONG),
    }
    person.waits_for(
        &t([words::SWITCH_OFF, words::SWITCH_ON][usize::from(is_off)]),
        LONG,
    );
    person.closes();
}

/// All that packages have started, and how long it takes to find: the first time their lists are read, and then no more.
#[test]
#[ignore = "only in a virtual machine"]
fn what_packages_have_started() {
    only_where_it_can_be_set_back();
    let roots = Roots::of_windows();
    let awake: Awake = Arc::new(|_| Power::On);
    let mut reader = tasks::Reader::default();
    for _ in 0..22 {
        let began = Instant::now();
        let all = reader.read(&roots, &awake).unwrap();
        println!("{} in {:?}", all.len(), began.elapsed());
        for item in all.iter().take(20) {
            println!("  {}: {:?}", item.name.shown(), item.state);
        }
    }
}
