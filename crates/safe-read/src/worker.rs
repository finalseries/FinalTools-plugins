//! The process that reads one file. It is told which over its standard input, says how it goes over its standard output, and
//! ends. It opens the file itself, so that whatever that leads to happens here: a share that does not answer, a file that
//! breaks its decoder.

use std::ffi::OsString;
use std::io::{self, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ft_plugin_core::process::read_frame;
use ft_plugin_core::wire;
use serde::{Deserialize, Serialize};

use crate::beside::{self, Refused};
use crate::book::{Ask, Wants};
use crate::count::{self, count};
use crate::facts::{Aim, Bin, Count, Drive, DriveKind, Fact, Halt};
use crate::kind::{self, Format, HEAD};
use crate::location::{self, visible, Location, Root};
use crate::near::{Kept, AHEAD, PIECE};
use crate::play::{Command, Media, Now};
use crate::previewer;
use crate::reason::{Limit, Reason, Unplayable};
use crate::shell::{self, Kind};
use crate::shortcut;
use crate::source::{Fault, Source};
use crate::survey::{survey, Place, Stop, Surveyed};
use crate::view::{Closed, Unit};
use crate::win;

/// The most one piece of what is shown may be.
pub const MAX_PART: usize = 4 << 20;
/// How often a file that is replaced while it is read is begun anew.
const TRIES: usize = 3;
/// How long a file that was brought here whole may still be said to be online.
const SETTLED: Duration = Duration::from_secs(3);
/// How often a count that goes on is told.
const STEP: Duration = Duration::from_millis(200);
/// A card waits so long for its icon, not to change as soon as it is there.
const ICON: Duration = Duration::from_millis(80);
/// After so long without a word from the disk, what a file is called by its name is found out meanwhile.
const LATE: Duration = Duration::from_secs(1);

/// Shows files of some formats. A decoder says what it takes and how large a file it takes on; it may crash or hang.
pub trait Decoder: Sync {
    fn formats(&self) -> &'static [Format] {
        &[]
    }

    /// Of files whose beginning tells nothing.
    fn extensions(&self) -> &'static [&'static str] {
        &[]
    }

    /// Whether Windows has what this needs to show `format`. Asked for each file.
    fn has_support(&self, _format: Format) -> bool {
        true
    }

    /// Whether a file that begins so, and has this extension, is for the decoder that shows text.
    fn is_text(&self, _head: &[u8], _extension: Option<&str>) -> bool {
        false
    }

    /// What it counts when it says how much of a file it has shown.
    fn unit(&self) -> Unit {
        Unit::Things
    }

    fn show(&self, input: &mut Input, out: &mut Out) -> Result<Extent, Problem>;
}

/// How much of a file was shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extent {
    Whole,
    /// The decoder came to its limit.
    Part,
}

/// Why a decoder shows no more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The content is not what it should be.
    Damaged,
    /// It is no file of the decoder's after all, and nothing is wrong with it.
    Unsupported,
    /// It is text in an encoding that is not shown.
    Encoding,
    /// There is no text in it.
    NoText,
    /// It takes more than a password to open it.
    Protected,
    Closed(Closed),
    /// The file is over this many bytes, and no part of it can be shown alone.
    TooLarge(u64),
    /// It would take more memory than this.
    TooMuchMemory(u64),
    Reading(Fault),
    /// It is over this one.
    Over(Limit),
    /// Nothing of it plays.
    Unplayable(Unplayable),
}

impl From<Fault> for Problem {
    fn from(fault: Fault) -> Problem {
        Problem::Reading(fault)
    }
}

/// The file, for a decoder.
pub struct Input<'a> {
    source: Source,
    head: Vec<u8>,
    name: &'a str,
    extension: Option<&'a str>,
    pipe: &'a Pipe,
    /// All of it, if it was kept.
    all: Option<Vec<u8>>,
    /// Nothing is read of it once it is another version than before.
    strict: bool,
    /// The file as it was chosen. None for one that was not, but is beside it.
    chosen: Option<Surveyed>,
}

