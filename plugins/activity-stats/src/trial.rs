//! Only in a build for tests (`--features trial`): where it keeps its data, and the ways to make it fail that the
//! acceptance needs. A file of these names in the folder `ACTIVITY_STATS_TRIAL` has each happen as long as it is there:
//!
//!   state-unread, settings-unread   what the person chose cannot be read: another program has the file
//!   save-fails     none of the files can be written: the disk is full
//!   stats-full, stats-denied   what is recorded cannot be saved: the disk is full, or nobody may write to the folder
//!   copies-fail    no copy of it can be made
//!   quick          it is saved a moment after it was counted, and not most of a minute
//!   types          a key is pressed twenty times a second; `typed.txt` has when, each before it is counted
//!   press          one key is pressed so often at once, and once for each new content: its number, how often, and any word
//!   sample         some of everything there is was done just before the start
//!   clock          the computer shows another time: by so many milliseconds as the file says
//!   delete-fails   where the window was cannot be deleted
//!   no-keyboard, no-mouse   Windows refuses to tell what is done with it
//!   listens        what is done with the real ones is counted. Without it nothing of the person at this computer is
//!   level-unknown  Windows does not say what the program in front may do
//!   no-size        the screens do not say how large they are
//!   page-fails     the page that is shown breaks down as it is drawn
//!   administrator  the program takes itself for an administrator's
//!   rights-unknown what it may do cannot be read
//!   old-windows    Windows is older than it may be
//!   login          the sign-in is the one of that name in the file
//!   pseudo         the texts are those of the language for tests: marked, and half as long again
//!   text-200       Windows has text at twice the usual size
//!   dark, contrast Windows is dark, or has a contrast theme
//!   icon-fails     there is no icon to be had in the taskbar
//!   icon-there     there is one, though this desktop has no taskbar
//!   behind         the window comes up without taking the keyboard from the person at this computer
//!   quiet          none of these is looked for later on: for measuring
//!   flood          20 MB go to the log, once
//!   breaks         every kind of mistake is noted once, with the words of that file in a panic
//!   clipboard      what is copied goes to copied.txt, and not into the clipboard of the person at this computer
//!
//! `ACTIVITY_STATS_DATA` is the folder of the data. What it has to say it writes to the first folder: `ready.txt` has when the
//! window could be used, `pressed.txt` each `press` that was counted, `icon.txt` each face of the icon, `told.txt` what the person was told beside it.

use std::io::{Error, Write as _};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use crate::diagnostics::{note, Event};
use crate::disk::{Folder, Step};
use crate::resident::book::{Ask, Books};
use crate::stats::day::{Count, Counts, Keys, News, Of, Totals};
use crate::stats::when::When;
use crate::stats::{copy, set};
use crate::system::{Contrast, Look};
use crate::{frame, store, system, time};

fn place() -> Option<&'static PathBuf> {
    static PLACE: OnceLock<Option<PathBuf>> = OnceLock::new();
    PLACE
        .get_or_init(|| std::env::var_os("ACTIVITY_STATS_TRIAL").map(PathBuf::from))
        .as_ref()
}

pub fn wants(name: &str) -> bool {
    place().is_some_and(|p| p.join(name).exists())
}

pub fn text(name: &str) -> Option<String> {
    let text = std::fs::read_to_string(place()?.join(name)).ok()?;
    Some(text.trim().to_owned())
}

/// A line more in the file `name`.
pub fn say(name: &str, line: &str) {
    if let Some(place) = place() {
        let file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(place.join(name));
        // At once, so that those of several threads do not mix.
        let line = format!("{line}\n");
        let _ = file.and_then(|mut f| f.write_all(line.as_bytes()));
    }
}

/// Microseconds since 1970.
pub fn now() -> u128 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |d| d.as_micros())
}

pub fn is_quick() -> bool {
    static QUICK: OnceLock<bool> = OnceLock::new();
    *QUICK.get_or_init(|| wants("quick"))
}

/// By how much the computer shows another time, in milliseconds. It is looked for at the start, and in [`watch`].
static APART: AtomicI64 = AtomicI64::new(0);

pub fn apart() -> i64 {
    static FIRST: std::sync::Once = std::sync::Once::new();
    FIRST.call_once(look_for_clock);
    APART.load(Ordering::Relaxed)
}

fn look_for_clock() {
    let apart = text("clock").and_then(|t| t.parse().ok());
    APART.store(apart.unwrap_or(0), Ordering::Relaxed);
}

pub fn is_pseudo() -> bool {
    static PSEUDO: OnceLock<bool> = OnceLock::new();
    *PSEUDO.get_or_init(|| wants("pseudo"))
}

