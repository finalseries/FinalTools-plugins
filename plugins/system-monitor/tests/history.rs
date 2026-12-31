//! What this computer did before (10), as the person has it: recorded, looked at, and never deleted without their yes. What
//! is on the disk is read here a second way (`made`), and compared minute by minute.
#![cfg(all(windows, feature = "trial"))]

mod made;
mod person;
mod sample;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ft_plugin_run::host::Action;
use made::seen::*;
use made::{told, Computer, HOUR, LARGE, USUAL};
use person::unseen::*;
use person::{pause, until, Person, Place, LONG};
use sample::Sample;
use system_monitor::words;
use windows::Win32::System::Threading::CREATE_SUSPENDED;

/// The records of the acceptance take no more room than they may (SM-REQ-1025), and are what they are said to be.
#[test]
fn what_is_made_up_is_there_as_it_was_made() {
    let place = Place::new("made");
    made::record(&data(&place), 25 * HOUR + 7, USUAL, Some(720 * 60));
    let all = told(&place.data("history"));
    assert_eq!(all.len() as u64, 25 * HOUR + 7);
    assert!(all.keys().copied().eq(0..25 * HOUR + 7));
    assert_eq!(all[&3].programs[0], format!("{:028}.exe", 15));
    assert_eq!(all[&(24 * HOUR)].before, 1);
    let sums: std::collections::HashSet<_> = all.values().map(|t| t.sum).collect();
    assert_eq!(sums.len(), all.len());
}

/// Waits until what is said of the curves is another than `before`, and tells how long that took.
fn changes(person: &Person, before: &str, began: Instant) -> (String, Duration) {
    loop {
        let now = curves(person);
        if !now.is_empty() && now != before {
            return (now, began.elapsed());
        }
        assert!(began.elapsed() < LONG, "it stays at {before:?}");
        pause(5);
    }
}

/// As many others as there are 2,000 processes with: they were begun and never go on.
fn many() -> impl Drop {
    struct Many(Vec<std::process::Child>);
    impl Drop for Many {
        fn drop(&mut self) {
            for one in &mut self.0 {
                let _ = one.kill();
                let _ = one.wait();
            }
        }
    }
    use std::os::windows::process::CommandExt;
    let there = system_monitor::metrics::sys::list::processes().map_or(0, |(all, _)| all.len());
    let own = std::env::current_exe().unwrap();
    // Those that are there already go too when one cannot be begun.
    let mut all = Many(Vec::new());
    for _ in there..2000 {
        let mut one = std::process::Command::new(&own);
        let one = one.creation_flags(CREATE_SUSPENDED.0).spawn();
        all.0.push(one.unwrap());
    }
    all
}

/// SM-REQ-1016, 1017, 1025 and SM-EDGE-1011: the most there can be of it, of a usual computer and of one with as many devices
/// as there may be. How long each way to another part of it takes is what somebody outside sees of it, with the time that
/// asking takes.
fn all_of_it_is_looked_at(name: &str, computer: Computer) {
    let place = Place::new(name);
    settings(&place, true, Some(2160));
    // As much as there is room for, but for the last ten minutes.
    made::record(&data(&place), HOUR, computer, Some(2160 * 60));
    let hour = made::bytes(&place.data("history"));
    let count = (2160 * HOUR).min((200_000_000 - 3_000_000) / hour * HOUR) - 10;
    made::record(&data(&place), count, computer, Some(2160 * 60));
    let bytes = made::bytes(&place.data("history"));
    println!("{name}: {count} minutes, {bytes} bytes");
    assert!(bytes <= 200_000_000);
    let others = many();
    let person = opened(&place);
    let mut slowest = Duration::ZERO;
    let mut took = |what: String, took: Duration, limit: u64| {
        println!("{what}: {took:?}");
        slowest = slowest.max(took);
        assert!(took <= Duration::from_millis(limit), "{what}: {took:?}");
    };
    let began = Instant::now();
    person.presses(&t(words::HISTORY_PAGE));
    // Until all of it is read that is said, which is as good (SM-REQ-1016).
    let is_there = || {
        let is_read = !curves(&person).is_empty();
        is_read || person.finds(&t(words::HISTORY_READING))
    };
    while !is_there() {
        assert!(began.elapsed() < LONG, "the page does not come");
        pause(5);
    }
    took("the page".into(), began.elapsed(), 1000);
    let (mut now, long) = changes(&person, "", began);
    println!("all of it is read: {long:?}");
    let mut go = |person: &Person, name: &str, limit: u64| {
        let began = Instant::now();
        person.presses(name);
        let (next, long) = changes(person, &now, began);
        now = next;
        took(name.to_owned(), long, limit);
    };
    for span in [words::SPAN_ALL, words::SPAN_WEEK] {
        go(&person, &t(span), 1000);
    }
    // The lengths are four, and the items are more.
    let count = 4 + computer.disks + computer.networks + computer.cards;
    let is_item = |x: &&person::Thing| {
        x.place.1 as u64 == count && x.chosen == Some(false) && x.name != t(words::SPAN_ALL)
    };
    let all = person.things();
    let items: Vec<String> = all.iter().filter(is_item).map(|x| x.name.clone()).collect();
    println!("{} items", items.len());
    assert_eq!(items.len() as u64, count - 1);
    for (n, item) in items.iter().enumerate() {
        go(&person, item, 1000);
        // Each length of each of them, and those of so many devices by turns.
        let spans = [
            words::SPAN_HOUR,
            words::SPAN_DAY,
            words::SPAN_WEEK,
            words::SPAN_ALL,
        ];
        match items.len() < 20 {
            true => spans.into_iter().for_each(|s| go(&person, &t(s), 1000)),
            false => go(&person, &t(spans[n % 4]), 1000),
        }
    }
    for span in [words::SPAN_WEEK, words::SPAN_HOUR] {
        let all = person.things();
        let is_it = |x: &person::Thing| x.name == t(span) && x.chosen == Some(true);
        if !all.iter().any(is_it) {
            go(&person, &t(span), 1000);
        }
    }
    for way in [
        words::GO_EARLIER,
        words::GO_EARLIER,
        words::EARLIEST,
        words::LATER,
        words::NEWEST,
    ] {
        go(&person, &t(way), 500);
    }
    // They have been read twice by then.
    pause(25_000);
    let [window, resident] = [person.pid, person.resident].map(person::private_working_set);
    println!("{name}: the slowest {slowest:?}, {window:.0} MB and {resident:.0} MB");
    assert!(window + resident <= 200., "{window} and {resident}");
    drop(others);
}

