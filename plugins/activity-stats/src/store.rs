//! What is kept from one start to the next, but for what is recorded: whether the person has paused it, the settings, and how
//! far the program got. Each is a small file, written whole or not at all. Only the process FinalTools starts writes them.

use std::io::{self, ErrorKind};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::disk::{Content, Folder};
use crate::status::{Broken, Problem, Settings, Span, State};

pub const STATE: &str = "state.json";
pub const SETTINGS: &str = "settings.json";
pub const RUN: &str = "run.json";
/// In the folder FinalTools has for the plug-in, which goes when that is removed: so a plug-in that was installed anew says
/// once more what it records before it does (AS-EDGE-113).
pub const INSTALLED: &str = "installed.txt";

/// What could not be read is kept under such a name before another is written in its place.
const ASIDE: &str = "unread-";

/// Under how many such names there may be one.
const ASIDES: RangeInclusive<u32> = 1..=999;

/// Longer than any of them ever is.
const MOST: u64 = 64 << 10;
/// Another program has a file for a moment.
const TRIES: u32 = 10;
const BETWEEN: Duration = Duration::from_millis(50);

/// The version of the files. One that is higher was written by a later version of this program.
const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum File {
    State,
    Settings,
    Run,
}

impl File {
    pub const ALL: [File; 3] = [File::State, File::Settings, File::Run];

    pub fn name(self) -> &'static str {
        match self {
            File::State => STATE,
            File::Settings => SETTINGS,
            File::Run => RUN,
        }
    }

    pub fn problem(self) -> Problem {
        match self {
            File::State => Problem::StateNotSaved,
            File::Settings => Problem::SettingsNotSaved,
            File::Run => Problem::NotSaved,
        }
    }
}

/// Whether a file of the folder is one of these, or was put aside from one.
pub fn is_own(name: &str) -> bool {
    File::ALL
        .iter()
        .any(|f| name == f.name() || of_aside(name) == Some(f.name()))
}

fn aside(name: &str, number: u32) -> String {
    format!("{ASIDE}{number}-{name}")
}

fn of_aside(name: &str) -> Option<&str> {
    let (number, of) = name.strip_prefix(ASIDE)?.split_once('-')?;
    let n: u32 = number.parse().ok()?;
    (ASIDES.contains(&n) && aside(of, n) == name).then_some(of)
}

/// What the person has said to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Consent {
    pub state: State,
    /// They were told that the program goes on when its window is closed (AS-REQ-106).
    pub told_staying: bool,
    /// FinalTools was asked to keep it running. When the person turns that off there, it is not asked again by itself.
    pub asked_to_stay: bool,
    /// When they were told that how far the program got cannot be written, as that cannot be in the file it is of.
    #[serde(default)]
    pub told_not_saved: Option<i64>,
    /// Something was recorded once. When it is not there at a start, that is not the first one (AS-EDGE-208).
    #[serde(default)]
    pub had_stats: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EndedBy {
    Person,
    Host,
    Session,
}

/// How far the program got, written again and again while it runs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// The person's sign-in it was of.
    pub login: Option<String>,
    /// Milliseconds since 1970, without the seconds: no file says more of when something was (AS-REQ-201).
    pub alive: i64,
    /// None as long as it runs, so that one that was broken off is told.
    pub ended: Option<EndedBy>,
    pub recorded: bool,
    /// The person had it paused. The state is a file of its own, and this one may be kept when that could not be.
    #[serde(default)]
    pub paused: bool,
    /// What the person has not read yet of how it ended before (AS-REQ-129).
    #[serde(default)]
    pub broken: Option<Broken>,
    /// From when to when something could not be saved when it ended, until the person has read of it (AS-EDGE-203).
    #[serde(default)]
    pub lost: Option<Span>,
    /// When the person was told of each problem there still is (AS-REQ-114), without the seconds as well.
    #[serde(default)]
    pub told: Vec<(Problem, i64)>,
}

