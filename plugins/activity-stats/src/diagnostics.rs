//! The log of what went wrong here (AS-REQ-125 to 127). An event has a name and numbers and no text at all, so nothing
//! of a process, an account or this computer can get into it.

use std::fmt::Write as _;
use std::fs::File;
use std::io::{ErrorKind, Write as _};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use crate::disk::{held, Content, Folder};
use crate::status::{Problem, State};

/// The folder it is in.
pub const FOLDER: &str = "log";

/// Nine files of a mebibyte are less than the 10 MB of AS-REQ-127, also with the two lines that each may be longer by: each
/// process of the program looks how long it is before every line it writes.
const FILES: usize = 9;
const LENGTH: u64 = 1 << 20;
/// How much of it is in the diagnostic information.
const LAST: usize = 40;

#[derive(Clone, Copy, Debug)]
pub enum Event {
    /// The process FinalTools starts: whether it did so with itself.
    Started(bool),
    Ended,
    EndedBadlyBefore,
    WindowStarted,
    WindowEnded,
    WindowNotStarted(i32),
    /// It did not end in time when all of the program was to.
    WindowEndedByForce,
    PageFailed(u32),
    /// One of [`crate::status::State`], by its place.
    State(u32),
    /// A problem there is from now on, or that is over ([`crate::status::Problem::code`]).
    Problem(u32, bool),
    /// Which of the files, and Windows' number for it.
    NotWritten(u32, i32),
    FrameNotSaved(i32),
    /// Where in the source: the number of the file ([`source`]), and the line.
    Panic(u32, u32),
    #[cfg(feature = "trial")]
    Trial(u32),
}

impl Event {
    fn line(self, time: i64) -> String {
        let mut line = crate::time::text(time);
        line.push_str("Z ");
        let _ = match self {
            Event::Started(is_kept) => write!(
                line,
                "started version={} kept={}",
                env!("CARGO_PKG_VERSION"),
                u8::from(is_kept)
            ),
            Event::Ended => write!(line, "ended"),
            Event::EndedBadlyBefore => write!(line, "ended-badly-before"),
            Event::WindowStarted => write!(line, "window-started"),
            Event::WindowEnded => write!(line, "window-ended"),
            Event::WindowNotStarted(code) => write!(line, "window-not-started code={code}"),
            Event::WindowEndedByForce => write!(line, "window-ended-by-force"),
            Event::PageFailed(page) => write!(line, "page-failed page={page}"),
            Event::State(state) => write!(line, "state is={state}"),
            Event::Problem(problem, is) => {
                write!(line, "problem code={problem} there={}", u8::from(is))
            }
            Event::NotWritten(file, code) => write!(line, "not-written file={file} code={code}"),
            Event::FrameNotSaved(code) => write!(line, "window-not-saved code={code}"),
            Event::Panic(file, at) => write!(line, "panic file={file} line={at}"),
            #[cfg(feature = "trial")]
            Event::Trial(n) => write!(line, "trial n={n} {}", "x".repeat(200)),
        };
        line.push('\n');
        line
    }
}

