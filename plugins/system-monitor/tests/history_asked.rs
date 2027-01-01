//! What the person is asked about their history (10): nothing goes without their yes, and with it only what was listed.
#![cfg(all(windows, feature = "trial"))]

mod made;
mod person;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

use made::seen::*;
use made::{told, Told, HOUR, USUAL};
use person::{pause, until, Person, Place, LONG};
use system_monitor::words::{self, Word};

const ENTER: u16 = 0x0d;
const SPACE: u16 = 0x20;
const ESCAPE: u16 = 0x1b;
const TAB: u16 = 0x09;
const HOME: u16 = 0x24;

/// So many hours that there are, and may be.
fn recorded(name: &str, count: u64, hours: u32) -> Place {
    let place = Place::new(name);
    settings(&place, true, Some(hours));
    made::record(&data(&place), count, USUAL, Some(hours * 60));
    place
}

fn is_asked(person: &Person, ask: Word) {
    person.waits_for(&t(ask), LONG);
    // So long nothing that was pressed before counts (SM-REQ-514).
    pause(800);
}

fn hours_kept(place: &Place) -> u64 {
    let all = place.read("settings.json").unwrap();
    let all: serde_json::Value = serde_json::from_slice(&all).unwrap();
    all["items"]["history_hours"].as_u64().unwrap()
}

/// What was said last of what the person has done.
fn has_said(person: &Person, start: &str) -> String {
    until(&format!("“{start}”"), LONG, || {
        let mut all = person.things().into_iter().map(|x| x.name);
        all.find(|n| n.starts_with(start))
    })
}

/// SM-REQ-1029, 1031, 1032 and SM-EDGE-1009: every way to say no leaves all as it is, also three minutes on nothing goes by
/// itself, and with a yes only what was listed goes.
#[test]
#[ignore = "takes four minutes"]
fn a_smaller_range_deletes_what_was_listed_and_only_with_a_yes() {
    let count = 2000 * HOUR;
    let place = recorded("narrows", count, 2160);
    let before = told(&history(&place));
    let mut person = opened(&place);
    for way in ["enter", "space", "escape", "cancel", "closed"] {
        person.presses(&t(words::SETTINGS));
        person.waits_for(&t(words::RECORDS), LONG);
        person.presses(&t(words::KEEP_30));
        is_asked(&person, words::HISTORY_DELETE_ASK);
        person.has_the_keyboard();
        person.waits_at(&t(words::CANCEL));
        match way {
            "enter" => person.key(ENTER),
            "space" => person.key(SPACE),
            "escape" => person.key(ESCAPE),
            "cancel" => person.presses(&t(words::CANCEL)),
            _ => {
                person.closes();
                person = opened(&place);
            }
        }
        person.waits_without(&t(words::HISTORY_DELETE_ASK), LONG);
        pause(500);
        is_all_there(&before, &place);
        assert_eq!(hours_kept(&place), 2160, "{way}");
    }
    person.presses(&t(words::SETTINGS));
    person.waits_for(&t(words::RECORDS), LONG);
    let there = told(&history(&place)).len() as u64;
    person.presses(&t(words::KEEP_30));
    is_asked(&person, words::HISTORY_DELETE_ASK);
    let things = person.things();
    let what: Vec<_> = things
        .iter()
        .map(|x| &x.name)
        .filter(|n| n.contains("无法复原"))
        .collect();
    println!("{what:?}");
    let listed = there - 720 * HOUR;
    let long = format!("{:?}", what);
    let hours = system_monitor::history::said::hours(listed).to_string();
    assert!(
        long.contains(&hours) && long.contains("留下 720 小时"),
        "{hours}"
    );
    let began = Instant::now();
    while began.elapsed() < seconds(185) {
        pause(5000);
        assert_eq!(gone(&before, &told(&history(&place))), 0);
    }
    let there = told(&history(&place));
    // With the keyboard alone.
    person.has_the_keyboard();
    person.waits_at(&t(words::CANCEL));
    let does = before_first(words::HISTORY_DELETE_CONFIRM);
    let at_it = || {
        person
            .things()
            .into_iter()
            .any(|x| x.focused && x.name.starts_with(&does))
    };
    until("the button", LONG, || {
        person.key(TAB);
        at_it().then_some(())
    });
    // The window came to the front just before, and what is pressed at once after that does not count either.
    pause(800);
    person.key(ENTER);
    println!(
        "{}",
        has_said(&person, &before_first(words::HISTORY_DELETED))
    );
    let after = told(&history(&place));
    assert_eq!(gone(&there, &after) as u64, listed);
    assert!(after.len() as u64 >= 720 * HOUR + 2);
    assert_eq!(hours_kept(&place), 720);
    person.closes();
}