#[derive(Serialize, Deserialize)]
struct Written<T> {
    version: u32,
    #[serde(flatten)]
    of: T,
}

pub fn bytes(of: &impl Serialize) -> Vec<u8> {
    let of = Written {
        version: VERSION,
        of,
    };
    serde_json::to_vec_pretty(&of).expect("numbers, names and lists")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Read<T> {
    Value(T),
    /// There is no such file.
    None,
    /// It is damaged, of a later version, or cannot be opened. Or there is only what was put aside from it: it ended before
    /// another was in its place.
    Unread,
}

impl<T> Read<T> {
    pub fn value(self) -> Option<T> {
        match self {
            Read::Value(of) => Some(of),
            _ => None,
        }
    }
}

fn read<T: DeserializeOwned>(folder: &Folder, file: File) -> Read<T> {
    for n in 1.. {
        match folder.read(file.name(), MOST) {
            Ok(Content::Bytes(bytes)) => {
                return match serde_json::from_slice::<Written<T>>(&bytes) {
                    Ok(of) if of.version == VERSION => Read::Value(of.of),
                    _ => Read::Unread,
                };
            }
            Err(e) if e.kind() == ErrorKind::NotFound && !is_set_aside(folder, file) => {
                return Read::None
            }
            Err(e) if e.kind() == ErrorKind::NotFound => return Read::Unread,
            Err(_) if n < TRIES => std::thread::sleep(BETWEEN),
            _ => return Read::Unread,
        }
    }
    unreachable!("the last try returns")
}

/// Also where nobody can say.
fn is_set_aside(folder: &Folder, file: File) -> bool {
    let names = folder.names();
    names.map_or(true, |all| {
        all.iter().any(|n| of_aside(n) == Some(file.name()))
    })
}

/// All of them, as they are at the start. Nothing is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub consent: Read<Consent>,
    pub settings: Read<Settings>,
    pub run: Read<Run>,
    /// The person has answered the first page since the plug-in was installed.
    pub installed: bool,
}

impl Kept {
    /// As if none of it could be read: the disk does not answer. `installed` is what is known of that from before. Where nothing
    /// is, the person is told what it records before it may (AS-EDGE-113).
    pub fn unread(installed: bool) -> Kept {
        Kept {
            consent: Read::Unread,
            settings: Read::Unread,
            run: Read::Unread,
            installed,
        }
    }

    pub fn read(folder: &Folder, mark: &Path) -> Kept {
        Kept {
            consent: read(folder, File::State),
            settings: read(folder, File::Settings),
            run: read(folder, File::Run),
            installed: is_marked(mark),
        }
    }

    /// Whether the program did not end as it should the last time, as far as is known.
    pub fn broke_off(&self) -> bool {
        match &self.run {
            Read::Value(run) => run.ended.is_none(),
            Read::None => false,
            Read::Unread => true,
        }
    }

    /// Whether the program is to be there when FinalTools starts it with itself: the person chose that, or it was running when
    /// FinalTools ended in the same sign-in (C2).
    pub fn starts_with_host(&self, login: Option<&str>) -> bool {
        let has_agreed = match &self.consent {
            Read::Value(of) => of.state != State::NotStarted,
            // They may have: it comes up paused, and says so (AS-EDGE-110).
            _ => true,
        };
        let chose = matches!(&self.settings, Read::Value(of) if of.with_host);
        let went_on = match &self.run {
            Read::Value(run) => {
                login.is_some()
                    && run.login.as_deref() == login
                    && run.ended != Some(EndedBy::Person)
            }
            _ => false,
        };
        self.installed && has_agreed && (chose || went_on)
    }
}

/// Why something could not be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Failure {
    Full,
    Denied,
    Busy,
    Other(i32),
}

