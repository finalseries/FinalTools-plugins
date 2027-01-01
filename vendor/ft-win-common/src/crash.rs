//! Writes a note when this program fails (04-preferences' REQ-455), and reads the notes back.
//!
//! A note is a file that is written once. How it went is told apart from it: beside the notes of one run of a program
//! stands one more file, which that run alone writes and holds open as long as it lives. It says which failures were
//! caught ([`caught`], or for another thread than the main one its end, as it ends no program by itself) and
//! that the run ended as it should ([`ends_well`]). Whoever reads the notes sees from it whether the run still lives, and
//! after its end which one failure, if any, it ended with ([`collect`]).
//!
//! A panic is noted by the hook. An exception of Windows is noted by a thread made for it at the start, since the failing
//! one may hold any lock; the failing one waits for it, [`WAITS`] at most.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::ffi::{c_void, OsString};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::{Thread, ThreadId};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ft_common::crash::{Crash, Fault, Outcome, Place, Program, FRAMES};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HANDLE, HMODULE};
use windows::Win32::Storage::FileSystem::{
    FileDispositionInfo, FileDispositionInfoEx, FileRenameInfo, SetFileInformationByHandle, DELETE, FILE_DISPOSITION_FLAG_DELETE,
    FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX, FILE_DISPOSITION_INFO_EX_FLAGS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_INFO_BY_HANDLE_CLASS, FILE_RENAME_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ,
};
use windows::Win32::System::Diagnostics::Debug::{RtlCaptureStackBackTrace, SetUnhandledExceptionFilter, EXCEPTION_POINTERS, LPTOP_LEVEL_EXCEPTION_FILTER};
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};

/// The folder of the notes, in the data folder.
pub const FOLDER: &str = "crashes";
/// After this a program that still runs goes on without the thread that failed.
const SETTLES: Duration = Duration::from_secs(2);
/// The longest a failing thread waits for its note.
const WAITS: Duration = Duration::from_secs(2);
/// The most notes one run keeps of what it went on after: a failure that comes again and again fills no disk. A note beyond
/// these stays only until it is known that the program went on, since it may be what the program ends with.
const MOST: u64 = 100;
/// What the name of a note ends with, of one that is being written, and of the file that says how they went.
const NOTE: &str = "txt";
const PART: &str = "part";
const RUN: &str = "run";
/// What each of them begins with, whatever its version.
const BEGINS: &[u8] = b"ft-crash ";
const RUN_HEAD: &str = "ft-crash run 1";
/// Before the number of notes there were when the run ended as it should.
const WELL: &str = "well ";
/// Before the number of a panic that the program certainly ended with, whatever was said of it before.
const ENDED: &str = "ended ";
/// Before the number of a note beyond [`MOST`] that could not be removed.
const BEYOND: &str = "beyond ";
/// Before the folder, the version and that of Windows in the command line of a program that notes for another.
const TOLD: &str = "--crash-notes";
/// More than this in a note is not read.
const READS: u64 = 64 * 1024;
/// And more than this of what a run said: it says little more than one line for each of [`MOST`].
const SAYS: u64 = 1024 * 1024;

struct Notes {
    folder: PathBuf,
    version: String,
    program: Program,
    windows: [u32; 4],
    /// What the names of this run's files begin with: when it began, to the clock's last digit, and its process. It stays
    /// the same when the clock is set back, and no other run has it.
    run: String,
    next: AtomicU64,
    /// How many of the notes it went on after stay.
    kept: AtomicU64,
    /// The run's own file, from the first note on.
    says: Mutex<Says>,
    settle: Mutex<Sender<(Noted, Instant)>>,
    /// The thread a panic of which ends the program, unless it is caught.
    main: ThreadId,
    faults: Thread,
}

#[derive(Default)]
struct Says {
    file: Option<File>,
    /// What there was no file or no room for yet. It goes before anything else, or a later note would be judged without it.
    waits: Vec<u8>,
}

impl Says {
    /// Whether all of it is in the file.
    fn written(&mut self) -> bool {
        let Some(file) = &mut self.file else { return false };
        while !self.waits.is_empty() {
            match file.write(&self.waits) {
                Ok(n) if n > 0 => drop(self.waits.drain(..n)),
                _ => return false,
            }
        }
        true
    }
}