/// SM-REQ-1029 and 1028: what cannot be saved is not taken for a yes, not even later.
#[test]
fn without_the_choice_kept_nothing_goes() {
    let place = recorded("unkept", 800 * HOUR, 2160);
    let before = told(&history(&place));
    let person = opened(&place);
    place.wish("save-fails");
    person.presses(&t(words::SETTINGS));
    person.waits_for(&t(words::RECORDS), LONG);
    person.presses(&t(words::KEEP_30));
    agrees(&person, &before_first(words::HISTORY_DELETE_CONFIRM));
    println!(
        "{}",
        has_said(&person, &before_first(words::KEEP_NOT_SAVED))
    );
    is_all_there(&before, &place);
    place.unwish("save-fails");
    person.closes();
    let person = opened(&place);
    pause(1500);
    is_all_there(&before, &place);
    assert_eq!(hours_kept(&place), 2160);
    person.closes();
}

/// SM-REQ-1034, 1035: all that was there when it was asked goes, and what came meanwhile stays, as do the other data. What
/// cannot be deleted is told of by how much it is.
#[test]
#[ignore = "takes five minutes"]
fn all_that_was_asked_about_goes_and_nothing_else() {
    let place = recorded("clears", 500 * HOUR, 720);
    let kept = place.data(r"kept\history-000001");
    std::fs::create_dir_all(&kept).unwrap();
    std::fs::write(
        kept.join(made::files(&history(&place))[0].file_name().unwrap()),
        b"kept",
    )
    .unwrap();
    let person = opened(&place);
    page(&person);
    let before = told(&history(&place));
    person.presses(&t(words::HISTORY_CLEAR));
    is_asked(&person, words::HISTORY_CLEAR_ASK);
    assert!(person.finds(&before_first(words::HISTORY_CLEAR_NOT_ORIGINALS)));
    person.has_the_keyboard();
    person.waits_at(&t(words::CANCEL));
    person.key(ENTER);
    person.waits_without(&t(words::HISTORY_CLEAR_ASK), LONG);
    is_all_there(&before, &place);

    person.presses(&t(words::HISTORY_CLEAR));
    is_asked(&person, words::HISTORY_CLEAR_ASK);
    let asked = told(&history(&place));
    let newest = |all: &All| {
        let last = all.iter().rev().take(3);
        last.map(|(p, m)| (*p, m.clone())).collect::<Vec<_>>()
    };
    until("three more", seconds(200), || {
        pause(500);
        (told(&history(&place)).len() == asked.len() + 3).then_some(())
    });
    let came = newest(&told(&history(&place)));
    // One of the files cannot go, because another program has it.
    let files = made::files(&history(&place));
    use std::os::windows::fs::OpenOptionsExt;
    let held = std::fs::File::options()
        .read(true)
        .share_mode(1)
        .open(&files[200])
        .unwrap();
    agrees(&person, &before_first(words::HISTORY_CLEAR_CONFIRM));
    let said = has_said(&person, &before_first(words::HISTORY_LEFT));
    let left = told(&history(&place));
    let still = left.keys().filter(|p| asked.contains_key(p)).count() as u64;
    println!("{said}: {still} are left");
    assert!(still > 0 && said.contains(&*system_monitor::history::said::hours(still)));
    // What came while it was asked is as it was.
    assert_eq!(came.len(), 3);
    for (at, minute) in &came {
        assert!(!asked.contains_key(at) && left.get(at) == Some(minute));
    }
    drop(held);

    person.presses(&t(words::HISTORY_CLEAR));
    is_asked(&person, words::HISTORY_CLEAR_ASK);
    let came = told(&history(&place)).len() as u64;
    let began = Instant::now();
    agrees(&person, &before_first(words::HISTORY_CLEAR_CONFIRM));
    has_said(&person, &t(words::HISTORY_CLEARED));
    println!(
        "{came} went in {:?}, with the 0.8 s before it is pressed",
        began.elapsed()
    );
    assert!(began.elapsed() < seconds(5));
    assert!(told(&history(&place)).is_empty());
    assert_eq!(std::fs::read_dir(&kept).unwrap().count(), 1);
    assert_eq!(hours_kept(&place), 720);
    // It goes on.
    until("the next", seconds(75), || {
        (told(&history(&place)).len() == 1).then_some(())
    });
    person.closes();
}

