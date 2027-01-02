//! The whole program of a build for tests, as the person and FinalTools have it (AS-REQ-101 to 143 and the edges beside them).
//! What is kept is in a folder of each test's own, and what is to fail does because of a file there (src/trial.rs).
//!
//! These run on a desktop without a taskbar as well. `AS_EXE` is another program to try than the one built for this.
#![cfg(all(windows, feature = "trial"))]

mod person;

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use activity_stats::between::{write, Hello, ToWindow};
use activity_stats::diagnostics::is_line;
use activity_stats::disk::Folder;
use activity_stats::stats::{copy::Copies, day::Count, set};
use activity_stats::status::State;
use activity_stats::words::{self, Word};
use ft_plugin_run::host::Action;
use ft_plugin_run::Run;
use person::unseen::*;
use person::{
    is_message_of, message_of, pause, picture, private_working_set, processor_time, unseen_window,
    until, window_processes, windows, Person, Place, LONG,
};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_RETURN;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconGetRect, Shell_NotifyIconW, NIM_DELETE, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER,
};
use windows::Win32::UI::WindowsAndMessaging::*;

fn exe() -> PathBuf {
    let own = env!("CARGO_BIN_EXE_activity-stats-plugin");
    std::env::var_os("AS_EXE").map_or_else(|| own.into(), PathBuf::from)
}

fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn is(state: State) -> String {
    let state = words::of_state(state).text();
    words::STATE_IS.with(&[&state]).to_string()
}

fn kept(place: &Place, name: &str) -> String {
    let all = place.read(name).unwrap_or_default();
    String::from_utf8(all).unwrap()
}

fn waits_for_kept(place: &Place, name: &str, words: &str) {
    until(words, seconds(5), || {
        kept(place, name).contains(words).then_some(())
    });
}

/// Until the program has written that it runs, and has not ended.
fn waits_until_it_goes_on(place: &Place) {
    until("that it goes on", seconds(5), || {
        let run = serde_json::from_slice::<serde_json::Value>(&place.read("run.json")?);
        run.ok()?.get("ended")?.is_null().then_some(())
    });
}

fn recording(name: &str) -> (Place, Person) {
    recording_with(name, |_| ())
}

fn recording_with(name: &str, wishes: impl Fn(&Place)) -> (Place, Person) {
    let place = Place::new(name);
    wishes(&place);
    place.has_agreed("Recording");
    let person = place.open(&exe(), Some(true));
    person.waits_for(&is(State::Recording), LONG);
    (place, person)
}

/// What a message box of this program says. It is pressed away.
fn told_and_closed(run: Run, words: Word) {
    let process = run.pid();
    let window = until("the message", LONG, || windows(process).first().copied());
    let person = Person::beside(run, window);
    let text = words.text();
    let first = text.split(['\n', '{']).next().unwrap();
    person.waits_for(first, LONG);
    person.post(WM_CLOSE, 0, 0);
    is_gone_in(process, seconds(5));
}

/// AS-REQ-103, 106: nothing before the person agrees, and then it goes on without its window.
#[test]
fn nothing_is_recorded_before_the_person_agrees() {
    let place = Place::new("first");
    let mut person = place.open(&exe(), Some(false));
    person.waits_for(&words::WELCOME.text(), LONG);
    person.waits_for(&is(State::NotStarted), LONG);
    for what in [
        words::RECORDS_KEYS,
        words::NEVER_TEXT,
        words::NOT_YET,
        words::HOW_TO_STOP_WHAT,
    ] {
        assert!(person.finds(&what.text()), "{}", what.text());
    }
    assert_eq!(kept(&place, "state.json"), "");
    person.presses(words::START);
    assert!(answers(person.run()), "FinalTools is asked to keep it");
    person.waits_for(&is(State::Recording), LONG);
    waits_for_kept(&place, "state.json", "\"Recording\"");
    person.waits_without(&words::WILL_STOP.text(), LONG);
    let resident = person.resident;
    let mut run = person.leaves();
    run.wait(seconds(3), |a| *a == Action::Close);
    is_in_the_background(resident);
    // They are told of that once (AS-REQ-106).
    let goes_on = |place: &Place| {
        let told = place.said("told.txt");
        told.iter().filter(|t| *t == "GoesOn").count()
    };
    until("what it says", seconds(5), || {
        (goes_on(&place) == 1).then_some(())
    });
    presses_icon(resident);
    let run = Person::at(run).leaves();
    is_in_the_background(resident);
    pause(300);
    assert_eq!(goes_on(&place), 1);
    drop(run);
}

/// AS-REQ-104: whoever closes the first page has said no, and nothing is left running.
#[test]
fn to_close_the_first_page_is_no() {
    let place = Place::new("closed");
    let person = place.open(&exe(), Some(true));
    person.waits_for(&words::WELCOME.text(), LONG);
    let took = person.closes();
    assert!(took < seconds(5), "{took:?}");
    assert!(kept(&place, "state.json").contains("\"NotStarted\""));
    // They are not asked again, and can begin at any time.
    let person = place.open(&exe(), Some(true));
    person.waits_for(&words::NOT_STARTED_WHAT.text(), LONG);
    assert!(!person.finds(&words::WELCOME_WHAT.text()));
    person.presses(words::START);
    person.waits_for(&is(State::Recording), LONG);
}

/// AS-REQ-110 to 112, AS-SAFE-08: paused from either place within a second, and for good.
#[test]
fn what_is_paused_stays_paused() {
    let (place, person) = recording("paused");
    let resident = person.resident;
    let began = chooses(resident, 1);
    person.waits_for(&is(State::Paused), seconds(5));
    let took = began.elapsed();
    println!("paused after {took:?}, with the menu");
    assert!(took <= seconds(1), "{took:?}");
    person.waits_to_hear(&is(State::Paused), seconds(5));
    chooses(resident, 1);
    person.waits_for(&is(State::Recording), seconds(5));
    let began = Instant::now();
    person.presses(words::PAUSE);
    person.waits_for(&is(State::Paused), seconds(1));
    let took = began.elapsed();
    println!("paused after {took:?}");
    assert!(took <= seconds(1), "{took:?}");
    waits_for_kept(&place, "state.json", "\"Paused\"");
    // Ended in each way there is, and started again.
    kills(resident);
    is_gone_in(person.pid, seconds(5));
    drop(person);
    for n in 0..3 {
        let mut person = place.open(&exe(), Some(true));
        person.waits_for(&is(State::Paused), LONG);
        pause(500);
        assert!(person.finds(&is(State::Paused)));
        let resident = person.resident;
        match n {
            0 => quits(person.run(), resident),
            1 => person.presses(words::END),
            _ => kills(resident),
        }
        is_gone_in(resident, seconds(5));
    }
    assert!(kept(&place, "state.json").contains("\"Paused\""));
}