impl From<io::Error> for Failure {
    fn from(e: io::Error) -> Failure {
        match e.raw_os_error() {
            Some(112 | 39) => Failure::Full,
            Some(5 | 19) => Failure::Denied,
            Some(32 | 33) => Failure::Busy,
            // What this program itself finds has no number of Windows'.
            None if e.kind() == ErrorKind::PermissionDenied => Failure::Denied,
            code => Failure::Other(code.unwrap_or(-1)),
        }
    }
}

impl Failure {
    pub fn code(self) -> i32 {
        match self {
            Failure::Full => 112,
            Failure::Denied => 5,
            Failure::Busy => 32,
            Failure::Other(code) => code,
        }
    }
}

/// A whole new content for a file.
pub struct Job {
    pub file: File,
    pub number: u64,
    pub bytes: Vec<u8>,
    /// What is there could not be read, and is kept under another name first.
    pub sets_aside: bool,
    /// That the person has answered is to be kept as well.
    pub installs: bool,
}

enum Ask {
    Write(Job),
    Done(Sender<()>),
}

/// The thread that writes: a disk that is slow holds nothing else up.
#[derive(Clone)]
pub struct Keeper(Sender<Ask>);

impl Keeper {
    /// `tell` hears what became of each, by its number.
    pub fn start(
        folder: Folder,
        mark: PathBuf,
        tell: impl Fn(File, u64, Result<(), Failure>) + Send + 'static,
    ) -> Keeper {
        let (to, asks) = channel();
        std::thread::spawn(move || work(&folder, &mark, &asks, tell));
        Keeper(to)
    }

    pub fn write(&self, job: Job) {
        let _ = self.0.send(Ask::Write(job));
    }

    /// Waits until all that was asked before is done, and not longer than that.
    pub fn finish(&self, limit: Duration) -> bool {
        let (to, done) = channel();
        self.0.send(Ask::Done(to)).is_ok() && done.recv_timeout(limit).is_ok()
    }
}

fn work(
    folder: &Folder,
    mark: &Path,
    asks: &Receiver<Ask>,
    tell: impl Fn(File, u64, Result<(), Failure>),
) {
    let mut waiting: Vec<Ask> = Vec::new();
    let mut written: Vec<File> = Vec::new();
    loop {
        if waiting.is_empty() {
            match asks.recv() {
                Ok(ask) => waiting.push(ask),
                Err(_) => return,
            }
        }
        waiting.extend(asks.try_iter());
        match waiting.remove(0) {
            Ask::Done(to) => drop(to.send(())),
            // A later one of the same file has all of this one. Whoever waits in between is to find this one kept.
            Ask::Write(job)
                if waiting
                    .iter()
                    .take_while(|a| !matches!(a, Ask::Done(_)))
                    .any(|a| matches!(a, Ask::Write(later) if later.file == job.file)) => {}
            Ask::Write(mut job) => {
                // What is there by now is this program's own, though who asked may not have heard of it yet.
                job.sets_aside &= !written.contains(&job.file);
                let mut done = put(folder, &job);
                if done.is_ok() {
                    if !written.contains(&job.file) {
                        written.push(job.file);
                    }
                    done = marks(mark, &job);
                }
                tell(job.file, job.number, done.map_err(Failure::from));
            }
        }
    }
}

/// What is there goes only when all that takes its place is on the disk. What ends between the two is known at the next start
/// ([`is_set_aside`]).
fn put(folder: &Folder, job: &Job) -> io::Result<()> {
    let staged = folder.stage(job.file.name(), &job.bytes)?;
    if job.sets_aside {
        set_aside(folder, job.file.name())?;
    }
    staged.put()
}

