//! The log of what went wrong here (AS-REQ-125 to 127). An event has a name and numbers and no text at all, so nothing
//! of a process, an account or this computer can get into it.

use std::fmt::Write as _;
use std::fs::File;
use std::io::{ErrorKind, Write as _};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use crate::disk::{Content, Folder};

/// The folder it is in.
pub const FOLDER: &str = "log";

/// Nine files of a mebibyte are less than the 10 MB of AS-REQ-127.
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
    /// Where in the source. Built in, and shortened so that no folder of the computer it was built on is in it.
    Panic(&'static str, u32),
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
            Event::Panic(file, at) => write!(line, "panic at={file}:{at}"),
            #[cfg(feature = "trial")]
            Event::Trial(n) => write!(line, "trial n={n} {}", "x".repeat(200)),
        };
        line.push('\n');
        line
    }
}

/// The last two parts of a path of the source.
pub fn short(file: &'static str) -> &'static str {
    let cut = file.rmatch_indices(['/', '\\']).nth(1);
    cut.map_or(file, |(at, _)| &file[at + 1..])
}

/// How much there is, and the lines that came last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub files: usize,
    pub bytes: u64,
}

pub struct Log {
    folder: Folder,
    file: Option<(File, u64)>,
}

fn name(number: u64) -> String {
    format!("log-{number:06}.txt")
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

    fn names(&self) -> std::io::Result<Vec<String>> {
        Log::names_in(&self.folder)
    }

    /// The oldest first, by number.
    fn names_in(folder: &Folder) -> std::io::Result<Vec<String>> {
        let mut names = folder.names()?;
        names.retain(|n| number(n).is_some());
        names.sort_by_key(|n| number(n));
        Ok(names)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// The file to write to: the last one until it is full, then another, and the oldest go. It fails where the folder is a way
    /// to another: nothing is written or removed there.
    fn file(&mut self) -> std::io::Result<&mut (File, u64)> {
        if self
            .file
            .as_ref()
            .is_none_or(|(_, length)| *length >= LENGTH)
        {
            self.file = None;
            self.file = Some(match self.next() {
                // The other process was faster.
                Err(e) if e.kind() == ErrorKind::AlreadyExists => self.next(),
                next => next,
            }?);
        }
        Ok(self.file.as_mut().expect("opened above"))
    }

    fn next(&self) -> std::io::Result<(File, u64)> {
        let folder = self.folder.made()?;
        let mut names = Log::names_in(&folder)?;
        let last = names.last().and_then(|n| number(n)).unwrap_or(0);
        // One that may be somewhere else as well is left as it is.
        let before = names.last().map(|n| folder.append(n)).transpose()?;
        if let Some(file) = before.flatten() {
            let length = file.metadata()?.len();
            if length < LENGTH {
                return Ok((file, length));
            }
        }
        let next = last.checked_add(1).ok_or(ErrorKind::InvalidData)?;
        names.push(name(next));
        for name in &names[..names.len().saturating_sub(FILES)] {
            folder.remove(name)?;
        }
        Ok((folder.make(&name(next))?, 0))
    }

    /// Nothing else depends on whether it can be written.
    pub fn write(&mut self, event: Event, time: i64) {
        let line = event.line(time);
        let written = self.file().and_then(|(file, length)| {
            *length += line.len() as u64;
            file.write_all(line.as_bytes())
        });
        if written.is_err() {
            self.file = None;
        }
    }

    pub fn summary(&self) -> std::io::Result<Summary> {
        let names = self.names()?;
        let mut bytes = 0;
        for name in &names {
            bytes += std::fs::metadata(self.path(name))?.len();
        }
        Ok(Summary {
            files: names.len(),
            bytes,
        })
    }

    pub fn last(&self) -> std::io::Result<String> {
        let names = self.names()?;
        let mut lines: Vec<String> = Vec::new();
        for name in names.iter().rev().take(2) {
            let Content::Bytes(bytes) = self.folder.read(name, 2 * LENGTH)? else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            let mut own: Vec<String> = text.lines().map(str::to_owned).collect();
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

/// Whether a line is one that [`Event::line`] gives: a time, a name and numbers, and for a panic a place in the source.
#[cfg(any(test, feature = "trial"))]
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
        ("panic", &["at"]),
        ("trial", &["n"]),
    ];
    let is_number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    let Some((time, what)) = line.split_once("Z ") else {
        return false;
    };
    let is_time = time.len() == 19 && time.split(['-', ' ', ':']).all(is_number);
    let mut words = what.split(' ');
    let kind = words.next().unwrap_or_default();
    let Some((_, keys)) = KINDS.iter().find(|(k, _)| *k == kind) else {
        return false;
    };
    let has_keys = keys.iter().all(|key| {
        let of = words.next().and_then(|w| w.split_once('='));
        of.is_some_and(|(k, value)| {
            let is_sound = match *key {
                "version" => value == env!("CARGO_PKG_VERSION"),
                "at" => value.rsplit_once(':').is_some_and(|(file, at)| {
                    file.ends_with(".rs") && file.matches(['/', '\\']).count() <= 1 && is_number(at)
                }),
                _ => is_number(value.trim_start_matches('-')),
            };
            k == *key && is_sound
        })
    });
    // Only to make it long.
    let rest = words.collect::<String>();
    let is_done = rest.is_empty() || kind == "trial" && rest.bytes().all(|b| b == b'x');
    is_time && has_keys && is_done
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
    use crate::disk::tests::{leads, Temp};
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
        log.write(Event::PageFailed(77), 0);
        let summary = log.summary().unwrap();
        assert!(summary.bytes <= 10_000_000, "{summary:?}");
        assert!(summary.bytes > 8_000_000, "{summary:?}");
        assert_eq!(summary.files, FILES);
        let last = log.last().unwrap();
        assert!(last.ends_with("page-failed page=77"));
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
            Log::new(folder).write(Event::Started(false), 0);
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
            Event::Problem(7, true),
            Event::NotWritten(0, 112),
            Event::FrameNotSaved(5),
            Event::Panic(short(r"C:\Users\somebody\src\a.rs"), 12),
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

    #[test]
    fn a_place_in_the_source_has_no_folder_of_the_computer_it_was_built_on() {
        assert_eq!(
            short(r"C:\Users\somebody\.cargo\registry\src\gpui-0.3.0\src\window.rs"),
            r"src\window.rs"
        );
        assert_eq!(short("src/a.rs"), "src/a.rs");
        assert_eq!(short("a.rs"), "a.rs");
    }
}
