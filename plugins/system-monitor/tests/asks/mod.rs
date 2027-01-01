//! A person at the page of processes who has one ended.
#![allow(dead_code)]

use std::path::Path;

use serde_json::json;
use system_monitor::words::{self, Word};

use crate::person::{pause, until, Person, Place, LONG};

pub const ESCAPE: u16 = 0x1b;
pub const MENU: u16 = 0x5d;

/// The right to end a process, and all that this program ever asks for.
pub const TO_END: u32 = 1;
pub const ALLOWED: u32 = 0x1000 | 0x400 | 0x10 | 0x10_0000 | TO_END;

pub fn exe() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_system-monitor-plugin"))
}

pub fn t(word: Word) -> String {
    word.text().to_string()
}

/// How a row says its number.
pub fn number(pid: u32) -> String {
    format!("{} {pid}", t(words::OF_PID))
}

/// The page of processes, the newest first.
pub fn open(place: &Place, view: &str) -> Person {
    open_by(place, view, "falling")
}

/// By when they were started, `rising` or `falling`.
pub fn open_by(place: &Place, view: &str, order: &str) -> Person {
    let items =
        json!({"processes_view": view, "processes_sort": "created", "processes_order": order});
    let all = json!({"format": 1, "saved": 1, "items": items});
    place.put("settings.json", all.to_string().as_bytes());
    place.wish("rights");
    if std::env::var_os("SM_NO_NUMBERS").is_some() {
        place.wish("sequences-unsupported");
    }
    let person = place.open(exe());
    person.is_the_active_one();
    person.stays_back();
    person.presses(&t(words::PROCESSES));
    until("the list", LONG, || {
        (!person.rows().is_empty()).then_some(())
    });
    person
}

pub fn confirm(count: usize) -> String {
    words::END_CONFIRM.with(&[&count.to_string()]).to_string()
}

/// What is said of a program of that name that has ended.
pub fn ended(name: &str, pid: u32) -> String {
    let of = format!("\u{2068}{name}\u{2069}（{pid}）");
    words::END_IS.with(&[&of, &t(words::END_ENDED)]).to_string()
}

pub fn is_asked(person: &Person) -> bool {
    person.finds(&words::END_WHAT.text())
}

/// Looks for its number, so that it is on the page whatever else there is, and chooses it.
pub fn chooses(person: &Person, pid: u32) {
    person.goes_to(&t(words::SEARCH));
    // What was there goes.
    person.key(ESCAPE);
    person.types(&pid.to_string());
    chooses_row(person, &number(pid));
}

/// Until it is drawn as chosen, the buttons are still those for the one before.
pub fn chooses_row(person: &Person, words: &str) {
    until("its row", LONG, || person.row(words));
    person.presses_row(words);
    until("its row chosen", LONG, || {
        (person.row(words)?.chosen == Some(true)).then_some(())
    });
}

/// Has that done with the chosen one: what is below it goes with it only from the menu of its row.
pub fn does(person: &Person, what: Word) {
    if what.text() == words::END_TREE.text() {
        person.key(MENU);
    }
    person.presses(&t(what));
}

/// Chooses it and what is to be done, and waits for the question.
pub fn asks(person: &Person, pid: u32, what: Word) {
    chooses(person, pid);
    does(person, what);
    person.waits_for(&words::END_WHAT.text(), LONG);
}

/// Yes, as soon as that counts: whenever another window comes before this one, the wait begins anew.
pub fn says_yes(person: &Person, count: usize) {
    until("answer that counts", LONG, || {
        person.tries_to_press(&confirm(count));
        pause(150);
        (!is_asked(person)).then_some(())
    });
}

/// Each right that was asked for, and the process.
pub fn rights(lines: Vec<String>) -> Vec<(u32, u32)> {
    let read = |line: &String| {
        let mut all = line.split(' ').skip(1);
        let pid = all.next()?.parse().ok()?;
        Some((pid, u32::from_str_radix(all.next()?, 16).ok()?))
    };
    lines.iter().map(|line| read(line).expect(line)).collect()
}

/// Those that the right to end was asked for.
pub fn to_end(lines: Vec<String>) -> Vec<u32> {
    let all = rights(lines);
    assert!(all.iter().all(|(_, mask)| mask & !ALLOWED == 0));
    let all = all.iter().filter(|(_, mask)| mask & TO_END != 0);
    all.map(|(pid, _)| *pid).collect()
}