#[derive(Clone)]
struct Noted {
    number: u64,
    path: PathBuf,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Notes {
    /// Before the first note is there, so that none is ever without it.
    fn begins(&self) -> bool {
        let mut says = lock(&self.says);
        if says.file.is_none() {
            // Others may read it. That they can neither write nor remove it shows that this run lives.
            let path = self.folder.join(format!("{}.{RUN}", self.run));
            if let Ok(mut file) = OpenOptions::new().write(true).access_mode((FILE_GENERIC_WRITE | DELETE).0).create_new(true).share_mode(FILE_SHARE_READ.0).open(&path) {
                if writeln!(file, "{RUN_HEAD}").is_ok() {
                    says.file = Some(file);
                } else {
                    // Out of the way of the next one: there may be room by then.
                    let _ = delete(&file);
                }
            }
        }
        says.written()
    }

    fn say(&self, what: std::fmt::Arguments) {
        // Before the first note is there it waits for it: a thread may be about to write one that has its number already.
        let mut says = lock(&self.says);
        says.waits.extend(format!("{what}\n").bytes());
        says.written();
    }

    fn went_on(&self, noted: &Noted) {
        // One beyond the most is none to keep. Only one that stays has to be told of, or the file would grow and grow.
        if self.kept.fetch_add(1, Ordering::Relaxed) < MOST {
            self.say(format_args!("{}", noted.number));
        } else if !removed(&noted.path) {
            self.say(format_args!("{BEYOND}{}", noted.number));
        }
    }
}

/// Whether it is gone, by whomever. What somebody else put in its place stays.
fn removed(path: &Path) -> bool {
    remove_note(path, Instant::now()).is_ok()
}

static NOTES: OnceLock<Notes> = OnceLock::new();

thread_local! {
    /// This thread's panics that nobody is known to have caught, the last one last, with their numbers: while it is on its
    /// way out for one, another may come and be caught. None is one without a note.
    static OPEN: RefCell<Open> = const { RefCell::new(Open { mains: false, all: Vec::new() }) };
}

struct Open {
    /// Kept here, as a thread that ends cannot be asked any more which one it is.
    mains: bool,
    all: Vec<(u64, Option<Noted>)>,
}

impl Drop for Open {
    /// This thread is over, and so are they. Neither time nor another panic says so: it may take long on its way out, catch
    /// others there, and end the program then.
    fn drop(&mut self) {
        let Some(notes) = NOTES.get().filter(|_| !self.mains) else { return };
        for noted in self.all.iter().filter_map(|(_, noted)| noted.clone()) {
            let _ = lock(&notes.settle).send((noted, Instant::now()));
        }
    }
}


/// What the filter leaves for the thread that writes. Only the first failing thread writes it.
static FAILING: AtomicBool = AtomicBool::new(false);
static CODE: AtomicU32 = AtomicU32::new(0);
static ADDRESS: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static CALLS: [AtomicPtr<c_void>; FRAMES] = [const { AtomicPtr::new(std::ptr::null_mut()) }; FRAMES];
static INSTALLED: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);
static DONE: AtomicBool = AtomicBool::new(false);
/// The filter that was there before ours.
static BEFORE: OnceLock<LPTOP_LEVEL_EXCEPTION_FILTER> = OnceLock::new();

/// Notes this program's failures from here on, under `data_dir`. For the main thread to call. The hook that was there before still
/// runs, after ours, and the filter before ours. Without the threads nothing is noted: the program works as well without.
pub fn install(data_dir: &Path, version: &str, windows: [u32; 4], program: Program) {
    let folder = data_dir.join(FOLDER);
    install_in(folder, version, windows, program);
}

/// What the command line of a program that comes with this one ends with, for [`install_as_told`] there; nothing while
/// this one notes nothing.
pub fn tells() -> Vec<OsString> {
    NOTES.get().map_or_else(Vec::new, |n| vec![TOLD.into(), n.folder.clone().into(), n.version.clone().into(), n.windows.map(|n| n.to_string()).join(".").into()])
}

/// The same as a command line has it after what is there: a folder's name holds no quote, and this one does not end with
/// a backslash.
pub fn tells_line() -> OsString {
    let mut line = OsString::new();
    for word in tells() {
        line.push(" \"");
        line.push(word);
        line.push("\"");
    }
    line
}

/// As the program that started this one said ([`tells`]); nothing is noted where it said nothing.
pub fn install_as_told(program: Program) {
    let mut words = std::env::args_os().skip_while(|w| w != TOLD).skip(1);
    if let (Some(folder), Some(version), Some(windows)) = (words.next(), words.next(), words.next()) {
        // Zeros for what is no number.
        let windows = windows.to_string_lossy();
        let mut numbers = windows.split('.').map(|n| n.parse().unwrap_or(0));
        install_in(folder.into(), &version.to_string_lossy(), std::array::from_fn(|_| numbers.next().unwrap_or(0)), program);
    }
}

