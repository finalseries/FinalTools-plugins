//! The program without its window (09), as the person and FinalTools have it: what is left when the window is closed, how
//! it comes back, and that nothing is left that there is no way to. FinalTools is played here, and answers as it does.
//!
//! These run on a desktop without a taskbar as well: whether there is an icon, and what is done with a real press on it or
//! on the keys, is in `taskbar.rs`.
#![cfg(all(windows, feature = "trial"))]

mod person;

use std::path::Path;
use std::time::{Duration, Instant};

use ft_plugin_run::host::Action;
use ft_plugin_run::Run;
use person::unseen::*;
use person::{pause, private_working_set, processor_time, window_process, windows};
use person::{Person, Place, LONG};
use serde_json::json;
use system_monitor::words::{self, Word};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn exe() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_system-monitor-plugin"))
}

fn t(word: Word) -> String {
    word.text().to_string()
}

fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn opened(place: &Place, stays: bool) -> Person {
    let mut run = place.launch_with(exe(), Some(stays));
    run.tell(|h| h.open(None));
    let person = Person::at(run);
    person.stays_back();
    person
}

fn back(run: Run) -> Person {
    let person = Person::at(run);
    person.stays_back();
    person
}

/// The tests that take the combination take turns: there is one for the whole computer.
fn alone() -> impl Drop {
    struct Alone(HANDLE);
    impl Drop for Alone {
        fn drop(&mut self) {
            // SAFETY: this thread has it, and closes it once.
            unsafe {
                let _ = ReleaseMutex(self.0);
                let _ = CloseHandle(self.0);
            }
        }
    }
    // SAFETY: the name is written here.
    unsafe {
        let all = CreateMutexW(None, false, w!("Local\\system-monitor-test-keys")).unwrap();
        WaitForSingleObject(all, INFINITE);
        Alone(all)
    }
}

/// SM-REQ-906, 907, 909: nothing of the window is left, and it is there again within a second whichever way it is asked for.
#[test]
fn it_stays_and_comes_back_each_way() {
    let place = Place::new("ways");
    let mut person = opened(&place, true);
    let resident = person.resident;
    person.presses(&t(words::PROCESSES));
    for way in ["icon", "menu", "keys", "again", "FinalTools"] {
        person.is_the_active_one();
        person.searches(&t(words::SEARCH), "7f3a9c52");
        let mut run = person.leaves();
        run.wait(seconds(3), |a| *a == Action::Close);
        is_in_the_background(resident);
        pause(1200);
        is_in_the_background(resident);
        let began = Instant::now();
        match way {
            "icon" => presses_icon(resident),
            "menu" => chooses(resident, 0),
            "keys" => posts(resident, WM_HOTKEY, 1, 0),
            "again" => {
                let mut other = place.launch_with(exe(), Some(true));
                other.tell_last(|h| h.open(None), seconds(5));
            }
            _ => drop(run.tell(|h| h.open(None))),
        }
        person = back(run);
        // It is at the same page, and that can be used.
        person.waits_for(&t(words::SEARCH), LONG);
        let took = began.elapsed();
        println!("{way}: {took:?}");
        assert!(took < seconds(1), "{way}: {took:?}");
        assert_eq!(windows(resident).len(), 1);
        let all = person.things();
        let field = all.iter().find(|x| x.name == t(words::SEARCH)).unwrap();
        assert_eq!(field.value, "", "nothing is looked for");
    }
    // One that is open is only brought to the front.
    let own = person.pid;
    presses_icon(resident);
    pause(800);
    assert_eq!(window_process(resident), Some(own));
    assert_eq!(windows(resident).len(), 1);
    quits(person.run(), resident);
}

