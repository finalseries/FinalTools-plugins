//! The acceptance of 07 that needs a process and a window, with the program as it is built for tests:
//!
//!   cargo test -p system-monitor --features trial --test startup
//!   cargo test -p system-monitor --features trial --test startup -- --ignored   what takes minutes
//!
//! What is started here is in a hive and in folders of the test's own, of which Windows starts nothing. What this
//! computer starts is neither read nor changed: that is for a virtual machine (docs/system-monitor-m7.md).
#![cfg(windows)]

mod person;

use std::collections::{BTreeMap, BTreeSet};
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ft_plugin_run::host::Action;
use person::{pause, until, Person, Place, LONG};
use system_monitor::disk::Folder;
use system_monitor::startup::records::{Records, FILE};
use system_monitor::startup::switch::{off, Saved, BINARY, ON};
use system_monitor::startup::sys::{Roots, TEXT};
use system_monitor::startup::{Key, Origin};
use system_monitor::words::{self, Word};

fn exe() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_system-monitor-plugin"))
}

fn t(word: Word) -> String {
    word.text().to_string()
}

struct Case {
    place: Place,
    roots: Roots,
    folder: Folder,
}

fn text(of: &str) -> Vec<u8> {
    let units = of.encode_utf16().chain([0]);
    units.flat_map(u16::to_le_bytes).collect()
}

impl Case {
    /// With one in the person's part of the registry, and one of the computer's.
    fn new(name: &str) -> Case {
        let place = Place::new(name);
        std::fs::create_dir_all(place.startup()).unwrap();
        std::fs::create_dir_all(place.data("")).unwrap();
        let roots = Roots::apart(&place.startup());
        let folder = Folder::new(place.data(""));
        let case = Case {
            place,
            roots,
            folder,
        };
        let program = text(r"C:\Windows\System32\where.exe --secret");
        case.roots.plant(&case.key(), Some((TEXT, &program)));
        let of_all = Key::new(Origin::MachineRun, &units("Computer"));
        case.roots.plant(&of_all, Some((TEXT, &program)));
        case
    }

    fn key(&self) -> Key {
        Key::new(Origin::UserRun, &units("Tool"))
    }

    /// The page, with that one chosen.
    fn page(&self) -> Person {
        let person = self.place.open(exe());
        person.stays_back();
        person.presses(&t(words::STARTUP));
        person.presses_row("Tool");
        person.waits_for(&words::IS_CHOSEN.with(&["\u{2068}Tool"]), LONG);
        person
    }

    fn is_off(&self) -> bool {
        match self.roots.saved(&self.key()).unwrap() {
            Saved::None => false,
            Saved::Value(BINARY, bytes) => bytes[0] == 3,
            other => panic!("{other:?}"),
        }
    }

    /// Whether it is said there that this program switched it off, and whether that still counts.
    fn record(&self) -> Option<bool> {
        let Records::Known(book) = Records::read(&self.folder) else {
            panic!("the records cannot be read");
        };
        let saved = self.roots.saved(&self.key()).unwrap();
        book.find(&self.key())?;
        Some(book.by_us(&self.key(), &saved).is_some())
    }
}

fn units(of: &str) -> Vec<u16> {
    of.encode_utf16().collect()
}