fn install_in(folder: PathBuf, version: &str, windows: [u32; 4], program: Program) {
    if INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    // Without the second thread the first one ends, as nobody can send it anything any more.
    let (settle, settles) = channel::<(Noted, Instant)>();
    let settler = std::thread::Builder::new().name("crash settle".into()).spawn(move || {
        for (noted, from) in settles {
            std::thread::sleep(SETTLES.saturating_sub(from.elapsed()));
            #[cfg(test)]
            tests::held();
            if let Some(notes) = NOTES.get() {
                notes.went_on(&noted);
            }
        }
    });
    if settler.is_err() {
        return;
    }
    let Ok(faults) = std::thread::Builder::new().name("crash note".into()).spawn(|| {
        while !READY.load(Ordering::Acquire) {
            std::thread::park();
        }
        note_fault();
        DONE.store(true, Ordering::Release);
    }) else {
        return;
    };
    let notes = Notes {
        folder,
        version: version.to_string(),
        program,
        windows,
        run: format!("{}-{}", since_1970().as_nanos(), std::process::id()),
        next: AtomicU64::new(0),
        kept: AtomicU64::new(0),
        says: Mutex::default(),
        settle: Mutex::new(settle),
        main: std::thread::current().id(),
        faults: faults.thread().clone(),
    };
    let _ = NOTES.set(notes);
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // What it said is not looked at: it may hold anything the person wrote.
        note_panic(info.location().map(|l| (l.file(), l.line())));
        before(info);
    }));
    // SAFETY: the filter is a plain function that lives as long as the program.
    let _ = BEFORE.set(unsafe { SetUnhandledExceptionFilter(Some(filter)) });
}

/// For [`caught`]: the panics from here on.
pub fn mark() -> u64 {
    NOTES.get().map_or(0, |notes| notes.next.load(Ordering::Relaxed))
}

/// This thread's panics since `mark` were caught and it goes on. For whoever catches one in a thread that does not end
/// soon after. One
/// that is thrown on ([`std::panic::resume_unwind`]) comes past no hook, so nothing may have been noted since.
pub fn caught(mark: u64) {
    let since = OPEN.try_with(|o| {
        let open = &mut o.borrow_mut().all;
        let at = open.iter().position(|(number, _)| *number >= mark).unwrap_or(open.len());
        open.split_off(at)
    });
    if let Some(notes) = NOTES.get() {
        since.unwrap_or_default().iter().filter_map(|(_, noted)| noted.as_ref()).for_each(|noted| notes.went_on(noted));
    }
}

/// This program ends as it should, so whatever panic it noted so far it has caught.
pub fn ends_well() {
    if let Some(notes) = NOTES.get() {
        notes.say(format_args!("{WELL}{}", notes.next.load(Ordering::Relaxed)));
    }
}

/// The files of this kind that are named as this program names them. Any other is somebody else's and stays.
fn found(folder: &Path, kind: &str) -> std::io::Result<Vec<PathBuf>> {
    let mut all = everything(folder)?;
    all.retain(|p| named(p, kind));
    Ok(all)
}

/// The files, without folders and what stands for a file elsewhere: neither is made by this program.
fn everything(folder: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut all = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            all.push(entry.path());
        }
    }
    Ok(all)
}

/// `<when the run began>-<process>-<1 for the main thread>-<number>-<when it was>`; the run's own file has the first two.
fn named(path: &Path, kind: &str) -> bool {
    path.extension().is_some_and(|x| x == kind) && numbers(path).is_some_and(|n| if kind == RUN { n.len() == 2 } else { matches!(n[..], [_, _, 0 | 1, _, _]) })
}

fn numbers(path: &Path) -> Option<Vec<u64>> {
    // As they are written, so without a zero in front: a date is none of ours.
    let number = |n: &str| n.parse::<u64>().ok().filter(|v| v.to_string() == n);
    path.file_stem()?.to_str()?.split('-').map(number).collect()
}

/// Whether what is in it begins as a note does.
fn is_note(path: &Path) -> std::io::Result<bool> {
    begins(&File::open(path)?)
}

fn begins(file: &File) -> std::io::Result<bool> {
    let mut begins = Vec::new();
    file.take(BEGINS.len() as u64).read_to_end(&mut begins)?;
    Ok(begins == BEGINS)
}

/// Tells Windows something about an open file.
///
/// # Safety
/// `what` is the structure that `class` takes, `size` bytes long.
unsafe fn tell(file: &File, class: FILE_INFO_BY_HANDLE_CLASS, what: *const c_void, size: usize) -> std::io::Result<()> {
    // SAFETY: the file owns the handle and outlives the call; the rest is the caller's.
    unsafe { SetFileInformationByHandle(HANDLE(file.as_raw_handle()), class, what, size as u32) }.map_err(|_| std::io::Error::last_os_error())
}

