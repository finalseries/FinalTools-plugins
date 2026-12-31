//! Files that could not be read and that the person has replaced: copies of them, as they were (SM-REQ-216, 736). Of each
//! file there are no more than three, and which is the oldest is told by their number, whatever the clock said.

use std::fs::File;
use std::io::{self, ErrorKind, Read};

use crate::disk::Folder;
use crate::words::{self, Word};

/// The folder they are in.
pub const KEPT: &str = "kept";
const MOST: usize = 3;

/// Why something was not written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Failure {
    Full,
    Denied,
    InUse,
    TooBig,
    Gone,
    /// The disk has not answered yet.
    Late,
    Other(i32),
}

impl From<io::Error> for Failure {
    fn from(e: io::Error) -> Failure {
        match e.raw_os_error() {
            Some(39 | 112) => Failure::Full,
            Some(5 | 19) => Failure::Denied,
            Some(32 | 33) => Failure::InUse,
            Some(2 | 3 | 21) => Failure::Gone,
            code => Failure::Other(code.unwrap_or_default()),
        }
    }
}

impl Failure {
    pub fn why(self) -> gpui::SharedString {
        let word: Word = match self {
            Failure::Full => words::WHY_FULL,
            Failure::Denied => words::WHY_DENIED,
            Failure::InUse => words::WHY_IN_USE,
            Failure::TooBig => words::WHY_TOO_BIG,
            Failure::Gone => words::WHY_GONE,
            Failure::Late => words::WHY_LATE,
            Failure::Other(code) => return words::WHY_OTHER.with(&[&code.to_string()]),
        };
        word.text()
    }

    /// For the log.
    pub fn code(self) -> i32 {
        match self {
            Failure::Full => 112,
            Failure::Denied => 5,
            Failure::InUse => 32,
            Failure::TooBig => -1,
            Failure::Gone => 3,
            Failure::Late => -2,
            Failure::Other(code) => code,
        }
    }
}

/// How many files are left, unless Windows does not say it, and why.
pub type NotCleared = (Option<usize>, Failure);

/// Those of one file.
pub struct Originals<'a> {
    folder: &'a Folder,
    file: &'static str,
    /// How their names begin.
    prefix: &'static str,
}

impl<'a> Originals<'a> {
    pub fn new(folder: &'a Folder, file: &'static str, prefix: &'static str) -> Originals<'a> {
        Originals {
            folder,
            file,
            prefix,
        }
    }

    fn name(&self, number: u64) -> String {
        format!("{}{number:06}.json", self.prefix)
    }

    /// Only of a name that [`Self::name`] gives: a file that is called almost so is somebody else's.
    fn number(&self, name: &str) -> Option<u64> {
        let digits = name.strip_prefix(self.prefix)?.strip_suffix(".json")?;
        let number = digits.parse().ok()?;
        (self.name(number) == name).then_some(number)
    }

    /// Their names, the oldest first.
    pub fn all(&self) -> io::Result<Vec<String>> {
        let mut names = self.folder.inner(KEPT).names()?;
        names.retain(|n| self.number(n).is_some());
        names.sort_by_key(|n| self.number(n));
        Ok(names)
    }

    /// The one that is kept already and has the same content as the file.
    fn same(&self, kept: &[String]) -> io::Result<Option<String>> {
        let own = self.folder.path().join(self.file);
        for name in kept.iter().rev() {
            let other = self.folder.path().join(KEPT).join(name);
            if is_same(File::open(&own)?, File::open(other)?)? {
                return Ok(Some(name.clone()));
            }
        }
        Ok(None)
    }

    /// Which one goes if the file is kept now. `is_gone`: there is no file.
    pub fn will_drop(&self, kept: &[String], is_gone: bool) -> Option<String> {
        let more = usize::from(!is_gone && !matches!(self.same(kept), Ok(Some(_))));
        (kept.len() + more > MOST).then(|| kept.first().cloned())?
    }

    /// Copies the file to where it is kept, unless the same is there already. Not when it is not known what is there: one
    /// of the same number would be lost.
    pub fn keep(&self) -> Result<String, Failure> {
        let kept = self.all()?;
        if let Some(name) = self.same(&kept)? {
            return Ok(name);
        }
        let mut number = kept.last().and_then(|n| self.number(n)).unwrap_or(0) + 1;
        loop {
            let name = self.name(number);
            let mut from = File::open(self.folder.path().join(self.file))?;
            let staged = self.folder.inner(KEPT).stage_from(&name, &mut from)?;
            match staged.put_new() {
                Ok(()) => return Ok(name),
                // Somebody else's, whose name is only almost the same.
                Err(e) if e.kind() == ErrorKind::AlreadyExists => number += 1,
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// Those that are too many go. Only once what came of the last one is safe, and nothing where a folder is a way to
    /// another.
    pub fn drop_oldest(&self) {
        let Ok(Some(_own)) = self.folder.held() else {
            return;
        };
        let Ok(Some(kept)) = self.folder.inner(KEPT).held() else {
            return;
        };
        let all = self.all().unwrap_or_default();
        for name in &all[..all.len().saturating_sub(MOST)] {
            let _ = kept.remove(name);
        }
    }

    /// Removes all of them, and what is left of a copy that was not finished. Nothing where the folder is a way to another.
    pub fn clear(&self) -> Result<(), NotCleared> {
        let unknown = |e: io::Error| (None, e.into());
        let Some(folder) = self.folder.inner(KEPT).held().map_err(unknown)? else {
            return Ok(());
        };
        let mut all = self.all().map_err(unknown)?;
        let is_one = |name: &str| self.number(name).is_some();
        all.extend(folder.left_over(is_one).map_err(unknown)?);
        let failed: Vec<_> = all.iter().filter_map(|n| folder.remove(n).err()).collect();
        let left = failed.len();
        match failed.into_iter().next() {
            Some(e) => Err((Some(left), e.into())),
            None => Ok(()),
        }
    }

    /// Takes away what a process left that was ended while it copied.
    pub fn sweep(&self) {
        // The folder it is in stays the one that was looked at meanwhile. That of the originals is held by `Folder::sweep`:
        // where either is a way to another, nothing is removed.
        let Ok(Some(_held)) = self.folder.held() else {
            return;
        };
        let is_one = |name: &str| self.number(name).is_some();
        self.folder.inner(KEPT).sweep(is_one);
    }
}

fn is_same(mut a: File, mut b: File) -> io::Result<bool> {
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut one, mut two) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    loop {
        let n = a.read(&mut one)?;
        if n == 0 {
            return Ok(true);
        }
        b.read_exact(&mut two[..n])?;
        if one[..n] != two[..n] {
            return Ok(false);
        }
    }
}