#[test]
#[ignore = "for a release build, and nothing beside it"]
fn the_most_of_a_usual_computer_is_looked_at() {
    all_of_it_is_looked_at("most-usual", USUAL);
}

#[test]
#[ignore = "for a release build, and nothing beside it"]
fn the_most_of_a_large_computer_is_looked_at() {
    all_of_it_is_looked_at("most-large", LARGE);
}

fn shot(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let all = std::fs::read_dir(folder).unwrap();
    let of = |e: std::io::Result<std::fs::DirEntry>| {
        let path = e.unwrap().path();
        let bytes = std::fs::read(&path).unwrap();
        (path.file_name().unwrap().into(), bytes)
    };
    all.map(of).collect()
}

/// SM-REQ-1001 to 1004: off and unasked, within two minutes when it is switched on, without a window only in the background,
/// and nothing more once it is off.
#[test]
#[ignore = "takes eight minutes"]
fn it_is_recorded_only_when_it_is_to_be() {
    let place = Place::new("fresh");
    let person = opened(&place);
    for page in [
        words::PROCESSES,
        words::PERFORMANCE,
        words::STARTUP,
        words::SERVICES,
        words::LINKS,
        words::HISTORY_PAGE,
        words::PRIVACY,
        words::ABOUT,
    ] {
        person.presses(&t(page));
        pause(700);
        assert!(!person.finds(&t(words::HISTORY_CLEAR_ASK)));
    }
    assert!(!history(&place).exists());
    person.presses(&t(words::HISTORY_PAGE));
    person.waits_for(&t(words::HISTORY_NONE), LONG);
    person.presses(&t(words::SETTINGS));
    let began = Instant::now();
    switches(&person, words::HISTORY_ON);
    until("the first", seconds(120), || {
        (told(&history(&place)).len() == 1).then_some(())
    });
    println!("the first after {:?}", began.elapsed());
    // Not at the bottom of the taskbar either is it lost.
    pause(65_000);
    let all = told(&history(&place));
    assert_eq!(all.len(), 2);
    assert_eq!(all[&1].before, 0);
    // The window is closed, and with it the program ends: what there is of this minute is kept, and nothing after it.
    person.closes();
    let all = told(&history(&place));
    assert_eq!(all.len(), 3);
    assert!(all[&2].seconds < 60);
    pause(70_000);
    assert_eq!(told(&history(&place)), all);
    // In the background it goes on without a window.
    let mut run = hidden(&place);
    let resident = run.pid();
    pause(125_000);
    let more = told(&history(&place));
    println!("{} without a window", more.len() - all.len());
    assert!((1..=2).contains(&(more.len() - all.len())));
    assert_eq!(more[&3].before, 1, "it was not running");
    assert_eq!(gone(&all, &more), 0);
    run.tell(|h| h.open(None));
    let mut person = Person::at(run);
    person.stays_back();
    page(&person);
    person.waits_for(&t(words::WHY_NOT_RUNNING), LONG);
    person.presses(&t(words::SETTINGS));
    switches(&person, words::HISTORY_OFF);
    person.waits_for(&t(words::STOP_OFF), LONG);
    let more = told(&history(&place));
    pause(130_000);
    assert_eq!(told(&history(&place)), more);
    page(&person);
    quits(person.run(), resident);
}

