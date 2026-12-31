//! What takes up a drive or a folder. [`Scan::start`] reads every folder under one on threads of its own; what is known so far
//! can be asked for at any time, by numbers that stay the same as long as the scan lives.
//!
//! Nothing here opens a file, writes, or needs more rights than the person has.
//!
//! Links that lead elsewhere are not followed, other drives mounted in a folder neither, and folders
//! whose names are kept in a cloud are not entered, as reading them could download them. A file with
//! several names (hard links) counts its size once on NTFS, see `links.rs`; its other names are files
//! of no size. Once the counted name is taken out, the size does not go over to another one.
//!
//! Files packed with `compact /exe` (some of Windows' own are) count as nothing: the list of a folder
//! says 0 for them and nothing that would tell them apart, and asking the file means opening it.
#![cfg(windows)]
#![deny(unsafe_code)]

mod found;
mod links;
mod tree;
#[allow(unsafe_code)]
mod win;

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use found::Found;
use links::Links;
use tree::{About, Job, Tree};

/// A folder or a file of a scan. The root is [`ROOT`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(pub u32);

pub const ROOT: Id = Id(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    File,
    /// The files of a folder that are too small to be kept one by one, together. It has no path of its own.
    Small,
}

/// One entry as it is known now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: Id,
    pub kind: Kind,
    /// Empty for [`Kind::Small`].
    pub name: String,
    /// Bytes it takes on the disk, with everything in it.
    pub size: u64,
    /// The files in it at any depth: 1 for a file.
    pub files: u64,
    /// It could not be read, for want of rights mostly.
    pub denied: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub files: u64,
    pub folders: u64,
    /// Bytes on the disk so far.
    pub bytes: u64,
    /// Folders that could not be read.
    pub denied: u64,
    /// Every folder was read, or [`Scan::stop`] ended it.
    pub done: bool,
}

/// A scan and its threads. Dropped, it stops.
pub struct Scan {
    shared: Arc<Shared>,
    root: PathBuf,
    threads: Vec<JoinHandle<()>>,
}

/// As long as there is one, no folder is read; see [`Scan::pause`]. It may outlive the scan.
#[must_use = "the scan goes on once it is dropped"]
pub struct Pause {
    shared: Arc<Shared>,
}

/// A pause waits so long for the folders being read. A drive that does not answer is no reason to wait
/// for ever.
const QUIET: Duration = Duration::from_secs(2);

/// More threads than this gain nothing: the drive's table is what they all wait for. They have the usual
/// priority, since the person looks on and waits: a lower one takes many times as long on a busy
/// computer. Half of its cores are left to everything else instead.
const THREADS: usize = 8;

/// So many entries are put into the tree at once. Who asks for something meanwhile waits for them.
const AT_ONCE: usize = 512;

/// Down to here folders show their files however small they are: `C:\Users\me\Documents`.
const NEAR: usize = 3;

struct Shared {
    tree: Mutex<Tree>,
    /// There is more to read, or it is over.
    more: Condvar,
    /// No folder is being read, for who waits in [`Scan::pause`].
    quiet: Condvar,
    /// The same as in the tree, for who reads a long folder and has no lock.
    stopped: AtomicBool,
    links: Links,
    /// In the long form, without a separator at its end.
    root: Vec<u16>,
}