impl Input<'_> {
    /// The first 4,096 bytes, or all there are.
    pub fn head(&self) -> &[u8] {
        &self.head
    }

    /// Of the file, as far as it is text.
    pub fn name(&self) -> &str {
        self.name
    }

    /// Of the file, in lower case and without the dot.
    pub fn extension(&self) -> Option<&str> {
        self.extension
    }

    /// The bytes there were at the beginning. There may be fewer by now, and are never more to read.
    pub fn size(&self) -> u64 {
        match &self.all {
            Some(all) => all.len() as u64,
            None => self.source.facts().size,
        }
    }

    /// `with` sees these bytes in place of the file: a picture that was in it, for the decoder of such.
    pub fn instead<T>(&mut self, bytes: Vec<u8>, with: impl FnOnce(&mut Input) -> T) -> T {
        let head = bytes[..bytes.len().min(HEAD)].to_vec();
        let before = (
            std::mem::replace(&mut self.head, head),
            self.all.replace(bytes),
            self.extension.take(),
        );
        let done = with(self);
        (self.head, self.all, self.extension) = before;
        done
    }

    /// `with` sees the file that is to be found by these names from the folder of this one on ([`beside`]), and no other
    /// beside that. Never is anything fetched for it. Nothing is read of it any more once it is another version than it was
    /// at first: that is [`Fault::Replaced`]. It is let go of when this returns.
    pub fn beside<T>(
        &mut self,
        names: &[&str],
        with: impl FnOnce(&mut Input) -> T,
    ) -> Result<T, Refused> {
        let chosen = self.chosen.as_ref().ok_or(Refused::NotAllowed)?;
        for _ in 0..TRIES {
            self.pipe.say(&Said::Waiting);
            let found = beside::find(chosen, names);
            self.pipe.say(&Said::Working);
            let file = found?;
            let extension = file.at.extension();
            let name = file.at.name().unwrap_or_default().to_string_lossy();
            let name = name.into_owned();
            let (source, head) = match begin(file, self.pipe) {
                Ok(begun) => begun,
                // It is another one by now, or somewhere else.
                Err(Fault::Replaced) => continue,
                Err(Fault::Online) => return Err(Refused::Online),
                Err(Fault::Failed(reason)) => return Err(Refused::Failed(reason)),
            };
            return Ok(with(&mut Input {
                source,
                head,
                name: &name,
                extension: extension.as_deref(),
                pipe: self.pipe,
                all: None,
                strict: true,
                chosen: None,
            }));
        }
        Err(Refused::Failed(Reason::InUse))
    }

    /// Reads from `offset` on until `into` is full or the file ends: how much that was.
    pub fn read_at(&mut self, offset: u64, into: &mut [u8]) -> Result<usize, Fault> {
        if let Some(all) = &self.all {
            let rest = usize::try_from(offset).ok().and_then(|at| all.get(at..));
            let rest = rest.unwrap_or_default();
            let got = rest.len().min(into.len());
            into[..got].copy_from_slice(&rest[..got]);
            return Ok(got);
        }
        let mut got = 0;
        if let Some(head) = usize::try_from(offset)
            .ok()
            .and_then(|at| self.head.get(at..))
        {
            got = head.len().min(into.len());
            into[..got].copy_from_slice(&head[..got]);
        }
        let is_near = into.len() as u64 <= AHEAD * PIECE && self.source.near().is_on();
        while is_near && got < into.len() {
            match self.read_near(offset + got as u64, &mut into[got..])? {
                0 => break,
                n => got += n,
            }
        }
        while !is_near && got < into.len() {
            match read(
                &mut self.source,
                self.pipe,
                offset + got as u64,
                &mut into[got..],
            )? {
                0 => break,
                n => got += n,
            }
        }
        if self.strict && self.source.changed() {
            return Err(Fault::Replaced);
        }
        Ok(got)
    }

    /// Up to the end of the piece it is in, all of which is kept.
    fn read_near(&mut self, offset: u64, into: &mut [u8]) -> Result<usize, Fault> {
        let number = offset / PIECE;
        let piece = match self.source.near().get(number) {
            Ok(piece) => piece,
            Err(time) => {
                // Whoever has read the one before it goes on with those after it.
                let goes_on = number > 0 && self.source.near().has(number - 1);
                let count = if goes_on { AHEAD } else { 1 };
                let (mut all, mut got) = (vec![0; (count * PIECE) as usize], 0);
                while got < all.len() {
                    let at = number * PIECE + got as u64;
                    match read(&mut self.source, self.pipe, at, &mut all[got..]) {
                        Ok(0) => break,
                        Ok(n) => got += n,
                        // What was wanted is there. The source has forgotten the rest, so nothing of this is kept as if the
                        // file ended here.
                        Err(Fault::Failed(_)) if got as u64 > offset % PIECE => break,
                        // It may be only what nobody wanted yet that cannot be read.
                        Err(Fault::Failed(Reason::InUse | Reason::Unreadable))
                            if all.len() as u64 > PIECE =>
                        {
                            all.truncate(PIECE as usize);
                        }
                        Err(fault) => return Err(fault),
                    }
                }
                all.truncate(got);
                let mut pieces = all.chunks(PIECE as usize).map(Arc::<[u8]>::from);
                let first = pieces.next().unwrap_or_else(|| [].into());
                self.source.near().put(number, time, first.clone());
                for (n, piece) in (number + 1..).zip(pieces) {
                    if !self.source.near().has(n) {
                        self.source.near().put(n, time, piece);
                    }
                }
                first
            }
        };
        let from = piece.get((offset % PIECE) as usize..).unwrap_or_default();
        let got = from.len().min(into.len());
        into[..got].copy_from_slice(&from[..got]);
        Ok(got)
    }

    /// Of small pieces that are read again, up to so many bytes are kept from now on, until the file is let go of.
    pub fn remember(&mut self, most: usize) {
        self.source.near().keep(most);
    }

    /// The same for another thread, which reads what is kept without asking this one.
    pub fn kept(&self) -> Kept {
        Kept(self.source.near().clone())
    }

    /// Reads all of it now if it is no longer than `most`, and has nothing more to do with the file from then on. Whether it
    /// did.
    pub fn keep(&mut self, most: u64) -> Result<bool, Fault> {
        if self.all.is_some() || self.size() > most {
            return Ok(self.all.is_some());
        }
        let mut all = vec![0; self.size() as usize];
        let read = self.read_at(0, &mut all)?;
        all.truncate(read);
        self.all = Some(all);
        self.rest();
        Ok(true)
    }

    /// From now on nothing is read once it is another version than it was: that is [`Fault::Replaced`].
    pub fn keep_to_one(&mut self) {
        self.strict = true;
    }

    /// Lets go of the file until more is read of it: who waits is in nobody's way.
    pub fn rest(&mut self) {
        self.source.rest();
    }
}

/// One piece, with the word before and after that the wait for it is the disk's.
fn read(source: &mut Source, pipe: &Pipe, offset: u64, into: &mut [u8]) -> Result<usize, Fault> {
    pipe.say(&Said::Waiting);
    let read = source.read(offset, into);
    // Whoever has enough without it goes on, and that is no waiting.
    pipe.say(&Said::Working);
    read
}

/// What a file begins with, as far as it can be read.
fn head(source: &mut Source, pipe: &Pipe) -> (Vec<u8>, Result<(), Fault>) {
    let mut head = vec![0; HEAD];
    let mut got = 0;
    let done = loop {
        match read(source, pipe, got as u64, &mut head[got..]) {
            Ok(0) => break Ok(()),
            Ok(n) => got += n,
            Err(fault) => break Err(fault),
        }
    };
    head.truncate(got);
    (head, done)
}

/// Opens a file that is read only as it was found, and what it begins with.
fn begin(file: Surveyed, pipe: &Pipe) -> Result<(Source, Vec<u8>), Fault> {
    let mut source = Source::new(file, false)?;
    let (head, read) = head(&mut source, pipe);
    read?;
    if source.changed() {
        return Err(Fault::Replaced);
    }
    Ok((source, head))
}

/// What a decoder shows, in the order it comes.
pub struct Out<'a> {
    pipe: &'a Pipe,
    began: bool,
    unit: Unit,
    asks: Arc<Asks>,
    moves: bool,
    /// The parts that are not for whoever listens.
    caught: Option<Vec<Vec<u8>>>,
    /// The number of what is being made, once it is read as it is looked at.
    makes: Option<u64>,
    opened: bool,
}