/// A number for a file of the source, by the last two parts of its path: what is in the log is no text, and who reads it can
/// see that it is none. Which file it is says the test `which_file_a_number_stands_for`.
pub fn source(file: &str) -> u32 {
    let cut = file.rmatch_indices(['/', '\\']).nth(1);
    let short = cut.map_or(file, |(at, _)| &file[at + 1..]);
    // FNV-1a: it is the same with every compiler.
    short.bytes().fold(0x811c_9dc5, |hash, b| {
        let b = if b == b'\\' { b'/' } else { b };
        (hash ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

/// How much there is, and the lines that came last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub files: usize,
    pub bytes: u64,
}

pub struct Log {
    folder: Folder,
    /// With where it is, whatever it was reached by.
    file: Option<(File, PathBuf)>,
}

fn name(number: u64) -> String {
    format!("log-{number:06}.txt")
}

pub fn is_own(file: &str) -> bool {
    number(file).is_some()
}

/// Only of a name that [`name`] gives: a file that is called almost so is somebody else's.
fn number(file: &str) -> Option<u64> {
    let digits = file.strip_prefix("log-")?.strip_suffix(".txt")?;
    let number = digits.parse().ok()?;
    (name(number) == file).then_some(number)
}

impl Log {
    pub fn new(folder: Folder) -> Log {
        Log { folder, file: None }
    }

    /// The oldest first, by number.
    fn names_in(folder: &Folder) -> std::io::Result<Vec<String>> {
        let mut names = folder.names()?;
        names.retain(|n| number(n).is_some());
        names.sort_by_key(|n| number(n));
        Ok(names)
    }

    /// The file to write to: the last one until it is full, then another, and the oldest go. It fails where the folder is a way
    /// to another, or others may read what is in it: nothing is written or removed there.
    fn file(&mut self) -> std::io::Result<&mut File> {
        // The other process writes to it as well, and since the last line others may have been let in, or it was moved away.
        let goes_on = match &self.file {
            Some((file, at)) => {
                file.metadata()?.len() < LENGTH && held::is_own(file)? && held::place(file)? == *at
            }
            None => false,
        };
        if !goes_on {
            self.file = None;
            let file = match self.next() {
                // The other process was faster.
                Err(e) if e.kind() == ErrorKind::AlreadyExists => self.next(),
                next => next,
            }?;
            let at = held::place(&file)?;
            self.file = Some((file, at));
        }
        Ok(&mut self.file.as_mut().expect("opened above").0)
    }

    fn next(&self) -> std::io::Result<File> {
        let folder = self.folder.made()?;
        if !folder.is_private()? {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let mut names = Log::names_in(&folder)?;
        let last = names.last().and_then(|n| number(n)).unwrap_or(0);
        // One that may be somewhere else as well, or that others may read, is left as it is.
        let before = names.last().map(|n| folder.append(n)).transpose()?;
        if let Some(file) = before.flatten() {
            if file.metadata()?.len() < LENGTH {
                return Ok(file);
            }
        }
        let next = last.checked_add(1).ok_or(ErrorKind::InvalidData)?;
        names.push(name(next));
        for name in &names[..names.len().saturating_sub(FILES)] {
            folder.remove(name)?;
        }
        folder.make(&name(next))
    }

    /// Nothing else depends on whether it can be written.
    pub fn write(&mut self, event: Event, time: i64) {
        let line = event.line(time);
        let written = self.file().and_then(|file| file.write_all(line.as_bytes()));
        if written.is_err() {
            self.file = None;
        }
    }

    pub fn summary(&self) -> std::io::Result<Summary> {
        // Where it is a way to another folder, what is there is none of this.
        let Some(folder) = self.folder.held()? else {
            return Ok(Summary::default());
        };
        let names = Log::names_in(&folder)?;
        let mut bytes = 0;
        for name in &names {
            bytes += std::fs::symlink_metadata(folder.path().join(name))?.len();
        }
        Ok(Summary {
            files: names.len(),
            bytes,
        })
    }

    /// What is shown and copied: of files that are this account's alone, and only what an [`Event`] says. Somebody else may
    /// have put a file there, or something in one.
    pub fn last(&self) -> std::io::Result<String> {
        let Some(folder) = self.folder.held()? else {
            return Ok(String::new());
        };
        let names = Log::names_in(&folder)?;
        let mut lines: Vec<String> = Vec::new();
        for name in names.iter().rev().take(2) {
            let Some(Content::Bytes(bytes)) = folder.read_own(name, 2 * LENGTH)? else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            let own = text.lines().filter(|l| is_line(l));
            let mut own: Vec<String> = own.map(str::to_owned).collect();
            own.append(&mut lines);
            lines = own;
            if lines.len() >= LAST {
                break;
            }
        }
        let last = lines.split_off(lines.len().saturating_sub(LAST));
        Ok(last.join("\n"))
    }

    /// Removes all of it. Whether nothing is left.
    pub fn clear(&mut self) -> bool {
        self.file = None;
        let held = match self.folder.held() {
            Ok(Some(held)) => held,
            // There is none, or it is a way to another folder, where nothing is removed.
            other => return other.is_ok(),
        };
        let Ok(names) = Log::names_in(&held) else {
            return false;
        };
        // Each is tried, whatever became of the one before.
        let left = names.iter().filter(|n| held.remove(n).is_err()).count();
        left == 0
    }
}

/// Whether that is a number as it is written here, and one of these.
fn is_in(value: &str, all: impl std::ops::RangeBounds<i64>) -> bool {
    let number = value.parse::<i64>().ok();
    number.is_some_and(|n| all.contains(&n) && n.to_string() == value)
}

/// As [`crate::time::text`] writes it.
fn is_time(text: &str) -> bool {
    const PARTS: [(usize, &str, i64, i64); 6] = [
        (4, "-", 1970, 9999),
        (2, "-", 1, 12),
        (2, " ", 1, 31),
        (2, ":", 0, 23),
        (2, ":", 0, 59),
        (2, "", 0, 59),
    ];
    let mut rest = text;
    let fits = PARTS.iter().all(|(long, then, from, to)| {
        let Some((digits, after)) = rest.split_at_checked(*long) else {
            return false;
        };
        let is_digits = digits.bytes().all(|b| b.is_ascii_digit());
        let is_it = is_digits && digits.parse().is_ok_and(|n| (*from..=*to).contains(&n));
        let after = after.strip_prefix(then);
        rest = after.unwrap_or_default();
        is_it && after.is_some()
    });
    fits && rest.is_empty()
}

/// Whether `value` may be what an event of that name has under `key`.
fn is_sound(kind: &str, key: &str, value: &str) -> bool {
    match (kind, key) {
        // It may be from before an update.
        (_, "version") => {
            value.split('.').count() == 3 && value.split('.').all(|n| is_in(n, 0..=999))
        }
        (_, "kept" | "there") => is_in(value, 0..=1),
        (_, "page") => is_in(value, 0..=9),
        (_, "is") => is_in(value, 0..State::ALL.len() as i64),
        ("problem", "code") => Problem::ALL.iter().any(|p| p.code().to_string() == value),
        ("not-written", "file") => is_in(value, 0..=2),
        (_, "code") => is_in(value, i64::from(i32::MIN)..=i64::from(i32::MAX)),
        _ => is_in(value, 0..=i64::from(u32::MAX)),
    }
}

/// Whether a line is one that [`Event::line`] gives: a time, a name and numbers.
pub fn is_line(line: &str) -> bool {
    const KINDS: [(&str, &[&str]); 14] = [
        ("started", &["version", "kept"]),
        ("ended", &[]),
        ("ended-badly-before", &[]),
        ("window-started", &[]),
        ("window-ended", &[]),
        ("window-not-started", &["code"]),
        ("window-ended-by-force", &[]),
        ("page-failed", &["page"]),
        ("state", &["is"]),
        ("problem", &["code", "there"]),
        ("not-written", &["file", "code"]),
        ("window-not-saved", &["code"]),
        ("panic", &["file", "line"]),
        ("trial", &["n"]),
    ];
    let Some((time, what)) = line.split_once("Z ") else {
        return false;
    };
    let mut words = what.split(' ');
    let kind = words.next().unwrap_or_default();
    let Some((_, keys)) = KINDS.iter().find(|(k, _)| *k == kind) else {
        return false;
    };
    let has_keys = keys.iter().all(|key| {
        let of = words.next().and_then(|w| w.split_once('='));
        of.is_some_and(|(k, value)| k == *key && is_sound(kind, key, value))
    });
    // Only to make it long.
    let rest = words.collect::<String>();
    let is_done = rest.is_empty() || kind == "trial" && rest.bytes().all(|b| b == b'x');
    is_time(time) && has_keys && is_done
}

enum Ask {
    Note(Event, i64),
    Done(Sender<()>),
    Summary(Sender<Option<Summary>>),
    Last(Sender<Option<String>>),
    Clear(Sender<bool>),
}

/// The way to the thread that writes.
static WAY: Mutex<Option<Sender<Ask>>> = Mutex::new(None);

/// Starts the thread. What was noted before is lost. No file stays open when there is nothing to write: the program has two processes. What
/// one of them has open the other could not clear, and what one of them has filled the other would go on writing to.
pub fn start(folder: Folder) {
    let (tx, rx) = channel();
    *WAY.lock().unwrap_or_else(PoisonError::into_inner) = Some(tx);
    std::thread::spawn(move || work(Log::new(folder), &rx));
}

fn work(mut log: Log, asks: &Receiver<Ask>) {
    while let Ok(mut ask) = asks.recv() {
        // All that waits at once, with the file opened but once for it.
        loop {
            match ask {
                Ask::Note(event, time) => log.write(event, time),
                Ask::Done(to) => {
                    log.file = None;
                    let _ = to.send(());
                }
                Ask::Summary(to) => drop(to.send(log.summary().ok())),
                Ask::Last(to) => drop(to.send(log.last().ok())),
                Ask::Clear(to) => drop(to.send(log.clear())),
            }
            match asks.try_recv() {
                Ok(next) => ask = next,
                Err(_) => break,
            }
        }
        log.file = None;
    }
}

fn ask(ask: Ask) {
    if let Some(way) = &*WAY.lock().unwrap_or_else(PoisonError::into_inner) {
        let _ = way.send(ask);
    }
}

pub fn note(event: Event) {
    ask(Ask::Note(event, crate::time::now()));
}

/// Asked from a thread that may wait. None when it cannot be had.
pub fn summary() -> Option<Summary> {
    let (tx, rx) = channel();
    ask(Ask::Summary(tx));
    rx.recv().ok()?
}

pub fn last() -> Option<String> {
    let (tx, rx) = channel();
    ask(Ask::Last(tx));
    rx.recv().ok()?
}

pub fn clear() -> bool {
    let (tx, rx) = channel();
    ask(Ask::Clear(tx));
    rx.recv().unwrap_or(false)
}

/// Waits up to `limit` for the writer to process earlier requests, even if a write failed.
pub fn finish(limit: Duration) {
    let (tx, rx) = channel();
    ask(Ask::Done(tx));
    let _ = rx.recv_timeout(limit);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::tests::{leads, lets_in, Temp};
    use crate::disk::Step;

    #[test]
    fn the_writer_answers_after_earlier_notes_without_listing_the_files_again() {
        let temp = Temp::new();
        let (listed, lists) = channel();
        let folder = Folder::with_fault(&temp.0, move |step, _| {
            if step == Step::List {
                listed.send(()).unwrap();
            }
            None
        });
        let (tx, rx) = channel();
        let writer = std::thread::spawn(move || work(Log::new(folder), &rx));
        tx.send(Ask::Note(Event::Started(false), 0)).unwrap();
        let (late, gone) = channel();
        drop(gone);
        tx.send(Ask::Done(late)).unwrap();
        tx.send(Ask::Note(Event::Ended, 1)).unwrap();
        let (done, reply) = channel();
        tx.send(Ask::Done(done)).unwrap();
        reply.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(lists.try_iter().count(), 2, "only for the two notes");
        let text = std::fs::read_to_string(temp.0.join("log-000001.txt")).unwrap();
        assert!(text.ends_with("ended\n"));

        let (summary, reply) = channel();
        tx.send(Ask::Summary(summary)).unwrap();
        drop(tx);
        writer.join().unwrap();
        assert_eq!(reply.recv().unwrap().unwrap().bytes, text.len() as u64);
        assert_eq!(lists.try_iter().count(), 1, "the requested summary");
    }

    #[test]
    fn it_never_gets_longer_than_it_may_and_the_newest_stays() {
        let temp = Temp::new();
        let mut log = Log::new(Folder::new(&temp.0));
        // 20 MB.
        let line = Event::PageFailed(1).line(0).len() as u64;
        for n in 0..(20_000_000 / line) {
            log.write(Event::PageFailed(1), n as i64 * 1000);
        }
        log.write(Event::PageFailed(7), 0);
        let summary = log.summary().unwrap();
        assert!(summary.bytes <= 10_000_000, "{summary:?}");
        assert!(summary.bytes > 8_000_000, "{summary:?}");
        assert_eq!(summary.files, FILES);
        let last = log.last().unwrap();
        assert!(last.ends_with("page-failed page=7"));
        assert_eq!(last.lines().count(), LAST);
        // Another process goes on where this one was.
        let mut log = Log::new(Folder::new(&temp.0));
        log.write(Event::Started(false), 0);
        assert_eq!(log.summary().unwrap().files, FILES);
        assert!(log.clear());
        assert_eq!(log.summary().unwrap(), Summary::default());
        log.write(Event::Started(false), 0);
        assert_eq!(log.summary().unwrap().files, 1);
    }

    /// The folder may lead to another, or the one it is in: there is nothing of this program's then.
    #[test]
    fn nothing_is_written_or_removed_in_another_folder() {
        let temp = Temp::new();
        let (other, way) = (temp.0.join("other"), temp.0.join("way"));
        let log = other.join("log");
        std::fs::create_dir_all(&log).unwrap();
        for n in 1..=FILES as u64 {
            let file = std::fs::File::create(log.join(name(n))).unwrap();
            file.set_len(LENGTH).unwrap();
        }
        let there = || {
            let all = Folder::new(&log).names().unwrap();
            let long = |n: &String| std::fs::metadata(log.join(n)).unwrap().len();
            all.iter().map(long).collect::<Vec<_>>()
        };
        for (to, folder) in [
            (&log, Folder::new(&way)),
            (&other, Folder::new(&way).inner(FOLDER)),
        ] {
            leads(&way, to);
            let mut of = Log::new(folder);
            of.write(Event::Started(false), 0);
            assert!(of.summary().is_err() && of.last().is_err() && !of.clear());
            assert_eq!(there(), [LENGTH; FILES]);
            std::fs::remove_dir(&way).unwrap();
        }
        Log::new(Folder::new(&other).inner(FOLDER)).write(Event::Started(false), 0);
        assert!(!log.join(name(1)).exists() && log.join(name(FILES as u64 + 1)).exists());
    }

    /// A file may have several names, and the last number there is may be somebody else's doing.
    #[test]
    fn it_goes_on_only_in_a_file_of_its_own() {
        let temp = Temp::new();
        let (other, log) = (temp.0.join("other"), temp.0.join("log"));
        std::fs::write(&other, "somebody else's").unwrap();
        std::fs::create_dir(&log).unwrap();
        std::fs::hard_link(&other, log.join(name(1))).unwrap();
        for _ in 0..2 {
            Log::new(Folder::new(&log)).write(Event::Started(false), 0);
        }
        assert_eq!(std::fs::read(&other).unwrap(), b"somebody else's");
        let own = std::fs::read_to_string(log.join(name(2))).unwrap();
        assert_eq!(own.lines().count(), 2);
        let last = std::fs::File::create(log.join(name(u64::MAX))).unwrap();
        last.set_len(LENGTH).unwrap();
        Log::new(Folder::new(&log)).write(Event::Started(false), 0);
        assert_eq!(Folder::new(&log).names().unwrap().len(), 3);
    }

    /// Neither may what both have written be more than one may.
    #[test]
    fn two_that_write_at_once_do_not_make_it_longer_than_it_may_be() {
        let temp = Temp::new();
        let of = |n| std::fs::File::create(temp.0.join(name(n))).unwrap();
        (1..FILES as u64).for_each(|n| of(n).set_len(LENGTH).unwrap());
        let mut logs = [(); 2].map(|()| Log::new(Folder::new(&temp.0)));
        let line = Event::PageFailed(1).line(0).len() as u64;
        // Each has the file open all the while, and alone it would not be full.
        for n in 0..2 * 900_000 / line {
            logs[n as usize % 2].write(Event::PageFailed(1), 0);
        }
        let summary = logs[0].summary().unwrap();
        assert_eq!(summary.files, FILES);
        assert!(summary.bytes <= 10_000_000, "{summary:?}");
        let names = Log::names_in(&Folder::new(&temp.0)).unwrap();
        let (last, full) = names.split_last().unwrap();
        for name in full {
            let long = std::fs::metadata(temp.0.join(name)).unwrap().len();
            assert!(
                (LENGTH..LENGTH + 2 * line).contains(&long),
                "{name}: {long}"
            );
        }
        assert_eq!(*last, name(FILES as u64 + 1));
    }

    /// C11, AS-REQ-125, 126
    #[test]
    fn what_others_may_read_or_have_put_there_is_neither_gone_on_with_nor_shown() {
        let temp = Temp::new();
        let (other, log) = (temp.0.join("other"), temp.0.join("log"));
        let strange = "2026-12-28 09:30:05Z ended\n";
        std::fs::write(&other, strange).unwrap();
        std::fs::create_dir(&log).unwrap();
        std::fs::hard_link(&other, log.join(name(1))).unwrap();
        let mut of = Log::new(Folder::new(&log));
        assert_eq!(of.last().unwrap(), "");
        of.write(Event::WindowStarted, 0);
        let last = of.last().unwrap();
        assert!(last.ends_with("window-started") && last.lines().count() == 1);

        // Something else has written to its own.
        let own = log.join(name(2));
        let before = std::fs::read_to_string(&own).unwrap();
        let mixed = format!("somebody C:\\Users\\somebody\n{before}ended somebody\n");
        std::fs::write(&own, mixed).unwrap();
        assert_eq!(of.last().unwrap(), last);

        // Others are let in, while the file is open.
        let count = || Folder::new(&log).names().unwrap().len();
        assert!(of.file.is_some());
        lets_in(&own);
        let was = std::fs::read(&own).unwrap();
        of.write(Event::Ended, 0);
        assert_eq!(std::fs::read(&own).unwrap(), was);
        assert!(of.last().unwrap().ends_with("ended"));
        assert_eq!(count(), 3);
        lets_in(&log);
        let was = std::fs::read(log.join(name(3))).unwrap();
        of.write(Event::Ended, 0);
        assert_eq!(std::fs::read(log.join(name(3))).unwrap(), was);
        assert_eq!(count(), 3, "nor is another made");
    }

    /// It is still a file of this account's alone then, and nothing would ever remove it.
    #[test]
    fn what_was_moved_away_is_not_gone_on_with() {
        let temp = Temp::new();
        let (log, other) = (temp.0.join("log"), temp.0.join("other"));
        std::fs::create_dir(&log).unwrap();
        std::fs::create_dir(&other).unwrap();
        let mut of = Log::new(Folder::new(&log));
        of.write(Event::Started(false), 0);
        let was = std::fs::read(log.join(name(1))).unwrap();
        std::fs::rename(log.join(name(1)), other.join(name(1))).unwrap();
        of.write(Event::Ended, 0);
        assert_eq!(std::fs::read(other.join(name(1))).unwrap(), was);
        assert!(of.last().unwrap().ends_with("ended"));
        assert_eq!(of.last().unwrap().lines().count(), 1);
    }

    /// The two processes of the program do so.
    #[test]
    fn two_that_write_at_once_do_not_write_over_each_other() {
        let temp = Temp::new();
        let mut logs = [(); 2].map(|()| Log::new(Folder::new(&temp.0)));
        for n in 0..10 {
            logs[n % 2].write(Event::PageFailed(n as u32), 0);
        }
        let last = logs[0].last().unwrap();
        let pages: Vec<_> = last
            .lines()
            .filter_map(|l| l.split("page=").nth(1))
            .collect();
        assert_eq!(pages, ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"]);
    }

    #[test]
    fn every_line_is_made_of_names_and_numbers() {
        for event in [
            Event::Started(true),
            Event::Ended,
            Event::EndedBadlyBefore,
            Event::WindowStarted,
            Event::WindowEnded,
            Event::WindowNotStarted(-1),
            Event::WindowEndedByForce,
            Event::PageFailed(3),
            Event::State(1),
            Event::Problem(Problem::ALL[0].code(), true),
            Event::NotWritten(0, 112),
            Event::FrameNotSaved(5),
            Event::Panic(source(r"C:\Users\somebody\src\a.rs"), 12),
        ] {
            let line = event.line(1_798_450_205_999);
            assert!(is_line(line.trim_end()), "{line}");
        }
        for line in [
            "",
            "somebody",
            "2026-12-28 09:30:05Z somebody",
            "2026-12-28 09:30:05Z ended somebody",
            "2026-12-28 09:30:05Z state is=somebody",
            "2026-12-28 09:30:05Z state",
            r"2026-12-28 09:30:05Z panic at=C:\Users\somebody\a.rs:1",
            "2026-12-28 09:30:05Z panic file=somebody/a.rs line=1",
            // Somebody's number, such as that of a telephone or an account.
            "1234567890123456789Z ended",
            "2026-13-28 09:30:05Z ended",
            "2026-12-28 09:30:60Z ended",
            "2026-12-28 09-30-05Z ended",
            "2026-12-28 09:30:05 Z ended",
            "2026-12-28 09:30:05Z state is=8613800138000",
            "2026-12-28 09:30:05Z problem code=9999 there=1",
            "2026-12-28 09:30:05Z not-written file=0 code=8613800138000",
            "2026-12-28 09:30:05Z panic file=8613800138000 line=1",
            "2026-12-28 09:30:05Z page-failed page=007",
            "2026-12-28 09:30:05Z started version=1.2.13800138000 kept=1",
            "somebody was hereZ ended",
        ] {
            assert!(!is_line(line), "{line}");
        }
    }

    #[test]
    fn a_folder_that_cannot_be_written_is_no_trouble() {
        let temp = Temp::new();
        std::fs::write(temp.0.join("file"), "").unwrap();
        let mut log = Log::new(Folder::new(temp.0.join("file")));
        log.write(Event::Started(false), 0);
        assert!(log.summary().is_err() && log.last().is_err());
    }

    #[test]
    fn what_cannot_be_listed_is_not_said_to_be_gone() {
        let temp = Temp::new();
        Log::new(Folder::new(&temp.0)).write(Event::Started(false), 0);
        let mut log = Log::new(Folder::with_fault(&temp.0, |step, _| {
            (step == Step::List).then(|| std::io::Error::from_raw_os_error(5))
        }));
        assert!(!log.clear());
        assert!(log.summary().is_err() && log.last().is_err());
        log.write(Event::Started(false), 0);
        let log = Log::new(Folder::new(&temp.0));
        assert_eq!(log.last().unwrap().lines().count(), 1, "nor written to");
    }

    fn sources(folder: &std::path::Path, all: &mut Vec<String>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, all);
            } else if path.extension().is_some_and(|e| e == "rs") {
                all.push(path.to_str().unwrap().to_owned());
            }
        }
    }

    #[test]
    fn a_file_of_the_source_has_the_same_number_wherever_it_was_built() {
        let here = source(r"C:\Users\somebody\.cargo\registry\src\gpui-0.3.0\src\window.rs");
        assert_eq!(here, source("src/window.rs"));
        assert_ne!(source("a.rs"), source("b.rs"));
        let mut all = Vec::new();
        sources(
            concat!(env!("CARGO_MANIFEST_DIR"), "/src").as_ref(),
            &mut all,
        );
        let mut numbers: Vec<_> = all.iter().map(|f| source(f)).collect();
        numbers.sort();
        numbers.dedup();
        assert_eq!(numbers.len(), all.len());
    }

    /// `AS_SOURCE` is the folder to look in, such as that of the crates Cargo has; otherwise it is this program's own.
    #[test]
    #[ignore = "for who reads a log"]
    fn which_file_a_number_stands_for() {
        let own = concat!(env!("CARGO_MANIFEST_DIR"), "/src").to_owned();
        let mut all = Vec::new();
        sources(std::env::var("AS_SOURCE").unwrap_or(own).as_ref(), &mut all);
        all.iter().for_each(|f| println!("{} {f}", source(f)));
    }
}