/// SM-REQ-710, 711, 713, 718: within two seconds, and as it was before.
#[test]
fn one_is_switched_off_and_on_again() {
    let case = Case::new("switch");
    let person = case.page();
    for _ in 0..3 {
        let began = Instant::now();
        person.presses(&t(words::SWITCH_OFF));
        until("off", LONG, || case.is_off().then_some(()));
        let written = began.elapsed();
        person.waits_to_hear("已停用", LONG);
        let told = began.elapsed();
        println!("off after {written:?}, told after {told:?}");
        assert!(told < Duration::from_secs(2));
        assert!(case.is_off());
        assert_eq!(case.record(), Some(true));
        person.waits_for(&words::BY_US.text(), LONG);
        person.waits_for(&words::SWITCH_ON.text(), LONG);
        person.presses(&t(words::SWITCH_ON));
        person.waits_to_hear("已启用", LONG);
        assert_eq!(case.roots.saved(&case.key()), Ok(Saved::None));
        assert_eq!(case.record(), None);
        person.waits_without(&words::BY_US.text(), LONG);
    }
    // The one of all accounts is not switched, with whatever rights (C9).
    person.presses_row("Computer");
    person.waits_for(&words::LOCKED_MACHINE.text(), LONG);
    person.tries_to_press(&t(words::SWITCH_OFF));
    pause(500);
    let of_all = Key::new(Origin::MachineRun, &units("Computer"));
    assert_eq!(case.roots.saved(&of_all), Ok(Saved::None));
    person.closes();
}

/// SM-REQ-718, 719: what did not come of it is never said to have.
#[test]
fn what_does_not_work_is_said_as_it_is() {
    for (wish, word) in [
        ("startup-refused", "没有改变"),
        ("startup-ignored", "没有改变"),
        ("startup-unreadable", "无法确认"),
        ("records-full", "没有改变"),
    ] {
        let case = Case::new(wish);
        case.place.wish(wish);
        let person = case.page();
        person.presses(&t(words::SWITCH_OFF));
        person.waits_for(word, LONG);
        assert_eq!(case.is_off(), wish == "startup-unreadable", "{wish}");
        person.closes();
    }
    // Nothing is switched off that could not be written down (SM-REQ-736).
    let case = Case::new("records-busy");
    case.place.wish("records-busy");
    let person = case.page();
    person.waits_for(&words::RECORDS_BUSY.text(), LONG);
    person.waits_for(&words::LOCKED_RECORDS.text(), LONG);
    person.tries_to_press(&t(words::SWITCH_OFF));
    pause(500);
    assert!(!case.is_off());
    person.closes();
}

/// SM-REQ-732: ended at any moment there is one of the two, and never one that is off without being said to be.
#[test]
fn ended_at_any_moment_it_is_known_what_is_so() {
    let (off, on) = (words::SWITCH_OFF, words::SWITCH_ON);
    for (moment, does) in [
        ("startup-recorded", off),
        ("startup-written", off),
        ("startup-written", on),
        ("startup-settled", on),
    ] {
        let case = Case::new(&format!("{moment}-{}", does == on));
        let person = case.page();
        if does == on {
            person.presses(&t(off));
            person.waits_to_hear("已停用", LONG);
            person.waits_for(&t(on), LONG);
        }
        case.place.wish(moment);
        person.presses(&t(does));
        let is_there = || {
            let said = case.place.said("startup.txt");
            said.iter().any(|l| l == moment).then_some(())
        };
        until(moment, LONG, is_there);
        person.killed();
        case.place.unwish(moment);
        let is_off = case.is_off();
        assert_eq!(is_off, does == off && moment != "startup-recorded");
        assert_eq!(case.record(), Some(is_off), "{moment}");

        let person = case.page();
        match is_off {
            true => person.waits_for(&words::BY_US.text(), LONG),
            // The record of what never was goes by itself.
            false => until("no record", LONG, || case.record().is_none().then_some(())),
        }
        person.closes();
    }
}

/// Always the same row of numbers for the same start, which is printed.
struct Chance(u64);

impl Chance {
    fn new() -> Chance {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        println!("chance {}", now.as_nanos() as u64);
        Chance(now.as_nanos() as u64 | 1)
    }

    fn below(&mut self, end: usize) -> usize {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) as usize % end
    }
}

type Dump = BTreeMap<String, Vec<u8>>;

