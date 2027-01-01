//! The acceptance of 01 and 02 that needs a process, a window and files, with the program as it is built for tests:
//!
//!   cargo test -p system-monitor --features trial --test trial
//!   cargo test -p system-monitor --features trial --test trial -- --ignored   the ones that take minutes
#![cfg(windows)]

mod person;
mod sample;

use ft_plugin_run::host::{End, Record};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use person::{pause, unseen_window, until, windows, Place, LONG};
use serde_json::{json, Value};
use system_monitor::metrics::outside::Outside;
use system_monitor::words;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::*;

fn exe() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_system-monitor-plugin"))
}

fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn t(word: words::Word) -> String {
    word.text().to_string()
}

fn settings(appearance: &str, interval: u32) -> Vec<u8> {
    let all = json!({"format": 1, "saved": 1_700_000_000_000_i64,
        "items": {"appearance": appearance, "interval": interval}});
    all.to_string().into_bytes()
}

fn items(place: &Place) -> Value {
    let bytes = place.read("settings.json").expect("settings");
    serde_json::from_slice::<Value>(&bytes).expect("JSON")["items"].clone()
}

/// One for each process that runs, or was ended from outside, by its number and when it began.
fn runs(place: &Place) -> Vec<String> {
    let mut names = place.names();
    names.retain(|n| n.starts_with("running-"));
    names
}

fn marks(place: &Place) -> usize {
    runs(place).len()
}

#[test]
fn the_first_start_says_nothing_and_writes_no_settings() {
    let place = Place::new("first");
    let person = place.open(exe());
    pause(2000);
    let things = person.things();
    assert!(
        !things.iter().any(|t| t.name == words::NOTICES.text()),
        "{things:#?}"
    );
    assert_eq!(person.hears(), "");
    for page in [words::PRIVACY, words::ABOUT, words::SETTINGS] {
        person.presses(&t(page));
        // That one is no tab, and what is on its page is waited for below.
        if page == words::SETTINGS {
            break;
        }
        until("page", LONG, || {
            let things = person.things();
            things
                .iter()
                .any(|x| x.name == t(page) && x.chosen == Some(true))
                .then_some(())
        });
    }
    // The defaults, and what there is to choose from.
    person.waits_for(&t(words::APPEARANCE_SYSTEM), LONG);
    let things = person.things();
    let chosen: Vec<_> = things
        .iter()
        .filter(|t| t.kind == UIA_RadioButtonControlTypeId && t.chosen == Some(true))
        .map(|t| t.name.clone())
        .collect();
    let defaults = [
        words::APPEARANCE_SYSTEM,
        words::INTERVAL_1,
        words::VIEW_GROUPS,
        words::OF_PROCESSOR,
        words::FALLING,
        words::RANGE_1,
        words::EACH_ALL,
        words::SERVICE_DISPLAY,
        words::RISING,
        words::LINK_SPEED,
        words::FALLING,
        words::HISTORY_OFF,
        words::KEEP_30,
    ];
    assert_eq!(chosen, defaults.map(t));
    let groups: Vec<_> = things
        .iter()
        .filter(|t| t.about.contains(&*words::DEFAULT_IS.with(&[""])))
        .collect();
    assert_eq!(groups.len(), 14, "{things:#?}");
    assert_eq!(marks(&place), 2, "one of each process");
    assert!(person.closes() < seconds(5));
    assert_eq!(marks(&place), 0);
    assert!(place.read("settings.json").is_none() && place.read("window.json").is_some());
}

#[test]
fn every_control_says_what_it_is() {
    let place = Place::new("controls");
    let person = place.open(exe());
    for page in [
        words::PROCESSES,
        words::SETTINGS,
        words::PRIVACY,
        words::ABOUT,
    ] {
        person.presses(&t(page));
        pause(300);
        for thing in person.things() {
            let can_be_pressed = [
                UIA_ButtonControlTypeId,
                UIA_TabItemControlTypeId,
                UIA_RadioButtonControlTypeId,
            ];
            if can_be_pressed.contains(&thing.kind) {
                assert!(!thing.name.is_empty(), "{thing:?}");
                let has_state = thing.kind != UIA_ButtonControlTypeId;
                assert!(!has_state || thing.chosen.is_some(), "{thing:?}");
            }
        }
    }
    person.quits();
}