/// SM-REQ-1039, 1040 and the second automatic check: however it is damaged, nothing of it is changed until the person says
/// so, and then all of it is kept elsewhere.
#[test]
fn a_damaged_one_stays_as_it_is() {
    let half = |b: &[u8]| b[..b.len() / 2].to_vec();
    let middle = |b: &[u8]| {
        let mut b = b.to_vec();
        let at = b.len() / 2;
        b[at..at + 200].iter_mut().for_each(|x| *x ^= 0x5a);
        b
    };
    let newer = |b: &[u8]| {
        let mut b = b.to_vec();
        b[8] = 9;
        b
    };
    let ways: [(&str, Damage); 5] = [
        ("empty", &|_| Vec::new()),
        ("zeros", &|b| vec![0; b.len()]),
        ("half", &half),
        ("middle", &middle),
        ("newer", &newer),
    ];
    type Damage<'a> = &'a dyn Fn(&[u8]) -> Vec<u8>;
    for (name, way) in ways {
        let place = Place::new(name);
        settings(&place, true, Some(720));
        made::record(&data(&place), 5 * HOUR, USUAL, Some(720 * 60));
        // The newest is where an end in the middle of writing would leave it.
        let file = made::files(&history(&place)).pop().unwrap();
        std::fs::write(&file, way(&std::fs::read(&file).unwrap())).unwrap();
        let before = shot(&history(&place));
        let person = opened(&place);
        page(&person);
        let says = match name {
            "newer" => words::HISTORY_NEWER,
            _ => words::HISTORY_BROKEN,
        };
        person.waits_for(&t(says), LONG);
        // The rest is there to be looked at.
        assert!(curves(&person).contains("86%"), "{}", curves(&person));
        person.tries_to_press(&t(words::HISTORY_CLEAR));
        pause(500);
        assert_eq!(shot(&history(&place)), before, "{name}");
        person.presses(&t(words::HISTORY_RESTART));
        until("a new one", LONG, || {
            (!person.finds(&t(says))).then_some(())
        });
        assert!(made::files(&history(&place)).is_empty());
        assert_eq!(shot(&place.data(r"kept\history-000001")), before, "{name}");
        person.closes();
    }
}

/// SM-REQ-1003: off and on again in one run. The window stays, and so does all there is.
#[test]
fn it_is_switched_off_and_on() {
    let place = Place::new("switched");
    settings(&place, true, Some(720));
    made::record(&data(&place), 2 * HOUR, USUAL, Some(720 * 60));
    let before = told(&history(&place));
    let person = opened(&place);
    person.presses(&t(words::SETTINGS));
    person.waits_for(&t(words::RECORDS), LONG);
    for _ in 0..3 {
        switches(&person, words::HISTORY_OFF);
        person.waits_for(&t(words::STOP_OFF), LONG);
        pause(1000);
        assert!(person.is_there());
        switches(&person, words::HISTORY_ON);
        person.waits_without(&t(words::STOP_OFF), LONG);
    }
    is_all_there(&before, &place);
    person.closes();
}

/// SM-EDGE-1006: as long as the disk sleeps nothing is read of it before the person says so, and then all that they had chosen.
#[test]
fn a_disk_that_sleeps_is_read_when_the_person_says_so() {
    let place = Place::new("sleeps");
    settings(&place, false, Some(720));
    made::record(&data(&place), 2 * HOUR, USUAL, Some(720 * 60));
    let asleep = t(words::HISTORY_ASLEEP);
    place.wish("history-asleep");
    // How often any of its files was listed or read as it slept, by either process.
    let reads = || place.said("history-reads.txt").len();
    let person = opened(&place);
    let before = reads();
    person.presses(&t(words::HISTORY_PAGE));
    person.waits_for(&asleep, LONG);
    pause(1000);
    assert!(curves(&person).is_empty());
    assert_eq!(reads(), before);
    person.presses(&t(words::HISTORY_WAKE));
    let (first, _) = changes(&person, "", Instant::now());
    assert!(!person.finds(&asleep));
    assert!(reads() > before);
    // It falls asleep while the page is there, and then another item is chosen.
    person.presses(&t(words::SETTINGS));
    person.waits_for(&t(words::KEEP_7), LONG);
    place.unwish("history-asleep");
    page(&person);
    place.wish("history-asleep");
    let memory = t(words::MEMORY);
    let is = |x: &&person::Thing| x.chosen == Some(false) && x.name.starts_with(&memory);
    let all = person.things();
    let before = reads();
    person.presses_last(&all.iter().find(is).unwrap().name);
    person.waits_for(&asleep, LONG);
    pause(1000);
    assert_eq!(reads(), before);
    person.presses(&t(words::HISTORY_WAKE));
    let (second, _) = changes(&person, "", Instant::now());
    assert!(reads() > before);
    assert!(second != first && second.contains(&memory), "{second}");
    person.closes();
}

/// The fifth automatic check, but for what sleeps: it records in the background, and as much as there may be is there, so that
/// each minute the oldest goes. `SM_MINUTES` is how long, ten if that is not said.
#[test]
#[ignore = "for a release build and nothing beside it, takes ten minutes"]
fn to_record_in_the_background_costs_little() {
    let minutes = std::env::var("SM_MINUTES").ok();
    let minutes: u64 = minutes.and_then(|m| m.parse().ok()).unwrap_or(10);
    let place = Place::new("cost");
    settings(&place, true, Some(2160));
    made::record(&data(&place), 2160 * HOUR, USUAL, Some(2160 * 60));
    let before = told(&history(&place));
    let mut run = hidden(&place);
    let resident = run.pid();
    pause(5000);
    let (used, began) = (person::processor_time(resident), Instant::now());
    let mut most: f64 = 0.;
    while began.elapsed() < seconds(minutes * 60) {
        pause(1000);
        most = most.max(person::private_working_set(resident));
    }
    let used = person::processor_time(resident) - used;
    let seats = std::thread::available_parallelism().unwrap().get() as f64;
    let share = used.as_secs_f64() / began.elapsed().as_secs_f64() / seats * 100.;
    println!("{minutes} minutes: {used:?}, {share:.4} % of the computer, {most:.1} MB at most");
    is_in_the_background(resident);
    let after = told(&history(&place));
    let went = gone(&before, &after) as u64;
    let came = after.keys().filter(|p| !before.contains_key(p)).count() as u64;
    println!("{came} came, {went} went, {} are there", after.len());
    // As much was there as there may be, so one goes for each that comes.
    assert!(came >= minutes - 1 && went == came);
    assert!(share <= 0.5 && most <= 200.);
    quits(&mut run, resident);
}