pub fn folder() -> Option<Folder> {
    let path = std::env::var_os("ACTIVITY_STATS_DATA")?;
    Some(Folder::with_fault(path, |step, name| {
        let of = |code| Some(Error::from_raw_os_error(code));
        match step {
            Step::Read if name == store::STATE && wants("state-unread") => of(32),
            Step::Read if name == store::SETTINGS && wants("settings-unread") => of(32),
            Step::Remove if name == frame::FILE && wants("delete-fails") => of(5),
            Step::Write if store::is_own(name) && wants("save-fails") => of(112),
            Step::Write if set::is_own(name) && wants("stats-full") => of(112),
            Step::Write if set::is_own(name) && wants("stats-denied") => of(5),
            Step::Write if copy::is_own(name) && wants("copies-fail") => of(112),
            _ => None,
        }
    }))
}

/// What says that the person has answered since the plug-in was installed: beside the data. The host of the tests has another
/// folder for the plug-in each time.
pub fn mark() -> Option<PathBuf> {
    let data = PathBuf::from(std::env::var_os("ACTIVITY_STATS_DATA")?);
    Some(data.with_file_name(store::INSTALLED))
}

/// One for each folder of data, beside the person's own.
pub fn instance() -> Option<String> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let path = std::env::var_os("ACTIVITY_STATS_DATA")?;
    let mut hash = DefaultHasher::new();
    path.hash(&mut hash);
    Some(format!("ActivityStatsTrial-{:016x}", hash.finish()))
}

pub fn look() -> Option<Look> {
    let contrast = Contrast {
        window: 0x202020,
        text: 0xffffff,
        highlight: 0x8ee3f0,
        on_highlight: 0x263b50,
    };
    let look = Look {
        dark: wants("dark"),
        contrast: wants("contrast").then_some(contrast),
        text: if wants("text-200") { 2. } else { 1. },
    };
    ["dark", "contrast", "text-200"]
        .iter()
        .any(|n| wants(n))
        .then_some(look)
}

/// A key was pressed so often just now.
fn press(key: u16, many: u64) -> News {
    let mut news = News::default();
    if let Some(when) = When::of(time::now(), system::local) {
        let mut totals = Totals::default();
        let hour = totals.hours.entry(when.hour()).or_default();
        hour.more(Count::Keys, many);
        news.days.insert(when.day, totals);
        news.keys.insert(when.day, Keys::from([(key, many)]));
    }
    news
}

/// Some of everything.
fn sample() -> News {
    let mut news = press(30, 12_480);
    for day in news.days.values_mut() {
        day.of_mut(Of::NoKeyboard).add(0, 12);
        day.of_mut(Of::NoMouse).add(0, 12);
        for hour in day.hours.values_mut() {
            hour.add(&Counts::of(&[
                (Count::Left, 2_315),
                (Count::Right, 204),
                (Count::Middle, 18),
                (Count::Back, 7),
                (Count::ScrollUp, 340 * 120),
                (Count::ScrollDown, 1_902 * 120 + 60),
                (Count::ScrollRight, 1),
                (Count::Distance, 386_400_000),
            ]));
        }
    }
    news
}

/// Looks for those that may come and go while the program runs.
pub fn watch(books: Books) {
    std::thread::spawn(move || {
        if wants("sample") {
            books.ask(Ask::News(Box::new(sample())));
        }
        let mut pressed = None;
        while !wants("quiet") {
            look_for_clock();
            if wants("types") {
                say("typed.txt", &now().to_string());
                books.ask(Ask::News(Box::new(press(30, 1))));
            }
            let asked = text("press");
            if asked != pressed {
                let words = asked.as_deref().unwrap_or_default();
                let mut numbers = words.split(' ').map_while(|n| n.parse::<u64>().ok());
                if let (Some(key), Some(many)) = (numbers.next(), numbers.next()) {
                    books.ask(Ask::News(Box::new(press(key as u16, many))));
                    say("pressed.txt", words);
                    pressed = asked;
                }
            }
            once("flood", || {
                (0..80_000).for_each(|n| note(Event::Trial(n)));
                true
            });
            once("breaks", || {
                // Another program may have it for a moment.
                let Some(words) = text("breaks") else {
                    return false;
                };
                let _ = std::thread::spawn(move || panic!("{words}")).join();
                for event in [
                    Event::PageFailed(0),
                    Event::NotWritten(0, 112),
                    Event::FrameNotSaved(5),
                    Event::WindowNotStarted(2),
                    Event::WindowEndedByForce,
                ] {
                    note(event);
                }
                true
            });
            std::thread::sleep(Duration::from_millis(50));
        }
    });
}

/// Does it when the file is there, and says so in another that is then there as well. Until it was done it is tried again.
fn once(name: &str, does: impl FnOnce() -> bool) {
    let done = format!("{name}-done.txt");
    if wants(name) && !wants(&done) && does() {
        say(&done, "");
    }
}