/// All there is at every place, to the last byte: what is started, and what is saved of its switch.
fn dump(case: &Case) -> Dump {
    let mut all = Dump::new();
    for of in [Origin::UserRun, Origin::MachineRun, Origin::MachineRun32] {
        for value in case.roots.values(of).unwrap() {
            all.insert(
                format!("{of:?} {:?}", String::from_utf16_lossy(&value.name)),
                [&value.kind.to_le_bytes()[..], &value.bytes.unwrap()].concat(),
            );
        }
    }
    for of in ["user", "machine"] {
        for file in std::fs::read_dir(case.place.startup().join(of)).unwrap() {
            let file = file.unwrap();
            let about = file.metadata().unwrap();
            let mut content = std::fs::read(file.path()).unwrap();
            content.extend(about.last_write_time().to_le_bytes());
            content.extend(about.file_attributes().to_le_bytes());
            all.insert(format!("{of} {:?}", file.file_name()), content);
        }
    }
    all
}

/// The switch of each, by its place in the list of keys.
fn switches(case: &Case, keys: &[Key]) -> Vec<Saved> {
    keys.iter().map(|k| case.roots.saved(k).unwrap()).collect()
}

/// The first automatic check of 07 (SM-REQ-712, 713, 717 to 720), in places Windows knows nothing of. With Windows' own it
/// is done in a virtual machine.
#[test]
#[ignore = "takes five minutes"]
fn a_hundred_switches_change_nothing_else() {
    let case = Case::new("hundred");
    let mut chance = Chance::new();
    let mut keys = Vec::new();
    for n in 0..60 {
        // Every fifth has one of its name at the other place.
        let own = format!("Item{:02}x.cmd", if n % 5 == 4 { n - 1 } else { n });
        let of = [Origin::UserRun, Origin::UserFolder][n % 2];
        let key = Key::new(of, &units(&own));
        match of {
            Origin::UserRun => {
                let bytes = text(&format!(r"C:\Apps\{n}.exe --number {n}"));
                case.roots.plant(&key, Some((TEXT, &bytes)));
            }
            _ => {
                std::fs::write(case.place.startup().join("user").join(&own), n.to_string()).unwrap()
            }
        }
        // A third has no switch yet. The last ten were off before, and nobody goes near them.
        let mut six = [0; 12];
        six[0] = 6;
        let before = match n {
            50.. => Some(off(n as u64)),
            _ => [None, Some(ON), Some(six)][n % 3],
        };
        if let Some(bytes) = before {
            case.roots.turn(&key, Some((BINARY, &bytes)));
        }
        keys.push(key);
    }
    let (first, all) = (switches(&case, &keys), dump(&case));
    let person = case.place.open(exe());
    person.stays_back();
    person.presses(&t(words::STARTUP));
    person.waits_for(&t(words::SWITCH_OFF), LONG);
    let mut is_off = [false; 50];
    let mut turn = |n: usize| {
        let key = &keys[n];
        let before = switches(&case, &keys);
        person.goes_to(&t(words::STARTUP_SEARCH));
        person.key(0x1b);
        let name = String::from_utf16(&key.name).unwrap();
        person.types(name.trim_end_matches(".cmd"));
        let place = match key.origin {
            Origin::UserRun => words::SOURCE_RUN,
            _ => words::SOURCE_FOLDER,
        };
        person.presses_row_with(&name, &place.text());
        let (word, told) = match is_off[n] {
            false => (words::SWITCH_OFF, "已停用"),
            true => (words::SWITCH_ON, "已启用"),
        };
        until("the button", LONG, || {
            person.tries_to_press(&t(word));
            pause(30);
            (case.roots.saved(key).unwrap() != before[n]).then_some(())
        });
        is_off[n] = !is_off[n];
        until("the end of it", LONG, || {
            let Records::Known(book) = Records::read(&case.folder) else {
                return None;
            };
            let count = is_off.iter().filter(|o| **o).count();
            (book.entries().count() == count).then_some(())
        });
        person.waits_for(told, LONG);
        for (at, (now, before)) in switches(&case, &keys).iter().zip(&before).enumerate() {
            assert_eq!(now == before, at != n, "{at} as {n} was switched");
        }
        assert_eq!(dump(&case), all, "nothing that is started is another");
        is_off[n]
    };
    let mut off_now = BTreeSet::new();
    for _ in 0..100 - 10 {
        let n = chance.below(50);
        match turn(n) {
            true => off_now.insert(n),
            false => off_now.remove(&n),
        };
    }
    for n in off_now {
        turn(n);
    }
    person.closes();
    assert_eq!(switches(&case, &keys), first);
    assert_eq!(dump(&case), all);
}

