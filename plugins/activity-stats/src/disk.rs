//! The files of one folder: read with a limit, and written so that whoever ends the program meets the old content or the
//! new one, never a part.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use held::Held;

use crate::system;

pub(crate) mod held;

/// What is about to be done to a file, for tests to stand in its way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Read,
    Write,
    Remove,
    /// To say which files there are. It has no name.
    List,
    /// To have it on the disk that a content took its place, which it did already.
    Settle,
}

type Fault = dyn Fn(Step, &str) -> Option<io::Error> + Send + Sync;

#[derive(Clone)]
pub struct Folder {
    path: PathBuf,
    fault: Option<Arc<Fault>>,
    /// The folder of this program's that this one is in.
    above: Option<PathBuf>,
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
    file: File,
    to: String,
    put: bool,
    fault: Option<Arc<Fault>>,
    /// So that it is put where it was made.
    _in: Arc<Held>,
}

const STAGED: &str = "tmp";

impl Folder {
    pub fn new(path: impl Into<PathBuf>) -> Folder {
        Folder {
            path: path.into(),
            fault: None,
            above: None,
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
            above: None,
            held: None,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn may(&self, step: Step, name: &str) -> io::Result<()> {
        may(self.fault.as_ref(), step, name)
    }

    /// The content, or that it is longer than `most`, for which no more than that is read.
    pub fn read(&self, name: &str, most: u64) -> io::Result<Content> {
        self.may(Step::Read, name)?;
        content(File::open(self.path.join(name))?, most)
    }

    /// The same of a file that is this account's alone. None when it is not ([`Held::open`]).
    pub fn read_own(&self, name: &str, most: u64) -> io::Result<Option<Content>> {
        self.may(Step::Read, name)?;
        let file = self.holds()?.open(&self.path.join(name), name, false)?;
        file.map(|file| content(file, most)).transpose()
    }

    /// Writes `bytes` beside `name` and has them on the disk before it returns.
    pub fn stage(&self, name: &str, bytes: &[u8]) -> io::Result<Staged> {
        let staged = self.begin(name, &mut &*bytes)?;
        staged.file.sync_all()?;
        Ok(staged)
    }

    /// The same of what comes bit by bit.
    pub fn stage_from(&self, name: &str, from: &mut dyn Read) -> io::Result<Staged> {
        let staged = self.begin(name, from)?;
        staged.file.sync_all()?;
        Ok(staged)
    }

    /// Writes the file `name`, which is of nothing yet, and has it on the disk before it returns. What has the name is the
    /// rest of a try that failed.
    pub fn write_new(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let mut file = match self.make(name) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                self.remove(name)?;
                self.make(name)?
            }
            file => file?,
        };
        file.write_all(bytes)?;
        file.sync_all()
    }