/// AS-REQ-105, AS-EDGE-103: twenty starts within five seconds are one program with one window.
#[test]
fn twenty_starts_are_one_window() {
    let (place, mut person) = recording("twenty");
    let (resident, own) = (person.resident, person.pid);
    let began = Instant::now();
    let others: Vec<_> = (0..20)
        .map(|_| {
            let mut run = place.launch(&exe(), Some(true));
            let _ = run.offer(|h| h.open(None), seconds(5));
            run
        })
        .collect();
    let took = began.elapsed();
    println!("twenty starts in {took:?}");
    assert!(took <= seconds(5), "{took:?}");
    for run in &others {
        is_gone_in(run.pid(), seconds(10));
    }
    assert_eq!(windows(resident), [person.window]);
    assert_eq!(window_processes(resident), [own]);
    assert!(person.finds(&is(State::Recording)));
    quits(person.run(), resident);
}

/// AS-EDGE-110: it is paused until the person says, and what could not be read is kept.
#[test]
fn what_cannot_be_read_is_taken_for_paused() {
    for (n, bad) in [
        &b"{\"version\":1,\"sta"[..],
        b"",
        b"{\"version\":99,\"state\":\"Recording\"}",
    ]
    .iter()
    .enumerate()
    {
        let place = Place::new(&format!("unread-{n}"));
        place.has_agreed("Recording");
        place.put("state.json", bad);
        let person = place.open(&exe(), Some(true));
        person.waits_for(&words::STATE_UNREAD.text(), LONG);
        person.waits_for(&is(State::Paused), LONG);
        assert_eq!(place.read("state.json").unwrap(), *bad);
        person.presses(words::KEEP_PAUSED);
        person.waits_without(&words::STATE_UNREAD.text(), LONG);
        waits_for_kept(&place, "state.json", "\"Paused\"");
        assert_eq!(place.read("unread-1-state.json").unwrap(), *bad);
        drop(person);
    }
    // Another program has it all the while.
    let place = Place::new("unread-busy");
    place.has_agreed("Recording");
    place.wish("state-unread");
    let person = place.open(&exe(), Some(true));
    person.waits_for(&words::STATE_UNREAD.text(), LONG);
    person.waits_for(&is(State::Paused), LONG);
}

/// AS-EDGE-111, AS-REQ-114: it is so at once, the person is told once, and it is tried again until it is kept.
#[test]
fn what_cannot_be_kept_is_told_and_tried_again() {
    let (place, person) = recording("full");
    place.wish("save-fails");
    let began = Instant::now();
    person.presses(words::PAUSE);
    person.waits_for(&is(State::Paused), seconds(1));
    person.waits_for(&words::STATE_NOT_SAVED.text(), seconds(10));
    println!("told after {:?}", began.elapsed());
    let told = || place.said("told.txt");
    until("what it says", seconds(10), || {
        told()
            .contains(&"Problem(StateNotSaved)".to_owned())
            .then_some(())
    });
    pause(12_000);
    let all = told();
    let of = |what: &str| all.iter().filter(|t| t.contains(what)).count();
    assert_eq!(of("StateNotSaved"), 1, "{all:?}");
    assert!(kept(&place, "state.json").contains("\"Recording\""));
    assert!(place
        .said("icon.txt")
        .iter()
        .any(|i| i.contains("attention: true")));
    place.unwish("save-fails");
    person.waits_without(&words::STATE_NOT_SAVED.text(), seconds(12));
    assert!(kept(&place, "state.json").contains("\"Paused\""));
}

/// AS-REQ-321: it says which of the two Windows refuses, goes on with all else, and has it again by itself.
#[test]
fn what_windows_refuses_is_said_and_comes_back() {
    let (place, person) = recording("refused");
    let (keyboard, mouse) = (words::NO_KEYBOARD.text(), words::NO_MOUSE.text());
    place.wish("no-keyboard");
    person.waits_for(&keyboard, seconds(10));
    assert!(person.finds(&is(State::Recording)) && !person.finds(&mouse));
    place.wish("no-mouse");
    person.waits_for(&mouse, seconds(10));
    place.unwish("no-keyboard");
    person.waits_without(&keyboard, seconds(10));
    assert!(person.finds(&mouse));
    // Whoever has paused it is told nothing of it, and nothing of that starts it again (AS-SAFE-08).
    person.presses(words::PAUSE);
    person.waits_for(&is(State::Paused), seconds(1));
    person.waits_without(&mouse, seconds(10));
    place.unwish("no-mouse");
    pause(1000);
    assert!(person.finds(&is(State::Paused)));
}

/// AS-REQ-129: what ended by force is told once, and the window alone ends nothing else.
#[test]
fn an_end_by_force_is_told_the_next_time() {
    let (place, mut person) = recording("forced");
    let resident = person.resident;
    waits_for_kept(&place, "run.json", "\"recorded\": true");
    kills(person.pid);
    is_gone_in(person.pid, seconds(5));
    pause(1500);
    is_in_the_background(resident);
    presses_icon(resident);
    let run = person.takes_run();
    let person = Person::at(run);
    for of in [
        words::ENDED_BADLY,
        words::ENDED_BADLY_UNKNOWN,
        words::ENDED_BADLY_IDLE,
    ] {
        assert!(!person.finds(&first(of)), "nothing is told of the window");
    }
    kills(resident);
    is_gone_in(person.pid, seconds(5));
    drop(person);
    let mut person = place.open(&exe(), Some(true));
    let first = first(words::ENDED_BADLY);
    person.waits_for(&first, LONG);
    person.presses(words::DISMISS);
    person.waits_without(&first, LONG);
    let resident = person.resident;
    quits(person.run(), resident);
    drop(person);
    let person = place.open(&exe(), Some(true));
    pause(300);
    assert!(!person.finds(&first));
}

/// How often a key was pressed by what is saved. None where nothing is.
fn saved_keys(place: &Place) -> Option<u128> {
    let found = set::look_in(&Folder::new(place.data("stats"))).expect("it is whole");
    found.map(|(of, _)| of.sum.counts[Count::Keys as usize])
}

/// The person chose that.
fn starts_with_finaltools(place: &Place) {
    let chosen = br#"{"version":1,"appearance":"System","with_host":true}"#;
    place.put("settings.json", chosen);
}

fn types(place: &Place) {
    place.wish("quick");
    place.wish("types");
}

fn waits_until_saved(place: &Place) {
    until("what is saved", LONG, || {
        // As it is saved a file goes that was just looked for.
        let found = set::look_in(&Folder::new(place.data("stats")));
        found
            .ok()?
            .filter(|(of, _)| of.sum.counts[Count::Keys as usize] > 0)
    });
}

type Keys = std::collections::BTreeMap<u16, u64>;

/// How often each key was pressed by what there is in a folder. None where it cannot be read, as it is saved just now.
fn keys_in(folder: &std::path::Path) -> Option<(u128, Keys)> {
    let found = set::look_in(&Folder::new(folder)).ok()?;
    let Some((of, _)) = found else {
        return Some(Default::default());
    };
    let mut keys = Keys::new();
    for (key, many) in of.recent_keys.values().flatten() {
        *keys.entry(*key).or_default() += *many;
    }
    Some((of.sum.counts[Count::Keys as usize], keys))
}