/// SM-REQ-1040: the fourth original takes the place of the oldest, by the order in which they were kept, and only with a
/// yes. All of them can be cleared.
#[test]
fn no_more_than_three_originals_and_the_oldest_goes_with_a_yes() {
    let place = recorded("originals", 2 * HOUR, 720);
    let person = opened(&place);
    let originals = || {
        let kept = place.data("kept");
        let mut all: Vec<_> = match std::fs::read_dir(&kept) {
            Ok(all) => all.map(|e| e.unwrap().file_name()).collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => panic!("{}: {e}", kept.display()),
        };
        all.sort();
        all
    };
    let mut person = person;
    for n in 1..=4 {
        person.closes();
        made::record(&data(&place), n * HOUR, USUAL, Some(720 * 60));
        std::fs::write(&made::files(&history(&place))[0], n.to_string()).unwrap();
        person = opened(&place);
        page_of_one_broken(&person);
        let before = originals();
        person.presses(&t(words::HISTORY_RESTART));
        if n == 4 {
            for key in [ENTER, SPACE, ESCAPE] {
                is_asked(&person, words::HISTORY_RESTART_ASK);
                person.has_the_keyboard();
                person.waits_at(&t(words::CANCEL));
                person.key(key);
                person.waits_without(&t(words::HISTORY_RESTART_ASK), LONG);
                assert_eq!(originals(), before);
                assert!(person.finds(&t(words::HISTORY_BROKEN)));
                person.presses(&t(words::HISTORY_RESTART));
            }
            is_asked(&person, words::HISTORY_RESTART_ASK);
            agrees(&person, &t(words::HISTORY_RESTART_CONFIRM));
        }
        println!(
            "{}",
            has_said(&person, &before_first(words::HISTORY_RESTARTED))
        );
        let now = originals();
        // The three newest, and those are what they were.
        let expected = (n.saturating_sub(2).max(1)..=n).map(|n| format!("history-00000{n}"));
        assert_eq!(
            now,
            expected.map(std::ffi::OsString::from).collect::<Vec<_>>()
        );
        let first: PathBuf = place
            .data("kept")
            .join(now.last().unwrap())
            .join("minutes-0000000000.bin");
        assert_eq!(std::fs::read(first).unwrap(), n.to_string().into_bytes());
    }
    person.presses(&t(words::SETTINGS));
    person.presses(&t(words::HISTORY_ORIGINALS_CLEAR));
    is_asked(&person, words::HISTORY_ORIGINALS_ASK);
    person.has_the_keyboard();
    person.key(ENTER);
    person.waits_without(&t(words::HISTORY_ORIGINALS_ASK), LONG);
    assert_eq!(originals().len(), 3);
    person.presses(&t(words::HISTORY_ORIGINALS_CLEAR));
    is_asked(&person, words::HISTORY_ORIGINALS_ASK);
    agrees(&person, &t(words::HISTORY_ORIGINALS_CLEAR));
    has_said(&person, &t(words::HISTORY_ORIGINALS_CLEARED));
    assert!(originals().is_empty());
    person.closes();
}

fn page_of_one_broken(person: &Person) {
    person.presses(&t(words::HISTORY_PAGE));
    person.waits_for(&t(words::HISTORY_BROKEN), LONG);
}