#[test]
fn an_end_from_outside_is_told_once_and_others_are_not() {
    let place = Place::new("ended");
    let person = place.open(exe());
    assert_eq!(marks(&place), 2, "one of each process");
    person.killed();
    let was = runs(&place);
    assert_eq!(was.len(), 1);
    // Another process would take that mark away and leave one of its own.
    for _ in 0..60 {
        assert_eq!(runs(&place), was, "it does not come back by itself");
        pause(50);
    }

    let person = place.open(exe());
    person.waits_for(&words::ENDED_BADLY.text(), seconds(5));
    person.waits_to_hear(&words::ENDED_BADLY.text(), seconds(5));
    // FinalTools has it end.
    person.quits();
    assert_eq!(marks(&place), 0);

    let person = place.open(exe());
    pause(500);
    assert!(!person.finds(&words::ENDED_BADLY.text()));
    // Windows has it end, and changes its mind (another program had it called off).
    let both = [person.window, unseen_window(person.resident)];
    // SAFETY: a message without pointers to a window that is there.
    let tells = |window, message| unsafe { SendMessageW(window, message, None, None).0 };
    for (n, window) in both.into_iter().enumerate() {
        let may = tells(window, WM_QUERYENDSESSION);
        assert_eq!(may, 1, "it does not stand in the way");
        assert_eq!(marks(&place), 1 - n, "all was done before the answer");
    }
    for window in both {
        tells(window, WM_ENDSESSION);
    }
    assert_eq!(marks(&place), 2, "it goes on");
    // And now it is the end: Windows does not wait after the answer.
    for window in both {
        tells(window, WM_QUERYENDSESSION);
    }
    person.killed();
    let person = place.open(exe());
    pause(500);
    assert!(!person.finds(&words::ENDED_BADLY.text()));
    person.quits();
}

#[test]
fn a_change_outlives_the_process_and_only_the_last_of_many_counts() {
    let place = Place::new("change");
    let person = place.open(exe());
    person.presses(&t(words::SETTINGS));
    person.presses(&t(words::INTERVAL_5));
    person.presses(&t(words::APPEARANCE_DARK));
    pause(2000);
    person.killed();
    assert_eq!(items(&place), json!({"appearance": "dark", "interval": 5}));

    let person = place.open(exe());
    person.presses(&t(words::SETTINGS));
    let began = Instant::now();
    for n in 0..100 {
        person.presses(&t([
            words::APPEARANCE_LIGHT,
            words::APPEARANCE_DARK,
            words::APPEARANCE_SYSTEM,
        ][n % 3]));
    }
    println!("100 changes in {:?}", began.elapsed());
    person.presses(&t(words::APPEARANCE_LIGHT));
    pause(2000);
    person.killed();
    assert_eq!(items(&place), json!({"appearance": "light", "interval": 5}));
}

/// SM-REQ-220, 221: a cancelled one changes nothing, a full disk neither, and what was confirmed outlives the process.
#[test]
fn a_reset_is_whole_or_not_at_all() {
    let place = Place::new("reset");
    let all = settings("dark", 5);
    place.put("settings.json", &all);
    let person = place.open(exe());
    person.presses(&t(words::SETTINGS));
    person.waits_for(&words::RESET_WHAT.text(), seconds(5));
    person.presses(&t(words::RESET));
    person.waits_for(&words::RESET_ASK_WHAT.text(), seconds(5));
    person.presses(&t(words::CANCEL));
    person.waits_without(&words::RESET_ASK_WHAT.text(), seconds(5));
    assert_eq!(place.read("settings.json").unwrap(), all);

    place.wish("save-fails");
    person.presses(&t(words::RESET));
    presses_in_question(&person, words::RESET);
    person.waits_for(
        &words::RESET_FAILED.with(&[&words::WHY_FULL.text()]),
        seconds(5),
    );
    assert_eq!(place.read("settings.json").unwrap(), all);

    place.unwish("save-fails");
    person.presses(&t(words::RESET));
    presses_in_question(&person, words::RESET);
    person.waits_for(&words::RESET_DONE.text(), seconds(5));
    person.killed();
    let (kept, person) = (items(&place), place.open(exe()));
    assert_eq!(kept["appearance"], "system");
    assert_eq!(kept["interval"], 1);
    person.quits();
}

/// SM-REQ-207, twenty times.
#[test]
fn ended_while_it_saves_the_settings_are_the_old_or_the_new() {
    let place = Place::new("torn");
    place.put("settings.json", &settings("dark", 2));
    // Not to be guessed, and to be found again in the output.
    let mut random = std::process::id();
    for n in 0..20 {
        let person = place.open(exe());
        person.presses(&t(words::SETTINGS));
        for choice in [
            words::APPEARANCE_LIGHT,
            words::APPEARANCE_SYSTEM,
            words::APPEARANCE_DARK,
        ] {
            person.presses(&t(choice));
        }
        random = random.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let after = Duration::from_micros(u64::from(random >> 16) % 20_000);
        person.presses(&t([words::APPEARANCE_LIGHT, words::APPEARANCE_DARK][n % 2]));
        std::thread::sleep(after);
        person.killed();
        let now = items(&place);
        let appearance = now["appearance"].as_str().unwrap();
        assert!(
            ["system", "light", "dark"].contains(&appearance),
            "{n}: {now}"
        );
        assert_eq!(now["interval"], 2, "{n}: {now}");
        println!("{n}: ended {after:?} after the last press, {appearance}");
    }
    let person = place.open(exe());
    pause(300);
    assert!(!person.finds(&t(words::USE_DEFAULTS)));
    person.quits();
}

