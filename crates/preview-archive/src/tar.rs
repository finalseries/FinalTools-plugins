//! A TAR, from one header to the next. It has no index: what is between them is left out.
//! <https://pubs.opengroup.org/onlinepubs/9799919799/utilities/pax.html>
//! <https://www.gnu.org/software/tar/manual/html_node/Standard.html>

use crate::feed::{Feed, Long, Supply};
use crate::list::{Item, Kind, Mark, Name, Packed, LONG};
use crate::tell::{Stop, Tell, DAMAGED};
use crate::time::Time;

const BLOCK: usize = 512;
type Block = [u8; BLOCK];

/// The words of a record that are of use here are all shorter.
const WORD: usize = 32;

pub(crate) fn list<S: Supply>(feed: &mut Feed<S>, tell: &mut Tell) -> Result<(), Stop> {
    let mut all = Notes::default();
    let mut one = Notes::default();
    loop {
        let Some(block) = block(feed, tell)? else {
            // It ends where a header would be, and without the two empty blocks that say so.
            tell.mark(Mark::Doubtful);
            return Ok(());
        };
        if is_empty(&block) {
            feed.skip(BLOCK as u64, tell)?;
            match self::block(feed, tell) {
                Ok(Some(next)) if is_header(&next) => continue,
                Ok(Some(next)) if !is_empty(&next) => tell.mark(Mark::Doubtful),
                // One is enough for some.
                Ok(_) | Err(DAMAGED) => {}
                Err(stop) => return Err(stop),
            }
            return Ok(());
        }
        if !is_header(&block) {
            return Err(DAMAGED);
        }
        feed.skip(BLOCK as u64, tell)?;
        let size = number(&block[124..136]);
        let what = block[156];
        // These say something of the next one, or of all that follow.
        if matches!(what, b'x' | b'X' | b'g' | b'L' | b'K' | b'V') {
            let size = size.and_then(|size| u64::try_from(size).ok());
            let size = size.ok_or(DAMAGED)?;
            match what {
                b'g' => {
                    all.read(feed, tell, size)?;
                    // Of all of them there are times and an encoding. Nothing else can be the same for each.
                    all = Notes {
                        time: all.time,
                        raw: all.raw,
                        ..Notes::default()
                    };
                }
                b'L' => one.name = Some((long(feed, tell, size)?, false)),
                b'K' => one.target = Some((long(feed, tell, size)?, false)),
                b'V' if !feed.skip(size, tell)? => return Err(DAMAGED),
                b'V' => {}
                _ => one.read(feed, tell, size)?,
            }
            feed.skip(size.next_multiple_of(BLOCK as u64) - size, tell)?;
            continue;
        }
        let notes = std::mem::take(&mut one).or(&all);
        let there = item(&block, &notes, size, tell)?;
        if what == b'M' {
            // The rest of a file that began in the part before.
            tell.mark(Mark::Scattered);
        }
        if what == b'S' {
            let mut more = block[482] != 0;
            while more {
                let block = self::block(feed, tell)?.ok_or(DAMAGED)?;
                feed.skip(BLOCK as u64, tell)?;
                more = block[504] != 0;
            }
        }
        // Some say how large the file is that a link leads to, which is not there then. A record of its own says what is there.
        if what == b'1' && there > 0 && notes.size.is_none() {
            let next = feed.peek(BLOCK, tell)?.first_chunk();
            if next.is_some_and(|block| is_empty(block) || is_header(block)) {
                continue;
            }
        }
        if !feed.skip(there, tell)? {
            return Err(DAMAGED);
        }
        // What fills the last block may be missing at the end of the file.
        feed.skip(there.next_multiple_of(BLOCK as u64) - there, tell)?;
    }
}