/// SM-REQ-1025 to 1028: near the space there may be, the oldest go one by one for the newest, and it says that there will be
/// fewer hours. When more than an hour would have to go it stops, says so, and waits for the person.
#[test]
#[ignore = "takes five minutes"]
fn at_the_end_of_the_space_it_makes_a_little_room_or_stops() {
    std::thread::scope(|all| {
        all.spawn(|| {
            let place = recorded("space", 100 * HOUR, 720);
            let bytes = made::bytes(&history(&place));
            place.wish_with("history-space", &(bytes + 2000).to_string());
            let before = told(&history(&place));
            let person = opened(&place);
            page(&person);
            let end = Instant::now() + seconds(250);
            let (mut last, mut came, mut all_that_went) = (before, 0, 0);
            while Instant::now() < end {
                pause(1000);
                let new = |now: &BTreeMap<u64, Told>| {
                    now.keys().filter(|p| !last.contains_key(p)).count()
                };
                if new(&told(&history(&place))) == 0 {
                    continue;
                }
                // It is written first, and then those go that have to for it.
                pause(2000);
                let now = told(&history(&place));
                let went = gone(&last, &now);
                assert_eq!(new(&now), 1, "each is looked at by itself");
                println!("one came and {went} went for it");
                assert!(went <= 60);
                (last, came, all_that_went) = (now, came + 1, all_that_went + went);
            }
            assert!(came >= 4 && all_that_went > 0);
            assert!(made::bytes(&history(&place)) <= bytes + 2000);
            person.waits_for(&before_first(words::HISTORY_SHORT), LONG);
            person.closes();
        });
        all.spawn(|| {
            let place = recorded("no-space", 100 * HOUR, 720);
            let bytes = made::bytes(&history(&place));
            place.wish_with("history-space", &(bytes / 2).to_string());
            let before = told(&history(&place));
            let person = opened(&place);
            page(&person);
            person.waits_for(&t(words::OVER_SPACE), LONG);
            person.waits_for(&t(words::STOP_FULL), LONG);
            pause(130_000);
            is_all_there(&before, &place);
            assert!(person.finds(&t(words::OVER_SPACE)) && person.finds(&t(words::STOP_FULL)));
            person.presses(&t(words::OVER_LOOK));
            is_asked(&person, words::HISTORY_DELETE_ASK);
            agrees(&person, &before_first(words::HISTORY_DELETE_CONFIRM));
            println!(
                "{}",
                has_said(&person, &before_first(words::HISTORY_DELETED))
            );
            let after = told(&history(&place));
            assert!(gone(&before, &after) > 60 && !after.is_empty());
            until("the next", seconds(125), || {
                let now = told(&history(&place));
                (now.last_key_value() != after.last_key_value()).then_some(())
            });
            person.waits_for(&t(words::RECORDS), LONG);
            person.closes();
        });
    });
}

/// SM-REQ-1030, 1033: as it is without the person having chosen a range, all stays, and a larger range makes the question go
/// away without anything being deleted.
#[test]
#[ignore = "takes two minutes"]
fn a_larger_range_ends_the_question() {
    let place = recorded("widens", 1440 * HOUR, 2160);
    settings(&place, true, Some(999));
    let before = told(&history(&place));
    let person = opened(&place);
    page(&person);
    person.waits_for(&t(words::OVER_RANGE), LONG);
    pause(65_000);
    is_all_there(&before, &place);
    let widen = person.things().into_iter().map(|x| x.name);
    let mut widen = widen.filter(|n| n.starts_with(&before_first(words::OVER_WIDEN)));
    person.presses(&widen.next().unwrap());
    person.waits_without(&t(words::OVER_RANGE), LONG);
    until("it to be kept", LONG, || {
        (hours_kept(&place) == 2160).then_some(())
    });
    is_all_there(&before, &place);
    person.closes();
}

/// SM-REQ-1043: what is copied is what is said, with its marks, and nothing that is missing is nought.
#[test]
fn what_is_copied_is_what_is_said() {
    let place = Place::new("copied");
    place.wish("clipboard");
    settings(&place, false, Some(720));
    made::record(&data(&place), 1000, USUAL, Some(720 * 60));
    let person = opened(&place);
    page(&person);
    let copied = || {
        person.presses(&t(words::COPY_ITEM));
        pause(400);
        let line = place.said("copied.txt").pop().unwrap();
        let units = line
            .split(' ')
            .skip(1)
            .map(|u| u16::from_str_radix(u, 16).unwrap());
        String::from_utf16(&units.collect::<Vec<_>>()).unwrap()
    };
    let all = copied();
    println!("{all}\n---");
    assert!(all.contains("缺口合计 10 分钟") && !all.contains(&t(words::HISTORY_AT)));
    // The gap: ten minutes of the last hundred.
    person.presses(&t(words::SPAN_HOUR));
    pause(500);
    person.goes_to(&curves(&person));
    person.presses(&t(words::GO_EARLIER));
    pause(500);
    person.goes_to(&curves(&person));
    person.key(HOME);
    pause(500);
    let one = copied();
    println!("{one}");
    assert!(
        one.contains(&t(words::BUSIEST_PROCESSOR)[..9]) && one.contains(".exe"),
        "{one}"
    );
    person.closes();
}