impl Out<'_> {
    /// What `with` shows, without anybody seeing it.
    pub fn catch<T>(&mut self, with: impl FnOnce(&mut Out) -> T) -> (T, Vec<Vec<u8>>) {
        let before = (self.began, self.caught.replace(Vec::new()));
        let done = with(self);
        self.began = before.0;
        let caught = std::mem::replace(&mut self.caught, before.1);
        (done, caught.unwrap_or_default())
    }

    /// One more part, no longer than [`MAX_PART`]. `shown` of `total` have been shown with it, in what the format counts;
    /// without a total nobody knows.
    pub fn part(&mut self, bytes: &[u8], shown: u64, total: Option<u64>) {
        assert!(bytes.len() <= MAX_PART, "a part is too long");
        self.began = true;
        if let Some(caught) = &mut self.caught {
            return caught.push(bytes.to_vec());
        }
        let unit = self.unit;
        let said = if self.moves || self.opened {
            Said::Strip
        } else {
            Said::Part { shown, total, unit }
        };
        self.pipe.send(&said, bytes);
    }

    /// What was shown so far is the first of several pictures that are seen one after another, this one for so many
    /// microseconds. From now on each [`Asks::take`] of [`Out::asks`] is answered by one [`Out::frame`], in order, with its parts before it.
    /// Whoever is done with that has nothing more to show, for a reason.
    pub fn moves(&mut self, input: &mut Input, time: u64) -> Result<(), Fault> {
        // Of one that was kept it does not matter any more.
        if input.all.is_none() {
            input.source.check()?;
            input.strict = true;
        }
        let changed = input.source.changed();
        // What comes would be of another one than what is seen.
        if input.strict && changed {
            return Err(Fault::Replaced);
        }
        self.moves = true;
        win::full_speed();
        self.asks.began.store(true, Ordering::Relaxed);
        self.pipe.say(&Said::End(End::Moves { time, changed }));
        Ok(())
    }

    /// It is ready to play, and paused at its beginning. `picture` is the number the surface it is seen on has in this
    /// process, and `with` a part that goes with it, if there is something in it: alone it would be taken for the whole. From
    /// now on `told` hears what it is to do, and each of these is answered in [`Out::now`]. Whoever is done with that has
    /// nothing more to play, for a reason.
    pub fn plays(
        &mut self,
        input: &mut Input,
        media: Media,
        picture: Option<u64>,
        with: &[u8],
        told: impl Fn(Command) + Send + 'static,
    ) -> Result<(), Fault> {
        assert!(with.len() <= MAX_PART, "a part is too long");
        input.source.check()?;
        input.strict = true;
        if input.source.changed() {
            return Err(Fault::Replaced);
        }
        self.began = true;
        win::full_speed();
        self.asks.began.store(true, Ordering::Relaxed);
        *self.asks.told() = Some(Box::new(told));
        self.pipe
            .send(&Said::End(End::Plays { media, picture }), with);
        Ok(())
    }

    /// How it goes, with so much more of what it was told done.
    pub fn now(&mut self, now: Now, done: u32) {
        self.pipe.say(&Said::Now { now, done });
    }

    /// What was shown so far is what is known at once, and the rest is made as it is asked for ([`Out::next`]). Whoever is
    /// done with that has nothing more to show, for a reason.
    pub fn opens(&mut self, input: &mut Input) -> Result<(), Fault> {
        input.source.check()?;
        input.strict = true;
        // What comes would be of another one than what is seen.
        if input.source.changed() {
            return Err(Fault::Replaced);
        }
        // Even if nothing was shown: whoever asks has it from now on, and it is not begun anew with another file.
        (self.began, self.opened) = (true, true);
        win::full_speed();
        self.asks.began.store(true, Ordering::Relaxed);
        self.pipe.say(&Said::End(End::Opens));
        Ok(())
    }

    /// What is wanted most. To wait for it the file is let go of; without that there may be nothing.
    pub fn next(&mut self, input: &mut Input, waits: bool) -> Option<Ask> {
        loop {
            if let Some((number, ask)) = self.asks.wants.take() {
                self.makes = Some(number);
                self.pipe.say(&Said::Begun(number));
                return Some(ask);
            }
            if !waits {
                return None;
            }
            input.rest();
            self.pipe.say(&Said::Rests);
            self.asks.wants.wait();
        }
    }

    /// The parts since the last one are the answer to what [`Out::next`] gave; or, without that, something that is to be
    /// known besides. With `keep` a process that takes the place of this one is asked the same first.
    pub fn answer(&mut self, keep: bool) {
        let number = self.makes.take();
        self.pipe.say(&Said::Answer { number, keep });
    }

    pub fn asks(&self) -> Arc<Asks> {
        self.asks.clone()
    }

    /// The parts since the last one are one picture. Without any the one before it stays.
    pub fn frame(&mut self, shown: Shown) {
        self.pipe.say(&Said::Frame(shown));
    }

    pub fn has_begun(&self) -> bool {
        self.began
    }
}

/// When a picture is seen, and what is to be known of it beside.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    /// In microseconds.
    pub time: u64,
    pub last: bool,
    pub lost: bool,
}

/// How many more pictures are asked for.
#[derive(Default)]
pub struct Asks {
    count: Mutex<u32>,
    more: Condvar,
    /// Its first picture is shown, so no card comes any more.
    began: AtomicBool,
    /// Who does what it is told, if it plays.
    told: Mutex<Option<Told>>,
    wants: Wants,
}

type Told = Box<dyn Fn(Command) + Send>;

impl Asks {
    fn told(&self) -> std::sync::MutexGuard<'_, Option<Told>> {
        self.told.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until one is asked for. `idle` is called if that takes a while.
    pub fn take(&self, idle: impl FnOnce()) {
        let count = || self.count.lock().unwrap_or_else(PoisonError::into_inner);
        if *count() == 0 {
            idle();
        }
        let more = self.more.wait_while(count(), |count| *count == 0);
        *more.unwrap_or_else(PoisonError::into_inner) -= 1;
    }

    /// Waits until `ready`, which is told how many are asked for. It is asked again with each more, and after each
    /// [`Asks::nudge`].
    pub fn wait(&self, mut ready: impl FnMut(u32) -> bool) {
        let count = self.count.lock().unwrap_or_else(PoisonError::into_inner);
        drop(self.more.wait_while(count, |count| !ready(*count)));
    }

    /// Something else came that somebody may wait for.
    pub fn nudge(&self) {
        // Whoever looked already and does not wait yet has this.
        drop(self.count.lock());
        self.more.notify_all();
    }

    /// So many are to be made still, or anew.
    pub fn give(&self, more: u32) {
        let mut count = self.count.lock().unwrap_or_else(PoisonError::into_inner);
        *count = count.saturating_add(more);
        self.more.notify_all();
    }
}

