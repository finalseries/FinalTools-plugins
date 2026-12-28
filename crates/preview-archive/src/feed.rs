//! Bytes one after another, from the file itself or from what is packed in it, with a look at the next few before they go.

use safe_read::worker::{Input, Problem};

use crate::list::{End, Name, LAST, LONG};
use crate::tell::{Stop, Tell, DAMAGED};
use crate::whole::Walk;

/// The most that is held of them. One entry of a ZIP's index may be 196 KB.
const ROOM: usize = 256 << 10;
/// The first piece, and each after something was left out: there may be no more to read there.
const FEW: usize = 4 << 10;

/// The file, for who goes through its index.
pub(crate) trait File {
    fn size(&self) -> u64;

    /// Reads from `at` on until `into` is full or the file ends: how much that was.
    fn read_at(&mut self, at: u64, into: &mut [u8]) -> Result<usize, Problem>;
}

impl File for Input<'_> {
    fn size(&self) -> u64 {
        Input::size(self)
    }

    fn read_at(&mut self, at: u64, into: &mut [u8]) -> Result<usize, Problem> {
        Ok(Input::read_at(self, at, into)?)
    }
}

/// Where the bytes come from.
pub(crate) trait Supply {
    /// Some of the next ones. 0 at the end.
    fn read(&mut self, into: &mut [u8]) -> Result<usize, Stop>;

    /// Leaves out the next so many without reading them: whether there are as many. None if they have to be read.
    fn jump(&mut self, by: u64) -> Option<bool>;

    /// How far it is.
    fn at(&self) -> u64;
}

/// A part of the file.
pub(crate) struct Part<'a, F> {
    pub file: &'a mut F,
    pub at: u64,
    pub end: u64,
}

impl<F: File> Supply for Part<'_, F> {
    fn read(&mut self, into: &mut [u8]) -> Result<usize, Stop> {
        let left = usize::try_from(self.end - self.at).unwrap_or(usize::MAX);
        let most = into.len().min(left);
        let read = self.file.read_at(self.at, &mut into[..most])?;
        self.at += read as u64;
        Ok(read)
    }

    fn jump(&mut self, by: u64) -> Option<bool> {
        let left = self.end - self.at;
        self.at += by.min(left);
        Some(by <= left)
    }

    fn at(&self) -> u64 {
        self.at
    }
}

pub(crate) struct Feed<S> {
    pub supply: S,
    room: Vec<u8>,
    from: usize,
    to: usize,
    /// How much the next piece is.
    piece: usize,
}

impl<S: Supply> Feed<S> {
    pub fn new(supply: S) -> Feed<S> {
        Feed {
            supply,
            room: vec![0; ROOM],
            from: 0,
            to: 0,
            piece: FEW,
        }
    }

    /// From now on only what is asked for is read, and nothing ahead of it.
    pub fn no_more_than_asked(&mut self) {
        self.piece = 0;
    }

    /// The next `long`, or as many as there are. They stay the next ones.
    pub fn peek(&mut self, long: usize, tell: &mut Tell) -> Result<&[u8], Stop> {
        debug_assert!(long <= ROOM);
        if self.to - self.from < long {
            tell.reached(self.supply.at());
            self.room.copy_within(self.from..self.to, 0);
            (self.from, self.to) = (0, self.to - self.from);
            while self.to < long {
                let end = (self.to + self.piece).clamp(long, ROOM);
                match self.supply.read(&mut self.room[self.to..end])? {
                    0 => break,
                    n => self.to += n,
                }
                self.piece = (self.piece * 2).min(ROOM);
            }
        }
        let have = self.to - self.from;
        Ok(&self.room[self.from..self.from + long.min(have)])
    }