/// AS-REQ-205 to 208 by the clock on the wall: three keys at three times, and a look at all there is every few seconds.
/// `AS_MINUTES` has it shorter to try this itself: then only the hours that went by in it are looked at.
#[test]
#[ignore = "takes more than two hours"]
fn each_key_is_saved_once_an_hour_by_the_clock_on_the_wall() {
    let minutes = std::env::var("AS_MINUTES").ok();
    let minutes: u64 = minutes.and_then(|m| m.parse().ok()).unwrap_or(130);
    // The hour begins with the program, and so no sooner than now.
    let started = Instant::now();
    let (place, mut person) = recording("hours");
    let resident = person.resident;
    let began = Instant::now();
    let mut presses = vec![(90, 46), (30, 48), (5, 30)];
    let mut does = vec![(70, "pause"), (20, "pages"), (10, "pause")];
    let (mut pressed, mut at) = (0, Instant::now());
    let (mut before, mut times) = (Default::default(), Vec::new());
    let mut copies = std::collections::BTreeMap::new();
    let hours = (minutes as usize / 60).min(2);
    // Each hour has five minutes more in which it is saved.
    let is_late = |times: &Vec<(u64, Keys)>| {
        times.len() < hours && started.elapsed() < seconds(hours as u64 * 65 * 60)
    };
    while began.elapsed() < seconds(minutes * 60) || is_late(&times) {
        pause(5000);
        let now = began.elapsed().as_secs() / 60;
        if let Some((_, key)) = presses.pop_if(|(m, _)| *m <= now) {
            place.wish_with("press", &format!("{key} 50"));
            (pressed, at) = (pressed + 50, Instant::now());
        }
        match does.pop_if(|(m, _)| *m <= now) {
            Some((_, "pause")) => {
                person.presses(words::PAUSE);
                person.waits_for(&is(State::Paused), LONG);
                pause(3000);
                person.presses(words::CONTINUE);
                person.waits_for(&is(State::Recording), LONG);
            }
            Some(_) => {
                person.presses(words::PRIVACY);
                person.presses(words::OVERVIEW);
            }
            None => {}
        }
        let Some((all, keys)) = keys_in(&place.data("stats")) else {
            continue;
        };
        assert!(
            all == pressed || at.elapsed() <= seconds(60),
            "{all} of {pressed}"
        );
        // Nor is more of it in a copy than there was when that was made.
        let all_copies = Copies(Folder::new(place.data("copies")));
        for (number, _) in all_copies.all().unwrap() {
            if copies.contains_key(&number) {
                continue;
            }
            // It may be written just now.
            let Ok((head, _, sum)) = all_copies.look(number) else {
                continue;
            };
            let is_one = |of: &Keys| sum.keys == u128::from(of.values().sum::<u64>());
            assert!(is_one(&before) || is_one(&keys), "{} in a copy", sum.keys);
            copies.insert(number, (started.elapsed().as_secs(), head.day, sum.keys));
        }
        if before != keys {
            times.push((started.elapsed().as_secs(), keys.clone()));
            before = keys;
        }
    }
    println!("after so many seconds the single keys were {times:?}");
    println!("{:.1} MB", private_working_set(resident));
    println!("the copies were made after so many seconds, with so many of them: {copies:?}");
    assert!(minutes < 10 || !copies.is_empty());
    let days: std::collections::BTreeSet<_> = copies.values().map(|(_, day, _)| *day).collect();
    assert_eq!(days.len(), copies.len(), "one of each day");
    let expected = [
        Keys::from([(30, 50), (48, 50)]),
        Keys::from([(30, 50), (46, 50), (48, 50)]),
    ];
    let saved: Vec<_> = times.iter().map(|(_, keys)| keys.clone()).collect();
    assert!(
        saved.len() >= hours && expected.starts_with(&saved),
        "{saved:?}"
    );
    // Each an hour after the one before and no later than five minutes after that. It is seen a few seconds after it was done.
    let mut last = 0;
    for (at, _) in times {
        assert!(
            (last + 3590..=last + 3900).contains(&at),
            "{at} after {last}"
        );
        last = at;
    }
    quits(person.run(), resident);
    let (all, keys) = keys_in(&place.data("stats")).unwrap();
    println!("at the end {keys:?}");
    assert_eq!(all, pressed);
    assert_eq!(u128::from(keys.values().sum::<u64>()), pressed);
}

/// Nothing more goes on the disk of that folder, until what this gives is removed.
fn fills(folder: &std::path::Path) -> PathBuf {
    let rest = folder.join("rest");
    std::fs::create_dir(&rest).unwrap();
    // A folder with many files needs room for one more, and one with few needs none: so there are many of these for the end.
    let inner: Vec<_> = (0..200).map(|n| rest.join(format!("in-{n}"))).collect();
    inner.iter().for_each(|f| std::fs::create_dir(f).unwrap());
    let fits = |to: PathBuf, long: usize| match std::fs::write(to, vec![7; long]) {
        Ok(()) => true,
        Err(e) => {
            assert_eq!(e.raw_os_error(), Some(112), "{e}");
            false
        }
    };
    // First all the room, in smaller and smaller pieces, and then what there is for files so small that they need none. What was
    // removed a moment ago is free only after a few seconds, so it is full when for some of them nothing went on it.
    let (mut number, mut full_since) = (0, Instant::now());
    let mut next = || {
        number += 1;
        number.to_string()
    };
    while full_since.elapsed() < seconds(8) {
        for long in [1 << 20, 1 << 16, 1 << 12, 600, 1] {
            while fits(rest.join(next()), long) {
                full_since = Instant::now();
            }
        }
        for folder in &inner {
            while fits(folder.join(next()), 1) {
                full_since = Instant::now();
            }
        }
        pause(250);
    }
    rest
}

fn with_rights(folder: &std::path::Path, how: &[&str]) {
    let done = std::process::Command::new("icacls")
        .arg(folder)
        .args(how)
        .output();
    assert!(done.unwrap().status.success());
}