/// SM-REQ-908, with the keys on as well. `SM_MINUTES` is how long, ten if that is not said.
#[test]
#[ignore = "takes ten minutes"]
fn in_the_background_it_reads_nothing_and_needs_next_to_nothing() {
    let _alone = alone();
    let minutes = std::env::var("SM_MINUTES").ok();
    let minutes = minutes.and_then(|m| m.parse().ok()).unwrap_or(10);
    let place = Place::new("cost");
    place.wish("reads");
    let person = opened(&place, true);
    let resident = person.resident;
    // Each of them reads something of its own.
    for page in [
        words::PROCESSES,
        words::PERFORMANCE,
        words::STARTUP,
        words::SERVICES,
        words::LINKS,
    ] {
        person.presses(&t(page));
        pause(2500);
    }
    person.presses(&t(words::SETTINGS));
    person.presses(&t(words::SHORTCUT));
    chooses_rare(&person);
    person.waits_for(&words::SHORTCUT_DONE.with(&[RARE_NAME]), LONG);
    pause(1500);
    let mut run = person.leaves();
    is_in_the_background(resident);
    let read = place.said("reads.txt").len();
    assert!(read > 5);
    let (used, began) = (processor_time(resident), Instant::now());
    let mut most: f64 = 0.;
    while began.elapsed() < seconds(minutes * 60) {
        pause(5000);
        most = most.max(private_working_set(resident));
        assert_eq!(windows(resident).len(), 0);
    }
    let used = processor_time(resident) - used;
    let seats = std::thread::available_parallelism().unwrap().get() as f64;
    let share = used.as_secs_f64() / began.elapsed().as_secs_f64() / seats * 100.;
    println!(
        "{minutes} minutes: {used:?} of processor time, {share:.4} % of the computer, {most:.1} MB"
    );
    assert!(share <= 0.5 && most <= 200.);
    assert_eq!(place.said("reads.txt").len(), read, "something was read");
    quits(&mut run, resident);
}

/// SM-REQ-905, 902: what is shown is what FinalTools says. Off again, the program ends with its window.
#[test]
fn it_is_turned_on_and_off() {
    let place = Place::new("switch");
    let mut person = opened(&place, false);
    let resident = person.resident;
    person.presses(&t(words::SETTINGS));
    let is = |word: Word| words::NOW_IS.with(&[&word.text()]).to_string();
    person.waits_for(&is(words::OFF), LONG);
    person.presses(&t(words::BACKGROUND));
    // Until it is said, it is only asked for.
    person.waits_for(&is(words::BACKGROUND_ASKED), LONG);
    assert!(answers(person.run()));
    person.waits_without(&is(words::BACKGROUND_ASKED), seconds(2));
    let mut run = person.leaves();
    is_in_the_background(resident);
    run.wait(seconds(3), |a| *a == Action::Close);
    presses_icon(resident);
    let mut person = back(run);
    person.presses(&t(words::BACKGROUND));
    assert!(!answers(person.run()));
    person.waits_for(&is(words::OFF), seconds(2));
    // FinalTools does not answer: nothing is said to be so.
    person.presses(&t(words::BACKGROUND));
    person.waits_for(&t(words::BACKGROUND_NOT_DONE), seconds(5));
    let took = person.closes();
    assert!(took < seconds(5), "{took:?}");
}