/// SM-REQ-1040: one that cannot be put aside is not begun anew.
#[test]
fn what_cannot_be_kept_is_not_begun_anew() {
    let place = Place::new("held");
    settings(&place, true, Some(720));
    made::record(&data(&place), 2 * HOUR, USUAL, Some(720 * 60));
    let files = made::files(&history(&place));
    std::fs::write(&files[0], b"not one").unwrap();
    let before = shot(&history(&place));
    let person = opened(&place);
    page(&person);
    person.waits_for(&t(words::HISTORY_BROKEN), LONG);
    // Another program has one of its files, so that the folder cannot go anywhere.
    let held = std::fs::File::open(&files[1]).unwrap();
    person.presses(&t(words::HISTORY_RESTART));
    let not = before_first(words::HISTORY_NOT_RESTARTED);
    person.waits_for(&not, LONG);
    drop(held);
    assert_eq!(shot(&history(&place)), before);
    person.waits_for(&t(words::HISTORY_BROKEN), LONG);
    person.closes();
}

/// SM-REQ-1038: another program has it for a while. Nothing new is begun beside it, and nothing goes because of it.
#[test]
#[ignore = "takes two minutes"]
fn another_program_has_it_for_a_while() {
    use std::os::windows::fs::OpenOptionsExt;
    let place = Place::new("busy");
    settings(&place, true, Some(2160));
    made::record(&data(&place), 1440 * HOUR, USUAL, Some(2160 * 60));
    let before = told(&history(&place));
    let files = made::files(&history(&place));
    let hold = |of: &PathBuf| {
        let file = std::fs::File::options().read(true).share_mode(0).open(of);
        file.unwrap()
    };
    let held: Vec<_> = files.iter().map(hold).collect();
    let person = opened(&place);
    person.presses(&t(words::SETTINGS));
    let busy = before_first(words::STOP_BUSY);
    person.waits_for(&busy, LONG);
    person.presses(&t(words::KEEP_30));
    pause(60_000);
    let names: Vec<_> = std::fs::read_dir(history(&place)).unwrap().collect();
    assert_eq!(names.len(), files.len(), "there is one more file");
    drop(held);
    person.waits_without(&busy, seconds(70));
    person.waits_for(&t(words::OVER_RANGE), LONG);
    pause(65_000);
    is_all_there(&before, &place);
    person.closes();
}

/// SM-REQ-1042: nothing can be written. It is said within five seconds, nothing goes for it, and it goes on afterwards.
#[test]
#[ignore = "takes four minutes"]
fn what_cannot_be_written_is_told_of() {
    let place = Place::new("full");
    settings(&place, true, Some(168));
    made::record(&data(&place), 168 * HOUR, USUAL, Some(168 * 60));
    let first = told(&history(&place));
    let person = opened(&place);
    page(&person);
    // One of this run is there before, so that what is missing then is only for this.
    until("the first", seconds(75), || {
        (told(&history(&place)) != first).then_some(())
    });
    let before = told(&history(&place));
    assert_eq!(gone(&first, &before), 1);
    place.wish("history-fails");
    let why = before_first(words::STOP_FAILED);
    until("the first that cannot be written", seconds(80), || {
        (!place.said("history-fails.txt").is_empty()).then_some(())
    });
    person.waits_for(&why, seconds(5));
    assert!(!person.finds(&t(words::RECORDS)));
    is_all_there(&before, &place);
    pause(60_000);
    is_all_there(&before, &place);
    place.unwish("history-fails");
    person.waits_without(&why, seconds(125));
    person.waits_for(&t(words::HISTORY_GOES_ON), LONG);
    let after = told(&history(&place));
    let (_, last) = after.last_key_value().unwrap();
    assert_eq!(last.before, 6, "it was not kept");
    // One came and one went.
    assert_eq!(gone(&before, &after), 1);
    person.closes();
}

fn random(most: u64) -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let state = std::collections::hash_map::RandomState::new();
    state.build_hasher().finish() % most
}