/// Its name is free at once where the file system can do that, else when the last one closes it.
/// <https://learn.microsoft.com/windows/win32/api/winbase/ns-winbase-file_disposition_info>
fn delete(file: &File) -> std::io::Result<()> {
    let flags = [FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE];
    let flags = FILE_DISPOSITION_INFO_EX_FLAGS(flags.iter().fold(0, |all, f| all | f.0));
    let (at_once, later) = (FILE_DISPOSITION_INFO_EX { Flags: flags }, FILE_DISPOSITION_INFO { DeleteFile: true.into() });
    // SAFETY: each is the structure of its class, with its size.
    unsafe {
        tell(file, FileDispositionInfoEx, (&raw const at_once).cast(), size_of_val(&at_once))
            .or_else(|_| tell(file, FileDispositionInfo, (&raw const later).cast(), size_of_val(&later)))
    }
}

/// Replaces nothing. `to` is as [`Path::canonicalize`] gives it, or it may be too long.
/// <https://learn.microsoft.com/windows/win32/api/winbase/ns-winbase-file_rename_info>
fn rename(file: &File, to: &Path) -> std::io::Result<()> {
    let name: Vec<u16> = to.as_os_str().encode_wide().collect();
    // The structure has room for the null at the end of the name.
    let size = size_of::<FILE_RENAME_INFO>() + size_of_val(&name[..]);
    let mut buffer = vec![0u64; size.div_ceil(size_of::<u64>())];
    let info: *mut FILE_RENAME_INFO = buffer.as_mut_ptr().cast();
    // SAFETY: the buffer is aligned for the structure and holds it with the whole name. All zero, it says to replace nothing.
    unsafe {
        (*info).FileNameLength = size_of_val(&name[..]) as u32;
        (&raw mut (*info).FileName).cast::<u16>().copy_from_nonoverlapping(name.as_ptr(), name.len());
        tell(file, FileRenameInfo, info.cast(), size)
    }
}

fn to_go(path: &Path) -> std::io::Result<File> {
    let mut how = OpenOptions::new();
    how.access_mode((DELETE | FILE_GENERIC_READ).0).share_mode((FILE_SHARE_READ | FILE_SHARE_DELETE).0).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0);
    how.open(path)
}

/// It is gone then, or was none.
fn remove_note(path: &Path, until: Instant) -> std::io::Result<()> {
    // What is looked at and what goes is one file, whatever gets its name meanwhile, and nobody writes something else into it.
    // One that stands for another is not followed to that.
    let remove = || {
        let file = to_go(path)?;
        if file.metadata()?.is_file() && begins(&file)? { delete(&file) } else { Ok(()) }
    };
    match patiently_until(until, remove) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Another program may have the file open, for a moment. That what is in it is wrong does not pass.
pub fn patiently<T>(f: impl Fn() -> std::io::Result<T>) -> std::io::Result<T> {
    patiently_until(Instant::now() + Duration::from_secs(1), f)
}

/// For many files, which are not to take as many times as long: after `until` each is tried once.
fn patiently_until<T>(until: Instant, f: impl Fn() -> std::io::Result<T>) -> std::io::Result<T> {
    for _ in 0..10 {
        match f() {
            Err(e) if ![ErrorKind::NotFound, ErrorKind::InvalidData, ErrorKind::Unsupported, ErrorKind::FileTooLarge].contains(&e.kind()) && Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(20));
            }
            done => return done,
        }
    }
    f()
}

/// Removes every note, those that wait for how it went too; false when one stays, or may. Of a run that still lives its own
/// file stays, which holds numbers alone. While another note of a run stays, so do the one it may have ended with and what it
/// says: what is left would be taken for something else.
pub fn clear(data_dir: &Path) -> bool {
    let folder = data_dir.join(FOLDER);
    // Somebody waits for all of it.
    let until = Instant::now() + Duration::from_secs(1);
    let gone = |path: &Path| remove_note(path, until).is_ok();
    // Each, whatever became of the one before. What is still being written goes first: what became a note meanwhile is
    // among the notes then.
    let parts = found(&folder, PART).map(|parts| parts.iter().filter(|p| !gone(p)).count());
    let (parts, runs) = match parts.and_then(|n| Ok((n, runs(&folder)?))) {
        Ok(there) => there,
        Err(e) => return e.kind() == ErrorKind::NotFound,
    };
    let mut all = parts == 0;
    for (run, (lives, notes)) in &runs {
        let run = file_of(&folder, run);
        // While they are held, nobody can open one so that it cannot be removed.
        let mut held = Vec::new();
        let last: Vec<&PathBuf> = match patiently_until(until, || judged(&run, notes, false, &HashSet::new())) {
            Ok(judged) => judged.iter().filter(|j| j.last).map(|j| j.path).collect(),
            // Which is to go last is not known, but a later version may still tell: either all go or none.
            Err(e) if [ErrorKind::InvalidData, ErrorKind::Unsupported].contains(&e.kind()) && notes.iter().all(|p| patiently_until(until, || may_go(p)).map(|h| held.push(h)).is_ok()) => {
                // One that cannot be understood keeps the others from being judged, as long as it is there.
                notes.iter().filter(|p| read(p).is_err()).collect()
            }
            Err(_) => {
                all = false;
                continue;
            }
        };
        let others = notes.iter().filter(|p| !last.contains(p) && !gone(p)).count() == 0;
        all &= others && last.iter().filter(|p| !gone(p)).count() == 0 && (*lives || gone(&run));
    }
    all
}