/// To the worker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Order {
    /// The path is the frame's payload: a name need not be Unicode.
    Look {
        /// Fetch the file first, if it is online only and still this one.
        fetch: Option<Mark>,
    },
    /// Only what files with this extension are called: the one in question is on no disk.
    Kind(String),
    Computer,
    Bin,
    /// So many more pictures of what moves. This and the next two are the only ones that come after another.
    Next(u32),
    /// To what plays.
    Play(Command),
    /// The payload is what is wanted of a file that is read as it is looked at.
    Want,
}

pub(crate) fn path_to_bytes(path: &std::ffi::OsStr) -> Vec<u8> {
    path.encode_wide().flat_map(u16::to_le_bytes).collect()
}

pub(crate) fn path_from_bytes(bytes: &[u8]) -> OsString {
    let units = bytes.as_chunks::<2>().0.iter();
    let units: Vec<u16> = units.map(|&c| u16::from_le_bytes(c)).collect();
    OsString::from_wide(&units)
}

/// From the worker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Said {
    /// It waits for the disk, or the network.
    Waiting,
    /// What it waited for came.
    Working,
    /// The file is being fetched.
    Fetching,
    /// The file as it is before it is read. The payload is its path, behind the link if it is one.
    Found(Mark),
    /// It is of this format, whatever its extension says; or of none after all.
    Format(Option<Format>),
    /// The payload shows it.
    Part {
        shown: u64,
        total: Option<u64>,
        unit: Unit,
    },
    End(End),
    /// The payload shows a part of the next picture.
    Strip,
    /// That is all of it.
    Frame(Shown),
    /// How it goes with what plays, and how much more of what it was told is done.
    Now {
        now: Now,
        done: u32,
    },
    /// What was asked for with this number is being made.
    Begun(u64),
    /// The strips since the last one are the answer to it.
    Answer {
        number: Option<u64>,
        keep: bool,
    },
    /// All that was asked for is made.
    Rests,
    // What a card is told besides, after its `End`; the first two also before.
    Kind(Option<String>),
    /// The payload is an icon this wide and high.
    Icon(u32),
    /// What was counted so far: it is said also if that is no more, as long as the disk answers.
    Count(Count),
    /// It is counted, or cannot be.
    Counted(Result<Option<Halt>, Reason>),
    /// All of them, as far as they are known.
    Drives(Vec<Drive>),
    Bin(Option<Bin>),
    /// There is nothing more to come.
    Done,
}

/// By what a file is known again, and whether it is as it was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Mark {
    pub id: Option<(u64, u128)>,
    pub size: u64,
    pub created: u64,
    pub modified: u64,
    pub network: bool,
}

impl Mark {
    /// Whether this file, once it was `opened`, is that one. Before, one that would be fetched by it has no number.
    fn is_when(&self, opened: &Mark) -> bool {
        let looks = |m: &Mark| (m.size, m.created, m.modified);
        looks(self) == looks(opened) && (self.id.is_none() || self.id == opened.id)
    }