impl Scan {
    /// Starts reading `root`, a drive (`C:\`) or a folder. An error when it cannot be opened at all.
    pub fn start(root: &Path) -> std::io::Result<Scan> {
        let root = std::path::absolute(root)?;
        win::check_folder(&root)?;
        let mut long = win::long(&root);
        without_separator(&mut long);

        let shared = Shared {
            links: Links::new(win::records(&open(&long, 0)?).unwrap_or(0)),
            tree: Mutex::new(Tree::new()),
            more: Condvar::new(),
            quiet: Condvar::new(),
            stopped: AtomicBool::new(false),
            root: long,
        };
        let mut scan = Scan {
            shared: Arc::new(shared),
            root,
            threads: Vec::new(),
        };
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        for _ in 0..(cores / 2).clamp(2, THREADS) {
            let shared = scan.shared.clone();
            let thread = std::thread::Builder::new().name("disk-scan".into());
            match thread.spawn(move || shared.work()) {
                Ok(thread) => scan.threads.push(thread),
                // Fewer do it as well.
                Err(_) if !scan.threads.is_empty() => break,
                Err(e) => return Err(e),
            }
        }
        Ok(scan)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `files` and `bytes` are without what was removed.
    pub fn progress(&self) -> Progress {
        let tree = self.shared.tree();
        let (files, bytes) = tree.about(ROOT.0).map_or((0, 0), |r| (r.files, r.size));
        let (folders, denied) = tree.counts();
        Progress {
            files,
            folders,
            bytes,
            denied,
            done: tree.is_done(),
        }
    }

    /// Ends the reading, and keeps what is known.
    pub fn stop(&self) {
        self.shared.stopped.store(true, Ordering::Relaxed);
        self.shared.tree().stop();
        self.shared.more.notify_all();
    }

    /// Lets go of the disk until the [`Pause`] is dropped. Windows does not move or rename a folder while
    /// one anywhere below it is open, and says it is in use. The scan has some open all the time, so
    /// who moves something to the recycle bin meanwhile has to pause it first.
    ///
    /// Returns once no folder is open any more: at once mostly, and after two seconds in any case. What
    /// was moved is best taken out with [`Scan::remove`] before the pause ends.
    pub fn pause(&self) -> Pause {
        let mut tree = self.shared.tree();
        tree.pause();
        // Also after a stop: a folder may be open for another moment then.
        let quiet = self
            .shared
            .quiet
            .wait_timeout_while(tree, QUIET, |t| t.is_reading());
        drop(quiet);
        Pause {
            shared: self.shared.clone(),
        }
    }

    pub fn entry(&self, id: Id) -> Option<Entry> {
        let about = self.shared.tree().about(id.0)?;
        Some(self.told(id.0, about))
    }

    /// What is in a folder, the largest first, [`Kind::Small`] in its place among them; at most `most`.
    pub fn children(&self, id: Id, most: usize) -> Vec<Entry> {
        let found = self.shared.tree().children(id.0, most);
        found
            .into_iter()
            .map(|(id, about)| self.told(id, about))
            .collect()
    }

    pub fn parent(&self, id: Id) -> Option<Id> {
        self.shared.tree().parent(id.0).map(Id)
    }

    /// Its full path. `None` for [`Kind::Small`] and for what was removed.
    ///
    /// It begins with `\\?\` where Windows would take the usual form for something else, for example
    /// a name with a dot at its end.
    pub fn path(&self, id: Id) -> Option<PathBuf> {
        let below = self.shared.tree().path(id.0)?;
        if id == ROOT {
            return Some(self.root.clone());
        }
        let below = OsString::from_wide(&below);
        let mut path: Vec<u16> = self.root.as_os_str().encode_wide().collect();
        without_separator(&mut path);
        let mut path = OsString::from_wide(&path);
        path.push(&below);
        if std::path::absolute(&path).is_ok_and(|p| p.as_os_str() == path) {
            return Some(path.into());
        }
        let mut exact = OsString::from_wide(&self.shared.root);
        exact.push(&below);
        Some(exact.into())
    }

    /// It is gone from the disk: it and what is in it are taken out, and off the size of everything it was in. The ids of the
    /// others stay.
    pub fn remove(&self, id: Id) {
        self.shared.tree().remove(id.0);
    }

    fn told(&self, id: u32, about: About) -> Entry {
        let kind = match about.flags {
            f if f & tree::FOLDER != 0 => Kind::Folder,
            f if f & tree::SMALL != 0 => Kind::Small,
            _ => Kind::File,
        };
        let denied = about.is_denied();
        let About {
            mut name,
            size,
            files,
            ..
        } = about;
        if id == ROOT.0 {
            // A drive has no name but its path.
            let own = self.root.file_name().unwrap_or(self.root.as_os_str());
            name = own.to_string_lossy().into_owned();
        }
        Entry {
            id: Id(id),
            kind,
            name,
            size,
            files,
            denied,
        }
    }
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.stop();
        for thread in self.threads.drain(..) {
            // Again and again, as it may have been just before asking Windows for something.
            while !thread.is_finished() {
                win::hurry(&thread);
                std::thread::sleep(Duration::from_millis(1));
            }
            let _ = thread.join();
        }
    }
}

impl Drop for Pause {
    fn drop(&mut self) {
        self.shared.tree().go_on();
        self.shared.more.notify_all();
    }
}

/// A drive has one at the end of its path, and others may.
fn without_separator(path: &mut Vec<u16>) {
    while path.last() == Some(&b'\\'.into()) {
        path.pop();
    }
}

/// `path` is a long one. The root is what its path leads to, the others are what they are themselves.
fn open(path: &[u16], depth: usize) -> io::Result<std::os::windows::io::OwnedHandle> {
    let mut path = path.to_vec();
    if depth == 0 {
        // `C:` alone is the drive and not the folder on it.
        path.push(b'\\'.into());
    }
    path.push(0);
    win::open_folder(&path, depth == 0)
}

impl Shared {
    fn tree(&self) -> MutexGuard<'_, Tree> {
        self.tree.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn work(&self) {
        let (mut found, mut buf) = (Found::default(), win::buffer());
        let mut path = Vec::new();
        let mut last = None;
        while let Some(job) = self.turn(last, &found, &mut path) {
            found.begin(job.depth <= NEAR);
            let read = self.read(&path, job, &mut buf, &mut found);
            found.finish();
            // One that is no more is none that could not be read.
            last = Some((job, read.is_err_and(|e| !win::is_gone(&e))));
        }
    }

    /// Hands in what was found in the last folder, and gets the next one. `None`: it is over.
    fn turn(&self, last: Option<(Job, bool)>, found: &Found, path: &mut Vec<u16>) -> Option<Job> {
        let mut tree = self.tree();
        if let Some((job, denied)) = last {
            for (n, part) in found.items.chunks(AT_ONCE).enumerate() {
                if n > 0 {
                    drop(tree);
                    tree = self.tree();
                }
                if tree.put(job.id, &found.names, part) {
                    self.more.notify_all();
                }
            }
            // The folder itself was closed at the end of `read`.
            tree.finish(job.id, denied);
            if !tree.is_reading() {
                self.quiet.notify_all();
            }
        }
        path.clear();
        path.extend(&self.root);
        let next = loop {
            let next = tree.take(path);
            if next.is_some() || tree.is_done() {
                break next;
            }
            tree = self.more.wait(tree).unwrap_or_else(PoisonError::into_inner);
        };
        drop(tree);
        if next.is_none() {
            self.more.notify_all();
        }
        next
    }

    fn read(
        &self,
        path: &[u16],
        job: Job,
        buf: &mut win::Buffer,
        found: &mut Found,
    ) -> io::Result<()> {
        let folder = open(path, job.depth)?;
        let go_on = || !self.stopped.load(Ordering::Relaxed);
        win::entries(&folder, buf, go_on, |seen| {
            if seen.is_folder() {
                found.folder(seen.name, seen.size, seen.may_enter());
            } else {
                let first = self.links.is_first(seen.number);
                found.file(seen.name, if first { seen.size } else { 0 });
            }
        })
    }
}