/// AS-REQ-211 to 213, AS-EDGE-201, 202, where it is Windows that does not let it be saved: 1,000 presses are there when it
/// does once more, and not before. `AS_WAITS` is how many seconds that takes.
fn what_windows_does_not_save(why: Word, stops: impl Fn(&Place), lets: impl Fn(&Place)) {
    let (place, mut person) = recording_with("not-saved", |place| place.wish("quick"));
    place.wish_with("press", "30 7");
    waits_until_saved(&place);
    // The copy of the day comes right after that.
    pause(1500);
    stops(&place);
    let before = files(&place, "stats");
    place.wish_with("press", "30 1000");
    person.waits_for(&words::STATS_NOT_SAVED.text(), LONG);
    person.waits_for(&why.text(), LONG);
    let waits = std::env::var("AS_WAITS").ok();
    pause(waits.and_then(|w| w.parse().ok()).unwrap_or(2) * 1000);
    assert!(files(&place, "stats") == before, "all is as it was");
    println!("{:.1} MB", private_working_set(person.resident));
    person.presses(words::END);
    person.waits_for(&words::LEAVE_ASK.text(), seconds(5));
    pause(700);
    key_to(person.window, VK_RETURN);
    person.waits_without(&words::LEAVE_ASK.text(), LONG);
    assert!(is_there(person.resident) && is_there(person.pid));
    let began = Instant::now();
    lets(&place);
    until("all of it", seconds(60), || {
        (keys_in(&place.data("stats"))?.0 == 1007).then_some(())
    });
    println!("there after {:?}", began.elapsed());
    person.waits_without(&words::STATS_NOT_SAVED.text(), LONG);
    let resident = person.resident;
    quits(person.run(), resident);
    assert_eq!(keys_in(&place.data("stats")).unwrap().1[&30], 1007);
}

#[test]
fn what_windows_does_not_let_it_write_is_kept() {
    what_windows_does_not_save(
        words::WHY_DENIED,
        |place| with_rights(&place.data("stats"), &["/deny", "*S-1-1-0:(WD,AD)"]),
        |place| with_rights(&place.data("stats"), &["/remove:d", "*S-1-1-0"]),
    );
}

/// `AS_SMALL` is a folder on a small disk that nobody else needs.
#[test]
#[ignore = "fills a disk"]
fn what_a_full_disk_does_not_take_is_kept() {
    std::env::var_os("AS_SMALL").expect("a folder on a small disk");
    what_windows_does_not_save(
        words::WHY_FULL,
        |place| drop(fills(place.folder().parent().unwrap())),
        |place| std::fs::remove_dir_all(place.folder().with_file_name("rest")).unwrap(),
    );
}

/// AS-EDGE-214: at each end the single keys are saved, and nothing of the time before stays.
#[test]
fn what_is_ended_again_and_again_has_all_of_it() {
    let place = Place::new("again");
    place.has_agreed("Recording");
    starts_with_finaltools(&place);
    let (mut pressed, mut missing) = (0, 0);
    for n in 1..=10 {
        let key = 30 + n % 2;
        place.wish_with("press", &format!("{key} 10 {n}"));
        let mut run = place.launch(&exe(), Some(true));
        waits_until_it_goes_on(&place);
        until("what was pressed", LONG, || {
            (place.said("pressed.txt").len() == n as usize).then_some(())
        });
        let resident = run.pid();
        quits(&mut run, resident);
        is_gone_in(resident, seconds(5));
        let (all, keys) = keys_in(&place.data("stats")).unwrap();
        let there = (all, keys.values().sum());
        if there != (u128::from(pressed + 10), pressed + 10) {
            // On a computer with too much to do it may take longer than FinalTools waits. Then all of it is missing, and it says
            // so.
            assert_eq!(there, (u128::from(pressed), pressed), "{n}");
            let run = serde_json::from_slice::<serde_json::Value>(&place.read("run.json").unwrap());
            let run = run.unwrap();
            assert!(!run["lost"].is_null(), "{n}: {run}");
            missing += 1;
        }
        pressed = there.1;
        // Four, and what the last save had no time to remove: the next start does that.
        let files = files(&place, "stats").len();
        assert!(files <= 7, "{files} files");
    }
    assert!(missing <= 3, "{missing} times");
}

/// What of a text is there before the first thing that is put into it.
fn first(of: Word) -> String {
    of.with(&["|", "|"]).split('|').next().unwrap().to_owned()
}

/// So often it is ended by force in the middle of saving, and one whole content is there each time, with all that was
/// counted more than a moment before (AS-REQ-205, 209, AS-SAFE-13).
fn ends_by_force(times: u32) {
    let place = Place::new("forced-saves");
    place.has_agreed("Recording");
    starts_with_finaltools(&place);
    types(&place);
    let mut before = 0;
    let mut most = 0;
    for n in 0..times {
        let typed = || place.said("typed.txt").len();
        // Nothing runs that could add to it.
        let first = typed();
        let run = place.launch(&exe(), Some(true));
        until("a key", LONG, || (typed() > first).then_some(()));
        pause(250 + u64::from(n * 37 % 400));
        let resident = run.pid();
        kills(resident);
        is_gone_in(resident, seconds(5));
        drop(run);
        let ended = activity_stats::trial::now();
        let typed = place.said("typed.txt");
        let keys = saved_keys(&place).unwrap_or(0) as usize;
        // Each start may have lost the end of what was typed in it, and none of what was there before. Nor is any there twice.
        let here = &typed[first..];
        assert!(
            (before..=before + here.len()).contains(&keys),
            "{keys} after {before} and {}",
            here.len()
        );
        let lost = here.len().saturating_sub(keys - before);
        let of_lost = here[here.len() - lost..].first();
        let long = of_lost.map_or(0, |t| ended - t.parse::<u128>().unwrap()) / 1000;
        most = most.max(long);
        before = keys;
    }
    println!("{times} times, {before} saved, at most the last {most} ms were not");
    assert!(before > 0);
    // The disk of a computer that is busy may take its time.
    assert!(most < 5000, "{most} ms");
}

#[test]
fn what_is_saved_is_whole_wherever_it_ends() {
    ends_by_force(6);
}

/// AS-REQ-209 has it 200 times. `AS_TIMES` has how many of them this one does.
#[test]
#[ignore = "takes minutes"]
fn what_is_saved_is_whole_wherever_it_ends_many_times() {
    let times = std::env::var("AS_TIMES").ok();
    ends_by_force(times.and_then(|t| t.parse().ok()).unwrap_or(200));
}

/// AS-REQ-211, 213, AS-EDGE-201 to 203.
#[test]
fn what_cannot_be_saved_is_asked_about_before_it_ends() {
    for (fault, why) in [
        ("stats-full", words::WHY_FULL),
        ("stats-denied", words::WHY_DENIED),
    ] {
        let (place, person) = recording_with(fault, types);
        waits_until_saved(&place);
        place.wish(fault);
        person.waits_for(&words::STATS_NOT_SAVED.text(), LONG);
        person.waits_for(&why.text(), LONG);
        let (resident, own) = (person.resident, person.pid);
        person.presses(words::END);
        person.answers(words::LEAVE_ASK, words::RETURN);
        assert!(person.finds(&is(State::Recording)));
        person.presses(words::END);
        person.waits_for(&words::LEAVE_ASK.text(), seconds(5));
        pause(2000);
        person.presses(words::ABANDON);
        let began = Instant::now();
        is_gone_in(resident, seconds(5));
        is_gone_in(own, seconds(5));
        println!("{fault}: {:?}", began.elapsed());
        assert!(kept(&place, "run.json").contains("\"Person\""));
        drop(person);
        // Who knows it is not told once more. FinalTools asks nobody, and then the next start says it.
        let mut person = place.open(&exe(), Some(true));
        person.waits_for(&words::STATS_NOT_SAVED.text(), LONG);
        assert!(!person.finds(&first(words::LOST)));
        let resident = person.resident;
        let began = Instant::now();
        quits(person.run(), resident);
        is_gone_in(resident, seconds(5));
        assert!(began.elapsed() <= seconds(2), "{:?}", began.elapsed());
        drop(person);
        place.unwish(fault);
        let person = place.open(&exe(), Some(true));
        person.waits_for(&first(words::LOST), LONG);
        person.presses(words::DISMISS);
        person.waits_without(&first(words::LOST), LONG);
        waits_for_kept(&place, "run.json", "\"lost\": null");
    }
}