/// Only once the answer itself is kept.
fn marks(mark: &Path, job: &Job) -> io::Result<()> {
    if !job.installs || is_marked(mark) {
        return Ok(());
    }
    let (folder, name) = place_of(mark).ok_or(ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(folder.path())?;
    let held = folder.held()?.ok_or(ErrorKind::NotFound)?;
    held.make(name).map(drop)
}

fn place_of(mark: &Path) -> Option<(Folder, &str)> {
    Some((Folder::new(mark.parent()?), mark.file_name()?.to_str()?))
}

/// Only a file says so, and nothing else that may have the name. Nor does one that is in another folder, to which this one only
/// leads.
fn is_marked(mark: &Path) -> bool {
    let held = place_of(mark).and_then(|(folder, _)| folder.held().ok()?);
    held.is_some() && std::fs::symlink_metadata(mark).is_ok_and(|of| of.is_file())
}

/// Nothing that is there is written over, and nothing gets another name in a folder that this one only leads to.
fn set_aside(folder: &Folder, name: &str) -> io::Result<()> {
    let until = Instant::now() + Duration::from_millis(400);
    loop {
        match set_aside_once(folder, name) {
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 33)) && Instant::now() < until => {
                std::thread::sleep(BETWEEN);
            }
            done => return done,
        }
    }
}