    fn begin(&self, name: &str, from: &mut dyn Read) -> io::Result<Staged> {
        self.may(Step::Write, name)?;
        let made = self.made()?;
        // It was when the program started, and may be another or have other rights by now (C11).
        if !made.is_private()? {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let held = made.holds()?;
        let mut staged = Staged {
            file: made.beside(name)?,
            to: name.to_owned(),
            put: false,
            fault: self.fault.clone(),
            _in: held.clone(),
        };
        io::copy(from, &mut staged.file)?;
        staged.file.flush()?;
        Ok(staged)
    }

    /// A new file to stage a content for `name` in. Nothing that has such a name already is written to: it may be another
    /// name of a file that is somewhere else.
    fn beside(&self, name: &str) -> io::Result<File> {
        const TRIES: u32 = 100;
        for n in 0..TRIES {
            let number = std::process::id().wrapping_add(n);
            let name = format!("{name}.{number}.{STAGED}");
            match self.holds()?.make(&self.path.join(&name), &name, true) {
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                file => return file,
            }
        }
        Err(ErrorKind::AlreadyExists.into())
    }

    /// For what may be lost when the computer loses its power: a busy disk can take longer than there is at the end.
    pub fn write_lightly(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.begin(name, &mut &*bytes)?.put()
    }

    pub fn write(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.stage(name, bytes)?.put()
    }

    /// Removes a file. One that is not there is no mistake.
    pub fn remove(&self, name: &str) -> io::Result<()> {
        self.may(Step::Remove, name)?;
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

    /// Gives a file another name in the same folder. Fails where that name is taken, and unless this is held.
    pub fn rename(&self, name: &str, to: &str) -> io::Result<()> {
        self.may(Step::Write, name)?;
        self.holds()?.rename(&self.path.join(name), name, to)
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

    /// The files in it, with how long each is and when it was last written to.
    pub fn listing(&self) -> io::Result<Vec<(String, u64, SystemTime)>> {
        self.may(Step::List, "")?;
        let mut all = Vec::new();
        for entry in fs::read_dir(&self.path)? {
            let entry = entry?;
            let of = entry.metadata()?;
            if let (true, Ok(name)) = (of.is_file(), entry.file_name().into_string()) {
                all.push((name, of.len(), of.modified()?));
            }
        }
        Ok(all)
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
    /// there. A way to another folder cannot be held: what is there is not known to be this program's. Nor can what is in
    /// one ([`Folder::inner`]).
    pub fn held(&self) -> io::Result<Option<Folder>> {
        match Held::new(&self.path, self.above.as_deref()) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            held => Ok(Some(Folder {
                held: Some(Arc::new(held?)),
                ..self.clone()
            })),
        }
    }

    /// The same, and made before if it is not there: for this account alone, or in a folder that is.
    pub fn made(&self) -> io::Result<Folder> {
        if self.held.is_some() {
            return Ok(self.clone());
        }
        if let Some(held) = self.held()? {
            return Ok(held);
        }
        // What it is in stays where it is until this one is there and held itself.
        let above = self.above.as_deref();
        let _above = above.map(|a| Held::new(a, None)).transpose()?;
        let made = match above {
            Some(_) => fs::create_dir(&self.path),
            None => system::make_private(&self.path, &[]),
        };
        match made {
            // The other process was faster.
            Err(e) if e.kind() != ErrorKind::AlreadyExists => Err(e),
            _ => self.held()?.ok_or_else(|| ErrorKind::NotFound.into()),
        }
    }

    /// Makes the file `name`, which there is not yet.
    pub fn make(&self, name: &str) -> io::Result<File> {
        self.may(Step::Write, name)?;
        self.holds()?.make(&self.path.join(name), name, false)
    }

    /// Opens a file to write at its end. None when it is not this account's alone ([`Held::open`]).
    pub fn append(&self, name: &str) -> io::Result<Option<File>> {
        self.may(Step::Write, name)?;
        self.holds()?.open(&self.path.join(name), name, true)
    }

    /// Whether another program has the file so that it can be neither removed nor replaced now.
    pub fn is_busy(&self, name: &str) -> bool {
        held::is_busy(&self.path.join(name))
    }

    /// Whether nobody but this account, Windows and administrators may use it. Fails unless this is held.
    pub fn is_private(&self) -> io::Result<bool> {
        Ok(system::is_of_one(self.holds()?.handle()))
    }

    fn holds(&self) -> io::Result<&Arc<Held>> {
        self.held
            .as_ref()
            .ok_or_else(|| ErrorKind::InvalidInput.into())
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
            above: Some(self.path.clone()),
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

fn may(fault: Option<&Arc<Fault>>, step: Step, name: &str) -> io::Result<()> {
    fault.and_then(|f| f(step, name)).map_or(Ok(()), Err)
}

fn content(file: File, most: u64) -> io::Result<Content> {
    let mut bytes = Vec::new();
    file.take(most + 1).read_to_end(&mut bytes)?;
    Ok(if bytes.len() as u64 > most {
        Content::TooBig
    } else {
        Content::Bytes(bytes)
    })
}

/// The `<name>` of `<name>.<number>.tmp`, the only names [`Folder::begin`] makes.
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
    /// The same, and that it is there is on the disk as well before it returns. An error may come after it took its place.
    pub fn put_for_good(mut self) -> io::Result<()> {
        self.takes_its_place()?;
        may(self.fault.as_ref(), Step::Settle, &self.to)?;
        self.file.sync_all()
    }

    /// In the place of the file, in one step.
    pub fn put(mut self) -> io::Result<()> {
        self.takes_its_place()
    }

    fn takes_its_place(&mut self) -> io::Result<()> {
        // A virus scanner has a file for a moment after it was written.
        const TRIES: u32 = 8;
        for n in 1.. {
            match held::rename(&self.file, &self.to, true) {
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
            let _ = held::delete(&self.file);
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

    /// Lets everybody read it.
    pub fn lets_in(path: &Path) {
        let how = match path.is_dir() {
            true => "*S-1-1-0:(OI)(CI)R",
            false => "*S-1-1-0:R",
        };
        let done = std::process::Command::new("icacls")
            .arg(path)
            .args(["/grant", how])
            .output();
        assert!(done.unwrap().status.success());
    }

    /// A folder that the test made and nobody else has, removed with it.
    pub(crate) struct Temp(pub PathBuf);

    impl Temp {
        pub(crate) fn new() -> Temp {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            loop {
                let n = NEXT.fetch_add(1, Ordering::Relaxed);
                let path = std::env::temp_dir().join(format!("as-test-{}-{n}", std::process::id()));
                match fs::create_dir(&path) {
                    Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                    made => {
                        made.unwrap();
                        return Temp(path);
                    }
                }
            }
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

    /// What is put is what was written and is on the disk, and nothing that came to it since.
    #[test]
    fn what_is_staged_is_nobody_elses_to_change() {
        let temp = Temp::new();
        let folder = Folder::new(&temp.0);
        let staged = folder.stage("a", b"new").unwrap();
        let name = folder.left_over(|n| n == "a").unwrap().remove(0);
        let path = temp.0.join(&name);
        assert!(File::options().write(true).open(&path).is_err());
        assert!(fs::write(&path, "other").is_err());
        assert!(fs::remove_file(&path).is_err());
        assert!(fs::rename(&path, temp.0.join("b")).is_err());
        // Nor is it taken for what another process has left.
        folder.sweep(|n| n == "a");
        staged.put().unwrap();
        assert_eq!(folder.read("a", 9).unwrap(), Content::Bytes(b"new".into()));
        folder.write("a", b"newer").unwrap();
    }

    /// Whoever reads it or has marked it so does not keep a new content from it.
    #[test]
    fn what_is_read_or_marked_is_replaced_all_the_same() {
        let temp = Temp::new();
        let folder = Folder::new(&temp.0);
        folder.write("a", b"old").unwrap();
        let mut reader = File::open(temp.0.join("a")).unwrap();
        let mut rights = reader.metadata().unwrap().permissions();
        rights.set_readonly(true);
        fs::set_permissions(temp.0.join("a"), rights).unwrap();
        folder.write("a", b"new").unwrap();
        assert_eq!(folder.read("a", 9).unwrap(), Content::Bytes(b"new".into()));
        let mut old = String::new();
        reader.read_to_string(&mut old).unwrap();
        assert_eq!(old, "old");
    }

    #[test]
    fn nothing_is_written_in_another_folder() {
        let temp = Temp::new();
        let (way, other) = (temp.0.join("way"), temp.0.join("other"));
        fs::create_dir(&other).unwrap();
        fs::write(other.join("a"), "somebody else's").unwrap();
        leads(&way, &other);
        let folder = Folder::new(&way);
        assert!(folder.write("a", b"new").is_err());
        assert!(folder.write_lightly("b", b"new").is_err());
        assert_eq!(Folder::new(&other).everything().unwrap().unwrap(), ["a"]);
        assert_eq!(fs::read(other.join("a")).unwrap(), b"somebody else's");
        fs::remove_dir(&way).unwrap();
    }

    /// C11: also where that came to be while the program runs.
    #[test]
    fn nothing_is_written_where_others_may_read_it() {
        let temp = Temp::new();
        let folder = Folder::new(temp.0.join("own"));
        folder.write("a", b"old").unwrap();
        lets_in(folder.path());
        for done in [folder.write("a", b"new"), folder.write_lightly("b", b"new")] {
            assert_eq!(done.unwrap_err().kind(), ErrorKind::PermissionDenied);
        }
        assert_eq!(folder.everything().unwrap().unwrap(), ["a"]);
        assert_eq!(folder.read("a", 9).unwrap(), Content::Bytes(b"old".into()));
    }

    /// A file may have several names: what is written to one of them is in all.
    #[test]
    fn what_has_the_name_already_is_not_written_to() {
        let temp = Temp::new();
        let (other, folder) = (temp.0.join("other"), Folder::new(temp.0.join("own")));
        fs::write(&other, "somebody else's").unwrap();
        fs::create_dir(folder.path()).unwrap();
        let name = format!("a.{}.tmp", std::process::id());
        fs::hard_link(&other, folder.path().join(&name)).unwrap();
        folder.write("a", b"new").unwrap();
        folder.write_lightly("a", b"newer").unwrap();
        drop(folder.stage("a", b"none").unwrap());
        assert_eq!(fs::read(&other).unwrap(), b"somebody else's");
        assert_eq!(
            folder.read("a", 9).unwrap(),
            Content::Bytes(b"newer".into())
        );
        assert_eq!(folder.left_over(|_| true).unwrap(), [name]);
    }

    #[test]
    fn another_name_is_given_only_where_it_is_free_and_only_here() {
        let temp = Temp::new();
        let (path, other) = (temp.0.join("own"), temp.0.join("other"));
        for folder in [&path, &other] {
            fs::create_dir(folder).unwrap();
            fs::write(folder.join("a"), "a").unwrap();
            fs::write(folder.join("b"), "b").unwrap();
        }
        let folder = Folder::new(&path);
        assert!(folder.rename("a", "c").is_err(), "it is not held");
        let held = folder.held().unwrap().unwrap();
        let why = |done: io::Result<()>| done.unwrap_err().kind();
        assert_eq!(why(held.rename("a", "b")), ErrorKind::AlreadyExists);
        assert_eq!(why(held.rename("none", "c")), ErrorKind::NotFound);
        assert_eq!(fs::read(path.join("b")).unwrap(), b"b");
        held.rename("a", "c").unwrap();
        assert_eq!(held.names().unwrap(), ["b", "c"]);
        let elsewhere = Folder {
            path: other.clone(),
            ..held
        };
        assert!(elsewhere.rename("a", "c").is_err());
        assert!(other.join("a").exists());
    }

    /// What is in a folder that leads elsewhere is elsewhere, though it is a folder itself.
    #[test]
    fn what_is_in_a_way_to_another_folder_is_not_held() {
        let temp = Temp::new();
        let (way, other) = (temp.0.join("way"), temp.0.join("other"));
        fs::create_dir_all(other.join("log")).unwrap();
        leads(&way, &other);
        assert!(Folder::new(&way).inner("log").held().is_err());
        assert!(Folder::new(&other).inner("log").held().unwrap().is_some());
        fs::remove_dir(&way).unwrap();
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