fn files(place: &Place, folder: &str) -> Vec<(std::ffi::OsString, Vec<u8>)> {
    let all = std::fs::read_dir(place.data(folder)).unwrap();
    let mut all: Vec<_> = all
        .map(|e| e.unwrap())
        .map(|e| (e.file_name(), std::fs::read(e.path()).unwrap()))
        .collect();
    all.sort();
    all
}

/// Something was recorded, with a copy of it, and one of its files is not as it was written.
fn is_damaged(place: &Place) {
    place.has_agreed("Recording");
    types(place);
    let mut person = place.open(&exe(), Some(true));
    until("a copy", LONG, || {
        let copies = std::fs::read_dir(place.data("copies")).ok()?;
        let names = copies.filter_map(|e| e.ok()?.file_name().into_string().ok());
        names.filter(|n| n == "copy-1.dat").count().checked_sub(1)
    });
    place.unwish("types");
    let resident = person.resident;
    quits(person.run(), resident);
    drop(person);
    let (name, mut bytes) = files(place, "stats").pop().unwrap();
    let half = bytes.len() / 2;
    bytes[half] ^= 1;
    std::fs::write(place.data("stats").join(name), bytes).unwrap();
}

/// AS-REQ-218, 219: nothing is written over, and the person goes on with a copy.
#[test]
fn what_is_damaged_is_kept_and_a_copy_goes_on() {
    let place = Place::new("damaged");
    is_damaged(&place);
    let files = |folder| files(&place, folder);
    let before = files("stats");
    let person = place.open(&exe(), Some(true));
    person.waits_for(&words::STATS_DAMAGED.text(), LONG);
    person.waits_for(&is(State::Unable), LONG);
    pause(1000);
    assert_eq!(files("stats"), before);
    person.presses(words::USE_COPY);
    person.answers(words::COPY_ASK, words::COPY_CONFIRM);
    person.waits_for(&is(State::Recording), LONG);
    person.waits_for(&first(words::KEPT_AS), LONG);
    assert_eq!(files("kept-1"), before);
    assert!(saved_keys(&place).unwrap() > 0);
}

/// AS-REQ-216.
#[test]
fn a_clock_that_was_set_is_told_until_the_person_says_it_is_right() {
    let (place, person) = recording_with("clock", |place| place.wish("quick"));
    place.wish_with("clock", "31536000000");
    person.waits_for(&words::CLOCK_DOUBT.text(), LONG);
    assert!(person.finds(&is(State::Recording)));
    person.presses(words::CLOCK_RIGHT);
    person.waits_without(&words::CLOCK_DOUBT.text(), LONG);
}

/// AS-EDGE-101, 104: it says why, and has touched nothing.
#[test]
fn it_does_not_run_where_it_must_not() {
    for (wish, words) in [
        ("administrator", words::ELEVATED),
        ("rights-unknown", words::RIGHTS_UNKNOWN),
        ("old-windows", words::TOO_OLD),
    ] {
        let place = Place::new(wish);
        place.wish(wish);
        let mut run = place.launch(&exe(), Some(true));
        let _ = run.offer(|h| h.open(None), Duration::from_millis(300));
        told_and_closed(run, words);
        assert!(!place.data("").exists(), "{wish}");
    }
}

/// AS-REQ-107, C3: all of it is gone in time, from wherever that is asked for.
#[test]
fn it_ends_in_time() {
    for way in [
        "menu",
        "window",
        "FinalTools",
        "FinalTools without a window",
    ] {
        let (place, mut person) = recording("ends");
        let (resident, own) = (person.resident, person.pid);
        // It counts from when it is to end.
        let mut began = Instant::now();
        match way {
            "menu" => began = chooses(resident, 2),
            "window" => person.presses(words::END),
            "FinalTools" => quits(person.run(), resident),
            _ => {
                let mut run = person.leaves();
                is_in_the_background(resident);
                began = Instant::now();
                quits(&mut run, resident);
            }
        }
        is_gone_in(resident, seconds(5));
        is_gone_in(own, seconds(5));
        let took = began.elapsed();
        println!("{way}: {took:?}");
        // So long each may take for all of it: FinalTools ends by force what is there after two seconds.
        let limit = if way.starts_with("FinalTools") { 2 } else { 5 };
        assert!(took <= seconds(limit), "{way}: {took:?}");
        let by = if way.starts_with("FinalTools") {
            "\"Host\""
        } else {
            "\"Person\""
        };
        assert!(kept(&place, "run.json").contains(by), "{way}");
    }
}

/// AS-EDGE-108: Windows asks, and the process may be gone as soon as it has answered.
#[test]
fn the_end_of_the_session_is_kept() {
    let (place, person) = recording("session");
    let window = unseen_window(person.resident);
    let asks = |message| {
        let (w, l) = (WPARAM(0), LPARAM(0));
        // SAFETY: a message without pointers.
        let mut answer = 0;
        let to = Some(&raw mut answer);
        // SAFETY: a message without pointers, and the place of the answer outlives the call.
        let done = unsafe { SendMessageTimeoutW(window, message, w, l, SMTO_NORMAL, 5000, to) };
        assert_ne!(done.0, 0, "{}", std::io::Error::last_os_error());
        answer
    };
    // With any other answer Windows would not go on.
    assert_eq!(asks(WM_QUERYENDSESSION), 1);
    assert!(kept(&place, "run.json").contains("\"Session\""));
    // It was called off: it goes on, and what is broken off now is told.
    asks(WM_ENDSESSION);
    waits_until_it_goes_on(&place);
    assert!(person.finds(&is(State::Recording)));
}

/// C5, C11: the process of the window asks for itself, and where others may read what is kept nothing is.
#[test]
fn nothing_is_touched_where_it_may_not_be() {
    let place = Place::new("window-alone");
    place.has_agreed("Recording");
    place.wish("administrator");
    tells_and_goes(place.launch_window(&exe()), words::ELEVATED);
    assert_eq!(place.names(), ["state.json"]);

    let place = Place::new("open-to-all");
    place.put("notes.txt", b"somebody else's");
    let opened = std::process::Command::new("icacls")
        .arg(place.data(""))
        .args(["/grant", "*S-1-1-0:(OI)(CI)R"])
        .output()
        .unwrap();
    assert!(opened.status.success());
    let mut run = place.launch(&exe(), Some(true));
    let _ = run.offer(|h| h.open(None), Duration::from_millis(300));
    told_and_closed(run, words::NOT_OWN);
    assert_eq!(place.names(), ["notes.txt"]);

    // Nor by the process of the window alone, even where it is this program's.
    place.has_agreed("Recording");
    tells_and_goes(place.launch_window(&exe()), words::NOT_OWN);
    let mut names = place.names();
    names.sort();
    assert_eq!(names, ["notes.txt", "state.json"]);
}