    fn of(file: &Surveyed) -> Mark {
        let f = &file.facts;
        Mark {
            id: f.id,
            size: f.size,
            created: f.created,
            modified: f.modified,
            network: file.network,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum End {
    /// All of it was shown. It `changed` while it was read.
    Whole {
        changed: bool,
    },
    /// The first picture was, for so many microseconds, and the others come when they are asked for.
    Moves {
        time: u64,
        changed: bool,
    },
    /// It plays as it is told. The number is the one its picture has in the worker.
    Plays {
        media: Media,
        picture: Option<u64>,
    },
    /// What is known at once was, and the rest comes as it is asked for.
    Opens,
    /// Not all of it: by the decoder's limit, or for this reason.
    Part {
        why: Option<Reason>,
        changed: bool,
    },
    Online,
    Elsewhere(String),
    Shortcut(Aim),
    Folder {
        modified: Option<u64>,
        network: bool,
        online: bool,
    },
    Drive(Drive),
    NoDrive {
        kind: DriveKind,
        why: Reason,
    },
    Empty,
    /// Nothing here shows files like it.
    Unsupported,
    /// It is text, in an encoding that is not shown.
    Encoding,
    /// There is only the mark of its encoding in it.
    NoText,
    /// It takes more than a password to open it.
    Protected,
    Closed(Closed),
    /// Windows lacks what it takes to show this format.
    NoSupport,
    Unplayable(Unplayable),
    Failed(Reason),
}

struct Pipe(Mutex<std::fs::File>);

impl Pipe {
    fn say(&self, said: &Said) {
        self.send(said, &[]);
    }

    fn send(&self, said: &Said, payload: &[u8]) {
        // What a part says is written as it is, and not put behind the rest first.
        let head = wire::encode(said, &[]);
        let length = (head.len() + payload.len()) as u32;
        let head = [&length.to_le_bytes()[..], &head].concat();
        let mut to = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if to
            .write_all(&head)
            .and_then(|()| to.write_all(payload))
            .is_err()
        {
            // Nobody listens any more.
            std::process::exit(0);
        }
    }
}

/// The whole of the worker's `main`.
pub fn run(decoders: &[&dyn Decoder]) -> ! {
    win::quiet();
    win::see_what_is_online();
    let mut input = io::stdin();
    let Ok(Some(frame)) = read_frame(&mut input) else {
        std::process::exit(0)
    };
    let Ok((order, path)) = wire::decode::<Order>(&frame) else {
        std::process::exit(2)
    };
    let path = path_from_bytes(path);
    // It ends with whoever asked, though Windows does not get it out of what it waits for.
    let asks = Arc::<Asks>::default();
    let to = asks.clone();
    std::thread::spawn(move || {
        while let Ok(Some(mut frame)) = previewer::read_frame(&mut input) {
            if !heard(&mut frame, &to) {
                break;
            }
        }
        std::process::exit(0);
    });
    let Some(output) = win::take_output() else {
        std::process::exit(2)
    };
    let pipe = Arc::new(Pipe(Mutex::new(output)));
    match order {
        Order::Look { fetch } => look(&path, fetch, decoders, &pipe, &asks),
        Order::Kind(extension) => {
            Looks::start(&pipe, || None).show(Kind::File(Some(extension)));
        }
        Order::Computer => {
            let looks = Looks::start(&pipe, || None);
            looks.ask(Kind::Computer);
            computer(&pipe);
            looks.wait();
        }
        Order::Bin => {
            let bin = shell::bin();
            pipe.say(&Said::Bin(bin));
            let full = bin.is_some_and(|b| b.items > 0);
            Looks::start(&pipe, || None).show(Kind::Bin(full));
        }
        // Nothing is shown yet.
        Order::Next(_) | Order::Play(_) | Order::Want => {}
    }
    pipe.say(&Said::Done);
    std::process::exit(0)
}

/// Does what somebody said who asked before. False if that is no such thing. Nothing of it is left in memory either way: it
/// may have been a password.
fn heard(frame: &mut [u8], asks: &Asks) -> bool {
    let is_known = match wire::decode(frame) {
        Ok((Order::Next(more), _)) => {
            asks.give(more);
            true
        }
        Ok((Order::Want, all)) => {
            asks.wants.set(all);
            true
        }
        Ok((Order::Play(command), _)) => {
            if let Some(told) = &*asks.told() {
                told(command);
            }
            true
        }
        _ => false,
    };
    win::wipe(frame);
    is_known
}

/// Previews what is at `path`, and of what has no content to show says what else there is to know.
fn look(
    path: &std::ffi::OsStr,
    fetch: Option<Mark>,
    decoders: &[&dyn Decoder],
    pipe: &Arc<Pipe>,
    asks: &Arc<Asks>,
) {
    let name = Location::parse(path).and_then(|at| at.name().map(OsString::from));
    let by_name = name.map(|n| Kind::File(location::extension(&n)));
    let moves = asks.clone();
    let late = by_name.clone();
    let looks = Looks::start(pipe, move || {
        late.filter(|_| !moves.began.load(Ordering::Relaxed))
    });
    let mut place = None;
    let end = preview(path, fetch, decoders, pipe, asks, &mut place);
    let kind = match &end {
        End::Whole { .. } | End::Part { .. } => return pipe.say(&Said::End(end)),
        End::Folder { .. } => Some(Kind::Folder),
        End::Drive(Drive { kind, .. }) | End::NoDrive { kind, .. } => Some(Kind::Drive(*kind)),
        _ => by_name,
    };
    // Counted from here on, not from when its icon is there.
    let counted = place.map(start_to_count);
    if let Some(kind) = kind {
        looks.ask(kind);
        looks.wait_for(ICON);
    } else {
        pipe.say(&Said::Kind(None));
    }
    pipe.say(&Said::End(end));
    if let Some(counted) = counted {
        tell_count(&counted, pipe);
    }
    looks.wait();
}

/// The thread that finds out what a kind of thing is called and looks like: Windows may take its time for it, and the rest
/// does not wait for that.
struct Looks {
    kinds: Sender<Kind>,
    done: Receiver<()>,
    asked: std::cell::Cell<bool>,
}

impl Looks {
    /// If nobody asks for another in good time, it is `late` that is looked for.
    fn start(pipe: &Arc<Pipe>, late: impl FnOnce() -> Option<Kind> + Send + 'static) -> Looks {
        let (kinds, asked) = channel::<Kind>();
        let (tell, done) = channel();
        let pipe = pipe.clone();
        std::thread::spawn(move || {
            let mut known = None;
            // Whoever asks is told when it is done, and nobody asked for `late`.
            let (mut next, mut is_asked) = match asked.recv_timeout(LATE) {
                Err(RecvTimeoutError::Timeout) => match late() {
                    Some(late) => (Some(late), false),
                    None => (asked.recv().ok(), true),
                },
                first => (first.ok(), true),
            };
            while let Some(kind) = next {
                if known.as_ref() != Some(&kind) {
                    if known.is_none() {
                        shell::begin();
                    }
                    let (word, icon) = shell::kind(&kind);
                    if let Some(icon) = icon {
                        pipe.send(&Said::Icon(icon.side), &icon.dots);
                    }
                    pipe.say(&Said::Kind(word));
                    known = Some(kind);
                }
                if std::mem::replace(&mut is_asked, true) {
                    let _ = tell.send(());
                }
                next = asked.recv().ok();
            }
        });
        Looks {
            kinds,
            done,
            asked: false.into(),
        }
    }

    fn ask(&self, kind: Kind) {
        self.asked.set(self.kinds.send(kind).is_ok());
    }

    fn wait_for(&self, time: Duration) {
        if self.asked.get() && self.done.recv_timeout(time) != Err(RecvTimeoutError::Timeout) {
            self.asked.set(false);
        }
    }

    /// As long as it takes: whoever listens does not wait for good.
    fn wait(&self) {
        if self.asked.replace(false) {
            let _ = self.done.recv();
        }
    }

    fn show(&self, kind: Kind) {
        self.ask(kind);
        self.wait();
    }
}

type Counted = (
    Arc<Mutex<(Count, u64)>>,
    Receiver<Result<Option<Halt>, Reason>>,
);

/// On a thread of its own, so that what is counted is told also while the disk takes its time.
fn start_to_count(place: Place) -> Counted {
    let so_far = Arc::<Mutex<(Count, u64)>>::default();
    let (tell, end) = channel();
    let to = so_far.clone();
    std::thread::spawn(move || {
        let root: Vec<u16> = place.at.path().encode_wide().collect();
        let end = count(&root, count::ITEMS, |count| {
            let mut to = to.lock().unwrap_or_else(PoisonError::into_inner);
            *to = (*count, to.1 + 1);
        });
        let _ = tell.send(end);
    });
    (so_far, end)
}

fn tell_count((so_far, end): &Counted, pipe: &Pipe) {
    let mut told = 0;
    loop {
        let end = match end.recv_timeout(STEP) {
            Ok(end) => Some(end),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => Some(Ok(Some(Halt::Broken))),
        };
        let (count, steps) = *so_far.lock().unwrap_or_else(PoisonError::into_inner);
        // Nothing is said as long as the disk does not answer.
        if steps != told {
            told = steps;
            pipe.say(&Said::Count(count));
        }
        if let Some(end) = end {
            return pipe.say(&Said::Counted(end));
        }
    }
}

/// The drives there are, each asked by a thread of its own: one that hangs does not hold up the others. Those of other
/// computers are not asked, for the person chose none of them.
fn computer(pipe: &Pipe) {
    let (tell, answers) = channel();
    let mut drives: Vec<Drive> = Vec::new();
    for letter in win::drives() {
        let (name, root) = (format!("{letter}:"), format!(r"{letter}:\"));
        let is_far = win::is_network_drive(letter);
        let kind = if is_far {
            DriveKind::Network
        } else {
            win::drive_kind(&root)
        };
        let n = drives.len();
        drives.push(Drive {
            name,
            kind,
            space: if is_far { Fact::Unknown } else { Fact::Coming },
        });
        if !is_far {
            let tell = tell.clone();
            std::thread::spawn(move || tell.send((n, drive_space(&root).ok())));
        }
    }
    drop(tell);
    pipe.say(&Said::Drives(drives.clone()));
    while let Ok((n, space)) = answers.recv() {
        drives[n].space = Fact::or_unknown(space);
        pipe.say(&Said::Drives(drives.clone()));
    }
}

fn drive_space(root: &str) -> Result<crate::facts::Space, u32> {
    let mut space = win::space(root)?;
    space.label = visible(&space.label);
    Ok(space)
}

/// The one the person chose.
fn drive(at: &Location) -> End {
    let (name, root, is_far) = match &at.root {
        Root::Drive(letter) => {
            let root = format!(r"{letter}:\");
            (format!("{letter}:"), root, win::is_network_drive(*letter))
        }
        _ => (at.shown(), at.path().to_string_lossy().into_owned(), false),
    };
    let kind = if is_far {
        DriveKind::Network
    } else {
        win::drive_kind(&root)
    };
    match drive_space(&root) {
        Ok(space) => End::Drive(Drive {
            name,
            kind,
            space: Fact::Is(space),
        }),
        Err(error) => End::NoDrive {
            kind,
            why: Reason::of(error),
        },
    }
}

/// What is written in the shortcut, or why that cannot be read.
fn shortcut(file: Surveyed, pipe: &Pipe) -> Result<Aim, Fault> {
    let is_link = file.at.extension().as_deref() == Some("lnk");
    if file.facts.size > shortcut::LIMIT {
        return Ok(Aim::TooLarge);
    }
    let mut source = Source::new(file, false)?;
    let mut bytes = vec![0; source.facts().size as usize];
    let mut got = 0;
    while got < bytes.len() {
        match read(&mut source, pipe, got as u64, &mut bytes[got..])? {
            0 => break,
            n => got += n,
        }
    }
    source.check()?;
    Ok(shortcut::read(&bytes[..got], is_link, &win::Language))
}

fn preview(
    path: &std::ffi::OsStr,
    fetch: Option<Mark>,
    decoders: &[&dyn Decoder],
    pipe: &Pipe,
    asks: &Arc<Asks>,
    to_count: &mut Option<Place>,
) -> End {
    pipe.say(&Said::Waiting);
    if let Some(seen) = fetch {
        if let Err(end) = fetch_all(path, &seen, pipe) {
            return end;
        }
    }
    for _ in 0..TRIES {
        let file = match survey(path, false) {
            Ok(file) => file,
            Err(Stop::Shortcut(file)) => {
                found(&file, pipe);
                match shortcut(*file, pipe) {
                    Ok(aim) => return End::Shortcut(aim),
                    Err(Fault::Replaced) => continue,
                    Err(Fault::Online) => return End::Online,
                    Err(Fault::Failed(reason)) => return End::Failed(reason),
                }
            }
            Err(Stop::Folder(place)) => {
                let (modified, network, online) = (place.modified, place.network, place.online);
                *to_count = (!network && !online).then_some(place);
                return End::Folder {
                    modified,
                    network,
                    online,
                };
            }
            Err(Stop::Drive(at)) => return drive(&at),
            Err(Stop::Online(file)) => {
                found(&file, pipe);
                return End::Online;
            }
            Err(Stop::Elsewhere(target)) => return End::Elsewhere(target),
            Err(Stop::Empty(file)) => {
                found(&file, pipe);
                return End::Empty;
            }
            Err(Stop::Failed(reason)) => return End::Failed(reason),
        };
        found(&file, pipe);
        let extension = file.at.extension();
        let name = file.at.name().unwrap_or_default().to_string_lossy();
        let name = name.into_owned();
        let mut out = Out {
            pipe,
            began: false,
            unit: Unit::Things,
            asks: asks.clone(),
            moves: false,
            caught: None,
            makes: None,
            opened: false,
        };
        let source = match Source::new(file.clone(), false) {
            Ok(source) => source,
            Err(_) => return End::Failed(Reason::Unreadable),
        };
        let named = (&*name, extension.as_deref());
        let (end, changed) = match show(source, file, named, decoders, &mut out) {
            Ok(end) => return end,
            Err(failed) => failed,
        };
        let why = match end {
            Problem::Unsupported if !out.began => return End::Unsupported,
            Problem::Encoding if !out.began => return End::Encoding,
            Problem::NoText if !out.began => return End::NoText,
            // That may show only when it is to begin.
            Problem::Unplayable(why) => return End::Unplayable(why),
            Problem::Protected if !out.began => return End::Protected,
            Problem::Closed(closed) if !out.began => return End::Closed(closed),
            // Too late for that.
            Problem::Unsupported
            | Problem::Encoding
            | Problem::NoText
            | Problem::Protected
            | Problem::Closed(_) => Some(Reason::Unreadable),
            Problem::Reading(Fault::Replaced) if !out.began => continue,
            Problem::Reading(Fault::Replaced) => None,
            Problem::Reading(Fault::Online) if !out.began => return End::Online,
            Problem::Reading(Fault::Online) => Some(Reason::Unreadable),
            Problem::Reading(Fault::Failed(reason)) => Some(reason),
            Problem::Damaged => Some(Reason::Damaged),
            Problem::TooLarge(limit) => Some(too_large(changed.size, Limit::Bytes(limit))),
            Problem::TooMuchMemory(limit) => Some(too_large(changed.size, Limit::Memory(limit))),
            Problem::Over(limit) => Some(too_large(changed.size, limit)),
        };
        let changed = changed.changed || end == Problem::Reading(Fault::Replaced);
        return match why {
            Some(why) if !out.began => End::Failed(why),
            why => End::Part { why, changed },
        };
    }
    // Somebody writes it anew all the time.
    End::Failed(Reason::InUse)
}

fn too_large(size: u64, limit: Limit) -> Reason {
    Reason::TooLarge { size, limit }
}

fn found(file: &Surveyed, pipe: &Pipe) {
    let path = path_to_bytes(&file.at.path());
    pipe.send(&Said::Found(Mark::of(file)), &path);
}

/// What a file that failed was like.
struct Left {
    size: u64,
    changed: bool,
}

fn show(
    mut source: Source,
    chosen: Surveyed,
    (name, extension): (&str, Option<&str>),
    decoders: &[&dyn Decoder],
    out: &mut Out,
) -> Result<End, (Problem, Left)> {
    let pipe = out.pipe;
    let (head, read) = head(&mut source, pipe);
    let mut input = Input {
        source,
        head,
        name,
        extension,
        pipe,
        all: None,
        strict: false,
        chosen: Some(chosen),
    };
    let shown = read
        .map_err(Problem::from)
        .and_then(|()| by_kind(&mut input, decoders, out));
    // Changes between the last piece and now were not seen yet.
    let shown = match shown {
        Ok(Ok(extent)) => match input.source.check() {
            Err(Fault::Failed(_) | Fault::Online) | Ok(()) => Ok(Ok((extent, false))),
            Err(Fault::Replaced) if out.began => Ok(Ok((extent, true))),
            Err(fault) => Err(fault.into()),
        },
        Ok(Err(end)) => Ok(Err(end)),
        Err(problem) => Err(problem),
    };
    let changed = input.source.changed();
    match shown {
        Ok(Ok((Extent::Whole, late))) => Ok(End::Whole {
            changed: changed || late,
        }),
        Ok(Ok((Extent::Part, late))) => Ok(End::Part {
            why: None,
            changed: changed || late,
        }),
        Ok(Err(end)) => Ok(end),
        Err(problem) => {
            let size = input.size();
            Err((problem, Left { size, changed }))
        }
    }
}

fn have_shown(
    decoder: &dyn Decoder,
    input: &mut Input,
    out: &mut Out,
) -> Result<Result<Extent, End>, Problem> {
    out.unit = decoder.unit();
    decoder.show(input, out).map(Ok)
}

/// Tells what the file is and has it shown: how much was, or why there is no decoder for it.
fn by_kind(
    input: &mut Input,
    decoders: &[&dyn Decoder],
    out: &mut Out,
) -> Result<Result<Extent, End>, Problem> {
    let extension = input.extension;
    let text = |input: &Input| {
        let takes = |d: &&&dyn Decoder| d.is_text(&input.head, extension);
        decoders.iter().find(takes)
    };
    let format = kind::by_head(&input.head, extension);
    let Some(format) = format else {
        // By the extension alone; what it holds is then found to be damaged, and not something else.
        let of = extension.and_then(Format::of_extension);
        let takes = |d: &&&dyn Decoder| {
            extension.is_some_and(|e| d.extensions().contains(&e))
                || of.is_some_and(|f| d.formats().contains(&f))
        };
        let mut takers = decoders.iter().filter(takes);
        let named = takers.next();
        // Every file of the formats Windows may lack something for begins as `by_head` knows. This one does not, whatever its
        // extension says: its content is not what it should be, and to blame Windows would be wrong. `End::NoSupport` is for
        // files that are of the format. The decoder is not asked, since it could not tell.
        if let (Some(decoder), Some(format)) = (named, of) {
            if decoder.formats().contains(&format) && !decoder.has_support(format) {
                return Err(Problem::Damaged);
            }
        }
        // Who shows it is told what it was taken for.
        if named.is_some_and(|d| of.is_some_and(|f| d.formats().contains(&f))) {
            input.pipe.say(&Said::Format(of));
        }
        let Some(decoder) = named.or_else(|| text(input)) else {
            let is_part = extension.is_some_and(kind::is_part);
            return Ok(Err(if is_part {
                End::Closed(Closed::Part)
            } else {
                End::Unsupported
            }));
        };
        let mut shown = have_shown(*decoder, input, out);
        // Two kinds of files may share an extension: the first decoder says that this one is not of its kind.
        while shown == Err(Problem::Unsupported) && !out.began {
            let Some(other) = takers.next() else {
                break;
            };
            shown = have_shown(*other, input, out);
        }
        return shown;
    };
    let decoder = decoders.iter().find(|d| d.formats().contains(&format));
    let shown = match decoder {
        None => Ok(Err(End::Unsupported)),
        Some(d) if !d.has_support(format) => Ok(Err(End::NoSupport)),
        Some(d) => {
            input.pipe.say(&Said::Format(Some(format)));
            have_shown(*d, input, out)
        }
    };
    // A text may begin like another format.
    let not_so = matches!(shown, Err(Problem::Damaged) | Ok(Err(End::Unsupported)));
    let may_be_text =
        extension.is_none_or(|e| decoders.iter().any(|d| d.extensions().contains(&e)));
    if not_so && may_be_text && !out.began {
        if let Some(decoder) = text(input) {
            input.pipe.say(&Said::Format(None));
            return have_shown(*decoder, input, out);
        }
    }
    if matches!(shown, Ok(Err(_))) {
        input.pipe.say(&Said::Format(Some(format)));
    }
    shown
}

/// Has the file fetched, by reading all of it: whoever keeps it online brings each piece as it is asked for. The person
/// agreed to the one they had `seen`. Of another one that is online they are asked anew, and nothing of it is read here.
fn fetch_all(path: &std::ffi::OsStr, seen: &Mark, pipe: &Pipe) -> Result<(), End> {
    match survey(path, false) {
        Err(Stop::Online(file)) => {
            found(&file, pipe);
            if Mark::of(&file) != *seen {
                return Err(End::Online);
            }
        }
        // It is here already, or there is something else about it.
        _ => return Ok(()),
    }
    // To open it may be to fetch it, so that is said first.
    pipe.say(&Said::Fetching);
    let file = match survey(path, true) {
        Err(Stop::Shortcut(file)) => Ok(*file),
        file => file,
    };
    if file.as_ref().is_ok_and(|f| !seen.is_when(&Mark::of(f))) {
        // Another one took its place just now. It is looked at like any other, with nothing agreed to.
        return Ok(());
    }
    let failed = End::Failed(Reason::DownloadFailed);
    let fetched = || {
        let file = file.ok()?;
        let (mut source, mut at) = (Source::new(file, true).ok()?, 0);
        let mut into = vec![0; 1 << 20];
        loop {
            match source.read(at, &mut into).ok()? {
                0 => break,
                n => at += n as u64,
            }
        }
        // All of it is here a moment before Windows says so.
        let since = Instant::now();
        while matches!(survey(path, false), Err(Stop::Online(_))) {
            if since.elapsed() > SETTLED {
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Some(())
    };
    fetched().ok_or(failed)?;
    pipe.say(&Said::Waiting);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What was said into that file.
    fn all_said(path: &std::path::Path) -> Vec<Said> {
        let bytes = std::fs::read(path).unwrap();
        let mut from = &bytes[..];
        let mut all = Vec::new();
        while let Ok(Some(frame)) = read_frame(&mut from) {
            all.push(wire::decode::<Said>(&frame).unwrap().0);
        }
        all
    }

    #[test]
    #[allow(unsafe_code)]
    fn what_cannot_be_read_further_on_is_not_taken_for_the_end_and_never_counts_as_work() {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::Storage::FileSystem::*;
        use windows::Win32::System::IO::OVERLAPPED;

        const P: usize = PIECE as usize;
        let folder = crate::testing::Folder::new();
        let content: Vec<u8> = (0..40 * P).map(|n| (n / 7 % 251) as u8).collect();
        // Of a disk it is read at once, and of what comes slowly in several goes.
        for slowly in [false, true] {
            let path = folder.0.join(format!("{slowly}.bin"));
            std::fs::write(&path, &content).unwrap();
            let said = folder.0.join(format!("{slowly}.said"));
            let pipe = Pipe(Mutex::new(std::fs::File::create_new(&said).unwrap()));
            let file = survey(path.as_os_str(), false).ok().unwrap();
            let mut input = Input {
                source: Source::new(file, slowly).unwrap(),
                head: Vec::new(),
                name: "",
                extension: None,
                pipe: &pipe,
                all: None,
                strict: false,
                chosen: None,
            };
            input.remember(64 * P);
            // Nobody else gets at what comes after the first six pieces.
            let other = std::fs::File::open(&path).unwrap();
            let handle = HANDLE(other.as_raw_handle());
            let mut from = OVERLAPPED::default();
            from.Anonymous.Anonymous.Offset = 6 * PIECE as u32;
            let how = LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY;
            // SAFETY: the file is open, and that says which part of it.
            unsafe { LockFileEx(handle, how, None, u32::MAX, 0, &mut from) }.unwrap();
            let mut into = vec![0; 100];
            for at in [0, P, 2 * P + 9, 6 * P - 100] {
                assert_eq!(input.read_at(at as u64, &mut into), Ok(100), "{at}");
                assert_eq!(into, content[at..at + 100]);
            }
            // Neither what is there no more nor that there is an end is made up.
            for at in [6 * P - 50, 6 * P, 20 * P] {
                let read = input.read_at(at as u64, &mut into);
                assert!(matches!(read, Err(Fault::Failed(_))), "{at}: {read:?}");
            }
            // SAFETY: as above.
            unsafe { UnlockFileEx(handle, None, u32::MAX, 0, &mut from) }.unwrap();
            for at in [6 * P - 50, 6 * P, 20 * P] {
                assert_eq!(input.read_at(at as u64, &mut into), Ok(100), "{at}");
                assert_eq!(into, content[at..at + 100]);
            }
            assert_eq!(input.read_at(40 * PIECE - 30, &mut into), Ok(30));
            drop(input);
            // One waits for the disk only as long as it reads, also if nothing comes of that.
            let all = all_said(&said);
            assert!(all.len() > 10);
            for pair in all.chunks(2) {
                assert!(matches!(pair, [Said::Waiting, Said::Working]), "{pair:?}");
            }
        }
    }

    #[test]
    fn a_file_that_changed_since_it_was_found_is_not_begun() {
        let folder = crate::testing::Folder::new();
        let path = folder.0.join("a.png");
        std::fs::write(&path, "one").unwrap();
        let said = std::fs::File::create_new(folder.0.join("said")).unwrap();
        let pipe = Pipe(Mutex::new(said));
        let found = survey(path.as_os_str(), false).unwrap();
        assert_eq!(begin(found.clone(), &pipe).ok().unwrap().1, b"one");
        std::fs::write(&path, "another").unwrap();
        assert_eq!(begin(found, &pipe).err(), Some(Fault::Replaced));
    }

    #[test]
    fn nothing_of_what_was_asked_is_left_even_if_nobody_knows_what_it_is() {
        let asks = Asks::default();
        let book = crate::Book::by_hand(|| {});
        book.want(vec![Ask::new(b"secret")]);
        let known = wire::encode(&Order::Want, &book.frame(true));
        let not_now = wire::encode(&Order::Computer, b"secret");
        let unknown = b"\xff\xffsecret".to_vec();
        for (mut frame, is_known) in [(known, true), (not_now, false), (unknown, false)] {
            assert!(frame.ends_with(b"secret"));
            assert_eq!(heard(&mut frame, &asks), is_known);
            assert!(frame.iter().all(|b| *b == 0), "{frame:?}");
        }
        assert_eq!(asks.wants.take().unwrap().1, Ask::new(b"secret"));
    }

    #[test]
    fn whoever_asks_late_waits_for_what_was_asked() {
        let named = format!("safe-read-looks-{}", std::process::id());
        let path = std::env::temp_dir().join(named);
        let kinds = || {
            let bytes = std::fs::read(&path).unwrap();
            let mut from = &bytes[..];
            let mut kinds = Vec::new();
            while let Ok(Some(frame)) = read_frame(&mut from) {
                if let Ok((Said::Kind(kind), _)) = wire::decode::<Said>(&frame) {
                    kinds.push(kind);
                }
            }
            kinds
        };
        let pipe = Pipe(Mutex::new(std::fs::File::create_new(&path).unwrap()));
        let looks = Looks::start(&Arc::new(pipe), || Some(Kind::File(Some("txt".into()))));
        // By its name first, for the disk took its time.
        let by = std::time::Instant::now() + Duration::from_secs(20);
        while kinds().is_empty() {
            assert!(std::time::Instant::now() < by);
            std::thread::sleep(Duration::from_millis(20));
        }
        looks.show(Kind::Folder);
        let said = kinds();
        let _ = std::fs::remove_file(&path);
        assert_eq!(said.len(), 2, "{said:?}");
        assert_ne!(said[0], said[1]);
    }

    #[test]
    fn only_a_file_that_had_no_number_may_get_one_by_being_opened() {
        let numbered = |id| Mark {
            id,
            size: 3,
            ..Mark::default()
        };
        let (none, one, other) = (
            numbered(None),
            numbered(Some((1, 1))),
            numbered(Some((1, 2))),
        );
        assert!(none.is_when(&one) && one.is_when(&one));
        assert!(!one.is_when(&other) && !one.is_when(&none));
        assert!(!none.is_when(&Mark { size: 4, ..one }));
        // Before it is opened, one that has a number by now is another file.
        assert_ne!(none, one);
    }
}