/// Lists it, and says how many bytes of it are there.
fn item(block: &Block, notes: &Notes, size: Option<i64>, tell: &mut Tell) -> Result<u64, Stop> {
    let what = block[156];
    let field = |range: std::ops::Range<usize>| {
        let field = &block[range];
        &field[..field.iter().position(|b| *b == 0).unwrap_or(field.len())]
    };
    let mut short = Vec::new();
    // GNU has something else there, and another mark.
    let before = if &block[257..263] == b"ustar\0" {
        field(345..500)
    } else {
        &[]
    };
    if !before.is_empty() {
        short.extend(before);
        short.push(b'/');
    }
    short.extend(field(0..100));
    if notes.name.is_none() {
        tell.charge(short.len())?;
    }
    let name = of(&notes.name).unwrap_or(Name::new(&short, false));
    let target = field(157..257);
    let kind = match what {
        b'1' | b'2' => Kind::Link,
        b'3' | b'4' | b'6' => Kind::Special,
        b'5' | b'D' => Kind::Folder,
        _ if name.end.map_or(name.bytes, |end| end.bytes).ends_with(b"/") => Kind::Folder,
        _ => Kind::File,
    };
    let size = size.and_then(|size| u64::try_from(size).ok());
    let size = notes.size.or(size);
    // A file with holes is larger than what is there of it.
    let whole = match what {
        b'S' => number(&block[483..495]).and_then(|size| u64::try_from(size).ok()),
        _ => notes.whole.or(size),
    };
    let time = notes.time.or_else(|| number(&block[136..148]));
    tell.item(&Item {
        name,
        kind,
        size: whole.filter(|_| kind == Kind::File),
        rough: false,
        packed: Packed::Never,
        time: time.and_then(Time::of_unix),
        locked: false,
        target: (kind == Kind::Link).then(|| of(&notes.target).unwrap_or(Name::new(target, false))),
    })?;
    // These have none, whatever they say.
    let has_none = matches!(what, b'2'..=b'6');
    Ok(if has_none { 0 } else { size.unwrap_or(0) })
}

/// None at the end of the file.
fn block<S: Supply>(feed: &mut Feed<S>, tell: &mut Tell) -> Result<Option<Block>, Stop> {
    let next = feed.peek(BLOCK, tell)?;
    match next.first_chunk() {
        Some(block) => Ok(Some(*block)),
        None if next.is_empty() => Ok(None),
        None => Err(DAMAGED),
    }
}

pub(crate) fn is_empty(block: &Block) -> bool {
    block.iter().all(|b| *b == 0)
}

/// Whether the sum of its bytes is written in it, as those with a sign or without one.
pub(crate) fn is_header(block: &Block) -> bool {
    let sum = |of: fn(u8) -> i64| {
        let all = block.iter().enumerate();
        let all = all.map(|(at, b)| if (148..156).contains(&at) { b' ' } else { *b });
        all.map(of).sum::<i64>()
    };
    let is = number(&block[148..156]);
    !is_empty(block) && (is == Some(sum(i64::from)) || is == Some(sum(|b| i64::from(b as i8))))
}

/// In digits of eight, or as GNU writes what is too long for that. None for what is no number.
fn number(field: &[u8]) -> Option<i64> {
    let first = *field.first()?;
    if first & 0x80 != 0 {
        // Its second bit is the sign.
        let begin = if first & 0x40 != 0 { -1 } else { 0 };
        let begin = begin << 6 | i64::from(first & 0x3F);
        return field[1..]
            .iter()
            .try_fold(begin, |all, b| Some(all.checked_mul(256)? | i64::from(*b)));
    }
    let field = field.trim_ascii_start();
    let end = field.iter().position(|b| matches!(b, 0 | b' '));
    let digits = &field[..end.unwrap_or(field.len())];
    if digits.is_empty() {
        return None;
    }
    digits.iter().try_fold(0_i64, |all, b| match b {
        b'0'..=b'7' => all.checked_mul(8)?.checked_add(i64::from(b - b'0')),
        _ => None,
    })
}

/// A name, and whether it is said to be UTF-8.
type Said = Option<(Long, bool)>;

fn of(said: &Said) -> Option<Name<'_>> {
    said.as_ref().map(|(name, sure)| name.name(*sure))
}