/// The process of the window alone, which says why it does not go on.
fn tells_and_goes(mut alone: std::process::Child, why: Word) {
    let hello = ToWindow::Hello(Hello::default());
    write(alone.stdin.as_mut().unwrap(), &hello).unwrap();
    let message = until("the message", LONG, || windows(alone.id()).first().copied());
    assert!(is_message_of(message, why), "{}", message_of(message));
    // SAFETY: a message without pointers.
    unsafe { PostMessageW(Some(message), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
    is_gone_in(alone.id(), seconds(5));
    alone.wait().unwrap();
}

/// C5: with other rights than the usual ones all of the data stays, which is said, and FinalTools asks about the rest.
#[test]
fn nothing_is_deleted_with_other_rights() {
    for wish in ["administrator", "rights-unknown"] {
        let place = Place::new(&format!("removal-{wish}"));
        place.has_agreed("Recording");
        place.wish(wish);
        let before = place.read("state.json").unwrap();
        let mut run = place.launch(&exe(), None);
        run.tell(|h| h.removing());
        told_and_closed(run, words::REMOVE_KEEPS);
        assert_eq!(place.names(), ["state.json"]);
        assert_eq!(place.read("state.json").unwrap(), before);
    }
}

/// AS-REQ-103, 128: where what it records cannot be shown nobody is asked whether it may.
#[test]
fn without_the_first_page_nobody_can_agree() {
    let place = Place::new("first-breaks");
    place.wish("page-fails");
    let person = place.open(&exe(), Some(false));
    let failed = words::PAGE_FAILED.with(&[&words::OVERVIEW.text()]);
    person.waits_for(&failed, LONG);
    assert!(!person.can_press(words::START));
    place.unwish("page-fails");
    person.presses(words::RETRY);
    person.waits_for(&words::WELCOME_WHAT.text(), LONG);
    assert!(person.can_press(words::START));
    person.presses(words::START);
    person.waits_for(&is(State::Recording), LONG);
}

/// AS-REQ-108, C2: FinalTools starts it with itself. It stays only where the person has said so, and has no window.
#[test]
fn it_starts_with_finaltools_only_where_that_was_chosen() {
    let goes = |place: &Place| {
        let run = place.launch(&exe(), Some(true));
        let process = run.pid();
        let end = Instant::now() + seconds(6);
        while is_there(process) {
            assert!(windows(process).is_empty(), "nobody asked for a window");
            assert!(Instant::now() < end, "it is still there");
            pause(20);
        }
    };
    let place = Place::new("with-host");
    goes(&place);
    assert!(!place.data("").exists());
    // Agreed, but not chosen.
    place.has_agreed("Recording");
    goes(&place);
    starts_with_finaltools(&place);
    for state in ["Recording", "Paused"] {
        place.has_agreed(state);
        let mut run = place.launch(&exe(), Some(true));
        let process = run.pid();
        pause(2500);
        is_in_the_background(process);
        waits_until_it_goes_on(&place);
        quits(&mut run, process);
    }
    // FinalTools was started once more in the same sign-in, as by its update: what was running goes on.
    place.put(
        "settings.json",
        br#"{"version":1,"appearance":"System","with_host":false}"#,
    );
    let run = place.launch(&exe(), Some(true));
    let process = run.pid();
    pause(2500);
    is_in_the_background(process);
    // The person ends it, and it does not come back with the next one.
    chooses(process, 2);
    is_gone_in(process, seconds(5));
    drop(run);
    goes(&place);
    // Nor what ran in another sign-in.
    let mut person = place.open(&exe(), Some(true));
    let resident = person.resident;
    quits(person.run(), resident);
    place.wish_with("login", "another");
    goes(&place);
}

/// AS-REQ-128: one page that breaks leaves the others and the recording alone.
#[test]
fn a_page_that_breaks_breaks_nothing_else() {
    let (place, person) = recording("breaks");
    person.presses(words::SETTINGS);
    person.waits_for(&words::LOG_WHAT.text(), LONG);
    place.wish("page-fails");
    person.presses(words::ABOUT);
    let failed = words::PAGE_FAILED.with(&[&words::ABOUT.text()]);
    person.waits_for(&failed, LONG);
    assert!(person.finds(&is(State::Recording)));
    place.unwish("page-fails");
    person.presses(words::PRIVACY);
    person.waits_for(&words::WHO_CAN_READ_WHAT.text(), LONG);
    person.presses(words::ABOUT);
    person.waits_for(&failed, LONG);
    person.presses(words::RETRY);
    person.waits_for(&words::RIGHTS_WHAT.text(), LONG);
}

/// The words there are in the log.
const LOG_WORDS: &[&str] = &[
    "Z", "badly", "before", "by", "code", "ended", "failed", "file", "force", "is", "kept", "line",
    "n", "not", "page", "panic", "problem", "saved", "started", "state", "there", "trial",
    "version", "window", "written",
];

/// Everything that is kept is a number or a word that this program itself gives, whatever the account and the computer are
/// called, and has nothing of what was `said`.
fn has_only_its_own(place: &Place, said: &str) {
    let files = place.all_files();
    assert!(!files.is_empty());
    for file in files {
        let name = file.file_name().unwrap().to_str().unwrap();
        // Nobody else may open it, and nothing is in it.
        if name == "stats.lock" {
            continue;
        }
        if name.ends_with(".dat") {
            let bytes = std::fs::read(&file).unwrap();
            assert!(!String::from_utf8_lossy(&bytes).contains(said), "{name}");
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains(said), "{name}");
        if name.ends_with(".txt") {
            let other = text.lines().find(|l| !is_line(l));
            assert_eq!(other, None, "{name}");
            // And by what this test knows itself: besides numbers there are these words, and no others.
            let words = text.split(|c: char| !c.is_alphabetic());
            let other = words.filter(|w| !w.is_empty()).find(|w| {
                let is_filler = w.len() == 200 && w.bytes().all(|b| b == b'x');
                !is_filler && !LOG_WORDS.contains(w)
            });
            assert_eq!(other, None, "{name}");
            continue;
        }
        let content: serde_json::Value = serde_json::from_str(&text).unwrap();
        for (of, value) in content.as_object().unwrap() {
            assert!(is_expected(name, of, value), "{name}: {of} {value}");
        }
    }
}

/// What each file may have, by the name it is under. Every other name is a mistake.
fn is_expected(file: &str, name: &str, value: &serde_json::Value) -> bool {
    let is_one_of = |all: &[&str]| value.as_str().is_some_and(|w| all.contains(&w));
    let is_number_or_none = value.is_null() || value.is_i64();
    // All of an object, by what is in it.
    let holds = |all: &[(&str, bool)]| {
        let of = value.as_object();
        of.is_some_and(|of| {
            of.len() == all.len() && all.iter().all(|(n, is)| *is && of.contains_key(*n))
        })
    };
    let of = |inner: &str| &value[inner];
    match (file, name) {
        (_, "version") => value == 1,
        ("state.json", "state") => is_one_of(&["Recording"]),
        ("state.json", "told_staying" | "asked_to_stay" | "had_stats") => value.is_boolean(),
        ("state.json", "told_not_saved") => is_number_or_none,
        ("settings.json", "appearance") => is_one_of(&["System"]),
        ("settings.json", "with_host") => value.is_boolean(),
        ("run.json", "login") => value.as_str().is_some_and(|w| {
            let parts: Vec<_> = w.split('-').collect();
            parts.len() == 3 && parts.iter().all(|n| u64::from_str_radix(n, 16).is_ok())
        }),
        ("run.json", "alive") => value.is_i64(),
        ("run.json", "ended") => value.is_null() || is_one_of(&["Person", "Host", "Session"]),
        ("run.json", "recorded" | "paused") => value.is_boolean(),
        ("run.json", "broken") => {
            value.is_null()
                || holds(&[
                    ("from", of("from").is_null() || of("from").is_i64()),
                    ("to", of("to").is_i64()),
                    ("recorded", of("recorded").is_boolean()),
                ])
        }
        ("run.json", "lost") => value.is_null(),
        // Nothing was the matter.
        ("run.json", "told") => value.as_array().is_some_and(Vec::is_empty),
        ("window.json", "area") => {
            holds(&["x", "y", "width", "height"].map(|n| (n, of(n).is_number())))
        }
        ("window.json", "maximized") => value.is_boolean(),
        ("window.json", "page") => is_one_of(&["page-overview", "page-settings"]),
        _ => false,
    }
}

/// AS-REQ-125 to 127, AS-SAFE-03, 05, 09: 10 MB at most, cleared on request, and nothing in it that anybody typed or has.
#[test]
fn the_log_is_short_and_says_nothing_of_the_person() {
    let (place, person) = recording("log");
    place.wish("clipboard");
    let secret = "a-secret-7f3a9c52";
    place.wish_with("breaks", secret);
    let logs = || -> Vec<PathBuf> {
        let all = place.all_files().into_iter();
        all.filter(|f| f.parent().unwrap().ends_with("log"))
            .collect()
    };
    // Before so much comes that the first of it goes.
    until("the last mistake", LONG, || {
        let text = std::fs::read_to_string(logs().first()?).ok()?;
        text.contains("window-ended-by-force").then_some(())
    });
    let text = std::fs::read_to_string(&logs()[0]).unwrap();
    assert!(text.contains("panic file="), "{text}");
    has_only_its_own(&place, secret);
    place.wish("flood");
    until("20 MB", seconds(60), || {
        (!place.said("flood-done.txt").is_empty()).then_some(())
    });
    until("the last of it", seconds(60), || {
        let last = logs().into_iter().max()?;
        let text = std::fs::read_to_string(last).ok()?;
        text.contains("trial n=79999 ").then_some(())
    });
    let size: u64 = logs().iter().map(|f| f.metadata().unwrap().len()).sum();
    println!("{size} bytes of log");
    assert!(size > 7_000_000 && size <= 10_000_000, "{size}");
    has_only_its_own(&place, secret);
    person.presses(words::SETTINGS);
    person.presses(words::INFO_COPY);
    person.waits_for(&words::INFO_ASK.text(), LONG);
    let shown = person.things();
    let shown = shown.iter().find(|t| t.name == *words::INFO_TEXT.text());
    let shown = shown.unwrap().value.clone();
    assert!(place.said("copied.txt").is_empty());
    person.answers(words::INFO_ASK, words::COPY);
    person.waits_for(&words::INFO_COPIED.text(), LONG);
    let lines: Vec<_> = shown.lines().map(str::to_owned).collect();
    assert_eq!(place.said("copied.txt"), lines);

    let read = || {
        logs()
            .into_iter()
            .map(|f| (f.clone(), std::fs::read(f).unwrap()))
    };
    let before: Vec<_> = read().collect();
    person.presses(words::LOG_CLEAR);
    person.answers(words::LOG_ASK, words::CANCEL);
    let after: HashMap<_, _> = read().collect();
    for (file, was) in before {
        let is = after.get(&file).expect("each is there");
        assert!(is.starts_with(&was), "{file:?}");
    }
    person.presses(words::LOG_CLEAR);
    person.answers(words::LOG_ASK, words::LOG_CONFIRM);
    person.waits_for(&words::LOG_CLEARED.text(), LONG);
    let size: u64 = logs().iter().map(|f| f.metadata().unwrap().len()).sum();
    assert!(size < 2000, "{size}");
    assert!(kept(&place, "state.json").contains("\"Recording\""));
}

/// AS-REQ-134, AS-EDGE-113: what is kept and what is not, and that it asks again when it comes back.
#[test]
fn the_data_goes_or_stays_as_the_person_says() {
    let place = Place::new("removal");
    place.has_agreed("Recording");
    let asks = || {
        let mut run = place.launch(&exe(), None);
        run.tell(|h| h.removing());
        let person = Person::at(run);
        person.waits_for(&words::REMOVE_DATA.text(), LONG);
        pause(900);
        person
    };
    let answer = |mut person: Person| {
        let is_answer = |a: &Action| matches!(a, Action::Removal { .. });
        let Action::Removal { go } = person.run().wait(LONG, is_answer) else {
            unreachable!()
        };
        go
    };
    let person = asks();
    person.presses(words::CANCEL);
    assert!(!answer(person));
    let person = asks();
    person.presses(words::REMOVE);
    assert!(answer(person));
    assert!(kept(&place, "state.json").contains("\"Recording\""));
    // Installed again with the data that stayed: it says what it records before it does.
    place.is_installed_anew();
    let person = place.open(&exe(), Some(true));
    person.waits_for(&words::WELCOME.text(), LONG);
    person.waits_for(&is(State::NotStarted), LONG);
    person.closes();
    place.put("notes.txt", b"somebody else's");

    let person = asks();
    person.presses(words::REMOVE_DELETE);
    person.presses(words::REMOVE_GOES_ON);
    person.waits_for(&words::REMOVE_SURE.text(), LONG);
    pause(900);
    assert!(place.data("state.json").exists());
    person.presses(words::REMOVE_SURE_YES);
    person.waits_for("notes.txt", LONG);
    person.presses(words::DONE);
    assert!(answer(person));
    assert_eq!(place.names(), ["notes.txt"]);
}

/// AS-EDGE-106: the taskbar is made anew without the icons that were in it. That is not done here, as it closes each folder the
/// person has open: the icon is taken away, and the program hears what Windows would say.
#[test]
fn the_icon_comes_back_with_the_taskbar() {
    // SAFETY: the text is written here.
    if unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.is_err() {
        return println!("there is no taskbar on this desktop");
    }
    let (_place, person) = recording("taskbar");
    let window = unseen_window(person.resident);
    let is_shown = || {
        let icon = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: window,
            uID: 1,
            ..Default::default()
        };
        // SAFETY: the structure says its length and outlives the call.
        unsafe { Shell_NotifyIconGetRect(&icon) }.is_ok()
    };
    until("the icon", LONG, || is_shown().then_some(()));
    let data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        ..Default::default()
    };
    // SAFETY: the structure says its length and outlives the call; the text is written here, and the message has no pointers.
    unsafe {
        assert!(Shell_NotifyIconW(NIM_DELETE, &data).as_bool());
        assert!(!is_shown());
        let made = RegisterWindowMessageW(w!("TaskbarCreated"));
        PostMessageW(Some(window), made, WPARAM(0), LPARAM(0)).unwrap();
    }
    let began = Instant::now();
    until("the icon again", seconds(10), || is_shown().then_some(()));
    println!("the icon came back after {:?}", began.elapsed());
    assert!(person.finds(&is(State::Recording)));
}