/// An error while somebody has it open in a way that [`remove_note`] cannot do its work. Else it can, as long as what comes
/// back is held.
fn may_go(path: &Path) -> std::io::Result<Option<File>> {
    match to_go(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        file => file.map(Some),
    }
}

/// None when it is gone or no note; an error when that cannot be told now.
fn read(path: &Path) -> std::io::Result<Option<Crash>> {
    match text(path)?.as_deref().and_then(Crash::decode) {
        // A later version's, or a broken one: what it was is not known.
        None if is_note(path).or_else(|e| if e.kind() == ErrorKind::NotFound { Ok(false) } else { Err(e) })? => Err(ErrorKind::InvalidData.into()),
        crash => Ok(crash),
    }
}

fn text(path: &Path) -> std::io::Result<Option<String>> {
    let mut bytes = Vec::new();
    // A folder is none, and does not open.
    let done = std::fs::metadata(path).and_then(|m| if m.is_file() { File::open(path)?.take(READS + 1).read_to_end(&mut bytes) } else { Ok(0) });
    match done {
        Ok(_) if bytes.is_empty() || bytes.len() as u64 > READS => Ok(None),
        Ok(_) => Ok(String::from_utf8(bytes).ok()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Whether the run whose own file this is still holds it, or that cannot be told now: then nothing it may still go on after
/// is taken for its end.
fn lives(run: &Path) -> bool {
    // Together with somebody who may write it, it does not open.
    let open = OpenOptions::new().read(true).share_mode((FILE_SHARE_READ | FILE_SHARE_DELETE).0).open(run);
    open.is_err_and(|e| e.kind() != ErrorKind::NotFound)
}

/// The space all of it takes.
pub fn size(data_dir: &Path) -> u64 {
    let all = everything(&data_dir.join(FOLDER)).unwrap_or_default();
    all.iter().filter(|p| [NOTE, PART, RUN].iter().any(|kind| named(p, kind))).filter(|p| is_note(p).unwrap_or(true)).filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.len()).sum()
}

/// Removes what a program left that ended while it wrote. At the start only, when no other is at it.
pub fn tidy(data_dir: &Path) {
    for part in found(&data_dir.join(FOLDER), PART).unwrap_or_default() {
        removed(&part);
    }
}

/// A note as it is found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub name: String,
    pub crash: Crash,
    /// Which of one second is the later: when it was, to the clock's last digit, and its number in its run.
    pub turn: (u64, u64),
}

/// The notes there are, each with how it went. They stay until [`forget`]. While a run lives, only what it went on after is
/// there. After its end one note at most is what it ended with ([`ended_with`]), and all of its notes wait while one of them
/// cannot be read. That one comes after the others of its run: whoever takes and forgets them in this order, and stops
/// anywhere, never leaves another to be taken for it.
pub fn collect(data_dir: &Path) -> Vec<Note> {
    collect_for_retry(data_dir, &[])
}

/// Like [`collect`], but may omit whole runs already counted. The caller still checks each returned name against `taken`.
pub fn collect_for_retry(data_dir: &Path, taken: &[String]) -> Vec<Note> {
    let folder = data_dir.join(FOLDER);
    let Ok(runs) = runs(&folder) else { return Vec::new() };
    let taken = taken.iter().map(String::as_str).collect();
    runs.iter().filter_map(|(run, (lives, notes))| of_run(&file_of(&folder, run), *lives, notes, &taken)).flatten().collect()
}

/// The runs there are, by the first two numbers of their names: whether each lives, and its notes.
type Runs = BTreeMap<Vec<u64>, (bool, Vec<PathBuf>)>;

fn runs(folder: &Path) -> std::io::Result<Runs> {
    // Whether a run lives is asked before its notes are looked for: once it is over, those are all there will be.
    let mut runs = Runs::new();
    for run in found(folder, RUN)? {
        if let Some(n) = numbers(&run) {
            runs.insert(n, (lives(&run), Vec::new()));
        }
    }
    for note in found(folder, NOTE)? {
        if let Some(n) = numbers(&note) {
            // One that has its file only now has just begun.
            runs.entry(n[..2].to_vec()).or_insert_with_key(|run| (file_of(folder, run).try_exists().unwrap_or(true), Vec::new())).1.push(note);
        }
    }
    Ok(runs)
}

fn file_of(folder: &Path, run: &[u64]) -> PathBuf {
    folder.join(format!("{}-{}.{RUN}", run[0], run[1]))
}

struct Judged<'a> {
    path: &'a PathBuf,
    number: u64,
    crash: Crash,
    /// The run said that it went on after it.
    caught: bool,
    /// What the run ended with, if it is over.
    last: bool,
    /// It is none to keep.
    beyond: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Said {
    /// What the run went on after.
    told: HashSet<u64>,
    /// It went on after every panic before this number.
    well: u64,
    ended: HashSet<u64>,
    beyond: HashSet<u64>,
    /// How many it went on after and kept, whatever became of their notes.
    kept: u64,
}

/// What a run said, as far as it is about `wanted`. None when this version does not know what it said, or it is far
/// longer than a run makes it, which nobody waits for. It is read line by line.
fn said(run: &Path, wanted: &HashSet<u64>) -> std::io::Result<Option<Said>> {
    /// No line is longer.
    const LINE: u64 = 32;
    let mut file = match File::open(run) {
        Ok(file) => BufReader::new(file),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Some(Default::default())),
        Err(e) => return Err(e),
    };
    if file.get_ref().metadata()?.len() > SAYS {
        return Ok(None);
    }
    let (mut said, mut begun, mut line) = (Said::default(), false, Vec::new());
    let mut kept = HashSet::new();
    loop {
        line.clear();
        file.by_ref().take(LINE).read_until(b'\n', &mut line)?;
        let Some(text) = line.strip_suffix(b"\n") else {
            // At the end. Half a line there may have said anything, too.
            return Ok((begun && line.is_empty()).then_some(said));
        };
        let Ok(text) = std::str::from_utf8(text) else { return Ok(None) };
        if !begun {
            if text != RUN_HEAD {
                return Ok(None);
            }
            begun = true;
            continue;
        }
        let (what, number) = [WELL, ENDED, BEYOND].iter().find_map(|w| Some((*w, text.strip_prefix(w)?))).unwrap_or(("", text));
        // What is broken may have said anything.
        let Ok(number) = number.parse() else { return Ok(None) };
        said.kept += u64::from(what.is_empty() && kept.insert(number));
        let of = match what {
            WELL => {
                said.well = said.well.max(number);
                continue;
            }
            ENDED => &mut said.ended,
            BEYOND => &mut said.beyond,
            _ => &mut said.told,
        };
        if wanted.contains(&number) {
            of.insert(number);
        }
    }
}