/// The second automatic check, as it records and as the oldest goes for the newest: ended by force at any moment, most of
/// them as the minute is written. `count` is how much there is before.
fn ended_as_it_records(name: &str, count: u64, hours: u32) {
    std::thread::scope(|all| {
        for n in 0..20 {
            all.spawn(move || {
                let place = Place::new(&format!("{name}-{n}"));
                settings(&place, true, Some(hours));
                made::record(&data(&place), count, USUAL, Some(hours * 60));
                let run = hidden(&place);
                let began = Instant::now();
                // Every other one within the tenth of a second in which it is written.
                let wait = match n % 2 {
                    0 => Duration::from_millis(61_000 + random(64_000)),
                    _ => {
                        let before = told(&history(&place)).len();
                        let last = |place: &Place| {
                            let files = made::files(&history(place));
                            files
                                .last()
                                .map(|f| std::fs::metadata(f).unwrap().modified().unwrap())
                        };
                        let was = last(&place);
                        until("the first", seconds(75), || {
                            (last(&place) != was || told(&history(&place)).len() > before)
                                .then_some(())
                        });
                        began.elapsed() + Duration::from_millis(59_950 + random(120))
                    }
                };
                std::thread::sleep(wait.saturating_sub(began.elapsed()));
                kills(run.pid());
                let ran = began.elapsed().as_secs();
                drop(run);
                let left = told(&history(&place));
                // What was there before, without the oldest that had to go.
                let made: All = {
                    let other = Place::new(&format!("{name}-{n}-again"));
                    made::record(&data(&other), count, USUAL, Some(hours * 60));
                    told(&history(&other))
                };
                let is_gone = gone(&made, &left);
                let new = left.keys().filter(|p| **p >= count).count() as u64;
                println!("{name} {n}: {ran} s, {new} came, {is_gone} went");
                assert!(new + 2 >= ran / 60, "more than two minutes are lost");
                assert!(is_gone as u64 <= (count + new).saturating_sub(u64::from(hours) * 60));
                // It is there to be looked at, and goes on.
                let person = opened(&place);
                page(&person);
                assert!(!person.finds(&t(words::HISTORY_BROKEN)));
                person.closes();
                let after = told(&history(&place));
                // Only those that are more than there may be.
                let came = after.keys().filter(|p| !left.contains_key(p)).count();
                let most = usize::try_from(hours * 60).unwrap();
                let is_over = (left.len() + came).saturating_sub(most);
                assert!(gone(&left, &after) <= is_over, "{is_over}");
            });
        }
    });
}

#[test]
#[ignore = "takes three minutes"]
fn an_end_as_it_records_costs_two_minutes_at_most() {
    ended_as_it_records("records", 3 * HOUR + 20, 168);
}

#[test]
#[ignore = "takes three minutes"]
fn an_end_as_the_oldest_goes_costs_no_more() {
    ended_as_it_records("trims", 168 * HOUR, 168);
}

/// The second automatic check, as the person has some or all of it deleted.
fn ended_as_it_deletes(name: &str, is_all: bool) {
    let mut partly = 0;
    for n in 0..20 {
        let place = Place::new(&format!("{name}-{n}"));
        settings(&place, true, Some(2160));
        made::record(&data(&place), 1000 * HOUR, USUAL, Some(2160 * 60));
        let before = told(&history(&place));
        let person = opened(&place);
        let resident = person.resident;
        let (ask, keep) = match is_all {
            true => {
                page(&person);
                person.presses(&t(words::HISTORY_CLEAR));
                (words::HISTORY_CLEAR_CONFIRM, 0)
            }
            false => {
                person.presses(&t(words::SETTINGS));
                until("the count", LONG, || {
                    person.finds(&t(words::RECORDS)).then_some(())
                });
                person.presses(&t(words::KEEP_7));
                (words::HISTORY_DELETE_CONFIRM, 168 * HOUR)
            }
        };
        let ask = before_first(ask);
        std::thread::scope(|all| {
            let folder = history(&place);
            all.spawn(move || {
                // From the first that goes on.
                let count = made::files(&folder).len();
                let end = Instant::now() + LONG;
                while made::files(&folder).len() == count && Instant::now() < end {
                    std::thread::yield_now();
                }
                std::thread::sleep(Duration::from_micros(random(90_000)));
                kills(resident);
            });
            agrees_or_ends(&person, &ask);
        });
        drop(person);
        let left = told(&history(&place));
        let is_gone = gone(&before, &left) as u64;
        println!("{name} {n}: {is_gone} of {} went", before.len());
        assert!(
            is_gone <= 1000 * HOUR - keep,
            "more than what was asked about"
        );
        // Each of those that were to stay did, and is what it was.
        for (at, own) in before.iter().rev().take(keep as usize) {
            assert_eq!(left.get(at), Some(own), "the one at {at}");
        }
        partly += u32::from(is_gone > 0 && is_gone < 1000 * HOUR - keep);
        let person = opened(&place);
        if left.is_empty() {
            person.presses(&t(words::HISTORY_PAGE));
            person.waits_for(&t(words::HISTORY_NONE), LONG);
        } else {
            page(&person);
        }
        assert!(!person.finds(&t(words::HISTORY_BROKEN)));
        is_all_there(&left, &place);
        person.closes();
    }
    println!("{name}: {partly} of 20 in the middle of it");
    assert!(partly >= 5);
}

/// The window may be gone before it is known that it was pressed.
fn agrees_or_ends(person: &Person, with: &str) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| agrees(person, with)));
}

#[test]
#[ignore = "takes three minutes"]
fn an_end_as_the_older_ones_are_deleted_costs_no_other() {
    ended_as_it_deletes("narrower", false);
}

#[test]
#[ignore = "takes three minutes"]
fn an_end_as_all_are_cleared_leaves_what_can_be_read() {
    ended_as_it_deletes("clears", true);
}

