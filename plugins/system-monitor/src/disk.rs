//! The files of one folder: read with a limit, and written so that whoever ends the program meets the old content or the
//! new one, never a part (SM-REQ-207).

use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use held::Held;

mod held;

/// What is about to be done to a file, for tests to stand in its way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Read,
    Write,
    /// To say which files there are. It has no name.
    List,
}

type Fault = dyn Fn(Step, &str) -> Option<io::Error> + Send + Sync;

#[derive(Clone)]
pub struct Folder {
    path: PathBuf,
    fault: Option<Arc<Fault>>,
    held: Option<Arc<Held>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Content {
    Bytes(Vec<u8>),
    TooBig,
}

/// A whole new content beside the file it is for. Removed when it is not put in its place.
#[must_use]
pub struct Staged {
    from: PathBuf,
    to: PathBuf,
    put: bool,
}

const STAGED: &str = "tmp";

impl Folder {
    pub fn new(path: impl Into<PathBuf>) -> Folder {
        Folder {
            path: path.into(),
            fault: None,
            held: None,
        }
    }

    #[cfg(any(test, feature = "trial"))]
    pub fn with_fault(
        path: impl Into<PathBuf>,
        fault: impl Fn(Step, &str) -> Option<io::Error> + Send + Sync + 'static,
    ) -> Folder {
        Folder {
            path: path.into(),
            fault: Some(Arc::new(fault)),
            held: None,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn may(&self, step: Step, name: &str) -> io::Result<()> {
        match self.fault.as_ref().and_then(|f| f(step, name)) {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// The content, or that it is longer than `most`, for which no more than that is read.
    pub fn read(&self, name: &str, most: u64) -> io::Result<Content> {
        self.may(Step::Read, name)?;
        let mut bytes = Vec::new();
        File::open(self.path.join(name))?
            .take(most + 1)
            .read_to_end(&mut bytes)?;
        Ok(if bytes.len() as u64 > most {
            Content::TooBig
        } else {
            Content::Bytes(bytes)
        })
    }

    /// Writes `bytes` beside `name` and has them on the disk before it returns.
    pub fn stage(&self, name: &str, bytes: &[u8]) -> io::Result<Staged> {
        self.stage_from(name, &mut &*bytes)
    }

    pub fn stage_from(&self, name: &str, from: &mut dyn Read) -> io::Result<Staged> {
        let (staged, file) = self.begin(name, from)?;
        file.sync_all()?;
        Ok(staged)
    }

    fn begin(&self, name: &str, from: &mut dyn Read) -> io::Result<(Staged, File)> {
        self.may(Step::Write, name)?;
        let to = self.path.join(name);
        let staged = Staged {
            from: self
                .path
                .join(format!("{name}.{}.{STAGED}", std::process::id())),
            to,
            put: false,
        };
        if let Some(folder) = staged.to.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut file = File::create(&staged.from)?;
        io::copy(from, &mut file)?;
        file.flush()?;
        Ok((staged, file))
    }

    /// For what may be lost when the computer loses its power: a busy disk can take longer than there is at the end.
    pub fn write_lightly(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.begin(name, &mut &*bytes)?.0.put()
    }

    pub fn write(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.stage(name, bytes)?.put()
    }

    /// The same, and it has its name on the disk too before anything that comes after it.
    pub fn write_for_good(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.write(name, bytes)?;
        let file = File::options().write(true).open(self.path.join(name))?;
        file.sync_all()
    }

    /// Removes a file. One that is not there is no mistake.
    pub fn remove(&self, name: &str) -> io::Result<()> {
        self.may(Step::Write, name)?;
        let path = self.path.join(name);
        let done = match &self.held {
            Some(held) => held.remove(&path, name),
            None => fs::remove_file(path),
        };
        match done {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// The names of the files in it, without what was staged. None when there is no such folder.
    pub fn names(&self) -> io::Result<Vec<String>> {
        let mut names = self.all()?;
        names.retain(|n| staged_for(n).is_none());
        Ok(names)
    }

    fn all(&self) -> io::Result<Vec<String>> {
        self.may(Step::List, "")?;
        let entries = match fs::read_dir(&self.path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            entries => entries?,
        };
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                names.extend(entry.file_name().into_string().ok());
            }
        }
        names.sort();
        Ok(names)
    }

    /// The names of all that is in it, folders and what is another's too. None when there is no such folder.
    pub fn everything(&self) -> io::Result<Option<Vec<String>>> {
        self.may(Step::List, "")?;
        let entries = match fs::read_dir(&self.path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            entries => entries?,
        };
        let name = |e: io::Result<fs::DirEntry>| Ok(e?.file_name().to_string_lossy().into_owned());
        entries.map(name).collect::<io::Result<_>>().map(Some)
    }

    /// The same folder, which stays what it is until this is dropped, and so do those made of it. None when it is not
    /// there. A way to another folder cannot be held: what is there is not known to be this program's.
    pub fn held(&self) -> io::Result<Option<Folder>> {
        match Held::new(&self.path) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            held => Ok(Some(Folder {
                held: Some(Arc::new(held?)),
                ..self.clone()
            })),
        }
    }

    /// Removes the folder itself, if nothing is in it and it is no way to another.
    pub fn remove_empty(&self) -> io::Result<()> {
        held::remove_empty(&self.path)
    }

    /// The folder `name` in this one. It is not held, even when this one is.
    pub fn inner(&self, name: &str) -> Folder {
        Folder {
            path: self.path.join(name),
            fault: self.fault.clone(),
            held: None,
        }
    }

    /// What was staged for files with such names by a process that was ended before it could put or remove it.
    pub fn left_over(&self, of: impl Fn(&str) -> bool) -> io::Result<Vec<String>> {
        let mut names = self.all()?;
        names.retain(|n| staged_for(n).is_some_and(&of));
        Ok(names)
    }

    /// Removes that, unless this is a way to another folder.
    pub fn sweep(&self, of: impl Fn(&str) -> bool) {
        let Ok(Some(held)) = self.held() else { return };
        for name in held.left_over(of).unwrap_or_default() {
            let _ = held.remove(&name);
        }
    }
}

/// The `<name>` of `<name>.<number>.tmp`, the only names [`Folder::stage`] makes.
fn staged_for(name: &str) -> Option<&str> {
    let (name, pid) = name
        .strip_suffix(STAGED)?
        .strip_suffix('.')?
        .rsplit_once('.')?;
    // As it is written there: a name that is only almost so is somebody else's.
    let number: u32 = pid.parse().ok()?;
    (number.to_string() == pid).then_some(name)
}

impl Staged {
    /// In the place of the file, in one step.
    pub fn put(self) -> io::Result<()> {
        self.put_by(|from, to| fs::rename(from, to))
    }

    /// The same where there is no file yet. One that is there stays as it is, and this fails.
    pub fn put_new(self) -> io::Result<()> {
        self.put_by(held::rename_to_new)
    }

    fn put_by(mut self, rename: impl Fn(&Path, &Path) -> io::Result<()>) -> io::Result<()> {
        // A virus scanner has a file for a moment after it was written.
        const TRIES: u32 = 8;
        for n in 1.. {
            match rename(&self.from, &self.to) {
                Err(e) if n < TRIES && matches!(e.raw_os_error(), Some(5 | 32 | 33)) => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                done => {
                    self.put = done.is_ok();
                    return done;
                }
            }
        }
        unreachable!("the last try returns")
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if !self.put {
            let _ = fs::remove_file(&self.from);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// Makes what an ordinary person may make: a junction, which can lead to any disk.
    pub fn leads(way: &Path, to: &Path) {
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/j"])
            .args([way, to])
            .output()
            .unwrap();
        assert!(made.status.success());
    }

    /// A folder of a test's own, removed with it.
    pub(crate) struct Temp(pub PathBuf);

    impl Temp {
        pub(crate) fn new() -> Temp {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("sm-test-{}-{n}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Temp(path)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_limit_is_the_last_length_that_is_read() {
        let temp = Temp::new();
        let folder = Folder::new(&temp.0);
        folder.write("a", &[7; 100]).unwrap();
        assert_eq!(folder.read("a", 100).unwrap(), Content::Bytes(vec![7; 100]));
        assert_eq!(folder.read("a", 99).unwrap(), Content::TooBig);
    }

    #[test]
    fn what_is_staged_changes_nothing_until_it_is_put() {
        let temp = Temp::new();
        let folder = Folder::new(&temp.0);
        folder.write("a", b"old").unwrap();
        let staged = folder.stage("a", b"new").unwrap();
        assert_eq!(folder.read("a", 9).unwrap(), Content::Bytes(b"old".into()));
        assert_eq!(folder.names().unwrap(), ["a"]);
        drop(staged);
        assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 1);
        folder.stage("a", b"new").unwrap().put().unwrap();
        assert_eq!(folder.read("a", 9).unwrap(), Content::Bytes(b"new".into()));
    }

    #[test]
    fn what_is_to_be_new_takes_nobodys_place() {
        let temp = Temp::new();
        let folder = Folder::new(&temp.0);
        folder.write("A", b"theirs").unwrap();
        let e = folder.stage("a", b"own").unwrap().put_new().unwrap_err();
        assert_eq!(e.kind(), ErrorKind::AlreadyExists);
        assert_eq!(
            folder.read("a", 9).unwrap(),
            Content::Bytes(b"theirs".into())
        );
        folder.stage("b", b"own").unwrap().put_new().unwrap();
        assert_eq!(folder.names().unwrap(), ["A", "b"]);
    }

    #[test]
    fn only_what_was_staged_is_swept() {
        let temp = Temp::new();
        for name in [
            "a.12.tmp",
            "a.0012.tmp",
            "a.+12.tmp",
            "a.4294967296.tmp",
            "a.tmp",
            "b.x.tmp",
            "c",
            "d.1.tmp",
        ] {
            fs::write(temp.0.join(name), "").unwrap();
        }
        let folder = Folder::new(&temp.0);
        folder.sweep(|n| n == "a");
        let left = [
            "a.+12.tmp",
            "a.0012.tmp",
            "a.4294967296.tmp",
            "a.tmp",
            "b.x.tmp",
            "c",
        ];
        assert_eq!(folder.names().unwrap(), left);
        assert_eq!(folder.left_over(|_| true).unwrap(), ["d.1.tmp"]);
    }

    #[test]
    fn a_folder_that_is_held_stays_what_it_is() {
        let temp = Temp::new();
        let (path, other) = (temp.0.join("own"), temp.0.join("other"));
        for folder in [&path, &other] {
            fs::create_dir(folder).unwrap();
            fs::write(folder.join("a"), "").unwrap();
        }
        let folder = Folder::new(&path);
        let held = folder.held().unwrap().unwrap();
        assert!(fs::rename(&path, temp.0.join("moved")).is_err());
        assert_eq!(held.names().unwrap(), ["a"]);
        held.remove("a").unwrap();
        held.remove("a").unwrap();
        assert!(held.names().unwrap().is_empty());
        assert!(fs::remove_dir(&path).is_err());
        drop(held);

        // The place it was in may lead to another by the time something is removed.
        let held = folder.held().unwrap().unwrap();
        let elsewhere = Folder {
            path: other.clone(),
            ..held
        };
        assert_eq!(
            elsewhere.remove("a").unwrap_err().raw_os_error(),
            Some(4395)
        );
        assert!(other.join("a").exists());
        drop(elsewhere);
        fs::write(path.join("b"), "").unwrap();
        assert!(folder.remove_empty().is_err());
        folder.remove("b").unwrap();
        folder.remove_empty().unwrap();
        assert!(!path.exists());
        assert!(folder.held().unwrap().is_none());
        leads(&path, &other);
        assert!(folder.held().is_err());
        // Nothing goes by it, and it stays itself.
        fs::write(other.join("a.12.tmp"), "").unwrap();
        folder.sweep(|_| true);
        assert!(other.join("a.12.tmp").exists());
        assert!(folder.remove_empty().is_err());
        assert!(fs::symlink_metadata(&path).is_ok());
        fs::remove_dir(&path).unwrap();
    }

    #[test]
    fn a_folder_goes_only_as_a_folder_and_a_file_only_as_a_file() {
        let temp = Temp::new();
        fs::create_dir(temp.0.join("a")).unwrap();
        fs::write(temp.0.join("b"), "x").unwrap();
        let folder = Folder::new(&temp.0);
        let held = folder.held().unwrap().unwrap();
        assert!(held.remove("a").is_err());
        assert!(held.inner("b").remove_empty().is_err());
        assert!(temp.0.join("a").is_dir() && temp.0.join("b").is_file());
        held.inner("a").remove_empty().unwrap();
        held.remove("b").unwrap();
        assert_eq!(held.everything().unwrap().unwrap(), [""; 0]);
    }

    #[test]
    fn a_folder_that_is_not_there_is_empty() {
        let temp = Temp::new();
        let folder = Folder::new(temp.0.join("none"));
        assert!(folder.names().unwrap().is_empty());
        assert_eq!(folder.read("a", 1).unwrap_err().kind(), ErrorKind::NotFound);
        folder.remove("a").unwrap();
        folder.write("a", b"x").unwrap();
        assert_eq!(folder.names().unwrap(), ["a"]);
    }
}