/// The notes of one run that this version knows. An error while something of it cannot be read, but for single notes if
/// `passes`.
fn judged<'a>(run: &Path, notes: &'a [PathBuf], passes: bool, taken: &HashSet<&str>) -> std::io::Result<Vec<Judged<'a>>> {
    let wanted = notes.iter().filter_map(|p| Some(numbers(p)?[3])).collect();
    // A later version's says nothing to this one.
    let Some(Said { told, well, ended, beyond, mut kept }) = said(run, &wanted)? else { return Err(ErrorKind::Unsupported.into()) };
    // A finished run may still have notes to remove. None can be beyond the limit if every number was
    // explicitly kept and none marked beyond. Only then can a retry skip reading all its counted notes.
    if !passes && !taken.is_empty() && beyond.is_empty() && wanted.is_subset(&told)
        && notes.iter().all(|p| p.file_name().and_then(|s| s.to_str()).is_some_and(|name| taken.contains(name)))
    {
        return Ok(Vec::new());
    }
    let (mut all, mut open) = (Vec::new(), Vec::new());
    for path in notes {
        let crash = match read(path) {
            Err(e) if !passes => return Err(e),
            found => found.ok().flatten(),
        };
        if let (Some(crash), Some(n)) = (crash, numbers(path)) {
            let (mains, number) = (n[2] == 1, n[3]);
            let (exception, ended) = (crash.fault != Fault::Panic, ended.contains(&number));
            let beyond = beyond.contains(&number);
            let caught = !exception && !ended && (told.contains(&number) || beyond || number < well);
            if !caught {
                open.push((all.len(), [exception, ended, mains], number));
            }
            all.push(Judged { path, number, crash, caught, last: false, beyond });
        }
    }
    if let Some(at) = ended_with(open) {
        all[at].last = true;
    }
    // What the run had no time to say is counted after what it did.
    all.sort_by_key(|j| (j.last, j.number));
    for j in all.iter_mut().filter(|j| !j.last && !j.beyond && !told.contains(&j.number)) {
        j.beyond = kept >= MOST;
        kept += 1;
    }
    Ok(all)
}