    /// Leaves out the next so many: whether there were as many.
    pub fn skip(&mut self, by: u64, tell: &mut Tell) -> Result<bool, Stop> {
        let have = (self.to - self.from) as u64;
        if by <= have {
            self.from += by as usize;
            return Ok(true);
        }
        let mut left = by - have;
        (self.from, self.to) = (0, 0);
        if let Some(all) = self.supply.jump(left) {
            self.piece = FEW;
            return Ok(all);
        }
        while left > 0 {
            tell.reached(self.supply.at());
            let read = self.supply.read(&mut self.room)?;
            if read == 0 {
                return Ok(false);
            }
            if read as u64 > left {
                (self.from, self.to) = (left as usize, read);
                return Ok(true);
            }
            left -= read as u64;
        }
        Ok(true)
    }

    /// The next one of so many of the index that are `left`, if there is one.
    pub fn byte(&mut self, left: &mut u64, tell: &mut Tell) -> Result<Option<u8>, Stop> {
        let mut byte = None;
        if *left > 0 {
            *left -= 1;
            self.take(1, tell, |piece| byte = piece.first().copied())?;
        }
        Ok(byte)
    }

    /// The next so many of the index, piece by piece, however many that are said to be. Damaged if there are fewer.
    pub fn take(
        &mut self,
        long: u64,
        tell: &mut Tell,
        mut to: impl FnMut(&[u8]),
    ) -> Result<(), Stop> {
        let mut left = long;
        while left > 0 {
            let most = usize::try_from(left).unwrap_or(usize::MAX).min(FEW);
            let piece = self.peek(most, tell)?;
            if piece.is_empty() {
                return Err(DAMAGED);
            }
            tell.charge(piece.len())?;
            to(piece);
            let long = piece.len();
            self.from += long;
            left -= long as u64;
        }
        Ok(())
    }
}

/// A name that comes in pieces, of which no more is kept than is said of it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Long {
    begin: Vec<u8>,
    end: Vec<u8>,
    /// Through all of it, once it is longer.
    walk: Option<Box<Walk>>,
}

impl Long {
    pub fn add(&mut self, piece: &[u8]) {
        let room = LONG - self.begin.len();
        let (first, rest) = piece.split_at(piece.len().min(room));
        self.begin.extend(first);
        if rest.is_empty() {
            return;
        }
        let walk = self.walk.get_or_insert_with(|| {
            let mut walk = Walk::new();
            walk.add(&self.begin);
            Box::new(walk)
        });
        walk.add(rest);
        // The last ones, of which some may be among the first.
        if self.end.is_empty() {
            self.end.extend(&self.begin[LONG - LAST..]);
        }
        self.end.extend(&rest[rest.len().saturating_sub(LAST)..]);
        let over = self.end.len().saturating_sub(LAST);
        self.end.drain(..over);
    }

    pub fn is_empty(&self) -> bool {
        self.begin.is_empty()
    }

    pub fn is_utf8(&self) -> bool {
        // The one is cut off at its end and the other at its beginning.
        let begins = match std::str::from_utf8(&self.begin) {
            Ok(_) => true,
            Err(e) => !self.end.is_empty() && e.error_len().is_none(),
        };
        let from = self.end.iter().take_while(|b| (0x80..0xC0).contains(*b));
        begins && std::str::from_utf8(&self.end[from.count()..]).is_ok()
    }

    pub fn name(&self, sure: bool) -> Name<'_> {
        Name {
            bytes: &self.begin,
            end: self.walk.as_ref().map(|walk| End {
                bytes: &self.end,
                found: walk.found(),
            }),
            sure,
        }
    }
}

#[cfg(test)]
impl File for &[u8] {
    fn size(&self) -> u64 {
        self.len() as u64
    }

    fn read_at(&mut self, at: u64, into: &mut [u8]) -> Result<usize, Problem> {
        let rest = usize::try_from(at).ok().and_then(|at| self.get(at..));
        let rest = rest.unwrap_or_default();
        let read = rest.len().min(into.len());
        into[..read].copy_from_slice(&rest[..read]);
        Ok(read)
    }
}