/// SM-REQ-1036: with the data of the account it goes as well, and without that it is there the next time.
#[test]
fn it_goes_with_the_other_data_or_stays() {
    let place = Place::new("removed");
    settings(&place, true, Some(720));
    made::record(&data(&place), 3 * HOUR, USUAL, Some(720 * 60));
    made::record(&place.data(r"kept\history-000001"), 2 * HOUR, USUAL, None);
    let from = place.data(r"kept\history-000001\history");
    for file in made::files(&from) {
        let to = place
            .data(r"kept\history-000001")
            .join(file.file_name().unwrap());
        std::fs::rename(file, to).unwrap();
    }
    std::fs::remove_dir(from).unwrap();
    let before = told(&history(&place));
    let removes = |deletes: bool| {
        let mut run = place.launch(&exe());
        run.tell(|h| h.removing());
        let mut person = Person::at(run);
        person.stays_back();
        person.waits_for(&t(words::REMOVE_DATA), LONG);
        pause(1000);
        if deletes {
            person.waits_for(&t(words::REMOVE_DELETE_WHAT), LONG);
            person.presses(&t(words::REMOVE_DELETE));
        }
        person.presses(&t(words::REMOVE));
        let is_it = |a: &Action| matches!(a, Action::Removal { go: true });
        person.run().wait(seconds(10), is_it);
        until("its end", LONG, || (!person.is_there()).then_some(()));
    };
    removes(false);
    is_all_there(&before, &place);
    // As it is once it was installed again.
    let person = opened(&place);
    page(&person);
    person.waits_for(&t(words::RECORDS), LONG);
    person.closes();
    removes(true);
    assert!(!data(&place).exists());
}

/// SM-EDGE-1008: each time for less than a minute.
#[test]
#[ignore = "takes seven minutes"]
fn many_short_times_add_one_each_at_most() {
    let place = Place::new("short");
    settings(&place, true, Some(720));
    made::record(&data(&place), 2 * HOUR, USUAL, Some(720 * 60));
    let mut before = told(&history(&place));
    for n in 0..20 {
        let person = opened(&place);
        pause(18_000);
        person.closes();
        let after = told(&history(&place));
        assert_eq!(gone(&before, &after), 0);
        assert!(after.len() <= before.len() + 1, "{n}");
        let (_, last) = after.last_key_value().unwrap();
        assert!(after.len() == before.len() || last.seconds < 60);
        before = after;
    }
    println!("{} came", before.len() as u64 - 2 * HOUR);
}

/// How each page of it looks, as pictures in the folder `SM_SHOTS`, which the program of `SM_SHOT` takes.
#[test]
#[ignore = "for somebody to look at"]
fn the_pages_are_shown() {
    let (Ok(to), Ok(with)) = (std::env::var("SM_SHOTS"), std::env::var("SM_SHOT")) else {
        return;
    };
    let shoot = |person: &Person, name: &str, size: [&str; 2]| {
        pause(700);
        let mut of = std::process::Command::new("python");
        let to = format!("{to}/{name}.png");
        of.args([&with, &person.pid.to_string(), &to]).args(size);
        assert!(of.status().unwrap().success());
    };
    let large = ["1500", "1000"];
    let place = Place::new("shown");
    let kept = std::env::var("SM_WISH").unwrap_or_default();
    kept.split(',')
        .filter(|w| !w.is_empty())
        .for_each(|w| place.wish(w));
    settings(&place, true, None);
    made::record(&data(&place), 725 * HOUR + 7, USUAL, Some(720 * 60));
    let person = opened(&place);
    person.presses(&t(words::HISTORY_PAGE));
    person.waits_for(&t(words::HISTORY_ITEMS), LONG);
    pause(1500);
    shoot(&person, "history", large);
    shoot(&person, "history-narrow", ["640", "860"]);
    person.presses(&t(words::SPAN_WEEK));
    person.goes_to(&t(words::SPAN_WEEK));
    shoot(&person, "history-week", large);
    person.presses(&t(words::SPAN_HOUR));
    // Then they are called something else.
    pause(700);
    person.goes_to(&curves(&person));
    person.key(0x24);
    pause(800);
    shoot(&person, "history-minute", ["1500", "1400"]);
    person.goes_to(&t(words::TIMELINE));
    shoot(&person, "history-parts", ["1500", "1400"]);
    person.presses(&t(words::OVER_LOOK));
    pause(800);
    person.goes_to(&t(words::CANCEL));
    shoot(&person, "history-asks", large);
    person.key(0x1b);
    person.presses(&t(words::SETTINGS));
    pause(800);
    person.goes_to(&t(words::HISTORY_GO));
    shoot(&person, "settings", ["1180", "3600"]);
}

