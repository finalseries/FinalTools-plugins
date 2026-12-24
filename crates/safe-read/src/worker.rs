//! The process that reads one file. It is told which over its standard input, says how it goes over its standard output, and
//! ends. It opens the file itself, so that whatever that leads to happens here: a share that does not answer, a file that
//! breaks its decoder.

use std::ffi::OsString;
use std::io::{self, Read};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::time::{Duration, Instant};

use ft_plugin_core::process::{read_frame, write_frame};
use ft_plugin_core::wire;
use serde::{Deserialize, Serialize};

use crate::kind::{self, Format, HEAD};
use crate::reason::{Limit, Reason};
use crate::source::{Fault, Source};
use crate::survey::{survey, Stop, Surveyed};
use crate::win;

/// The most one piece of what is shown may be.
pub const MAX_PART: usize = 4 << 20;
/// How often a file that is replaced while it is read is begun anew.
const TRIES: usize = 3;
/// How long a file that was brought here whole may still be said to be online.
const SETTLED: Duration = Duration::from_secs(3);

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

    /// Whether a file that begins so is plain text, for the decoder that shows text.
    fn is_text(&self, _head: &[u8]) -> bool {
        false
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
    /// The file is over this many bytes, and no part of it can be shown alone.
    TooLarge(u64),
    /// It would take more memory than this.
    TooMuchMemory(u64),
    Reading(Fault),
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
    pipe: &'a Pipe,
}

impl Input<'_> {
    /// The first 4,096 bytes, or all there are.
    pub fn head(&self) -> &[u8] {
        &self.head
    }

    /// The bytes there were at the beginning. There may be fewer by now, and are never more to read.
    pub fn size(&self) -> u64 {
        self.source.facts().size
    }

    /// Reads from `offset` on until `into` is full or the file ends: how much that was.
    pub fn read_at(&mut self, offset: u64, into: &mut [u8]) -> Result<usize, Fault> {
        let mut got = 0;
        if let Some(head) = usize::try_from(offset)
            .ok()
            .and_then(|at| self.head.get(at..))
        {
            got = head.len().min(into.len());
            into[..got].copy_from_slice(&head[..got]);
        }
        while got < into.len() {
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
        Ok(got)
    }
}

/// One piece, with the word before and after that the wait for it is the disk's.
fn read(source: &mut Source, pipe: &Pipe, offset: u64, into: &mut [u8]) -> Result<usize, Fault> {
    pipe.say(&Said::Waiting);
    let read = source.read(offset, into)?;
    pipe.say(&Said::Working);
    Ok(read)
}

/// What a decoder shows, in the order it comes.
pub struct Out<'a> {
    pipe: &'a Pipe,
    began: bool,
}

impl Out<'_> {
    /// One more part, no longer than [`MAX_PART`]. `shown` of `total` have been shown with it, in what the format counts;
    /// without a total nobody knows.
    pub fn part(&mut self, bytes: &[u8], shown: u64, total: Option<u64>) {
        assert!(bytes.len() <= MAX_PART, "a part is too long");
        self.began = true;
        self.pipe.send(&Said::Part { shown, total }, bytes);
    }

    pub fn has_begun(&self) -> bool {
        self.began
    }
}

/// To the worker. The path is the frame's payload: a name need not be Unicode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Order {
    /// Fetch the file first, if it is online only and still this one.
    pub fetch: Option<Mark>,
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
    },
    End(End),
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
    /// Not all of it: by the decoder's limit, or for this reason.
    Part {
        why: Option<Reason>,
        changed: bool,
    },
    Online,
    Elsewhere(String),
    Shortcut,
    Folder,
    Empty,
    /// Nothing here shows files like it.
    Unsupported,
    /// Windows lacks what it takes to show this format.
    NoSupport,
    Failed(Reason),
}

struct Pipe(std::cell::RefCell<std::fs::File>);

impl Pipe {
    fn say(&self, said: &Said) {
        self.send(said, &[]);
    }