#[test]
fn damaged_settings_are_told_and_not_touched() {
    let whole = settings("dark", 5);
    let long = [whole.as_slice(), &vec![b' '; 2 << 20]].concat();
    let noise: Vec<u8> = (0..4000_u32)
        .map(|n| (n.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    let samples = [
        ("empty", Vec::new()),
        ("zeros", vec![0; whole.len()]),
        ("half", whole[..whole.len() / 2].to_vec()),
        ("noise", noise),
        ("long", long),
    ];
    for (name, sample) in samples {
        let place = Place::new(&format!("damaged-{name}"));
        place.put("settings.json", &sample);
        place.put("settings.previous.json", &settings("light", 2));
        let mut person = place.open(exe());
        person.waits_for(&words::SETTINGS_BROKEN.text(), seconds(5));
        person.presses(&t(words::SETTINGS));
        person.waits_for(&words::LOCKED.text(), seconds(5));
        assert!(person.reacts_within(500), "{name}");
        assert!(person.run().memory() < 200 << 20, "{name}");
        person.presses(&t(words::PRIVACY));
        person.killed();
        assert_eq!(place.read("settings.json").unwrap(), sample, "{name}");

        // Told again the next time, and then there is a choice.
        let person = place.open(exe());
        person.waits_for(&words::SETTINGS_BROKEN.text(), seconds(5));
        let previous = t(words::USE_PREVIOUS).replace("{}）", "");
        let button = person
            .things()
            .into_iter()
            .find(|t| t.name.starts_with(&previous));
        person.presses(&button.expect("the one before").name);
        person.waits_for(r"kept\settings-000001.json", seconds(5));
        person.waits_without(&words::LOCKED.text(), seconds(5));
        person.closes();
        assert_eq!(
            items(&place),
            json!({"appearance": "light", "interval": 2}),
            "{name}"
        );
        assert_eq!(
            place.read("kept/settings-000001.json").unwrap(),
            sample,
            "{name}"
        );
    }
}

#[test]
fn one_value_that_cannot_be_used_leaves_the_rest() {
    let place = Place::new("invalid");
    let all =
        r#"{"format":1,"saved":5,"items":{"appearance":"dark","interval":"often","later":[1, 2]}}"#;
    place.put("settings.json", all.as_bytes());
    let person = place.open(exe());
    person.waits_for(&words::INVALID.with(&[&t(words::INTERVAL)]), seconds(5));
    person.presses(&t(words::SETTINGS));
    person.presses(&t(words::APPEARANCE_LIGHT));
    pause(1000);
    person.quits();
    let now = String::from_utf8(place.read("settings.json").unwrap()).unwrap();
    assert!(
        now.contains(r#""often""#) && now.contains("[1, 2]") && now.contains(r#""light""#),
        "{now}"
    );
}

#[test]
fn a_full_disk_is_told_and_asked_about_and_tried_again() {
    let place = Place::new("full");
    place.put("settings.json", &settings("system", 1));
    let before = place.read("settings.json");
    place.wish("save-fails");
    let person = place.open(exe());
    person.presses(&t(words::SETTINGS));
    pause(1800);
    person.hears();
    person.presses(&t(words::APPEARANCE_DARK));
    let told = words::NOT_SAVED.with(&[&words::WHY_FULL.text(), &words::APPEARANCE.text()]);
    person.waits_for(&told, seconds(5));
    person.waits_to_hear(&told, seconds(5));
    person.waits_for(&words::UNSAVED.text(), seconds(1));

    person.post(WM_CLOSE, 0, 0);
    person.waits_for(&words::LEAVE_ASK.text(), seconds(5));
    person.has_the_keyboard();
    person.waits_at(&words::BACK.text());
    person.key(0x0d);
    person.waits_without(&words::LEAVE_ASK.text(), seconds(5));
    assert!(person.is_there() && person.finds(&told));

    // Once there is room, trying again is enough.
    place.unwish("save-fails");
    person.presses(&t(words::RETRY));
    person.waits_without(&told, seconds(5));
    assert_eq!(items(&place)["appearance"], "dark");
    let saved = place.read("settings.json");
    assert_ne!(saved, before);

    // Given up.
    place.wish("save-fails");
    person.presses(&t(words::APPEARANCE_LIGHT));
    person.waits_for(&words::UNSAVED.text(), seconds(5));
    let closed = Instant::now();
    person.post(WM_CLOSE, 0, 0);
    person.waits_for(&words::LEAVE_ASK.text(), seconds(5));
    person.presses(&t(words::LEAVE));
    // On a busy computer it comes after the wait (src/shell/tests.rs has that by a clock).
    let is_early = closed.elapsed() < Duration::from_millis(500);
    pause(100);
    assert!(person.is_there() || !is_early);
    // The wait begins anew when another test's window takes the front.
    until("end", LONG, || {
        person.tries_to_press(&t(words::LEAVE));
        pause(600);
        (!person.is_there()).then_some(())
    });
    assert_eq!(place.read("settings.json"), saved);
    assert_eq!(marks(&place), 0);

    // There is room again by the time it is closed: nothing is asked.
    let person = place.open(exe());
    person.presses(&t(words::SETTINGS));
    person.presses(&t(words::APPEARANCE_LIGHT));
    person.waits_for(&words::UNSAVED.text(), seconds(5));
    place.unwish("save-fails");
    person.closes();
    assert_eq!(items(&place)["appearance"], "light");
}

#[test]
fn a_choice_that_cannot_be_kept_changes_nothing_and_the_oldest_of_four_goes_last() {
    let place = Place::new("kept");
    let kept = || -> Vec<String> {
        let all = std::fs::read_dir(place.data("kept")).map(|d| {
            d.map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect::<Vec<_>>()
        });
        let mut all = all.unwrap_or_default();
        all.sort();
        all
    };
    for n in 1..=4 {
        let sample = format!("broken {n}").into_bytes();
        place.put("settings.json", &sample);
        let fails = match n {
            1 => Some(("keep-fails", words::CHOICE_NOT_KEPT)),
            2 | 4 => Some(("save-fails", words::CHOICE_NOT_SAVED)),
            _ => None,
        };
        if let Some((fails, told)) = fails {
            place.wish(fails);
            let person = place.open(exe());
            if n == 4 {
                person.waits_for(
                    &words::WILL_DROP.with(&["settings-000001.json"]),
                    seconds(5),
                );
            }
            person.presses(&t(words::USE_DEFAULTS));
            person.waits_for(&told.with(&[&words::WHY_FULL.text()]), seconds(5));
            assert!(person.finds(&words::SETTINGS_BROKEN.text()));
            assert_eq!(place.read("settings.json").unwrap(), sample);
            if n == 4 {
                assert!(
                    kept().contains(&"settings-000001.json".to_owned()),
                    "{:?}",
                    kept()
                );
            }
            place.unwish(fails);
            person.quits();
        }
        let person = place.open(exe());
        person.presses(&t(words::USE_DEFAULTS));
        person.waits_without(&words::SETTINGS_BROKEN.text(), seconds(5));
        person.quits();
        assert_eq!(kept().len(), n.min(3), "{:?}", kept());
        let last = place.read(&format!("kept/settings-{n:06}.json"));
        assert_eq!(last.unwrap(), sample);
    }
    assert_eq!(kept(), [2, 3, 4].map(|n| format!("settings-{n:06}.json")));

    // Enter clears nothing; yes clears all.
    let settings = place.read("settings.json");
    let person = place.open(exe());
    person.presses(&t(words::SETTINGS));
    person.waits_for(r"kept\settings-000003.json", seconds(5));
    person.presses(&t(words::KEPT_CLEAR));
    person.waits_for(&words::KEPT_CLEAR_ASK.text(), seconds(5));
    pause(300);
    person.key(0x0d);
    person.waits_without(&words::KEPT_CLEAR_ASK.text(), seconds(5));
    assert_eq!(kept().len(), 3);
    person.presses(&t(words::KEPT_CLEAR));
    person.waits_for(&words::KEPT_CLEAR_ASK.text(), seconds(5));
    pause(600);
    presses_in_question(&person, words::KEPT_CLEAR);
    person.waits_for(&words::KEPT_CLEARED.text(), seconds(5));
    assert_eq!(kept().len(), 0);
    assert_eq!(place.read("settings.json"), settings);
    person.quits();
}

/// The button of the question has the words of the one that brought it up, and comes after it. Not with the keyboard:
/// while tests run beside each other their windows take the front from one another, and then the wait begins anew.
fn presses_in_question(person: &person::Person, word: words::Word) {
    until("answer that counts", LONG, || {
        person.presses_last(&t(word));
        pause(300);
        (!person.finds(&words::CANCEL.text())).then_some(())
    });
}

#[test]
fn settings_another_program_has_are_read_when_it_lets_go() {
    let place = Place::new("busy");
    let all = settings("dark", 5);
    place.put("settings.json", &all);
    place.wish("read-fails");
    let person = place.open(exe());
    person.waits_for(&words::SETTINGS_BUSY.text(), seconds(5));
    person.presses(&t(words::SETTINGS));
    person.waits_for(&words::LOCKED.text(), seconds(5));
    pause(3000);
    assert!(person.finds(&words::SETTINGS_BUSY.text()));
    place.unwish("read-fails");
    person.waits_for(&words::SETTINGS_BACK.text(), seconds(10));
    let dark =
        |t: &person::Thing| t.name == words::APPEARANCE_DARK.text() && t.chosen == Some(true);
    until("dark", seconds(5), || {
        person.things().iter().any(dark).then_some(())
    });
    person.quits();
    assert_eq!(place.read("settings.json").unwrap(), all);
}

#[test]
fn a_silent_source_holds_nothing_up() {
    use words::trial::*;
    let place = Place::new("silent");
    let person = place.open(exe());
    person.waits_for(&TRIAL_COUNT.with(&["2"]), seconds(10));
    place.wish("source-hangs");
    let gone = words::UNAVAILABLE_WHY.with(&[&words::NO_ANSWER.text()]);
    person.waits_for(&gone, Duration::from_millis(6500));
    for page in [words::SETTINGS, words::PRIVACY, words::ABOUT, TRIAL] {
        let began = Instant::now();
        person.presses(&t(page));
        assert!(person.reacts_within(500));
        println!("{} after {:?}", t(page), began.elapsed());
    }
    person.waits_for(&gone, seconds(2));
    let took = person.closes();
    println!("closed in {took:?}");
    assert!(took < seconds(5));
}

/// SM-REQ-322 to 324 and 335 to 338 as a screen reader has them, on the page with every value.
#[test]
fn values_and_why_there_is_none_are_said_apart() {
    use words::trial::*;
    let place = Place::new("values");
    // Its command line is one that turns the letters round, and says what this program says.
    let program = format!(
        "{}\\System32\\where.exe",
        std::env::var("SystemRoot").unwrap()
    );
    let line = format!("{program} <b>\u{202e}exe</b> {}", t(words::BLANK));
    let made = sample::Made::of(&line);
    place.wish_with("chosen", &made.id().to_string());
    let person = place.open(exe());
    person.presses(&t(ALL_VALUES));
    let why = |word: words::Word| words::UNAVAILABLE_WHY.with(&[&t(word)]).to_string();
    // Its path, what its file says of itself, that it has no window, and what the numbers are.
    person.waits_for(&program, seconds(20));
    person.waits_for("Microsoft Corporation", seconds(20));
    let line = Outside::of(&line, 32_767);
    assert!(person.finds(&line.spoken()));
    assert!(line.spoken().len() > line.shown().len());
    person.waits_for(&t(words::BLANK), seconds(20));
    for what in [
        words::PROCESSOR_WHAT,
        words::PRIVATE_WHAT,
        words::MOVED_WHAT,
        words::CLAIMS_WHAT,
        words::COMMAND_WHAT,
    ] {
        assert!(person.finds(&t(what)), "{}", t(what));
    }
    assert!(person.reacts_within(500));
    let refused = match system_monitor::system::is_elevated() {
        true => words::LACK_DENIED,
        false => words::LACK_ADMINISTRATOR,
    };
    // How often the reason is there between two headings. Something else may have it by itself.
    let count = |from: words::Word, to: words::Word, word| {
        let things = person.things();
        let at = |of: words::Word| things.iter().position(|t_| t_.name == t(of)).unwrap();
        let part = &things[at(from)..at(to)];
        part.iter().filter(|t| t.name.contains(&why(word))).count()
    };
    for (wish, word) in [
        ("processors-refused", refused),
        ("processors-fails", words::LACK_UNKNOWN),
        ("processors-odd", words::LACK_UNREASONABLE),
        ("processors-hangs", words::NO_ANSWER),
        ("power-asleep", words::LACK_ASLEEP),
        ("power-unknown", words::LACK_SLEEP_UNKNOWN),
    ] {
        let count = || match wish.starts_with("processors") {
            true => count(ALL_WHOLE, ALL_DISKS, word),
            false => count(ALL_DISKS, ALL_NETWORK, word),
        };
        let was = count();
        place.wish(wish);
        until(wish, seconds(8), || (count() > was).then_some(()));
        place.unwish(wish);
        let what = format!("the end of {wish}");
        until(&what, seconds(8), || (count() == was).then_some(()));
    }
    place.wish("battery-unknown");
    person.waits_without(&t(words::NO_BATTERY), seconds(5));
    made.end();
    person.quits();
}

#[test]
fn a_page_that_breaks_down_leaves_the_others() {
    let place = Place::new("page");
    let person = place.open(exe());
    pause(1800);
    person.hears();
    let told = words::PAGE_FAILED.with(&[&t(words::trial::TRIAL)]);
    place.wish("page-fails");
    person.waits_for(&told, seconds(2));
    person.waits_to_hear(&told, seconds(2));
    person.presses(&t(words::RETRY));
    pause(500);
    assert!(person.finds(&told));
    person.presses(&t(words::SETTINGS));
    person.presses(&t(words::INTERVAL_2));
    until("it to be kept", seconds(5), || {
        (place.read("settings.json").is_some() && items(&place)["interval"] == 2).then_some(())
    });
    place.unwish("page-fails");
    person.presses(&t(words::trial::TRIAL));
    person.waits_for(&told, seconds(2));
    person.presses(&t(words::RETRY));
    person.waits_without(&told, seconds(2));
    person.quits();
}

/// SM-REQ-126 to 128, SM-SAFE-11.
#[test]
fn the_log_has_nothing_of_the_person_and_stays_short() {
    let place = Place::new("log");
    let secret = "独特-7f3a9c51-secret";
    place.wish_with("breaks", secret);
    let person = place.open(exe());
    until("mistakes", LONG, || {
        (!place.said("broke.txt").is_empty()).then_some(())
    });
    person.presses(&t(words::ABOUT));
    person.presses(&t(words::INFO_COPY));
    person.waits_for(&words::INFO_ASK.text(), seconds(5));
    let info = person
        .things()
        .into_iter()
        .find(|x| x.name == t(words::INFO_TEXT))
        .unwrap();
    let info = info.value;
    assert!(info.contains("panic at=") && info.contains("26"), "{info}");
    person.key(0x1b);

    let log = || -> Vec<PathBuf> {
        let all = std::fs::read_dir(place.data("log")).unwrap();
        let mut all: Vec<_> = all.map(|e| e.unwrap().path()).collect();
        all.sort();
        all
    };
    let mut written = info;
    for file in log() {
        written.push_str(&std::fs::read_to_string(file).unwrap());
    }
    println!("{written}");
    let of = |name: &str| std::env::var(name).unwrap_or_default();
    let network = std::process::Command::new("ipconfig")
        .output()
        .unwrap()
        .stdout;
    let network = String::from_utf8_lossy(&network).into_owned();
    let addresses = network
        .split_whitespace()
        .filter(|w| {
            w.parse::<std::net::IpAddr>()
                .is_ok_and(|a| !a.is_unspecified())
        })
        .map(str::to_owned);
    let mut strange: Vec<String> = addresses.collect();
    strange.extend([
        secret.to_owned(),
        of("USERNAME"),
        of("COMPUTERNAME"),
        of("USERPROFILE"),
    ]);
    for word in strange.iter().filter(|w| !w.is_empty()) {
        assert!(
            !written.to_lowercase().contains(&word.to_lowercase()),
            "{word} is in it"
        );
    }

    place.wish("flood");
    until("flood", LONG, || {
        (!place.said("flooded.txt").is_empty()).then_some(())
    });
    let length = || {
        log()
            .iter()
            .map(|f| std::fs::metadata(f).unwrap().len())
            .sum::<u64>()
    };
    // The most of it is written after it was said.
    let newest = || std::fs::read_to_string(log().last().unwrap()).unwrap_or_default();
    until("the last of it", seconds(60), || {
        newest().contains("trial n=79999 ").then_some(())
    });
    assert!(length() <= 10_000_000, "{} bytes", length());

    person.presses(&t(words::SETTINGS));
    person.presses(&t(words::LOG_CLEAR));
    person.waits_for(&words::LOG_CLEAR_ASK.text(), seconds(5));
    pause(300);
    person.key(0x0d);
    person.waits_without(&words::LOG_CLEAR_ASK.text(), seconds(5));
    assert!(length() > 5_000_000);
    person.presses(&t(words::LOG_CLEAR));
    person.waits_for(&words::LOG_CLEAR_ASK.text(), seconds(5));
    pause(600);
    presses_in_question(&person, words::LOG_CLEAR);
    person.waits_for(&words::LOG_CLEARED.text(), seconds(5));
    assert!(length() < 1000);
    person.quits();
}

#[test]
fn in_the_language_for_tests_every_word_is_marked() {
    let place = Place::new("pseudo");
    place.wish("pseudo");
    place.put("settings.json", b"broken");
    place.put("settings.previous.json", &settings("light", 2));
    let person = place.open(exe());
    let look = |what: &str| {
        for thing in person.things() {
            // The title bar is Windows'.
            let of_windows = [
                UIA_TitleBarControlTypeId,
                UIA_MenuBarControlTypeId,
                UIA_MenuItemControlTypeId,
            ];
            let (name, about) = (&thing.name, &thing.about);
            let window = [
                "最小化",
                "最大化",
                "关闭",
                "Minimize",
                "Maximize",
                "Close",
                "System",
                "系统",
            ];
            // A row begins with a name, which is of others.
            let is_row = thing.kind == UIA_TreeItemControlTypeId;
            if is_row || of_windows.contains(&thing.kind) || window.contains(&name.as_str()) {
                continue;
            }
            for words in [name, about].into_iter().filter(|w| !w.is_empty()) {
                assert!(
                    words.contains('［') && words.contains('］'),
                    "{what}: {thing:?}"
                );
            }
        }
    };
    for page in [
        words::PROCESSES,
        words::SETTINGS,
        words::PRIVACY,
        words::ABOUT,
        words::trial::TRIAL,
    ] {
        // This process has the texts without the marks.
        let marked = |t: &person::Thing| {
            // The settings are beside the list of pages, and no tab of it.
            let kinds = [UIA_TabItemControlTypeId, UIA_ButtonControlTypeId];
            kinds.contains(&t.kind) && t.name.contains(&*page.text())
        };
        let tab = until("page", LONG, || person.things().into_iter().find(marked));
        person.presses(&tab.name);
        pause(300);
        look(&t(page));
    }
    person.quits();
}

#[test]
fn the_window_is_where_it_was() {
    let place = Place::new("frame");
    let rect = |window| {
        let mut rect = RECT::default();
        // SAFETY: the rectangle outlives the call.
        unsafe { GetWindowRect(window, &mut rect).unwrap() };
        (rect.left, rect.top, rect.right, rect.bottom)
    };
    let person = place.open(exe());
    person.presses(&t(words::ABOUT));
    let usual = rect(person.window);
    // SAFETY: a call by value.
    unsafe {
        SetWindowPos(
            person.window,
            None,
            137,
            91,
            901,
            577,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .unwrap()
    };
    pause(300);
    let was = rect(person.window);
    person.closes();
    for _ in 0..3 {
        let person = place.open(exe());
        assert_eq!(rect(person.window), was);
        let there = |t: &person::Thing| t.name == words::ABOUT.text() && t.chosen == Some(true);
        until("the page", seconds(5), || {
            person.things().iter().any(there).then_some(())
        });
        person.quits();
    }
    let person = place.open(exe());
    // SAFETY: a call by value.
    unsafe { ShowWindow(person.window, SW_MAXIMIZE).ok().unwrap_or(()) };
    pause(500);
    person.closes();
    let person = place.open(exe());
    // SAFETY: a call by value.
    unsafe {
        assert!(IsZoomed(person.window).as_bool());
        let _ = ShowWindow(person.window, SW_RESTORE);
    }
    pause(500);
    assert_eq!(rect(person.window), was);
    person.closes();

    place.wish("window-fails");
    let person = place.open(exe());
    let now = rect(person.window);
    assert_eq!(
        (now.2 - now.0, now.3 - now.1),
        (usual.2 - usual.0, usual.3 - usual.1)
    );
    assert!(!person.finds(&words::NOTICES.text()));
    person.closes();
}

/// SM-EDGE-113: with its title bar, also when it was larger than the screen is now, and the first time.
#[test]
fn all_of_the_window_is_on_the_screen() {
    let old = |x: i32, y: i32, side: i32| {
        let area = json!({"x": x, "y": y, "width": side, "height": side});
        json!({"area": area, "maximized": false, "page": "about"})
    };
    for from in [
        None,
        Some(old(-1000, 60, 3000)),
        Some(old(60, 2, 700)),
        Some(old(60, 600, 700)),
    ] {
        let place = Place::new("on-the-screen");
        if let Some(from) = &from {
            place.put("window.json", from.to_string().as_bytes());
        }
        let person = place.open(exe());
        let mut rect = RECT::default();
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: what is written to outlives the calls.
        let unseen = unsafe {
            GetWindowRect(person.window, &mut rect).unwrap();
            let monitor = MonitorFromWindow(person.window, MONITOR_DEFAULTTONEAREST);
            assert!(GetMonitorInfoW(monitor, &mut info).as_bool());
            let dpi = GetDpiForWindow(person.window);
            GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi)
                + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
        };
        let work = info.rcWork;
        println!("{from:?}: {rect:?} in {work:?}");
        assert!(rect.top >= work.top && rect.bottom - unseen < work.bottom);
        assert!(rect.left + unseen >= work.left && rect.right - unseen <= work.right);
        person.closes();
    }
}

/// SM-REQ-104, SM-EDGE-103: from as many FinalTools as there are starts.
#[test]
fn there_is_one_window_however_often_it_is_started() {
    let place = Place::new("twice");
    let mut person = place.open(exe());
    // SAFETY: calls by value.
    unsafe { ShowWindow(person.window, SW_MINIMIZE).ok().unwrap_or(()) };
    until("minimized", seconds(5), || {
        unsafe { IsIconic(person.window) }.as_bool().then_some(())
    });
    // Chosen again in the same FinalTools.
    person.run().tell(|h| h.close());
    person.run().tell(|h| h.open(Some(Record::Empty)));
    until("restored", seconds(5), || {
        (!unsafe { IsIconic(person.window) }.as_bool()).then_some(())
    });
    // In others.
    unsafe { ShowWindow(person.window, SW_MINIMIZE).ok().unwrap_or(()) };
    until("minimized", seconds(5), || {
        unsafe { IsIconic(person.window) }.as_bool().then_some(())
    });
    let began = Instant::now();
    let others: Vec<_> = (0..20).map(|_| place.launch(exe())).collect();
    println!("20 starts in {:?}", began.elapsed());
    for mut other in others {
        let pid = other.pid();
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        let (began, begun) = std::sync::mpsc::channel();
        // Its windows go with it, so it is looked for them as long as it runs.
        let looks = std::thread::spawn(move || {
            assert!(windows(pid).is_empty());
            began.send(()).unwrap();
            while stopped.try_recv() == Err(std::sync::mpsc::TryRecvError::Empty) {
                assert!(windows(pid).is_empty());
                pause(5);
            }
        });
        begun.recv().unwrap();
        let ended = other.tell_last(|h| h.open(Some(Record::Empty)), LONG);
        assert_eq!(ended, (End::Exited, Some(0)));
        drop(stop);
        looks.join().unwrap();
    }
    until("restored", seconds(10), || {
        (!unsafe { IsIconic(person.window) }.as_bool()).then_some(())
    });
    pause(1500);
    assert_eq!(windows(person.pid).len(), 1);
    assert!(person.reacts_within(500));
    person.closes();
}

/// SM-REQ-106: with the first page there is to come.
#[test]
fn a_page_is_there_at_once() {
    let place = Place::new("pages");
    let person = place.open(exe());
    for _ in 0..3 {
        for page in [
            words::PROCESSES,
            words::SETTINGS,
            words::PRIVACY,
            words::ABOUT,
            words::trial::TRIAL,
        ] {
            person.presses(&t(page));
            pause(250);
        }
    }
    person.quits();
    let shown = place.said("shown.txt");
    println!("ms: {}", shown.join(", "));
    assert_eq!(shown.len(), 15);
    for line in shown {
        let ms: u32 = line.split_once(' ').unwrap().1.parse().unwrap();
        assert!(ms <= 300, "{line}");
    }
}

#[test]
fn a_megabyte_of_settings_is_read_and_not_made_longer() {
    let place = Place::new("long");
    let head = r#"{"format":1,"saved":5,"items":{"appearance":"dark","interval":2,"later":""#;
    let tail = "\"}}";
    let most = 1 << 20;
    let all = format!("{head}{}{tail}", "x".repeat(most - head.len() - tail.len()));
    place.put("settings.json", all.as_bytes());
    let mut person = place.open(exe());
    person.presses(&t(words::SETTINGS));
    assert!(!person.finds(&words::LOCKED.text()));
    person.presses(&t(words::APPEARANCE_SYSTEM));
    person.waits_for(&words::WHY_TOO_BIG.text(), seconds(5));
    assert!(person.reacts_within(500) && person.run().memory() < 200 << 20);
    person.killed();
    assert_eq!(place.read("settings.json").unwrap(), all.as_bytes());
}

/// SM-REQ-203: the three side by side, twenty in a row each.
#[test]
#[ignore = "takes 105 seconds"]
fn the_page_is_as_often_new_as_the_setting_says() {
    let places: Vec<_> = [1, 2, 5]
        .map(|n| (n, Place::new(&format!("often-{n}"))))
        .into_iter()
        .collect();
    let people: Vec<_> = places
        .iter()
        .map(|(n, place)| {
            place.put("settings.json", &settings("system", *n));
            place.open(exe())
        })
        .collect();
    std::thread::sleep(seconds(104));
    drop(people.into_iter().map(|p| p.quits()).collect::<Vec<_>>());
    for (n, place) in &places {
        let times: Vec<u64> = place
            .said("source.txt")
            .iter()
            .map(|l| l.split_once(' ').unwrap().0.parse().unwrap())
            .collect();
        let average = (times[20] - times[0]) as f64 / 20e6;
        println!("every {n} s: {average:.3} s on average of 20");
        assert!((average / f64::from(*n) - 1.).abs() < 0.1);
    }
}