/// None while something of it cannot be read, or removed.
fn of_run(run: &Path, lives: bool, notes: &[PathBuf], taken: &HashSet<&str>) -> Option<Vec<Note>> {
    if notes.is_empty() {
        if !lives {
            removed(run);
        }
        return None;
    }
    let mut found = Vec::new();
    for j in judged(run, notes, lives, taken).ok()? {
        let ended = j.last && !lives;
        if lives && !j.caught {
            continue;
        }
        if !ended && j.beyond {
            // The run may not have been able to. While it lives, the others do not depend on it.
            if !removed(j.path) && !lives {
                return None;
            }
            continue;
        }
        let outcome = if ended { Outcome::Ended } else { Outcome::WentOn };
        let n = numbers(j.path)?;
        found.push(Note { name: j.path.file_name()?.to_str()?.to_string(), crash: Crash { outcome, ..j.crash }, turn: (n[4], j.number) });
    }
    Some(found)
}

/// Which of the failures nobody caught ended the program: an exception, else a panic that certainly did, else the first of
/// the main thread, since any after it came on its way out; else the last one of another thread. Each has its place, which is
/// what comes back, and says which of the first three it is.
fn ended_with(open: Vec<(usize, [bool; 3], u64)>) -> Option<usize> {
    let first = open.into_iter().min_by_key(|(_, how, number)| match how.iter().position(|is| *is) {
        Some(at) => (at, *number),
        None => (how.len(), u64::MAX - number),
    });
    first.map(|(at, ..)| at)
}

/// Removes the note of this name, which is kept elsewhere by now; false when it is still there. No other note ever has
/// its name.
pub fn forget(data_dir: &Path, name: &str) -> bool {
    let path = data_dir.join(FOLDER).join(name);
    let plain = Path::new(name).file_name().is_some_and(|n| n == name);
    if !plain || !named(&path, NOTE) {
        return true;
    }
    removed(&path)
}

fn write(notes: &Notes, (crash, nanos): &(Crash, u128), mains: bool, number: u64) -> Option<Noted> {
    std::fs::create_dir_all(&notes.folder).ok()?;
    let path = notes.folder.join(format!("{}-{}-{number}-{nanos}.{NOTE}", notes.run, u8::from(mains)));
    (notes.begins() && put(&path, &crash.encode()).is_ok()).then_some(Noted { number, path })
}

/// The note is there whole or not at all: another program may be reading. A file that is there already stays as it is.
fn put(path: &Path, text: &str) -> std::io::Result<()> {
    let part = path.with_extension(PART);
    // Nobody else reads it before it is whole, or gets its name before it has its own: who clears waits for it, or says that
    // something may stay.
    let mut file = OpenOptions::new().write(true).access_mode((FILE_GENERIC_WRITE | DELETE).0).create_new(true).share_mode(0).open(&part)?;
    let done = file.write_all(text.as_bytes()).and_then(|()| {
        // Unlike the calls of the standard library, this one takes a long path only in the form that comes back here.
        rename(&file, &path.parent().and_then(|f| f.canonicalize().ok()).zip(path.file_name()).map_or_else(|| path.into(), |(f, name)| f.join(name)))
    });
    if done.is_err() {
        let _ = delete(&file);
    }
    done
}

fn since_1970() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

fn crash(notes: &Notes, fault: Fault, place: Place, calls: Vec<Place>) -> (Crash, u128) {
    let now = since_1970();
    let crash = Crash {
        version: notes.version.clone(),
        program: notes.program,
        windows: notes.windows,
        at: now.as_secs(),
        outcome: Outcome::Ended,
        fault,
        place,
        calls,
    };
    (crash, now.as_nanos())
}

fn is_cores(file: &str) -> bool {
    file.rsplit(['/', '\\']).take(4).eq(["panicking.rs", "src", "core", "library"])
}

fn note_panic(at: Option<(&str, u32)>) {
    let Some(notes) = NOTES.get() else { return };
    // A panic that cannot unwind is reported a second time, by the core library, whose own file is not where the program
    // failed. However long the thread was on its way until then, that ends the program.
    let last = OPEN.try_with(|o| o.borrow().all.last().cloned()).ok().flatten();
    if let Some((number, noted)) = last.filter(|_| at.is_some_and(|(file, _)| is_cores(file))) {
        if noted.is_none_or(|n| n.path.try_exists().unwrap_or(true)) {
            notes.say(format_args!("{ENDED}{number}"));
            return;
        }
    }
    // Before anything that takes time, in which the program may end well and say of how many panics that is.
    let number = notes.next.fetch_add(1, Ordering::Relaxed);
    let mains = std::thread::current().id() == notes.main;
    let mut found = [std::ptr::null_mut(); FRAMES];
    // SAFETY: the buffer is as long as the call is told.
    let n = unsafe { RtlCaptureStackBackTrace(1, &mut found, None) };
    let calls: Vec<Place> = found[..n.into()].iter().map(|a| place(*a)).collect();
    let own = module_at(note_panic as *const c_void).0;
    let place = at.map_or_else(|| calls.first().cloned().unwrap_or_else(|| Place::offset(&own, 0)), |(file, line)| Place::line(&own, file, line));
    let crash = crash(notes, Fault::Panic, place, calls);
    let noted = write(notes, &crash, mains, number);
    let _ = OPEN.try_with(|o| {
        let mut open = o.borrow_mut();
        open.mains = mains;
        open.all.push((number, noted));
    });
}