/// The third automatic check: whatever happens to the settings, and however often the person changes their mind, nothing
/// goes that they did not say yes to, but for the oldest one for each that comes.
#[test]
#[ignore = "takes six minutes"]
fn nothing_goes_by_itself_in_a_hundred_changes() {
    let place = Place::new("hundred");
    settings(&place, true, Some(2160));
    made::record(&data(&place), 2160 * HOUR, USUAL, Some(2160 * 60));
    let first = told(&history(&place));
    let mut before = first.clone();
    let mut person = opened(&place);
    let mut done: BTreeMap<&str, u32> = BTreeMap::new();
    let file = place.data("settings.json");
    let has =
        |person: &Person, word: &str| person.things().iter().any(|x| x.name.starts_with(word));
    let previous = before_first(words::USE_PREVIOUS);
    for n in 0..100 {
        let is_locked = has(&person, &t(words::USE_DEFAULTS));
        // Of settings that are locked nothing can be chosen but how they are to be put right.
        let what = match random(9) {
            4.. if is_locked => random(4),
            what => what,
        };
        let name = match what {
            0 | 1 => {
                person.closes();
                match (what, n % 3) {
                    (0, 0) => std::fs::write(&file, b"{").unwrap(),
                    (0, 1) => {
                        let _ = std::fs::remove_file(&file);
                    }
                    (0, _) => settings(&place, true, Some(999)),
                    _ => {}
                }
                person = opened(&place);
                ["broken", "begun again"][what as usize]
            }
            2 if has(&person, &previous) => {
                let all = person.things();
                let it = all.iter().find(|x| x.name.starts_with(&previous)).unwrap();
                person.presses(&it.name);
                "the previous"
            }
            2 | 3 if is_locked => {
                person.presses(&t(words::USE_DEFAULTS));
                "the usual"
            }
            4 => {
                person.presses(&t(words::SETTINGS));
                person.presses(&t(words::RESET));
                pause(700);
                if has(&person, &t(words::RESET_ASK)) {
                    person.presses_last(&t(words::RESET));
                }
                "reset"
            }
            5 | 6 => {
                person.presses(&t(words::SETTINGS));
                pause(300);
                person.presses(&t(if what == 5 {
                    words::KEEP_7
                } else {
                    words::KEEP_30
                }));
                pause(500);
                if has(&person, &t(words::HISTORY_DELETE_ASK)) {
                    match n % 2 {
                        0 => person.key(0x1b),
                        _ => person.presses(&t(words::CANCEL)),
                    }
                    "narrower, and not"
                } else {
                    "narrower, unasked"
                }
            }
            7 => {
                person.presses(&t(words::SETTINGS));
                person.presses(&t(words::KEEP_90));
                "the largest"
            }
            _ => {
                person.presses(&t(words::SETTINGS));
                switches(&person, [words::HISTORY_OFF, words::HISTORY_ON][n % 2]);
                "on or off"
            }
        };
        *done.entry(name).or_default() += 1;
        println!("{n}: {name}");
        pause(400);
        let after = told(&history(&place));
        let new = after.keys().filter(|p| !before.contains_key(p)).count();
        assert!(gone(&before, &after) <= new, "{n}: {name}");
        // A question that is left would be in the way of the next.
        person.key(0x1b);
        before = after;
    }
    println!("{done:?}");
    let new = before.keys().filter(|p| !first.contains_key(p)).count();
    println!("{} went and {new} came", gone(&first, &before));
    person.closes();
}

/// What must never be found: in the command, in what is around the program, in the title of its window, and in its path.
const SECRETS: [&str; 4] = ["7f3acommand", "7f3aaround", "7f3atitle", "7f3afolder"];

/// The first of `never` that is in it. Names of others may be in small letters or in large ones.
fn found<'a>(never: &'a [Vec<u8>], bytes: &[u8]) -> Option<&'a [u8]> {
    let low: Vec<u8> = bytes.iter().map(u8::to_ascii_lowercase).collect();
    let is_in = |of: &[u8], one: &[u8]| of.windows(one.len()).any(|w| w == one);
    let mut all = never.iter().map(Vec::as_slice);
    all.find(|one| is_in(&low, one) || is_in(bytes, one))
}