/// The third of them (SM-EDGE-701): ended whenever it may be, twenty times each way.
#[test]
fn ended_whenever_it_may_be_there_is_no_third_way() {
    let mut chance = Chance::new();
    let mut seen = BTreeMap::new();
    let case = Case::new("chance");
    let what = dump(&case);
    for n in 0..40 {
        let goes_off = !case.is_off();
        let person = case.page();
        let word = t([words::SWITCH_ON, words::SWITCH_OFF][usize::from(goes_off)]);
        let after = Duration::from_micros(chance.below(60_000) as u64);
        person.killed_during(after, |person| person.tries_to_press(&word));
        let (is_off, record) = (case.is_off(), case.record());
        // Off without a record there is not. A record of what is on says nothing, and goes with the next start.
        assert_eq!(record.unwrap_or(false), is_off, "{n}: {record:?}");
        assert_eq!(dump(&case), what);
        *seen.entry((goes_off, is_off, record)).or_insert(0) += 1;
    }
    println!("which way, off, record: {seen:?}");
}

/// The records are as they were, whatever another program did (SM-REQ-717).
#[test]
fn what_was_changed_since_is_not_switched_unseen() {
    let case = Case::new("since");
    let person = case.page();
    person.presses(&t(words::SWITCH_OFF));
    person.waits_to_hear("已停用", LONG);
    let program = text(r"C:\Windows\System32\whoami.exe");
    case.roots.plant(&case.key(), Some((TEXT, &program)));
    // The page has it within ten seconds (SM-REQ-708), and then it asks.
    person.waits_for("whoami.exe", Duration::from_secs(10));
    person.presses(&t(words::SWITCH_ON));
    person.waits_for(&words::SWITCH_ASK_CHANGED.text(), LONG);
    assert!(case.is_off());
    person.presses(&t(words::CANCEL));
    pause(500);
    assert!(case.is_off());
    person.closes();
}

/// The window that comes before the plug-in goes, by FinalTools' own host.
fn asked(case: &Case) -> Person {
    let mut run = case.place.launch(exe());
    run.tell(|h| h.removing());
    let person = Person::at(run);
    person.stays_back();
    person.waits_for(&words::REMOVE_DATA.text(), LONG);
    // An answer counts half a second after the question could be read.
    pause(1000);
    person
}

/// The process ends by itself then.
fn answer(mut person: Person) -> bool {
    let is_it = |a: &Action| matches!(a, Action::Removal { .. });
    let answer = person.run().wait(Duration::from_secs(10), is_it);
    until("its end", LONG, || (!person.is_there()).then_some(()));
    matches!(answer, Action::Removal { go: true })
}