/// Runs in the failing thread. No lock, no memory of the heap: only numbers for the other thread.
// https://learn.microsoft.com/en-us/windows/win32/api/errhandlingapi/nf-errhandlingapi-setunhandledexceptionfilter
unsafe extern "system" fn filter(info: *const EXCEPTION_POINTERS) -> i32 {
    /// EXCEPTION_CONTINUE_SEARCH: the program ends as it would have.
    const ON: i32 = 0;
    /// EXCEPTION_CONTINUE_EXECUTION: it was dealt with, and the program goes on.
    const GOES_ON: i32 = -1;
    // SAFETY: Windows handed this filter out as the one before ours; it gets what ours got.
    let on = BEFORE.get().copied().flatten().map_or(ON, |before| unsafe { before(info) });
    if on == GOES_ON {
        return on;
    }
    // SAFETY: it is what Windows handed to this filter.
    unsafe { note_exception(info) };
    on
}

/// Notes the exception that the program ends with. A filter that was there before ours and ends the program itself calls
/// this first, as nothing after it runs. The second call for one exception does nothing.
///
/// # Safety
/// `info` is what Windows handed to the filter that calls this, and that filter still runs.
pub unsafe fn note_exception(info: *const EXCEPTION_POINTERS) {
    let Some(notes) = NOTES.get() else { return };
    if FAILING.swap(true, Ordering::AcqRel) {
        // Another thread failed first: its note is waited for here too, or this one would end the program before.
        noted();
        return;
    }
    // SAFETY: Windows hands the filter its own record, valid while the filter runs.
    if let Some(record) = unsafe { info.as_ref().and_then(|i| i.ExceptionRecord.as_ref()) } {
        CODE.store(record.ExceptionCode.0 as u32, Ordering::Relaxed);
        ADDRESS.store(record.ExceptionAddress, Ordering::Relaxed);
    }
    let mut found = [std::ptr::null_mut(); FRAMES];
    // SAFETY: the buffer is as long as the call is told.
    let n = unsafe { RtlCaptureStackBackTrace(0, &mut found, None) };
    for (to, from) in CALLS.iter().zip(&found[..n.into()]) {
        to.store(*from, Ordering::Relaxed);
    }
    READY.store(true, Ordering::Release);
    notes.faults.unpark();
    noted();
}

fn noted() {
    let from = Instant::now();
    while !DONE.load(Ordering::Acquire) && from.elapsed() < WAITS {
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn note_fault() {
    let Some(notes) = NOTES.get() else { return };
    let calls = CALLS.iter().map(|c| c.load(Ordering::Relaxed)).take_while(|c| !c.is_null()).map(|c| place(c)).collect();
    let at = place(ADDRESS.load(Ordering::Relaxed));
    write(notes, &crash(notes, Fault::Exception(CODE.load(Ordering::Relaxed)), at, calls), false, notes.next.fetch_add(1, Ordering::Relaxed));
}

fn place(address: *const c_void) -> Place {
    let (module, base) = module_at(address);
    Place::offset(&module, (address as usize).wrapping_sub(base) as u64)
}

/// The file name of the module that holds `address`, and where it starts. An address in none is only a number that
/// says nothing, so it counts from itself.
fn module_at(address: *const c_void) -> (String, usize) {
    let none = || ("?".to_string(), address as usize);
    let mut module = HMODULE::default();
    let how = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    // SAFETY: with FROM_ADDRESS the name is an address that is only looked up; the handle is not kept.
    if address.is_null() || unsafe { GetModuleHandleExW(how, PCWSTR(address.cast()), &mut module) }.is_err() {
        return none();
    }
    let mut buf = [0u16; 1024];
    // SAFETY: the buffer is as long as the call is told.
    let n = unsafe { GetModuleFileNameW(Some(module), &mut buf) } as usize;
    (name_in(&buf, n).unwrap_or_else(|| "?".to_string()), module.0 as usize)
}

/// The file name in the first `n` of `buf`. A path that fills it was cut off, and its last part may be a folder's name.
fn name_in(buf: &[u16], n: usize) -> Option<String> {
    let path = String::from_utf16_lossy(buf.get(..n).filter(|p| p.len() < buf.len())?);
    path.rsplit('\\').next().filter(|name| !name.is_empty()).map(str::to_string)
}

#[cfg(test)]
mod tests;