/// AS-EDGE-107, AS-SAFE-17: without an icon the window takes its place after half a minute, and closing it ends nothing.
#[test]
fn without_an_icon_there_is_a_window() {
    let place = Place::new("no-icon");
    place.has_agreed("Recording");
    place.wish("icon-fails");
    let person = place.open(&exe(), Some(true));
    let resident = person.resident;
    let run = person.leaves();
    is_in_the_background(resident);
    let began = Instant::now();
    until("the window", seconds(45), || {
        windows(resident).first().copied()
    });
    println!("the window came {:?} after the other went", began.elapsed());
    let person = Person::at(run);
    person.waits_for(&words::NO_ICON.text(), LONG);
    person.post(WM_CLOSE, 0, 0);
    // SAFETY: a call by value.
    let is_small = || unsafe { IsIconic(person.window) }.as_bool();
    until("it is only small", seconds(5), || is_small().then_some(()));
    assert!(is_there(resident) && person.is_there());
    place.unwish("icon-fails");
}

/// Twenty of them in a row, which says how long a person waits (AS-REQ-102). `AS_EXE` is to be a release build for that.
#[test]
#[ignore = "for a release build, by itself"]
fn how_long_a_start_takes() {
    let (place, mut person) = recording("starts");
    let resident = person.resident;
    quits(person.run(), resident);
    drop(person);
    let mut all = Vec::new();
    for n in 1..=21 {
        let began = activity_stats::trial::now();
        let mut person = place.open(&exe(), Some(true));
        let ready = until("ready", LONG, || place.said("ready.txt").get(n).cloned());
        all.push((ready.parse::<u128>().unwrap() - began) / 1000);
        let resident = person.resident;
        quits(person.run(), resident);
    }
    let first = all.remove(0);
    all.sort();
    println!("the first {first} ms, then {all:?}");
    println!("half of them in {} ms, all in {} ms", all[10], all[19]);
}