/// SM-REQ-133, 737 to 740.
#[test]
fn before_it_goes_it_says_what_stays_off() {
    let case = Case::new("removal");
    let person = case.page();
    person.presses(&t(words::SWITCH_OFF));
    person.waits_to_hear("已停用", LONG);
    person.closes();
    // One that Windows' settings switched off is not this program's.
    let other = Key::new(Origin::UserRun, &units("Windows did it"));
    case.roots.plant(&other, Some((TEXT, &text("a.exe"))));
    case.roots.turn(&other, Some((BINARY, &off(5))));
    let saved = case.roots.saved(&case.key());
    let names = case.place.names();
    let records = case.place.read(FILE);
    let is_as_it_was = || {
        assert_eq!(case.place.names(), names);
        assert_eq!(case.place.read(FILE), records);
        assert_eq!(case.roots.saved(&case.key()), saved);
    };

    let person = asked(&case);
    assert!(person.row("Tool").is_some());
    assert!(!person.finds("Windows did it"));
    is_as_it_was();
    person.presses(&t(words::CANCEL));
    assert!(!answer(person));
    is_as_it_was();

    // Enter at once: the data stays.
    let person = asked(&case);
    person.has_the_keyboard();
    person.key(0x0d);
    assert!(answer(person));
    is_as_it_was();

    // What it stands for is gone, and Windows still has it switched off.
    case.roots.plant(&case.key(), None);
    let person = asked(&case);
    person.waits_for(&words::REMOVE_GONE.text(), LONG);
    case.place.wish("delete-fails");
    person.presses(&t(words::REMOVE_DELETE));
    pause(300);
    is_as_it_was();
    person.presses(&t(words::REMOVE));
    person.waits_for("window.json", LONG);
    person.presses(&t(words::DONE));
    assert!(answer(person));
    assert_eq!(case.place.names(), ["window.json"]);
    assert_eq!(case.roots.saved(&case.key()), saved, "it stays off");
}

/// SM-REQ-740.
#[test]
fn records_that_cannot_be_read_do_not_keep_it_from_going() {
    let case = Case::new("removal-broken");
    case.place.put(FILE, b"nothing");
    let person = asked(&case);
    person.waits_for(&words::REMOVE_HAS_MORE.text(), LONG);
    person.presses(&t(words::REMOVE));
    assert!(answer(person));
    assert_eq!(case.place.read(FILE).as_deref(), Some(&b"nothing"[..]));
}

/// While its window is open it is not removed, and the window stays.
#[test]
fn one_that_is_open_is_not_removed() {
    let case = Case::new("removal-open");
    let person = case.place.open(exe());
    let mut other = case.place.launch(exe());
    other.tell(|h| h.removing());
    let box_of_it = until("what it says", LONG, || {
        person::windows(other.pid()).first().copied()
    });
    // SAFETY: a message without pointers.
    unsafe {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
        PostMessageW(Some(box_of_it), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap();
    }
    let is_it = |a: &Action| matches!(a, Action::Removal { .. });
    let answer = other.wait(Duration::from_secs(10), is_it);
    assert!(matches!(answer, Action::Removal { go: false }));
    assert!(person.is_there());
    person.closes();
}

/// SM-EDGE-715: a thousand, on the page and as it goes.
#[test]
fn a_thousand_are_there_and_can_be_read_to_the_last() {
    use system_monitor::startup::records::{Book, Entry};
    use system_monitor::startup::What;
    let case = Case::new("thousand");
    let mut book = Book::default();
    for n in 0..1000 {
        let key = Key::new(Origin::UserRun, &units(&format!("Item {n:04}")));
        let bytes = text(&format!(r"C:\Apps\{n}.exe"));
        case.roots.plant(&key, Some((TEXT, &bytes)));
        let wrote = off(n);
        case.roots.turn(&key, Some((BINARY, &wrote)));
        let wrote = Saved::Value(BINARY, wrote.to_vec());
        let what = What::Value(TEXT, Arc::from(bytes));
        book = book.with(Entry::new(key, 1, wrote, Saved::None, &what).unwrap());
    }
    book.save(&case.folder).unwrap();

    let person = case.place.open(exe());
    person.stays_back();
    let began = Instant::now();
    person.presses(&t(words::STARTUP));
    until("rows", LONG, || person.row("Item 0000"));
    println!("a thousand after {:?}", began.elapsed());
    assert!(began.elapsed() < Duration::from_secs(2));
    assert!(person.reacts_within(500));
    person.closes();

    let person = asked(&case);
    assert_eq!(person.rows().len(), 1000);
    assert!(person.row("Item 0999").is_some());
    person.has_the_keyboard();
    for key in [0x23, 0x24, 0x22, 0x21] {
        person.key(key);
        assert!(person.reacts_within(500), "{key}");
    }
    person.presses(&t(words::CANCEL));
    assert!(!answer(person));
}