fn set_aside_once(folder: &Folder, name: &str) -> io::Result<()> {
    let Some(held) = folder.held()? else {
        return Ok(());
    };
    for n in ASIDES {
        match held.rename(name, &aside(name, n)) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            // There is nothing to be kept.
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            done => return done,
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

/// Reads `f` on another thread, and not longer than that.
pub fn in_time<T: Send + 'static>(
    limit: Duration,
    f: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (to, of) = channel();
    std::thread::spawn(move || to.send(f()));
    of.recv_timeout(limit).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::tests::{leads, Temp};
    use crate::disk::Step;

    fn write(folder: &Folder, mark: &Path, job: &Job) -> io::Result<()> {
        put(folder, job).and_then(|()| marks(mark, job))
    }

    fn job(file: File, number: u64, bytes: &[u8]) -> Job {
        Job {
            file,
            number,
            bytes: bytes.to_vec(),
            sets_aside: false,
            installs: false,
        }
    }

    fn agreed(state: State) -> Consent {
        Consent {
            state,
            ..Consent::default()
        }
    }

    #[test]
    fn what_is_written_is_what_is_read() {
        let temp = Temp::new();
        let folder = Folder::new(&temp.0);
        let mark = temp.0.join("host").join(INSTALLED);
        let none = Kept::read(&folder, &mark);
        assert_eq!(none.consent, Read::None);
        assert!(!none.installed);

        let (tell, told) = channel();
        let keeper = Keeper::start(folder.clone(), mark.clone(), move |file, n, done| {
            tell.send((file, n, done)).unwrap();
        });
        let consent = Consent {
            state: State::Paused,
            told_staying: true,
            asked_to_stay: false,
            told_not_saved: Some(60_000),
            had_stats: true,
        };
        let run = Run {
            login: Some("1-2".into()),
            alive: 60_000,
            ended: Some(EndedBy::Session),
            recorded: true,
            paused: true,
            broken: Some(Broken {
                from: None,
                to: 60_000,
                recorded: true,
            }),
            lost: Some((0, 60_000)),
            told: vec![(Problem::NotSaved, 5)],
        };
        keeper.write(Job {
            installs: true,
            ..job(File::State, 1, &bytes(&consent))
        });
        keeper.write(job(File::Run, 2, &bytes(&run)));
        assert!(keeper.finish(Duration::from_secs(5)));
        assert_eq!(
            told.try_iter().collect::<Vec<_>>(),
            [(File::State, 1, Ok(())), (File::Run, 2, Ok(()))]
        );
        let kept = Kept::read(&folder, &mark);
        assert_eq!(kept.consent, Read::Value(consent));
        assert_eq!(kept.run, Read::Value(run));
        assert_eq!(kept.settings, Read::None);
        assert!(kept.installed);
        assert!(folder.names().unwrap().iter().all(|n| is_own(n)));
    }

    #[test]
    fn what_cannot_be_read_is_not_written_over() {
        let temp = Temp::new();
        let folder = Folder::new(&temp.0);
        let mark = temp.0.join(INSTALLED);
        let later =
            br#"{"version":2,"state":"Recording","told_staying":false,"asked_to_stay":false}"#;
        for (n, bad) in [&b"{"[..], b"", b"\0\0\0\0", later].iter().enumerate() {
            std::fs::write(temp.0.join(STATE), bad).unwrap();
            assert_eq!(Kept::read(&folder, &mark).consent, Read::Unread);
            let new = bytes(&agreed(State::Recording));
            let job = Job {
                sets_aside: true,
                ..job(File::State, 1, &new)
            };
            write(&folder, &mark, &job).unwrap();
            let name = aside(STATE, n as u32 + 1);
            assert_eq!(std::fs::read(temp.0.join(&name)).unwrap(), *bad);
            assert!(is_own(&name));
            let read = Kept::read(&folder, &mark).consent;
            assert_eq!(read, Read::Value(agreed(State::Recording)));
        }
        for name in [
            "unread-01-state.json",
            "unread-1-other.json",
            "unread-0-state.json",
            "unread-1000-settings.json",
        ] {
            assert!(!is_own(name), "{name}");
        }
        assert!(is_own("unread-999-state.json"));
    }

    #[test]
    fn what_was_put_aside_before_stays_however_many_there_are() {
        let temp = Temp::new();
        let folder = Folder::new(&temp.0);
        let of = |n| temp.0.join(aside(STATE, n));
        for n in ASIDES {
            std::fs::write(of(n), n.to_string()).unwrap();
        }
        std::fs::write(temp.0.join(STATE), "{").unwrap();
        let done = set_aside(&folder, STATE).unwrap_err();
        assert_eq!(done.kind(), ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(temp.0.join(STATE)).unwrap(), b"{");
        std::fs::remove_file(of(999)).unwrap();
        set_aside(&folder, STATE).unwrap();
        assert_eq!(std::fs::read(of(999)).unwrap(), b"{");
        assert_eq!(std::fs::read(of(1)).unwrap(), b"1");
        assert!(!of(1000).exists());
    }

    /// The pause may be in the one that could not be read, and nowhere else (AS-SAFE-08).
    #[test]
    fn what_is_put_aside_is_not_lost_when_nothing_takes_its_place() {
        let temp = Temp::new();
        let (folder, mark) = (Folder::new(&temp.0), temp.0.join("m"));
        std::fs::write(temp.0.join(RUN), "{").unwrap();
        let job = Job {
            sets_aside: true,
            ..job(File::Run, 1, &bytes(&Run::default()))
        };
        let full = Folder::with_fault(&temp.0, |step, _| {
            (step == Step::Write).then(|| io::Error::from_raw_os_error(112))
        });
        assert!(write(&full, &mark, &job).is_err());
        assert_eq!(folder.names().unwrap(), [RUN], "it is where it was");
        // The program is ended just then.
        set_aside(&folder, RUN).unwrap();
        let kept = Kept::read(&folder, &mark);
        assert_eq!((&kept.run, kept.broke_off()), (&Read::Unread, true));
        assert_eq!(kept.consent, Read::None, "that is another file");
        write(&folder, &mark, &job).unwrap();
        let kept = Kept::read(&folder, &mark);
        assert_eq!(kept.run, Read::Value(Run::default()));
        assert_eq!(folder.names().unwrap(), [RUN, &aside(RUN, 1)]);
    }

    /// AS-EDGE-113
    #[test]
    fn only_a_file_says_that_the_person_has_answered() {
        let temp = Temp::new();
        let (folder, mark) = (Folder::new(temp.0.join("data")), temp.0.join(INSTALLED));
        let job = || Job {
            installs: true,
            ..job(File::State, 1, b"{}")
        };
        std::fs::create_dir(&mark).unwrap();
        assert!(!Kept::read(&folder, &mark).installed);
        assert!(write(&folder, &mark, &job()).is_err());
        std::fs::remove_dir(&mark).unwrap();
        write(&folder, &mark, &job()).unwrap();
        assert!(Kept::read(&folder, &mark).installed);
        std::fs::write(&mark, "somebody else's").unwrap();
        write(&folder, &mark, &job()).unwrap();
        assert_eq!(std::fs::read(&mark).unwrap(), b"somebody else's");
    }

    #[test]
    fn what_the_folder_of_the_mark_leads_to_does_not_count() {
        let temp = Temp::new();
        let (own, other, way) = (temp.0.join("own"), temp.0.join("other"), temp.0.join("way"));
        std::fs::create_dir(&other).unwrap();
        leads(&way, &other);
        let (folder, mark) = (Folder::new(&own), way.join(INSTALLED));
        let job = Job {
            installs: true,
            ..job(File::State, 1, b"{}")
        };
        assert!(write(&folder, &mark, &job).is_err());
        assert!(!other.join(INSTALLED).exists());
        std::fs::write(other.join(INSTALLED), "").unwrap();
        assert!(!Kept::read(&folder, &mark).installed);
        std::fs::remove_dir(&way).unwrap();
        // One that is not there yet is made.
        write(&folder, &mark, &job).unwrap();
        assert!(Kept::read(&folder, &mark).installed);
    }

    #[test]
    fn why_it_could_not_be_written_is_known_with_and_without_a_number() {
        let of = |code| Failure::from(io::Error::from_raw_os_error(code));
        assert_eq!(
            [of(112), of(5), of(32)],
            [Failure::Full, Failure::Denied, Failure::Busy]
        );
        assert_eq!(
            Failure::from(io::Error::from(ErrorKind::PermissionDenied)).code(),
            5
        );
        assert_eq!(
            Failure::from(io::Error::from(ErrorKind::InvalidData)).code(),
            -1
        );
    }

    #[test]
    fn nothing_is_put_aside_in_another_folder() {
        let temp = Temp::new();
        let (other, way) = (temp.0.join("other"), temp.0.join("way"));
        std::fs::create_dir(&other).unwrap();
        std::fs::write(other.join(STATE), "{").unwrap();
        leads(&way, &other);
        let job = Job {
            sets_aside: true,
            ..job(File::State, 1, b"new")
        };
        assert!(write(&Folder::new(&way), &temp.0.join("m"), &job).is_err());
        assert_eq!(Folder::new(&other).names().unwrap(), [STATE]);
        assert_eq!(std::fs::read(other.join(STATE)).unwrap(), b"{");
        std::fs::remove_dir(&way).unwrap();
    }

    /// Whoever waits for what was asked before finds it kept, whatever else was asked since.
    #[test]
    fn what_is_waited_for_is_written_before_the_answer() {
        let temp = Temp::new();
        let (to, asks) = channel();
        let (first, done) = channel();
        to.send(Ask::Write(job(File::State, 1, b"1"))).unwrap();
        to.send(Ask::Write(job(File::State, 2, b"2"))).unwrap();
        to.send(Ask::Done(first)).unwrap();
        to.send(Ask::Write(job(File::State, 3, b"3"))).unwrap();
        drop(to);
        let written = std::cell::RefCell::new(Vec::new());
        work(
            &Folder::new(&temp.0),
            &temp.0.join("m"),
            &asks,
            |_, n, _| {
                written.borrow_mut().push((n, done.try_recv().is_ok()));
            },
        );
        assert_eq!(*written.borrow(), [(2, false), (3, true)]);
    }

    #[test]
    fn what_was_written_meanwhile_is_not_put_aside() {
        let temp = Temp::new();
        std::fs::write(temp.0.join(STATE), "{").unwrap();
        let (to, done) = channel();
        let keeper = Keeper::start(Folder::new(&temp.0), temp.0.join("m"), move |_, n, d| {
            to.send((n, d)).unwrap();
        });
        for n in [1, 2] {
            keeper.write(Job {
                sets_aside: true,
                ..job(File::State, n, format!("{n}").as_bytes())
            });
            let long = Duration::from_secs(10);
            assert_eq!(done.recv_timeout(long).unwrap(), (n, Ok(())));
        }
        assert_eq!(std::fs::read(temp.0.join(STATE)).unwrap(), b"2");
        assert_eq!(std::fs::read(temp.0.join(aside(STATE, 1))).unwrap(), b"{");
        assert!(!temp.0.join(aside(STATE, 2)).exists());
    }

    /// The state is kept, and that it was answered is not: what is tried again is not put aside each time.
    #[test]
    fn what_was_written_without_the_mark_is_not_put_aside() {
        let temp = Temp::new();
        let (data, mark) = (temp.0.join("data"), temp.0.join("m"));
        std::fs::create_dir(&data).unwrap();
        std::fs::write(data.join(STATE), "{").unwrap();
        std::fs::create_dir(&mark).unwrap();
        let (to, done) = channel();
        let keeper = Keeper::start(Folder::new(&data), mark.clone(), move |_, _, d| {
            to.send(d).unwrap();
        });
        for n in 1..=4 {
            if n == 4 {
                std::fs::remove_dir(&mark).unwrap();
            }
            keeper.write(Job {
                sets_aside: true,
                installs: true,
                ..job(File::State, n, format!("{n}").as_bytes())
            });
            let done = done.recv_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(done.is_ok(), n == 4);
        }
        let names = Folder::new(&data).names().unwrap();
        assert_eq!(names, [STATE, &aside(STATE, 1)]);
        assert!(is_marked(&mark));
    }

    #[test]
    fn a_disk_that_is_full_leaves_what_was_there() {
        let temp = Temp::new();
        std::fs::write(temp.0.join(STATE), "old").unwrap();
        let folder = Folder::with_fault(&temp.0, |step, _| {
            (step == Step::Write).then(|| io::Error::from_raw_os_error(112))
        });
        let done = write(&folder, &temp.0.join("m"), &job(File::State, 1, b"new"));
        assert_eq!(Failure::from(done.unwrap_err()), Failure::Full);
        assert_eq!(std::fs::read(temp.0.join(STATE)).unwrap(), b"old");
        assert!(!temp.0.join("m").exists());
    }

    /// C2: by the person's choice, or because it was running in this very sign-in.
    #[test]
    fn it_starts_with_finaltools_only_as_the_person_wants() {
        let run = |login: &str, ended| {
            Read::Value(Run {
                login: Some(login.into()),
                ended,
                ..Run::default()
            })
        };
        let kept = |state, with_host, run| Kept {
            consent: Read::Value(agreed(state)),
            settings: Read::Value(Settings {
                with_host,
                ..Settings::default()
            }),
            run,
            installed: true,
        };
        let now = Some("now");
        let is = |kept: Kept| kept.starts_with_host(now);
        // The same sign-in: FinalTools was updated, or broke down.
        assert!(is(kept(
            State::Recording,
            false,
            run("now", Some(EndedBy::Host))
        )));
        assert!(is(kept(State::Paused, false, run("now", None))));
        // The person ended it.
        assert!(!is(kept(
            State::Recording,
            false,
            run("now", Some(EndedBy::Person))
        )));
        // Another sign-in, or one that is not known.
        assert!(!is(kept(
            State::Recording,
            false,
            run("old", Some(EndedBy::Session))
        )));
        assert!(!is(kept(State::Recording, false, Read::Unread)));
        let same = kept(State::Recording, false, run("now", Some(EndedBy::Host)));
        assert!(!same.starts_with_host(None));
        // Chosen.
        assert!(is(kept(
            State::Recording,
            true,
            run("old", Some(EndedBy::Person))
        )));
        // Never agreed to, and installed anew.
        assert!(!is(kept(State::NotStarted, true, run("now", None))));
        let anew = Kept {
            installed: false,
            ..kept(State::Recording, true, run("now", None))
        };
        assert!(!is(anew));
    }
}