/// The fourth automatic check. `SM_MINUTES` is how long, ten if that is not said.
#[test]
#[ignore = "takes ten minutes, and keeps five processors busy"]
fn nothing_of_the_person_is_recorded() {
    let minutes = std::env::var("SM_MINUTES").ok();
    let minutes: u32 = minutes.and_then(|m| m.parse().ok()).unwrap_or(10);
    let place = Place::new("secret");
    settings(&place, true, Some(720));
    let computer = std::env::var("COMPUTERNAME").unwrap();
    let account = std::env::var("USERNAME").unwrap();
    // There need not be another account on this computer.
    place.wish_with("names", "account Somebody-Else");
    let folder = place.data("").parent().unwrap().join(SECRETS[3]);
    std::fs::create_dir_all(&folder).unwrap();
    let copy = |name: &str| {
        let to = folder.join(format!("{name}.exe"));
        std::fs::copy(std::env::current_exe().unwrap(), &to).unwrap();
        to
    };
    // The first two are both in its command and in what is around it.
    let begins = |name: &String| {
        let does = format!("busy=1|{}", SECRETS[2]);
        Sample::with(&copy(name), &does, &SECRETS[..2])
    };
    let names = [
        "sm-plain".to_owned(),
        format!("sm {account} x"),
        "sm Somebody-Else x".to_owned(),
        format!("sm {computer} x"),
        "sm 192.0.2.7 x".to_owned(),
    ];
    let busy: Vec<_> = names.iter().map(begins).collect();
    // A service and a connection there are anyway: they are looked at, and nothing of them stays.
    let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = door.local_addr().unwrap().port();
    let link = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    let person = opened(&place);
    for page in [words::SERVICES, words::LINKS, words::PROCESSES] {
        person.presses(&t(page));
        pause(2000);
    }
    pause(u64::from(minutes) * 60_000);
    // Every way it can fail that has something to say.
    for wish in [
        "history-fails",
        "save-fails",
        "keep-fails",
        "processes-refused",
    ] {
        place.wish(wish);
    }
    person.presses(&t(words::SETTINGS));
    person.presses(&t(words::KEEP_90));
    pause(70_000);
    for wish in [
        "history-fails",
        "save-fails",
        "keep-fails",
        "processes-refused",
    ] {
        place.unwish(wish);
    }
    let all = told(&history(&place));
    assert!(all.len() as u32 >= minutes, "{}", all.len());
    let programs: std::collections::BTreeSet<&str> = all
        .values()
        .flat_map(|m| m.programs.iter().map(String::as_str))
        .collect();
    println!("{programs:?}");
    for is in [
        "sm-plain.exe",
        "sm <账号名称> x.exe",
        "sm <电脑名称> x.exe",
        "sm <IP 地址> x.exe",
    ] {
        assert!(programs.contains(is), "{is} is not there");
    }
    // One is put aside, so that there is an original to be searched as well.
    let files = made::files(&history(&place));
    person.presses(&t(words::ABOUT));
    person.presses(&t(words::INFO_COPY));
    person.waits_for(&t(words::INFO_ASK), LONG);
    let info = person
        .things()
        .into_iter()
        .find(|x| x.name == t(words::INFO_TEXT))
        .unwrap()
        .value;
    assert!(info.contains(&t(words::PRIVACY_HISTORY)[..12]), "{info}");
    person.key(0x1b);
    person.closes();
    // With what was written as it ended.
    let whole = std::fs::read(&files[0]).unwrap();
    std::fs::write(&files[0], &whole[..whole.len() - 1]).unwrap();
    let person = opened(&place);
    person.presses(&t(words::HISTORY_PAGE));
    person.presses(&t(words::HISTORY_RESTART));
    until("a new one", LONG, || {
        place.data(r"kept\history-000001").exists().then_some(())
    });
    person.closes();

    let shell = |line: &str| {
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", line])
            .output();
        let out = String::from_utf8_lossy(&out.unwrap().stdout).into_owned();
        out.lines()
            .map(|l| l.trim().to_owned())
            .filter(|l| l.len() > 5)
            .collect::<Vec<_>>()
    };
    let cards = shell("(Get-NetAdapter -IncludeHidden).MacAddress");
    let disks = shell("(Get-PhysicalDisk).SerialNumber; (Get-Disk).UniqueId");
    let addresses = shell("(Get-NetIPAddress).IPAddress");
    println!(
        "{} cards, {} disks, {} addresses",
        cards.len(),
        disks.len(),
        addresses.len()
    );
    assert!(!cards.is_empty() && !disks.is_empty() && !addresses.is_empty());
    let mut never: Vec<Vec<u8>> = Vec::new();
    // As it is, and in small letters: what is searched has only those of ASCII made small.
    let add = |never: &mut Vec<Vec<u8>>, text: &str| {
        for text in [
            text.to_owned(),
            text.to_ascii_lowercase(),
            text.to_lowercase(),
        ] {
            let wide = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            never.extend([text.into_bytes(), wide]);
        }
        never.sort();
        never.dedup();
    };
    SECRETS.iter().for_each(|s| add(&mut never, s));
    let without = |text: &str| text.replace(['-', ':', '.', '_'], "");
    for own in ["192.0.2.7", "somebody-else", &format!(":{port}")] {
        add(&mut never, own);
    }
    for own in [&computer, &account] {
        // A short one is a part of many a word, so its bytes alone say nothing. Then it is searched for with what was around it,
        // and in every name that is read out of the history, where it would be a word by itself.
        match own.chars().count() {
            0..6 => add(&mut never, &format!("sm {own} x")),
            _ => add(&mut never, own),
        }
        for name in &programs {
            assert!(!person::has_word(name, own), "{own} is in {name}");
        }
    }
    for own in cards.iter().chain(&disks) {
        add(&mut never, own);
        add(&mut never, &without(own));
        let bytes: Option<Vec<u8>> = (0..without(own).len() / 2)
            .map(|n| u8::from_str_radix(without(own).get(n * 2..n * 2 + 2)?, 16).ok())
            .collect();
        // Nothing but zeros is everywhere, and no number of anything.
        let is_one = |b: &Vec<u8>| b.len() >= 6 && b.iter().any(|x| *x != b[0]);
        never.extend(bytes.filter(is_one));
    }
    addresses
        .iter()
        .filter(|a| a.len() > 7)
        .for_each(|a| add(&mut never, a));
    let files = place.all_files();
    let searches = |bytes: &[u8], what: &str| {
        let found = found(&never, bytes).map(String::from_utf8_lossy);
        assert!(found.is_none(), "{found:?} is in {what}");
    };
    let mut kinds = [0; 3];
    for file in &files {
        let path = file.to_string_lossy().into_owned();
        let kind = [r"\history\", r"\kept\", r"\log\"]
            .iter()
            .position(|k| path.contains(k));
        if let Some(kind) = kind {
            kinds[kind] += 1;
            searches(&std::fs::read(file).unwrap(), &path);
        }
    }
    println!("{kinds:?} files");
    assert!(kinds[1] > 0 && kinds[2] > 0);
    searches(info.as_bytes(), "the information");
    // This way of searching finds what is there, also with letters that are not of ASCII.
    let finds = |never: &[Vec<u8>], bytes: &[u8]| found(never, bytes).is_some();
    assert!(finds(&never, &[&whole, SECRETS[3].as_bytes()].concat()));
    let mut name = Vec::new();
    add(&mut name, "Sm-CAFÉ");
    for there in ["Sm-CAFÉ", "SM-CAFÉ", "sm-café"] {
        let wide: Vec<u8> = there.encode_utf16().flat_map(u16::to_le_bytes).collect();
        for bytes in [there.as_bytes(), &wide] {
            assert!(finds(&name, &[&whole, bytes].concat()), "{there}");
        }
    }
    assert!(!finds(&name, &whole));
    drop((door, link, busy));
}

#[test]
#[ignore = "the program the tests look at"]
fn sample() {
    sample::does();
}