    fn send(&self, said: &Said, payload: &[u8]) {
        let frame = wire::encode(said, payload);
        if write_frame(&mut *self.0.borrow_mut(), &frame).is_err() {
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
    let Ok((Order { fetch }, path)) = wire::decode(&frame) else {
        std::process::exit(2)
    };
    let path = path_from_bytes(path);
    // It ends with whoever asked, though Windows does not get it out of what it waits for.
    std::thread::spawn(move || {
        let _ = input.read(&mut [0]);
        std::process::exit(0);
    });
    let Some(output) = win::take_output() else {
        std::process::exit(2)
    };
    let pipe = Pipe(output.into());
    let end = preview(&path, fetch, decoders, &pipe);
    pipe.say(&Said::End(end));
    std::process::exit(0)
}

fn preview(
    path: &std::ffi::OsStr,
    fetch: Option<Mark>,
    decoders: &[&dyn Decoder],
    pipe: &Pipe,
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
            Err(stop) => return stopped(stop, pipe),
        };
        found(&file, pipe);
        let extension = file.at.extension();
        let mut out = Out { pipe, began: false };
        let source = match Source::new(file, false) {
            Ok(source) => source,
            Err(_) => return End::Failed(Reason::Unreadable),
        };
        let (end, changed) = match show(source, extension.as_deref(), decoders, &mut out) {
            Ok(end) => return end,
            Err(failed) => failed,
        };
        let why = match end {
            Problem::Reading(Fault::Replaced) if !out.began => continue,
            Problem::Reading(Fault::Replaced) => None,
            Problem::Reading(Fault::Online) if !out.began => return End::Online,
            Problem::Reading(Fault::Online) => Some(Reason::Unreadable),
            Problem::Reading(Fault::Failed(reason)) => Some(reason),
            Problem::Damaged => Some(Reason::Damaged),
            Problem::TooLarge(limit) => Some(too_large(changed.size, Limit::Bytes(limit))),
            Problem::TooMuchMemory(limit) => Some(too_large(changed.size, Limit::Memory(limit))),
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

fn stopped(stop: Stop, pipe: &Pipe) -> End {
    match stop {
        Stop::Online(file) => {
            found(&file, pipe);
            End::Online
        }
        Stop::Elsewhere(target) => End::Elsewhere(target),
        Stop::Shortcut => End::Shortcut,
        Stop::Folder => End::Folder,
        Stop::Empty => End::Empty,
        Stop::Failed(reason) => End::Failed(reason),
    }
}

/// What a file that failed was like.
struct Left {
    size: u64,
    changed: bool,
}

fn show(
    mut source: Source,
    extension: Option<&str>,
    decoders: &[&dyn Decoder],
    out: &mut Out,
) -> Result<End, (Problem, Left)> {
    let pipe = out.pipe;
    let mut head = vec![0; HEAD];
    let mut got = 0;
    let read = loop {
        match read(&mut source, pipe, got as u64, &mut head[got..]) {
            Ok(0) => break Ok(()),
            Ok(n) => got += n,
            Err(fault) => break Err(fault),
        }
    };
    head.truncate(got);
    let mut input = Input { source, head, pipe };
    let shown = read
        .map_err(Problem::from)
        .and_then(|()| by_kind(&mut input, extension, decoders, out));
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

/// Tells what the file is and has it shown: how much was, or why there is no decoder for it.
fn by_kind(
    input: &mut Input,
    extension: Option<&str>,
    decoders: &[&dyn Decoder],
    out: &mut Out,
) -> Result<Result<Extent, End>, Problem> {
    let text = |input: &Input| decoders.iter().find(|d| d.is_text(&input.head));
    let format = kind::by_head(&input.head, extension);
    let Some(format) = format else {
        // By the extension alone; what it holds is then found to be damaged, and not something else.
        let named = extension.and_then(|e| {
            let of = Format::of_extension(e);
            let takes = |d: &&&dyn Decoder| {
                d.extensions().contains(&e) || of.is_some_and(|f| d.formats().contains(&f))
            };
            decoders.iter().find(takes)
        });
        // Every file of the formats Windows may lack something for begins as `by_head` knows. This one does not, whatever its
        // extension says: its content is not what it should be, and to blame Windows would be wrong. `End::NoSupport` is for
        // files that are of the format. The decoder is not asked, since it could not tell.
        let of = extension.and_then(Format::of_extension);
        if let (Some(decoder), Some(format)) = (named, of) {
            if decoder.formats().contains(&format) && !decoder.has_support(format) {
                return Err(Problem::Damaged);
            }
        }
        return match named.or_else(|| text(input)) {
            Some(decoder) => decoder.show(input, out).map(Ok),
            None => Ok(Err(End::Unsupported)),
        };
    };
    let decoder = decoders.iter().find(|d| d.formats().contains(&format));
    let shown = match decoder {
        None => Ok(Err(End::Unsupported)),
        Some(d) if !d.has_support(format) => Ok(Err(End::NoSupport)),
        Some(d) => {
            input.pipe.say(&Said::Format(Some(format)));
            d.show(input, out).map(Ok)
        }
    };
    // A text may begin like another format.
    let not_so = matches!(shown, Err(Problem::Damaged) | Ok(Err(End::Unsupported)));
    let may_be_text =
        extension.is_none_or(|e| decoders.iter().any(|d| d.extensions().contains(&e)));
    if not_so && may_be_text && !out.began {
        if let Some(decoder) = text(input) {
            input.pipe.say(&Said::Format(None));
            return decoder.show(input, out).map(Ok);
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
    let file = survey(path, true);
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
