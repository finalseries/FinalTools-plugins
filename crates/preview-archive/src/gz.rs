//! What is packed with gzip: a TAR, or one file alone, of which only the beginning is unpacked to tell.
//! <https://www.rfc-editor.org/rfc/rfc1952.html>

use std::io::{BufReader, ErrorKind, Read};
use std::time::Instant;

use flate2::bufread::MultiGzDecoder;

use crate::feed::{Feed, File, Supply};
use crate::list::{Format, Item, Kind, Mark, Name, Packed};
use crate::tar;
use crate::tell::{Limits, Stop, Tell, DAMAGED};
use crate::time::Time;

/// So much is read of the file at once.
const PIECE: usize = 256 << 10;
/// So much of one file alone is unpacked, to tell what it is, and how large if that is all of it.
const BEGIN: usize = 64 << 10;
/// What is in front of the packed bytes is no longer than this, or else no gzip: two fields of 64 KB at most.
const FRONT: usize = 140 << 10;

/// `is_tar`: the name of the file says that there is one in it. `inner` is what a file alone is called if nothing says so.
pub(crate) fn list(
    file: &mut impl File,
    is_tar: bool,
    inner: &str,
    tell: &mut Tell,
) -> Result<(), Stop> {
    let size = file.size();
    let front = Front::read(file)?;
    let last = if size >= 18 { size - 4 } else { size };
    let mut whole = [0; 4];
    file.read_at(last, &mut whole)?;
    let mut feed = Feed::new(Unpack::new(file, tell.limits));
    let first = feed.peek(512, tell).map(|b| b.first_chunk().copied());
    if is_tar || matches!(&first, Ok(Some(block)) if tar::is_header(block)) {
        // Not even one block, of which an empty one has two.
        first?.ok_or(DAMAGED)?;
        tell.is(Format::TarGz);
        return tar::list(&mut feed, tell);
    }
    // Something may be wrong with what is behind it, and it is there still.
    feed.no_more_than_asked();
    let begin = first.and_then(|_| feed.peek(BEGIN, tell).map(<[u8]>::len));
    // What is written at the end is less by any number of times 4 GB, and only of the last piece if several were put one
    // behind the other. Whoever wants to know better has to unpack all of it, which is not done for a number: it goes on as
    // one that may be wrong, which the window says beside it.
    let whole = u32::from_le_bytes(whole);
    let (size_of, rough, broken) = match begin {
        Ok(all) if all < BEGIN => (Some(all as u64), false, None),
        Ok(some) => (Some(whole.into()).filter(|n| *n >= some as u64), true, None),
        Err(DAMAGED) => (Some(whole.into()), true, Some(DAMAGED)),
        Err(stop) => return Err(stop),
    };
    let name = if front.name.is_empty() {
        Name::new(inner.as_bytes(), true)
    } else {
        Name::new(&front.name, false)
    };
    tell.item(&Item {
        name,
        kind: Kind::File,
        size: size_of,
        rough,
        packed: Packed::Is(size),
        time: front.time,
        locked: false,
        target: None,
    })?;
    broken.map_or(Ok(()), Err)
}

/// What is said of the packed file before it.
struct Front {
    name: Vec<u8>,
    time: Option<Time>,
}

impl Front {
    fn read(file: &mut impl File) -> Result<Front, Stop> {
        // Mostly there is no more than this, and it is there already.
        for long in [4_096, FRONT] {
            let mut bytes = vec![0; long];
            let read = file.read_at(0, &mut bytes)?;
            if let Some(front) = Front::of(&bytes[..read])? {
                return Ok(front);
            }
        }
        Err(DAMAGED)
    }

    /// None if there is more of it.
    fn of(bytes: &[u8]) -> Result<Option<Front>, Stop> {
        let Some((head, mut rest)) = bytes.split_first_chunk::<10>() else {
            return Ok(None);
        };
        // Deflate, and none of the flags nobody knows.
        if !head.starts_with(&[0x1F, 0x8B, 8]) || head[3] & 0xE0 != 0 {
            return Err(DAMAGED);
        }
        if head[3] & 4 != 0 {
            let Some((long, behind)) = rest.split_first_chunk::<2>() else {
                return Ok(None);
            };
            let Some(behind) = behind.get(usize::from(u16::from_le_bytes(*long))..) else {
                return Ok(None);
            };
            rest = behind;
        }
        let mut name = &rest[..0];
        if head[3] & 8 != 0 {
            let Some(end) = rest.iter().position(|b| *b == 0) else {
                return Ok(None);
            };
            name = &rest[..end];
        }
        let time = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
        Ok(Some(Front {
            name: name.to_vec(),
            time: (time != 0).then(|| Time::of_unix(time.into())).flatten(),
        }))
    }
}

/// The packed bytes, for the decoder.
struct Raw<'a, F> {
    file: &'a mut F,
    at: u64,
    since: Instant,
    limits: Limits,
    /// Why it said that there was an error.
    stop: Option<Stop>,
}

impl<F: File> Read for Raw<'_, F> {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        let read = if self.since.elapsed() > self.limits.late {
            Err(Stop::Limit(Mark::Late))
        } else {
            self.file.read_at(self.at, into).map_err(Stop::from)
        };
        read.inspect(|read| self.at += *read as u64)
            .map_err(|stop| {
                self.stop = Some(stop);
                ErrorKind::Other.into()
            })
    }
}

/// What is packed, as it is unpacked. No more of it than the piece that was asked for last is there.
struct Unpack<'a, F> {
    from: MultiGzDecoder<BufReader<Raw<'a, F>>>,
    at: u64,
    since: Instant,
    limits: Limits,
    /// More than there may be came out.
    over: bool,
}

impl<'a, F: File> Unpack<'a, F> {
    fn new(file: &'a mut F, limits: Limits) -> Unpack<'a, F> {
        let since = Instant::now();
        let raw = Raw {
            file,
            at: 0,
            since,
            limits,
            stop: None,
        };
        Unpack {
            from: MultiGzDecoder::new(BufReader::with_capacity(PIECE, raw)),
            at: 0,
            since,
            limits,
            over: false,
        }
    }
}

impl<F: File> Supply for Unpack<'_, F> {
    fn read(&mut self, into: &mut [u8]) -> Result<usize, Stop> {
        if self.over {
            return Err(Stop::Limit(Mark::Unpacked));
        }
        if self.since.elapsed() > self.limits.late {
            return Err(Stop::Limit(Mark::Late));
        }
        let Ok(read) = self.from.read(into) else {
            let stop = self.from.get_mut().get_mut().stop.take();
            return Err(stop.unwrap_or(DAMAGED));
        };
        let left = self.limits.unpacked - self.at;
        self.over = read as u64 > left;
        if self.over && left == 0 {
            return Err(Stop::Limit(Mark::Unpacked));
        }
        let read = (read as u64).min(left);
        self.at += read;
        Ok(read as usize)
    }

    fn jump(&mut self, _: u64) -> Option<bool> {
        None
    }

    fn at(&self) -> u64 {
        self.at
    }
}