/// What is said of a file before its own header.
#[derive(Clone, Debug, Default)]
struct Notes {
    name: Said,
    /// Of a file with holes, which has another one instead for who does not know of them.
    own: Said,
    target: Said,
    size: Option<u64>,
    /// With the holes in it.
    whole: Option<u64>,
    /// In seconds.
    time: Option<i64>,
    /// Names are not in UTF-8, though they should be.
    raw: Option<bool>,
}

fn long<S: Supply>(feed: &mut Feed<S>, tell: &mut Tell, size: u64) -> Result<Long, Stop> {
    let mut long = Long::default();
    let mut is_over = false;
    feed.take(size, tell, |piece| {
        // What is behind the first 0 is not of the name.
        let end = piece.iter().position(|b| *b == 0);
        if !is_over {
            long.add(&piece[..end.unwrap_or(piece.len())]);
        }
        is_over |= end.is_some();
    })?;
    Ok(long)
}

impl Notes {
    fn or(self, all: &Notes) -> Notes {
        let mut notes = Notes {
            name: self.own.or(self.name),
            own: None,
            target: self.target,
            size: self.size,
            whole: self.whole,
            time: self.time.or(all.time),
            raw: self.raw.or(all.raw),
        };
        for (name, sure) in [&mut notes.name, &mut notes.target].into_iter().flatten() {
            *sure &= notes.raw != Some(true) && name.is_utf8();
        }
        notes
    }

    /// Records of the form `length key=value\n`, of which each says how long it is. What is no such record ends them.
    fn read<S: Supply>(
        &mut self,
        feed: &mut Feed<S>,
        tell: &mut Tell,
        size: u64,
    ) -> Result<(), Stop> {
        let mut left = size;
        while left > 0 {
            // The number, the space behind it, and the word.
            let before = left;
            let mut long = 0_u64;
            let is_number = loop {
                match feed.byte(&mut left, tell)? {
                    Some(b @ b'0'..=b'9') if long < 1 << 50 => {
                        long = long * 10 + u64::from(b - b'0')
                    }
                    Some(b' ') => break true,
                    _ => break false,
                }
            };
            // With what was read of it.
            let read = before - left;
            let Some(mut rest) = long
                .checked_sub(read)
                .filter(|r| is_number && *r > 0 && *r <= left)
            else {
                tell.mark(Mark::Doubtful);
                return feed.take(left, tell, |_| {});
            };
            left -= rest;
            let mut word = Vec::new();
            loop {
                match feed.byte(&mut rest, tell)? {
                    Some(b'=') => break,
                    Some(b) if word.len() < WORD => word.push(b),
                    // It is none of those that are looked for.
                    Some(_) => {}
                    None => break,
                }
            }
            let mut value = Long::default();
            // The last one ends the line.
            feed.take(rest.saturating_sub(1), tell, |piece| value.add(piece))?;
            feed.take(rest.min(1), tell, |_| {})?;
            self.set(&word, value);
        }
        Ok(())
    }

    fn set(&mut self, word: &[u8], value: Long) {
        let name = value.name(false);
        let text = std::str::from_utf8(name.bytes).ok();
        let text = text.filter(|_| name.end.is_none() && name.bytes.len() < LONG);
        let size = || {
            text.and_then(|t| t.parse().ok())
                .filter(|n| i64::try_from(*n).is_ok())
        };
        match word {
            b"path" => self.name = (!value.is_empty()).then_some((value, true)),
            b"GNU.sparse.name" => self.own = (!value.is_empty()).then_some((value, true)),
            b"linkpath" => self.target = (!value.is_empty()).then_some((value, true)),
            b"size" => self.size = size(),
            b"GNU.sparse.realsize" | b"GNU.sparse.size" => self.whole = size(),
            b"mtime" => {
                // Parts of a second are left out, towards the past.
                let text = text.map(|t| t.split_once('.').unwrap_or((t, "")));
                self.time = text.and_then(|(whole, part)| {
                    let is_part = part.bytes().any(|b| b != b'0');
                    let seconds: i64 = whole.parse().ok()?;
                    seconds.checked_sub(i64::from(whole.starts_with('-') && is_part))
                });
            }
            b"hdrcharset" => self.raw = Some(text == Some("BINARY")),
            _ => {}
        }
    }
}
