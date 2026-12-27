//! What is done to the files of the settings, one thing after the other, without a thread or a clock of its own. While
//! the content is not known, or the person has not chosen what to do about it, nothing here writes (SM-SAFE-14).

use std::fs::File;
use std::io::{self, ErrorKind, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::file::{Document, Unreadable, MOST};
use super::{Changes, Item, Values};
use crate::disk::{Content, Folder};
use crate::words::{self, Word};

pub const FILE: &str = "settings.json";
pub const PREVIOUS: &str = "settings.previous.json";
/// The folder of what could not be read and is kept (SM-REQ-216).
pub const KEPT: &str = "kept";
const KEPT_MOST: usize = 3;

/// Why something was not written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// The names of what is kept, the oldest first. None when Windows does not say them.
pub type Kept = Option<Vec<String>>;

/// How many files are left, unless Windows does not say it, and why.
pub type NotCleared = (Option<usize>, Failure);

/// What the window is told of the files.
#[derive(Clone, Debug)]
pub enum State {
    Ready(Ready),
    /// They cannot be read for now (SM-REQ-213).
    Busy,
    Broken(Broken),
}

#[derive(Clone, Debug, Default)]
pub struct Ready {
    pub values: Values,
    /// These have a value that cannot be used, and their default until it is changed.
    pub invalid: Vec<usize>,
    /// There were settings, and none are left (SM-EDGE-206).
    pub lost: bool,
    /// The one before cannot be read. It is left as it is.
    pub previous_broken: bool,
    pub kept: Kept,
    /// How often they were written since the start.
    pub writes: u64,
}

#[derive(Clone, Debug)]
pub struct Broken {
    pub why: Why,
    pub previous: Offer,
    /// Goes when the choice is saved.
    pub will_drop: Option<String>,
    pub kept: Kept,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Unreadable,
    Newer,
    /// The file is not there, while the one before is.
    Gone,
}

/// The settings saved before, as something to go back to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    None,
    /// It is there, and cannot be read for now.
    Busy,
    /// With the time it was saved.
    From(Option<i64>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Previous,
    Defaults,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChoiceFailure {
    NotKept(Failure),
    NotSaved(Failure),
}

enum Now {
    Ready {
        document: Document,
        /// What is in the file; none before there is one.
        bytes: Option<Vec<u8>>,
        lost: bool,
    },
    Busy,
    Broken {
        why: Why,
    },
}

enum Before {
    None,
    Busy,
    Broken,
    Good(Box<Document>),
}

pub struct Store {
    folder: Folder,
    items: &'static [Item],
    now: Now,
    before: Before,
    /// There is something else of the person's, such as history: without settings this is not the first start.
    others: bool,
    /// See [`Ready::writes`].
    pub writes: u64,
    /// The settings before each time they were saved, with how often they had been written by then. Those that the window
    /// has heard of go: see [`Store::heard`].
    undo: Vec<(u64, Document)>,
    /// The person has given up what is being saved: it is not put in the place of the file any more.
    pub given_up: Arc<AtomicBool>,
}

impl Store {
    pub fn open(folder: Folder, items: &'static [Item], others: bool) -> Store {
        let mut store = Store {
            folder,
            items,
            now: Now::Busy,
            before: Before::Busy,
            others,
            writes: 0,
            undo: Vec::new(),
            given_up: Arc::default(),
        };
        store.read();
        store
    }

    /// Whether something could not be read for now.
    pub fn is_waiting(&self) -> bool {
        matches!(self.now, Now::Busy) || matches!(self.before, Before::Busy)
    }

    /// Reads that again. Whether there is something to be told.
    pub fn retry(&mut self) -> bool {
        match self.now {
            Now::Busy => {
                self.read();
                !matches!(self.now, Now::Busy)
            }
            _ => {
                self.before = self.read_before();
                !matches!(self.before, Before::Busy)
            }
        }
    }

    fn read_before(&self) -> Before {
        match self.folder.read(PREVIOUS, MOST) {
            Ok(Content::Bytes(bytes)) => match Document::read(&bytes) {
                Ok(document) => Before::Good(Box::new(document)),
                Err(_) => Before::Broken,
            },
            Ok(Content::TooBig) => Before::Broken,
            Err(e) if e.kind() == ErrorKind::NotFound => Before::None,
            Err(_) => Before::Busy,
        }
    }

    fn read(&mut self) {
        self.before = self.read_before();
        self.now = match self.folder.read(FILE, MOST) {
            Ok(Content::Bytes(bytes)) => match Document::read(&bytes) {
                Ok(document) => Now::Ready {
                    document,
                    bytes: Some(bytes),
                    lost: false,
                },
                Err(Unreadable::Newer) => Now::Broken { why: Why::Newer },
                Err(Unreadable::Broken) => Now::Broken {
                    why: Why::Unreadable,
                },
            },
            Ok(Content::TooBig) => Now::Broken {
                why: Why::Unreadable,
            },
            Err(e) if e.kind() == ErrorKind::NotFound => match self.before {
                Before::None => Now::Ready {
                    document: Document::empty(),
                    bytes: None,
                    lost: self.others,
                },
                _ => Now::Broken { why: Why::Gone },
            },
            Err(_) => Now::Busy,
        };
    }

    pub fn state(&self) -> State {
        let kept = self.kept().ok();
        match &self.now {
            Now::Busy => State::Busy,
            Now::Ready { document, lost, .. } => {
                let (values, invalid) = document.values(self.items);
                State::Ready(Ready {
                    values,
                    invalid,
                    lost: *lost,
                    previous_broken: matches!(self.before, Before::Broken),
                    kept,
                    writes: self.writes,
                })
            }
            Now::Broken { why } => State::Broken(Broken {
                why: *why,
                previous: match &self.before {
                    Before::None | Before::Broken => Offer::None,
                    Before::Busy => Offer::Busy,
                    Before::Good(document) => Offer::From(document.saved()),
                },
                will_drop: kept.as_ref().and_then(|k| self.will_drop(k)),
                kept,
            }),
        }
    }

    /// Keeps `changes`; all of them, or none.
    pub fn save(&mut self, changes: &Changes, now: i64) -> Result<(), Failure> {
        let Now::Ready { document, .. } = &self.now else {
            return Err(Failure::InUse);
        };
        let (values, invalid) = document.values(self.items);
        if changes
            .iter()
            .all(|(i, c)| values[*i] == *c && !invalid.contains(i))
        {
            return Ok(());
        }
        let (old, new) = (document.clone(), document.with(self.items, changes, now));
        let before = self.writes;
        self.replace(new)?;
        self.undo.push((before, old));
        Ok(())
    }

    /// The window knows what was written up to then: that is not taken back any more.
    pub fn heard(&mut self, writes: u64) {
        self.undo.retain(|(before, _)| *before >= writes);
    }

    /// Back to what was there after so many writes: what was saved since then was given up as the disk had it already.
    pub fn take_back(&mut self, writes: u64) -> Result<(), Failure> {
        self.heard(writes);
        match std::mem::take(&mut self.undo).into_iter().next() {
            Some((_, old)) => self.replace(old),
            None => Ok(()),
        }
    }

    /// Every setting back to its default (SM-REQ-221). What is not known here is not touched.
    pub fn reset(&mut self, now: i64) -> Result<(), Failure> {
        let Now::Ready { document, .. } = &self.now else {
            return Err(Failure::InUse);
        };
        let new = document.with(self.items, &self.all_defaults(), now);
        self.replace(new)?;
        self.undo.clear();
        Ok(())
    }

    fn all_defaults(&self) -> Changes {
        let default = |(n, item): (usize, &Item)| (n, item.default);
        self.items.iter().enumerate().map(default).collect()
    }

    /// Writes `new`, and what was there into the place of the one before. All that needs room on the disk is done before
    /// anything is replaced.
    fn replace(&mut self, new: Document) -> Result<(), Failure> {
        let new_bytes = new.bytes();
        if new_bytes.len() as u64 > MOST {
            return Err(Failure::TooBig);
        }
        let Now::Ready {
            document, bytes, ..
        } = &self.now
        else {
            return Err(Failure::InUse);
        };
        let staged = self.folder.stage(FILE, &new_bytes)?;
        // One before that cannot be read stays as it is: it may be of use to somebody yet.
        let before = match (bytes, &self.before) {
            (Some(bytes), Before::None | Before::Good(_)) => {
                Some((self.folder.stage(PREVIOUS, bytes)?, document.clone()))
            }
            _ => None,
        };
        // A disk that was busy may have let go of this only now.
        if self.given_up.load(Ordering::SeqCst) {
            return Err(Failure::Late);
        }
        staged.put()?;
        self.writes += 1;
        // The settings are safe. Without this the one before is an older one, and as good.
        if let Some((staged, document)) = before {
            if staged.put().is_ok() {
                self.before = Before::Good(Box::new(document));
            }
        }
        self.now = Now::Ready {
            document: new,
            bytes: Some(new_bytes),
            lost: false,
        };
        Ok(())
    }

    /// Settles what is broken (SM-REQ-215): keeps it, then saves the choice. The path of what was kept, when there was
    /// something to keep.
    pub fn choose(&mut self, pick: Pick, now: i64) -> Result<Option<String>, ChoiceFailure> {
        let Now::Broken { why } = self.now else {
            return Err(ChoiceFailure::NotSaved(Failure::InUse));
        };
        let new = match (pick, &self.before) {
            (Pick::Previous, Before::Good(document)) => (**document).clone(),
            (Pick::Previous, _) => return Err(ChoiceFailure::NotSaved(Failure::InUse)),
            (Pick::Defaults, _) => Document::empty(),
        };
        let changes = match pick {
            Pick::Previous => Changes::new(),
            Pick::Defaults => self.all_defaults(),
        };
        let new = new.with(self.items, &changes, now);
        let bytes = new.bytes();
        // The one before may be as long as it can be, and is longer with the time.
        if bytes.len() as u64 > MOST {
            return Err(ChoiceFailure::NotSaved(Failure::TooBig));
        }
        let kept = match why {
            Why::Gone => None,
            _ => Some(self.keep().map_err(ChoiceFailure::NotKept)?),
        };
        self.folder
            .write(FILE, &bytes)
            .map_err(|e| ChoiceFailure::NotSaved(e.into()))?;
        self.now = Now::Ready {
            document: new,
            bytes: Some(bytes),
            lost: false,
        };
        // Only now that the choice is safe.
        let all = self.kept().unwrap_or_default();
        for name in &all[..all.len().saturating_sub(KEPT_MOST)] {
            let _ = self.folder.inner(KEPT).remove(name);
        }
        Ok(kept.map(|name| format!("{KEPT}\\{name}")))
    }

    /// What was kept, the oldest first: by its number, whatever the clock said (SM-REQ-216).
    fn kept(&self) -> io::Result<Vec<String>> {
        let mut names = self.folder.inner(KEPT).names()?;
        names.retain(|n| is_kept(n));
        names.sort_by_key(|n| number(n));
        Ok(names)
    }

    /// The one that is kept already and has the same content as the file.
    fn same(&self, kept: &[String]) -> io::Result<Option<String>> {
        let own = self.folder.path().join(FILE);
        for name in kept.iter().rev() {
            let other = self.folder.path().join(KEPT).join(name);
            if is_same(File::open(&own)?, File::open(other)?)? {
                return Ok(Some(name.clone()));
            }
        }
        Ok(None)
    }

    fn will_drop(&self, kept: &[String]) -> Option<String> {
        let gone = matches!(self.now, Now::Broken { why: Why::Gone });
        let more = usize::from(!gone && !matches!(self.same(kept), Ok(Some(_))));
        (kept.len() + more > KEPT_MOST).then(|| kept.first().cloned())?
    }

    /// Copies the file to where it is kept, unless the same is there already. Not when it is not known what is there: one
    /// of the same number would be lost.
    fn keep(&self) -> Result<String, Failure> {
        let kept = self.kept()?;
        if let Some(name) = self.same(&kept)? {
            return Ok(name);
        }
        let last = kept.last().and_then(|n| number(n)).unwrap_or(0);
        let name = format!("settings-{:06}.json", last + 1);
        let mut from = File::open(self.folder.path().join(FILE))?;
        self.folder
            .inner(KEPT)
            .stage_from(&name, &mut from)?
            .put()?;
        Ok(name)
    }

    /// Removes all that was kept, and what is left of a copy that was not finished.
    pub fn clear_kept(&mut self) -> Result<(), NotCleared> {
        let folder = self.folder.inner(KEPT);
        let unknown = |e: io::Error| (None, e.into());
        let mut all = self.kept().map_err(unknown)?;
        all.extend(folder.left_over(is_kept).map_err(unknown)?);
        let failed: Vec<_> = all.iter().filter_map(|n| folder.remove(n).err()).collect();
        let left = failed.len();
        match failed.into_iter().next() {
            Some(e) => Err((Some(left), e.into())),
            None => Ok(()),
        }
    }
}

/// Takes away what a process left that was ended while it wrote.
pub fn sweep(folder: &Folder) {
    folder.sweep(|_| true);
    folder.inner(KEPT).sweep(is_kept);
}

fn is_kept(name: &str) -> bool {
    number(name).is_some()
}

fn number(name: &str) -> Option<u64> {
    let digits = name.strip_prefix("settings-")?.strip_suffix(".json")?;
    digits
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| digits.parse().ok())?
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

#[cfg(test)]
mod tests;