/// What it needs without a window and with one (AS-REQ-130). `AS_SECONDS` is how long each is looked at.
#[test]
#[ignore = "for a release build, by itself"]
fn what_it_needs() {
    let (place, person) = recording("needs");
    place.wish("quiet");
    let long = std::env::var("AS_SECONDS").ok();
    let long = seconds(long.and_then(|s| s.parse().ok()).unwrap_or(25));
    let resident = person.resident;
    let seats = std::thread::available_parallelism().unwrap().get() as f64;
    let share = |before: Duration, after: Duration, began: Instant| {
        (after - before).as_secs_f64() / began.elapsed().as_secs_f64() / seats * 100.
    };
    let own = person.pid;
    let both = || processor_time(resident) + processor_time(own);
    let (before, began) = (both(), Instant::now());
    pause(long.as_millis() as u64);
    println!(
        "with a window: {:.3} %, {:.1} MB and {:.1} MB",
        share(before, both(), began),
        private_working_set(own),
        private_working_set(resident),
    );
    let mut run = person.leaves();
    is_in_the_background(resident);
    let (before, began) = (processor_time(resident), Instant::now());
    pause(long.as_millis() as u64);
    println!(
        "without one: {:.4} %, {:.1} MB",
        share(before, processor_time(resident), began),
        private_working_set(resident)
    );
    quits(&mut run, resident);
}

/// Pictures of every page in the folder `AS_PICTURES`, as Windows may be set.
#[test]
#[ignore = "makes pictures"]
fn pictures() {
    let to = PathBuf::from(std::env::var_os("AS_PICTURES").expect("a folder"));
    for look in ["light", "dark", "contrast", "text-200", "pseudo"] {
        let place = Place::new(&format!("pictures-{look}"));
        place.wish("quiet");
        if look != "light" {
            place.wish(look);
        }
        let take = |person: &Person, name: &str| {
            pause(350);
            picture(person.window, &to.join(format!("{look}-{name}.bmp")));
        };
        let person = place.open(&exe(), Some(false));
        take(&person, "welcome");
        drop(person);
        if look == "pseudo" {
            continue;
        }
        place.has_agreed("Recording");
        place.put("settings.json", b"broken");
        place.wish("sample");
        let person = place.open(&exe(), Some(false));
        person.waits_for(&words::UNHEARD.text(), LONG);
        take(&person, "overview");
        for (page, name) in [
            (words::SETTINGS, "settings"),
            (words::PRIVACY, "privacy"),
            (words::ABOUT, "about"),
        ] {
            person.presses(page);
            take(&person, name);
        }
        person.presses(words::SETTINGS);
        person.presses(words::INFO_COPY);
        person.waits_for(&words::INFO_ASK.text(), LONG);
        take(&person, "question");
        drop(person);
        let mut run = place.launch(&exe(), None);
        run.tell(|h| h.removing());
        let person = Person::at(run);
        take(&person, "removal");
        drop(person);

        let place = Place::new(&format!("pictures-of-stats-{look}"));
        is_damaged(&place);
        if look != "light" {
            place.wish(look);
        }
        let person = place.open(&exe(), Some(true));
        person.waits_for(&words::STATS_DAMAGED.text(), LONG);
        take(&person, "damaged");
        person.presses(words::USE_COPY);
        person.waits_for(&words::COPY_ASK.text(), LONG);
        take(&person, "copies");
        person.answers(words::COPY_ASK, words::COPY_CONFIRM);
        person.waits_for(&is(State::Recording), LONG);
        place.wish("types");
        place.wish("stats-full");
        person.waits_for(&words::STATS_NOT_SAVED.text(), LONG);
        take(&person, "not-saved");
        person.presses(words::END);
        person.waits_for(&words::LEAVE_ASK.text(), LONG);
        take(&person, "leave");
    }
}