/// SM-EDGE-912, both parts.
#[test]
fn twenty_times_leave_what_was_done_last() {
    let place = Place::new("twenty");
    let mut person = opened(&place, true);
    let resident = person.resident;
    person.presses(&t(words::SETTINGS));
    for _ in 0..20 {
        person.presses(&t(words::BACKGROUND));
        answers(person.run());
    }
    pause(5000);
    assert!(
        person.finds(&words::NOW_IS.with(&[&words::BACKGROUND_COMING.text()]))
            || person.finds(&words::NOW_IS.with(&[&words::ON.text()]))
    );
    let run = person.leaves();
    for n in 0..20 {
        presses_icon(resident);
        pause(250);
        for window in windows(resident) {
            // SAFETY: a message without pointers.
            let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        pause(if n % 2 == 0 { 0 } else { 250 });
    }
    presses_icon(resident);
    pause(5000);
    assert_eq!(windows(resident).len(), 1);
    let mut person = back(run);
    quits(person.run(), resident);
}

/// SM-EDGE-903, SM-REQ-113: nobody starts it again, and whoever opens it next is told.
#[test]
fn an_end_by_force_leaves_nothing_and_is_told_later() {
    let place = Place::new("forced");
    let ended = t(words::ENDED_BADLY);
    // Without a window.
    let person = opened(&place, true);
    let resident = person.resident;
    let run = person.leaves();
    is_in_the_background(resident);
    kills(resident);
    is_gone_in(resident, seconds(5));
    drop(run);
    pause(1000);
    let person = opened(&place, true);
    person.waits_for(&ended, LONG);
    // With one: that does not go on alone.
    let (resident, own) = (person.resident, person.pid);
    kills(resident);
    is_gone_in(own, seconds(5));
    drop(person);
    // Only the window: the rest is there, and no other window comes by itself.
    let person = opened(&place, true);
    person.waits_for(&ended, LONG);
    let resident = person.resident;
    kills(person.pid);
    is_gone_in(person.pid, seconds(5));
    pause(2000);
    is_in_the_background(resident);
    presses_icon(resident);
    let run = person.takes_run();
    let mut person = back(run);
    person.waits_for(&ended, LONG);
    quits(person.run(), resident);
    // And nothing is told of one that ended well.
    let person = opened(&place, false);
    pause(500);
    assert!(!person.finds(&ended));
    person.closes();
}

/// SM-REQ-921 as C6 has it: with FinalTools' start there is no window, and where it may not stay it is not there.
#[test]
fn finaltools_starts_it_without_a_window() {
    let place = Place::new("signed-in");
    let run = place.launch_with(exe(), Some(true));
    let resident = run.pid();
    for _ in 0..30 {
        assert!(windows(resident).is_empty() && is_there(resident));
        pause(100);
    }
    // It is the one there is.
    let mut other = place.launch_with(exe(), Some(true));
    other.tell_last(|h| h.open(None), seconds(5));
    let mut person = back(run);
    quits(person.run(), resident);

    // Once more beside one that runs: nothing changes (SM-REQ-922).
    let mut person = opened(&place, true);
    let own = person.pid;
    let other = place.launch_with(exe(), Some(true));
    is_gone_in(other.pid(), seconds(5));
    assert_eq!(window_process(person.resident), Some(own));
    let resident = person.resident;
    quits(person.run(), resident);

    for wish in ["administrator", "read-fails"] {
        place.wish(wish);
        let run = place.launch_with(exe(), Some(true));
        let resident = run.pid();
        let end = Instant::now() + seconds(8);
        while is_there(resident) {
            assert!(windows(resident).is_empty(), "{wish}");
            assert!(Instant::now() < end, "{wish}");
            pause(20);
        }
        place.unwish(wish);
    }
    // The settings are of a later version.
    let later = json!({"format": 99, "saved": 1, "items": {}}).to_string();
    place.put("settings.json", later.as_bytes());
    let run = place.launch_with(exe(), Some(true));
    is_gone_in(run.pid(), seconds(8));
    assert_eq!(place.read("settings.json").unwrap(), later.as_bytes());
}

/// SM-REQ-923, 924.
#[test]
fn an_administrators_ends_with_its_window() {
    let place = Place::new("administrator-stays");
    place.wish("administrator");
    for _ in 0..3 {
        let person = opened(&place, true);
        person.waits_for(&t(words::ADMINISTRATOR_ENDS), LONG);
        person.presses(&t(words::SETTINGS));
        let is = words::NOW_IS.with(&[&words::BACKGROUND_ADMINISTRATOR.text()]);
        person.waits_for(&is, LONG);
        let took = person.closes();
        assert!(took < seconds(5), "{took:?}");
    }
}

/// SM-REQ-910, 911: from the menu, with a window and without, and what cannot be kept is asked about first.
#[test]
fn the_menu_leads_to_the_settings_and_ends_all_of_it() {
    let place = Place::new("menu");
    let person = opened(&place, true);
    let resident = person.resident;
    person.presses(&t(words::PROCESSES));
    let run = person.leaves();
    is_in_the_background(resident);
    chooses(resident, 1);
    let person = back(run);
    person.waits_for(&t(words::BACKGROUND_WHAT), LONG);
    person.presses(&t(words::PROCESSES));
    person.waits_without(&t(words::BACKGROUND_WHAT), LONG);
    chooses(resident, 1);
    person.waits_for(&t(words::BACKGROUND_WHAT), LONG);
    // With its window.
    chooses(resident, 2);
    is_gone_in(resident, seconds(5));
    is_gone_in(person.pid, seconds(1));
    drop(person);
    // Without one.
    let person = opened(&place, true);
    let resident = person.resident;
    let run = person.leaves();
    is_in_the_background(resident);
    chooses(resident, 2);
    is_gone_in(resident, seconds(5));
    drop(run);

    // Something cannot be kept.
    let person = opened(&place, true);
    let resident = person.resident;
    person.presses(&t(words::SETTINGS));
    place.wish("save-fails");
    person.presses(&t(words::APPEARANCE_DARK));
    person.waits_for(&t(words::UNSAVED), LONG);
    chooses(resident, 2);
    person.waits_for(&t(words::LEAVE), LONG);
    pause(6000);
    assert!(is_there(resident) && person.is_there(), "it waits");
    person.presses(&t(words::BACK));
    pause(5000);
    assert!(is_there(resident) && person.is_there(), "it goes on");
    chooses(resident, 2);
    person.waits_for(&t(words::LEAVE), LONG);
    pause(700);
    person.presses(&t(words::LEAVE));
    is_gone_in(resident, seconds(5));
}

/// SM-REQ-927, 930, 933, 934: Windows gives the keys to one program at a time.
#[test]
fn the_keys_are_had_and_given_back() {
    let _alone = alone();
    assert!(is_free(), "another program has {RARE_NAME}");
    let place = Place::new("keys");
    let mut person = opened(&place, true);
    let resident = person.resident;
    person.presses(&t(words::SETTINGS));
    person.presses(&t(words::SHORTCUT));
    chooses_rare(&person);
    person.waits_for(&words::SHORTCUT_DONE.with(&[RARE_NAME]), LONG);
    assert!(!is_free());
    // Without its window as well, and it is pressed there.
    pause(1500);
    let run = person.leaves();
    is_in_the_background(resident);
    pause(500);
    assert!(!is_free());
    presses_icon(resident);
    person = back(run);
    person.waits_for(&words::NOW_IS.with(&[RARE_NAME]), LONG);
    person.presses(&t(words::SHORTCUT));
    is_free_in_two_seconds();
    person.waits_for(&t(words::SHORTCUT_OFF), LONG);
    person.presses(&t(words::SHORTCUT));
    chooses_rare(&person);
    person.waits_for(&words::SHORTCUT_DONE.with(&[RARE_NAME]), LONG);
    pause(1500);
    // Ended by force.
    kills(resident);
    is_free_in_two_seconds();
    is_gone_in(person.pid, seconds(5));
    drop(person);

    // Another program was first.
    // SAFETY: calls by value, of this thread's.
    unsafe { RegisterHotKey(None, 8, RARE, VK_F11.0.into()).unwrap() };
    let mut person = opened(&place, true);
    let resident = person.resident;
    let lacks = words::SHORTCUT_UNUSABLE.with(&[RARE_NAME, &words::KEYS_TAKEN.text()]);
    let lacks = words::NOW_IS.with(&[&lacks]);
    person.waits_for(&lacks, LONG);
    person.presses(&t(words::RETRY));
    pause(500);
    person.waits_for(&lacks, LONG);
    // SAFETY: as above.
    unsafe { UnregisterHotKey(None, 8).unwrap() };
    person.presses(&t(words::RETRY));
    person.waits_for(&words::SHORTCUT_USABLE.with(&[RARE_NAME]), LONG);
    assert!(!is_free());
    // All of it ended.
    quits(person.run(), resident);
    is_free_in_two_seconds();
}
