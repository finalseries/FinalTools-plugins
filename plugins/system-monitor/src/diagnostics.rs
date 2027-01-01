//! The log of what went wrong here (SM-REQ-126 to 128). An event has a name and numbers and no text at all, so nothing
//! of a process, an account or this computer can get into it.

use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use crate::disk::{Content, Folder};
use crate::settings::store::{Failure, NotCleared};

/// The folder it is in.
pub const FOLDER: &str = "log";

/// Nine files of a mebibyte are less than the 10 MB of SM-REQ-128.
const FILES: usize = 9;
const LENGTH: u64 = 1 << 20;
/// How much of it is in the diagnostic information.
const LAST: usize = 40;

#[derive(Clone, Copy, Debug)]
pub enum Event {
    Started,
    /// By the window, by FinalTools, or by Windows as the person signs out.
    Ended(End),
    EndedBadlyBefore,
    PageFailed(u32),
    SettingsNotSaved(i32),
    SettingsNotRead(i32),
    SettingsChosen(i32),
    SettingsReset(i32),
    FrameNotSaved(i32),
    MarkNotWritten(i32),
    SourceSilent(u32),
    /// Something that is started was to be switched: whether off, the place it is in, what came of it, and Windows' number.
    Switched(bool, u32, u32, i32),
    /// The process that has no window: whether FinalTools started it with itself.
    ResidentStarted(bool),
    ResidentEnded,
    WindowNotStarted(i32),
    /// It did not end in time when all of the program was to.
    WindowEndedByForce,
    /// No icon could be had for so long that the window comes up instead.
    NoIcon,
    /// The combination of keys could not be had: 0 when another has it. Which one it is, is never said (SM-REQ-939).
    KeysNotGiven(i32),
    /// What the program wrote down of what it had switched off was begun anew.
    RecordsBegun(i32),
    /// How many minutes there are, or why they cannot be used.
    HistoryOpened(u64, i32),
    HistoryNotSaved(i32),
    /// So many went by themselves.
    HistoryTrimmed(u64),
    /// So many the person had deleted; with a code, so many of those are left.
    HistoryDeleted(u64, i32),
    HistoryRestarted(i32),
    /// Where in the source. Built in, and shortened so that no folder of the computer it was built on is in it.
    Panic(&'static str, u32),
    #[cfg(feature = "trial")]
    Trial(u32),
}

#[derive(Clone, Copy, Debug)]
#[repr(u32)]
pub enum End {
    Window = 1,
    Host = 2,
    Session = 3,
}

impl Event {
    fn line(self, time: i64) -> String {
        let mut line = crate::time::text(time);
        line.push_str("Z ");
        let _ = match self {
            Event::Started => write!(line, "started version={}", env!("CARGO_PKG_VERSION")),
            Event::Ended(by) => write!(line, "ended by={}", by as u32),
            Event::EndedBadlyBefore => write!(line, "ended-badly-before"),
            Event::PageFailed(page) => write!(line, "page-failed page={page}"),
            Event::SettingsNotSaved(code) => write!(line, "settings-not-saved code={code}"),
            Event::SettingsNotRead(code) => write!(line, "settings-not-read state={code}"),
            Event::SettingsChosen(code) => write!(line, "settings-chosen code={code}"),
            Event::SettingsReset(code) => write!(line, "settings-reset code={code}"),
            Event::FrameNotSaved(code) => write!(line, "window-not-saved code={code}"),
            Event::MarkNotWritten(code) => write!(line, "mark-not-written code={code}"),
            Event::SourceSilent(source) => write!(line, "source-silent source={source}"),
            Event::Switched(to_off, place, outcome, code) => {
                let to = if to_off { "off" } else { "on" };
                write!(
                    line,
                    "startup-switched to={to} place={place} outcome={outcome} code={code}"
                )
            }
            Event::ResidentStarted(is_kept) => {
                write!(line, "resident-started kept={}", u8::from(is_kept))
            }
            Event::ResidentEnded => write!(line, "resident-ended"),
            Event::WindowNotStarted(code) => write!(line, "window-not-started code={code}"),
            Event::WindowEndedByForce => write!(line, "window-ended-by-force"),
            Event::NoIcon => write!(line, "no-icon"),
            Event::KeysNotGiven(code) => write!(line, "keys-not-given code={code}"),
            Event::RecordsBegun(code) => write!(line, "startup-records-begun code={code}"),
            Event::HistoryOpened(count, code) => {
                write!(line, "history-opened count={count} code={code}")
            }
            Event::HistoryNotSaved(code) => write!(line, "history-not-saved code={code}"),
            Event::HistoryTrimmed(count) => write!(line, "history-trimmed count={count}"),
            Event::HistoryDeleted(count, code) => {
                write!(line, "history-deleted count={count} code={code}")
            }
            Event::HistoryRestarted(code) => write!(line, "history-restarted code={code}"),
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

    /// The oldest first, by number.
    fn names(&self) -> std::io::Result<Vec<String>> {
        let mut names = self.folder.names()?;
        names.retain(|n| number(n).is_some());
        names.sort_by_key(|n| number(n));
        Ok(names)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// The file to write to: the last one until it is full, then another, and the oldest go.
    fn file(&mut self) -> std::io::Result<&mut (File, u64)> {
        if self
            .file
            .as_ref()
            .is_none_or(|(_, length)| *length >= LENGTH)
        {
            self.file = None;
            let mut names = self.names()?;
            let length = |n: &String| std::fs::metadata(self.path(n)).map_or(LENGTH, |m| m.len());
            if names.last().is_none_or(|n| length(n) >= LENGTH) {
                let last = names.last().and_then(|n| number(n)).unwrap_or(0);
                names.push(name(last + 1));
                for name in &names[..names.len().saturating_sub(FILES)] {
                    self.folder.remove(name)?;
                }
            }
            let path = self.path(names.last().expect("one was put in"));
            std::fs::create_dir_all(self.folder.path())?;
            let file = OpenOptions::new().append(true).create(true).open(path)?;
            let length = file.metadata()?.len();
            self.file = Some((file, length));
        }
        Ok(self.file.as_mut().expect("opened above"))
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

    /// Removes all of it.
    pub fn clear(&mut self) -> Result<(), NotCleared> {
        self.file = None;
        let unknown = |e: std::io::Error| (None, e.into());
        // Nothing goes where the folder is a way to another.
        let Some(folder) = self.folder.held().map_err(unknown)? else {
            return Ok(());
        };
        let names = self.names().map_err(unknown)?;
        let failed: Vec<_> = names
            .iter()
            .filter_map(|n| folder.remove(n).err())
            .collect();
        let left = failed.len();
        match failed.into_iter().next() {
            Some(e) => Err((Some(left), e.into())),
            None => Ok(()),
        }
    }
}

enum Ask {
    Note(Event, i64),
    Done(Sender<()>),
    Summary(Sender<Option<Summary>>),
    Last(Sender<Option<String>>),
    Clear(Sender<Result<(), NotCleared>>),
}

/// The way to the thread that writes.
static WAY: Mutex<Option<Sender<Ask>>> = Mutex::new(None);

/// Starts the thread. What was noted before is lost. No file stays open between two notes: the program has two processes. What
/// one of them has open the other could not clear, and what one of them has filled the other would go on writing to.
pub fn start(folder: Folder) {
    let (tx, rx) = channel();
    *WAY.lock().unwrap_or_else(PoisonError::into_inner) = Some(tx);
    std::thread::spawn(move || work(Log::new(folder), &rx));
}

fn work(mut log: Log, asks: &Receiver<Ask>) {
    for ask in asks {
        match ask {
            Ask::Note(event, time) => {
                log.write(event, time);
                log.file = None;
            }
            Ask::Done(to) => drop(to.send(())),
            Ask::Summary(to) => drop(to.send(log.summary().ok())),
            Ask::Last(to) => drop(to.send(log.last().ok())),
            Ask::Clear(to) => drop(to.send(log.clear())),
        }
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

pub fn clear() -> Result<(), NotCleared> {
    let (tx, rx) = channel();
    ask(Ask::Clear(tx));
    rx.recv().unwrap_or(Err((None, Failure::Late)))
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
    use crate::disk::tests::Temp;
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
        tx.send(Ask::Note(Event::Started, 0)).unwrap();
        let (late, gone) = channel();
        drop(gone);
        tx.send(Ask::Done(late)).unwrap();
        tx.send(Ask::Note(Event::Ended(End::Window), 1)).unwrap();
        let (done, reply) = channel();
        tx.send(Ask::Done(done)).unwrap();
        reply.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(lists.try_iter().count(), 2, "only for the two notes");
        let text = std::fs::read_to_string(temp.0.join("log-000001.txt")).unwrap();
        assert!(text.ends_with("ended by=1\n"));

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
        log.write(Event::Started, 0);
        assert_eq!(log.summary().unwrap().files, FILES);
        log.clear().unwrap();
        assert_eq!(log.summary().unwrap(), Summary::default());
        log.write(Event::Started, 0);
        assert_eq!(log.summary().unwrap().files, 1);
    }

    #[test]
    fn a_folder_that_cannot_be_written_is_no_trouble() {
        let temp = Temp::new();
        std::fs::write(temp.0.join("file"), "").unwrap();
        let mut log = Log::new(Folder::new(temp.0.join("file")));
        log.write(Event::Started, 0);
        assert!(log.summary().is_err() && log.last().is_err());
    }

    #[test]
    fn what_cannot_be_listed_is_not_said_to_be_gone() {
        let temp = Temp::new();
        Log::new(Folder::new(&temp.0)).write(Event::Started, 0);
        let mut log = Log::new(Folder::with_fault(&temp.0, |step, _| {
            (step == Step::List).then(|| std::io::Error::from_raw_os_error(5))
        }));
        assert_eq!(log.clear(), Err((None, Failure::Denied)));
        assert!(log.summary().is_err() && log.last().is_err());
        log.write(Event::Started, 0);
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
