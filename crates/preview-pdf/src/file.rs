//! Finds the objects of a file, wherever it says they are; or by looking for them, if what it says cannot be. Nothing is read
//! that is not asked for, and of what is, no more is kept than a few of the streams that have small objects in them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::time::{Duration, Instant};

use memchr::memmem;
use safe_read::source::Fault;
use safe_read::worker::Input;
use safe_read::Kept;

use crate::crypt::{Key, Lock};
use crate::filter::{how, inflate, unpredict, Came, Packed};
use crate::object::{is_regular, is_space, Bad, Dict, Object, Reader};

/// Where the bytes come from.
pub trait Bytes {
    fn size(&self) -> u64;
    /// Less than `into` only at the end.
    fn read_at(&mut self, at: u64, into: &mut [u8]) -> Result<usize, Fault>;
    /// What another thread may read of it without asking, if there is such a thing.
    fn kept(&self) -> Option<Kept> {
        None
    }
}

impl Bytes for Input<'_> {
    fn size(&self) -> u64 {
        Input::size(self)
    }

    fn read_at(&mut self, at: u64, into: &mut [u8]) -> Result<usize, Fault> {
        Input::read_at(self, at, into)
    }

    fn kept(&self) -> Option<Kept> {
        Some(Input::kept(self))
    }
}

/// How far the last `startxref` may be from the end, and what is before the header from the beginning.
const TAIL: u64 = 64 << 10;
/// The most an object may be that is no stream.
const LONG: usize = 16 << 20;
/// The most a table of all objects may be, once unpacked.
const TABLE: usize = 32 << 20;
const PACK: usize = 16 << 20;
/// How much of the streams with objects in them is kept.
const PACKS: usize = 16 << 20;
/// How far a file is looked through that does not say where its objects are, and how many it may have.
pub const SCAN: u64 = 256 << 20;
const MANY: usize = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    At(u64),
    /// In the stream with this number, as the one that is counted so.
    In(u32, u32),
}

/// Objects one after another, from this number on.
struct Section {
    first: u64,
    count: u64,
    kind: Kind,
    /// Those it calls free may be in the next section.
    is_shy: bool,
}

enum Kind {
    /// 20 bytes for each, from here on.
    Table(u64),
    /// Numbers of these lengths, from this place on.
    Stream(Rc<Vec<u8>>, usize, [usize; 3]),
    List(Vec<Option<Place>>),
}

/// What was found by looking for it.
#[derive(Default)]
pub struct Found {
    places: HashMap<u32, Place>,
    /// Each with where it is, to be put in that order.
    pages: Vec<(u64, u32, u32)>,
    catalog: Option<u32>,
    packs: Vec<(u64, u32)>,
    /// It was looked through to its end.
    pub is_all: bool,
}

pub struct File {
    /// Where it begins: what it says is counted from here.
    pub base: u64,
    pub size: u64,
    sections: Vec<Section>,
    pub trailer: Dict,
    /// What its texts and streams were locked with, for Windows, which knows only the ways before the newest one.
    pub guarded: Dict,
    pub found: Option<Found>,
    pub lock: Option<Lock>,
    pub key: Option<Key>,
    packs: VecDeque<(u32, Rc<Pack>)>,
    /// Something was not where it should be.
    pub is_wrong: bool,
    /// No object has this number, nor one above it.
    pub top: u32,
}

/// A stream with objects in it.
struct Pack {
    bytes: Vec<u8>,
    first: usize,
    all: Vec<(u32, usize)>,
}

/// An object, and where its stream begins if it has one.
#[derive(Clone, Debug)]
pub struct Thing {
    pub number: u32,
    pub generation: u16,
    pub object: Object,
    pub stream: Option<u64>,
}

/// Whether the file can be read with a password, if it takes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guard {
    None,
    Password,
    Other,
}

fn peek(from: &mut dyn Bytes, at: u64, length: usize) -> Result<Vec<u8>, Fault> {
    let mut bytes = vec![0; length];
    let got = from.read_at(at, &mut bytes)?;
    bytes.truncate(got);
    Ok(bytes)
}

/// Reads what is there with `read`, and more of it as long as that is too little.
fn reading<T>(
    from: &mut dyn Bytes,
    at: u64,
    read: impl Fn(&mut Reader) -> Result<T, Bad>,
) -> Result<Option<(T, u64)>, Fault> {
    let mut length = 2 << 10;
    loop {
        let bytes = peek(from, at, length)?;
        let is_all = bytes.len() < length;
        let mut reader = Reader::new(&bytes, 0, is_all);
        match read(&mut reader) {
            Ok(found) => return Ok(Some((found, at + reader.at as u64))),
            Err(Bad::Short) if !is_all && length < LONG => length = (length * 4).min(LONG),
            Err(_) => return Ok(None),
        }
    }
}

/// `n g obj`, what it is, and how far after it its stream begins.
type Read = (u32, u16, Object, bool);

fn whole(reader: &mut Reader) -> Result<Read, Bad> {
    let number = u32::try_from(reader.unsigned()?).map_err(|_| Bad::Wrong)?;
    let generation = reader.unsigned()?.min(u64::from(u16::MAX)) as u16;
    reader.skip();
    // Some write the object right behind it.
    let rest = reader.bytes.get(reader.at..).unwrap_or_default();
    if !rest.starts_with(b"obj") {
        let is_short = rest.len() < 3 && b"obj".starts_with(rest);
        return Err(if is_short { Bad::Short } else { Bad::Wrong });
    }
    reader.at += 3;
    let (object, has_stream) = body(reader)?;
    Ok((number, generation, object, has_stream))
}

/// What comes after `obj`, and whether a stream begins where the reader is then.
fn body(reader: &mut Reader) -> Result<(Object, bool), Bad> {
    let object = reader.object()?;
    if object.dict().is_none() {
        return Ok((object, false));
    }
    let after = reader.at;
    match reader.takes(b"stream") {
        Ok(true) => {}
        // Whatever comes there, the object is whole.
        Ok(false) | Err(Bad::Wrong) => {
            reader.at = after;
            return Ok((object, false));
        }
        Err(bad) => return Err(bad),
    }
    let rest = reader.bytes.get(reader.at..).unwrap_or_default();
    // Two bytes, if they are there.
    if rest.len() < 2 {
        return Err(Bad::Short);
    }
    reader.at += match (rest[0], rest[1]) {
        (b'\r', b'\n') => 2,
        (b'\r' | b'\n', _) => 1,
        _ => 0,
    };
    Ok((object, true))
}

fn number(bytes: &[u8]) -> u64 {
    let add = |n: u64, b: &u8| n.wrapping_shl(8) | u64::from(*b);
    bytes.iter().fold(0, add)
}

/// An entry of 20 bytes, `nnnnnnnnnn ggggg n`: where that is, or `None` if it is free.
fn entry(bytes: &[u8]) -> Option<Option<Place>> {
    let bytes: &[u8; 20] = bytes.try_into().ok()?;
    let digits = |b: &[u8]| b.iter().all(u8::is_ascii_digit);
    let looks = digits(&bytes[..10]) && bytes[10] == b' ' && digits(&bytes[11..16]);
    if !looks || !is_space(bytes[16]) || !is_space(bytes[18]) || !is_space(bytes[19]) {
        return None;
    }
    let at = std::str::from_utf8(&bytes[..10]).ok()?.parse().ok()?;
    match bytes[17] {
        b'n' if at > 0 => Some(Some(Place::At(at))),
        b'n' | b'f' => Some(None),
        _ => None,
    }
}

impl File {
    /// By what it says itself, or else by what is found in it until `by`.
    pub fn open(from: &mut dyn Bytes, by: Instant) -> Result<File, Fault> {
        let head = peek(from, 0, 1 << 10)?;
        let base = memmem::find(&head, b"%PDF-").unwrap_or(0) as u64;
        let mut file = File {
            base,
            size: from.size(),
            sections: Vec::new(),
            trailer: Dict::default(),
            guarded: Dict::default(),
            found: None,
            lock: None,
            key: None,
            packs: VecDeque::new(),
            is_wrong: false,
            top: 1,
        };
        let mut is_read = file.tables(from)?;
        if !is_read && base > 0 {
            file.base = 0;
            is_read = file.tables(from)?;
        }
        if !is_read {
            file.base = base;
            file.scan(from, by)?;
        }
        Ok(file)
    }

    /// All its tables, from the last one on. False if they are not as they should be.
    fn tables(&mut self, from: &mut dyn Bytes) -> Result<bool, Fault> {
        (self.sections, self.trailer) = (Vec::new(), Dict::default());
        let end = self.size.saturating_sub(TAIL);
        let tail = peek(from, end, TAIL as usize)?;
        let Some(at) = memmem::rfind(&tail, b"startxref") else {
            return Ok(false);
        };
        let Ok(last) = Reader::new(&tail, at + 9, true).unsigned() else {
            return Ok(false);
        };
        let (mut next, mut seen) = (Some(last), HashSet::new());
        let mut kept = 0;
        while let Some(at) = next.take() {
            if !seen.insert(at) {
                break;
            }
            let before = self.sections.len();
            let Some(trailer) = self.table(from, at, &mut kept)? else {
                // Without an older one the rest is still there.
                if self.trailer.has(b"Root") {
                    self.is_wrong = true;
                    break;
                }
                return Ok(false);
            };
            let other = |name: &[u8]| trailer.get(name).int().and_then(|n| u64::try_from(n).ok());
            if let Some(beside) = other(b"XRefStm") {
                // What is hidden from old programs comes before the older tables.
                self.sections[before..]
                    .iter_mut()
                    .for_each(|s| s.is_shy = true);
                if seen.insert(beside) {
                    self.table(from, beside, &mut kept)?;
                }
            }
            next = other(b"Prev");
            for (name, value) in trailer.0 {
                if !self.trailer.has(&name) {
                    self.trailer.0.push((name, value));
                }
            }
            if seen.len() > 5_000 {
                return Ok(false);
            }
        }
        let size = self.trailer.get(b"Size").int().unwrap_or(0).max(1) as u64;
        let most = self.sections.iter().map(|s| s.first + s.count).max();
        self.top = match u32::try_from(size.max(most.unwrap_or(0))) {
            Ok(top) if top < u32::MAX - 1_000 => top,
            _ => return Ok(false),
        };
        Ok(self.trailer.has(b"Root"))
    }

    /// The one table there, in either way of writing it. `kept` counts what is kept of all of them.
    fn table(
        &mut self,
        from: &mut dyn Bytes,
        at: u64,
        kept: &mut usize,
    ) -> Result<Option<Dict>, Fault> {
        let Some(at) = self.base.checked_add(at).filter(|at| *at < self.size) else {
            return Ok(None);
        };
        let is_old = reading(from, at, |r| r.takes(b"xref"))?;
        match is_old {
            Some((true, after)) => self.old_table(from, after, kept),
            _ => self.new_table(from, at, kept),
        }
    }

    fn old_table(
        &mut self,
        from: &mut dyn Bytes,
        mut at: u64,
        kept: &mut usize,
    ) -> Result<Option<Dict>, Fault> {
        loop {
            let head = reading(from, at, |r| {
                if r.takes(b"trailer")? {
                    return Ok(None);
                }
                let head = (r.unsigned()?, r.unsigned()?);
                r.skip();
                Ok(Some(head))
            })?;
            let (first, count, start) = match head {
                Some((Some((first, count)), start)) => (first, count, start),
                Some((None, after)) => {
                    let trailer = reading(from, after, |r| r.object())?;
                    return Ok(match trailer {
                        Some((Object::Dict(trailer), _)) => Some(trailer),
                        _ => None,
                    });
                }
                None => return Ok(None),
            };
            if count == 0 {
                at = start;
                continue;
            }
            if first + count > u64::from(u32::MAX) || self.sections.len() > MANY {
                return Ok(None);
            }
            let end = start.saturating_add(count * 20);
            let first_one = peek(from, start, 20)?;
            let last_one = peek(from, end - 20, 20)?;
            let kind = if entry(&first_one).is_some() && entry(&last_one).is_some() {
                at = end;
                Kind::Table(start)
            } else {
                // Not as it should be written, but as it can be read.
                *kept += count as usize * 24;
                if *kept > TABLE * 2 {
                    return Ok(None);
                }
                let list = reading(from, start, |r| {
                    let mut all = Vec::new();
                    for _ in 0..count {
                        let (at, _) = (r.unsigned()?, r.unsigned()?);
                        let is_there = r.word()? == b"n" && at > 0;
                        all.push(is_there.then_some(Place::At(at)));
                    }
                    Ok(all)
                })?;
                let Some((list, after)) = list else {
                    return Ok(None);
                };
                at = after;
                Kind::List(list)
            };
            self.sections.push(Section {
                first,
                count,
                kind,
                is_shy: false,
            });
        }
    }

    fn new_table(
        &mut self,
        from: &mut dyn Bytes,
        at: u64,
        kept: &mut usize,
    ) -> Result<Option<Dict>, Fault> {
        let Some(((number, generation, object, true), data)) = reading(from, at, whole)? else {
            return Ok(None);
        };
        let thing = Thing {
            number,
            generation,
            object,
            stream: Some(data),
        };
        let Some(dict) = thing.object.dict().filter(|d| d.get(b"Type").is(b"XRef")) else {
            return Ok(None);
        };
        // Its length is said right there, as it says where everything else is.
        let Some((bytes, _)) = self.unpacked(from, &thing, TABLE, false)? else {
            return Ok(None);
        };
        *kept += bytes.len();
        let mut widths = [0; 3];
        let w = dict.get(b"W").array().unwrap_or_default();
        if *kept > TABLE * 2 || w.len() < 3 {
            return Ok(None);
        }
        for (to, w) in widths.iter_mut().zip(w) {
            match w.int() {
                Some(w @ 0..=8) => *to = w as usize,
                _ => return Ok(None),
            }
        }
        let row: usize = widths.iter().sum();
        let size = Object::Array(vec![Object::Int(0), dict.get(b"Size").clone()]);
        let index = if dict.has(b"Index") {
            dict.get(b"Index")
        } else {
            &size
        };
        let (bytes, mut start) = (Rc::new(bytes), 0);
        if row == 0 {
            return Ok(None);
        }
        for [first, count] in index.array().unwrap_or_default().as_chunks().0 {
            let (Some(first), Some(count)) = (first.int(), count.int()) else {
                return Ok(None);
            };
            let there = (bytes.len() - start.min(bytes.len())) / row;
            let (Ok(first), Ok(count)) = (u64::try_from(first), usize::try_from(count)) else {
                return Ok(None);
            };
            let count = count.min(there);
            if first + count as u64 > u64::from(u32::MAX) {
                return Ok(None);
            }
            self.sections.push(Section {
                first,
                count: count as u64,
                kind: Kind::Stream(bytes.clone(), start, widths),
                is_shy: false,
            });
            start += count * row;
        }
        Ok(Some(dict.clone()))
    }

    fn place(&mut self, from: &mut dyn Bytes, number: u32) -> Result<Option<Place>, Fault> {
        if let Some(found) = &self.found {
            return Ok(found.places.get(&number).copied());
        }
        let n = u64::from(number);
        for section in &self.sections {
            let Some(at) = n.checked_sub(section.first).filter(|n| *n < section.count) else {
                continue;
            };
            let place = match &section.kind {
                Kind::Table(start) => entry(&peek(from, start + at * 20, 20)?).flatten(),
                Kind::List(all) => all[at as usize],
                Kind::Stream(bytes, start, [a, b, c]) => {
                    let row = start + at as usize * (a + b + c);
                    let row = &bytes[row..row + a + b + c];
                    let how = if *a == 0 { 1 } else { self::number(&row[..*a]) };
                    let (one, two) = (self::number(&row[*a..a + b]), self::number(&row[a + b..]));
                    match how {
                        1 if one > 0 => Some(Place::At(one)),
                        2 => u32::try_from(one)
                            .ok()
                            .zip(u32::try_from(two).ok())
                            .map(|(pack, index)| Place::In(pack, index)),
                        _ => None,
                    }
                }
            };
            if place.is_some() || !section.is_shy {
                return Ok(place);
            }
        }
        Ok(None)
    }

    /// None if there is no such thing, or it is not where it should be.
    pub fn thing(&mut self, from: &mut dyn Bytes, number: u32) -> Result<Option<Thing>, Fault> {
        match self.place(from, number)? {
            None => Ok(None),
            Some(Place::At(at)) => {
                let at = self.base.saturating_add(at);
                let read = if at < self.size {
                    reading(from, at, whole)?
                } else {
                    None
                };
                let Some(((_, generation, mut object, has_stream), data)) =
                    read.filter(|((is, ..), _)| *is == number)
                else {
                    self.is_wrong = true;
                    return Ok(None);
                };
                if let (Some(key), Some(lock)) = (&self.key, &self.lock) {
                    object.texts(&mut |text| key.open(lock.texts, number, generation, text));
                }
                Ok(Some(Thing {
                    number,
                    generation,
                    object,
                    stream: has_stream.then_some(data),
                }))
            }
            Some(Place::In(pack, index)) => {
                let Some(pack) = self.pack(from, pack)? else {
                    return Ok(None);
                };
                let named = |(n, _): &&(u32, usize)| *n == number;
                let counted = pack.all.get(index as usize).filter(named);
                let Some((_, at)) = counted.or_else(|| pack.all.iter().find(named)) else {
                    self.is_wrong = true;
                    return Ok(None);
                };
                let object = Reader::new(&pack.bytes, pack.first + at, true).object();
                Ok(object.ok().map(|object| Thing {
                    number,
                    generation: 0,
                    object,
                    stream: None,
                }))
            }
        }
    }

    /// What that is, if it only says where it is.
    pub fn follow(&mut self, from: &mut dyn Bytes, object: &Object) -> Result<Object, Fault> {
        let mut object = object.clone();
        for _ in 0..8 {
            let Object::Ref(number, _) = object else {
                return Ok(object);
            };
            object = match self.thing(from, number)? {
                Some(thing) => thing.object,
                None => Object::Null,
            };
        }
        Ok(Object::Null)
    }

    fn pack(&mut self, from: &mut dyn Bytes, number: u32) -> Result<Option<Rc<Pack>>, Fault> {
        if let Some(at) = self.packs.iter().position(|(n, _)| *n == number) {
            let kept = self
                .packs
                .remove(at)
                .unwrap_or_else(|| unreachable!("found"));
            self.packs.push_back(kept.clone());
            return Ok(Some(kept.1));
        }
        // It is in none itself.
        let Some(Place::At(_)) = self.place(from, number)? else {
            return Ok(None);
        };
        let Some(thing) = self.thing(from, number)? else {
            return Ok(None);
        };
        let Some(pack) = self.opened(from, &thing)? else {
            return Ok(None);
        };
        let pack = Rc::new(pack);
        self.packs.push_back((number, pack.clone()));
        let bytes = |all: &VecDeque<(u32, Rc<Pack>)>| -> usize {
            all.iter()
                .map(|(_, p)| p.bytes.len() + p.all.len() * 16)
                .sum()
        };
        while self.packs.len() > 1 && bytes(&self.packs) > PACKS {
            self.packs.pop_front();
        }
        Ok(Some(pack))
    }

    fn opened(&mut self, from: &mut dyn Bytes, thing: &Thing) -> Result<Option<Pack>, Fault> {
        let Some(dict) = thing.object.dict().filter(|d| d.get(b"Type").is(b"ObjStm")) else {
            return Ok(None);
        };
        let of = |name: &[u8]| dict.get(name).int().and_then(|n| usize::try_from(n).ok());
        let (Some(count), Some(first)) = (of(b"N"), of(b"First")) else {
            return Ok(None);
        };
        let Some((bytes, _)) = self.unpacked(from, thing, PACK, true)? else {
            return Ok(None);
        };
        let mut reader = Reader::new(&bytes, 0, true);
        let mut all = Vec::new();
        for _ in 0..count {
            let (Ok(number), Ok(at)) = (reader.unsigned(), reader.unsigned()) else {
                break;
            };
            let (Ok(number), Ok(at)) = (u32::try_from(number), usize::try_from(at)) else {
                break;
            };
            all.push((number, at));
        }
        Ok(Some(Pack { bytes, first, all }))
    }

    /// How long that stream is: as it says, if it ends there, and else as far as it goes.
    pub fn length(&mut self, from: &mut dyn Bytes, thing: &Thing) -> Result<Option<u64>, Fault> {
        let (Some(dict), Some(start)) = (thing.object.dict(), thing.stream) else {
            return Ok(None);
        };
        let said = self.follow(from, dict.get(b"Length"))?.int();
        if let Some(said) = said.and_then(|n| u64::try_from(n).ok()) {
            let end = start.saturating_add(said);
            if end < self.size && peek_ends(from, end)? {
                return Ok(Some(said));
            }
        }
        let mut at = start;
        let mut chunk = 64 << 10;
        while at - start < 2 * TABLE as u64 {
            let bytes = peek(from, at, chunk)?;
            if let Some(end) = memmem::find(&bytes, b"endstream") {
                return Ok(Some(at + end as u64 - start));
            }
            if bytes.len() < chunk {
                // It was cut off there.
                return Ok(Some(at + bytes.len() as u64 - start));
            }
            at += chunk as u64 - 8;
            chunk = 1 << 20;
        }
        Ok(None)
    }

    /// What is in a stream, up to `most` bytes, and whether that is all. None if it is too long, locked, or packed in a way
    /// that only Windows knows.
    pub fn unpacked(
        &mut self,
        from: &mut dyn Bytes,
        thing: &Thing,
        most: usize,
        is_locked: bool,
    ) -> Result<Option<(Vec<u8>, Came)>, Fault> {
        let (Some(dict), Some(start)) = (thing.object.dict(), thing.stream) else {
            return Ok(None);
        };
        let mut dict = dict.clone();
        for name in [&b"Filter"[..], b"DecodeParms"] {
            if let Object::Ref(..) = dict.get(name) {
                let is = self.follow(from, &dict.get(name).clone())?;
                dict.set(name, is);
            }
        }
        let (packed, parameters) = how(&dict);
        // With an `F` it is in another file, where nobody looks.
        if packed == Packed::Other || dict.has(b"F") {
            return Ok(None);
        }
        let Some(length) = self.length(from, thing)?.filter(|l| *l <= most as u64) else {
            return Ok(None);
        };
        let mut bytes = peek(from, start, length as usize)?;
        if let Some(lock) = self.lock.as_ref().filter(|_| is_locked) {
            let Some(key) = &self.key else {
                return Ok(None);
            };
            key.open(lock.streams, thing.number, thing.generation, &mut bytes);
        }
        if packed == Packed::Plain {
            return Ok(Some((bytes, Came::Whole)));
        }
        let (bytes, came) = inflate(&bytes, most);
        Ok(unpredict(bytes, &parameters).map(|bytes| (bytes, came)))
    }

    /// Finds out whether it is locked, and how. To be asked once.
    pub fn guard(&mut self, from: &mut dyn Bytes) -> Result<Guard, Fault> {
        let encrypt = self.trailer.get(b"Encrypt").clone();
        if encrypt == Object::Null {
            return Ok(Guard::None);
        }
        let Object::Dict(mut dict) = self.follow(from, &encrypt)? else {
            return Ok(Guard::Other);
        };
        for (_, value) in &mut dict.0 {
            *value = self.follow(from, value)?;
        }
        let ids = self.trailer.get(b"ID").clone();
        let ids = self.follow(from, &ids)?;
        self.guarded = Dict(vec![
            (b"ID".to_vec(), ids.clone()),
            (b"Encrypt".to_vec(), Object::Dict(dict.clone())),
        ]);
        let id = ids
            .array()
            .and_then(|a| a.first()?.text())
            .unwrap_or_default();
        self.lock = Lock::new(&dict, id);
        Ok(if self.lock.is_some() {
            Guard::Password
        } else {
            Guard::Other
        })
    }

    pub fn open_with(&mut self, password: &str) -> bool {
        self.key = self.lock.as_ref().and_then(|lock| lock.open(password));
        self.packs.clear();
        let again = self.lock.as_ref().zip(self.key.as_ref());
        if let Some(again) = again.and_then(|(lock, key)| lock.again(key)) {
            self.guarded.set(b"Encrypt", Object::Dict(again));
        }
        self.key.is_some()
    }

    /// Looks for its objects, whatever it says, until `by`: that much of a file on a slow disk is enough.
    pub fn scan(&mut self, from: &mut dyn Bytes, by: Instant) -> Result<(), Fault> {
        let mut found = Found::default();
        // What it says is right until there is something else.
        let mut trailer = std::mem::take(&mut self.trailer);
        let (objects, trailers) = (memmem::Finder::new(b"obj"), memmem::Finder::new(b"trailer"));
        let end = self.size.min(self.base.saturating_add(SCAN));
        // What is looked at, where that is, and from where on it is new.
        let (mut bytes, mut start, mut at) = (Vec::new(), self.base, 0_usize);
        let mut chunk = 64 << 10;
        'all: loop {
            // The end of what was there may be the beginning of something.
            let keep = at.saturating_sub(40);
            start += keep as u64;
            bytes.drain(..keep);
            at -= keep;
            let next = start + bytes.len() as u64;
            if next >= end {
                found.is_all = next >= self.size;
                break;
            }
            let began = Instant::now();
            if began >= by || found.places.len() >= MANY {
                break;
            }
            let more = peek(from, next, chunk.min((end - next) as usize))?;
            if more.is_empty() {
                break;
            }
            bytes.extend(more);
            if began.elapsed() < Duration::from_millis(50) {
                chunk = (chunk * 2).min(1 << 20);
            }
            let mut next_trailer = trailers.find(&bytes[at..]).map(|n| at + n);
            while let Some(hit) = objects.find(&bytes[at..]).map(|n| at + n) {
                if let Some(here) = next_trailer.filter(|t| *t < hit) {
                    let dict = Reader::new(&bytes, here + 7, false).object();
                    let dict = match dict {
                        Err(Bad::Short) => {
                            let at = start + here as u64 + 7;
                            reading(from, at, |r| r.object())?.map(|(object, _)| object)
                        }
                        dict => dict.ok(),
                    };
                    merge(&mut trailer, dict.as_ref().and_then(Object::dict));
                    next_trailer = trailers.find(&bytes[here + 7..]).map(|n| here + 7 + n);
                    continue;
                }
                at = hit + 3;
                let Some((number, begin)) = before(&bytes[..hit]) else {
                    continue;
                };
                let place = start + begin as u64;
                let mut reader = Reader::new(&bytes, at, false);
                let read = match body(&mut reader) {
                    Ok(read) => Some((read, start + reader.at as u64)),
                    Err(Bad::Short) => reading(from, start + at as u64, body)?,
                    Err(Bad::Wrong) => None,
                };
                found.places.insert(number, Place::At(place - self.base));
                let Some(((object, has_stream), after)) = read else {
                    continue;
                };
                let Some(dict) = object.dict() else { continue };
                match dict.get(b"Type").name().unwrap_or_default() {
                    b"Page" => found.pages.push((place, 0, number)),
                    b"Catalog" => found.catalog = Some(number),
                    b"ObjStm" => found.packs.push((place, number)),
                    b"XRef" => merge(&mut trailer, Some(dict)),
                    _ => {}
                }
                if !has_stream {
                    continue;
                }
                // What is in it is none of the file's objects.
                let length = dict
                    .get(b"Length")
                    .int()
                    .and_then(|l| u64::try_from(l).ok());
                let Some(over) = length.and_then(|l| after.checked_add(l)) else {
                    continue;
                };
                let is_here = (over - start).saturating_add(40) < bytes.len() as u64;
                if is_here {
                    if ends(&bytes[(over - start) as usize..]) {
                        at = (over - start) as usize;
                        next_trailer = trailers.find(&bytes[at..]).map(|n| at + n);
                    }
                } else if over < end && peek_ends(from, over)? {
                    bytes.clear();
                    (start, at) = (over, 0);
                    continue 'all;
                }
            }
            if let Some(here) = next_trailer {
                let place = start + here as u64 + 7;
                let dict = reading(from, place, |r| r.object())?;
                merge(&mut trailer, dict.as_ref().and_then(|(o, _)| o.dict()));
            }
            // Of `obj` there may be a part.
            at = at.max(bytes.len().saturating_sub(8));
        }
        self.top = self
            .top
            .max(found.places.keys().max().map_or(1, |n| n.saturating_add(1)));
        (self.sections, self.trailer, self.is_wrong) = (Vec::new(), trailer, false);
        self.packs.clear();
        self.found = Some(found);
        Ok(())
    }

    /// What is in the streams that were found: they may have been locked until now.
    pub fn look_inside(&mut self, from: &mut dyn Bytes, by: Instant) -> Result<(), Fault> {
        let Some(mut found) = self.found.take() else {
            return Ok(());
        };
        let packs = std::mem::take(&mut found.packs);
        self.found = Some(Found {
            places: found.places.clone(),
            ..Found::default()
        });
        for (at, number) in packs {
            if Instant::now() >= by || found.places.len() >= MANY {
                found.is_all = false;
                break;
            }
            // Only the last one with its number is there.
            if found.places.get(&number) != Some(&Place::At(at - self.base)) {
                continue;
            }
            let Some(pack) = self.pack(from, number)? else {
                continue;
            };
            for (index, (n, inside)) in pack.all.iter().enumerate() {
                let is_older = match found.places.get(n) {
                    Some(Place::At(other)) => *other < at - self.base,
                    _ => true,
                };
                if !is_older || *n == number {
                    continue;
                }
                let index = index as u32;
                found.places.insert(*n, Place::In(number, index));
                let object = Reader::new(&pack.bytes, pack.first + inside, true).object();
                let kind = object.as_ref().ok().and_then(Object::dict);
                match kind.and_then(|d| d.get(b"Type").name()).unwrap_or_default() {
                    b"Page" => found.pages.push((at, index, *n)),
                    b"Catalog" => found.catalog = Some(*n),
                    _ => {}
                }
            }
        }
        self.top = self
            .top
            .max(found.places.keys().max().map_or(1, |n| n.saturating_add(1)));
        self.found = Some(found);
        Ok(())
    }

    /// The catalog, by what the file says or by what was found.
    pub fn catalog(&mut self, from: &mut dyn Bytes) -> Result<Option<Dict>, Fault> {
        let root = self.trailer.get(b"Root").clone();
        let catalog = self.found.as_ref().and_then(|f| f.catalog);
        for root in [Some(root), catalog.map(|n| Object::Ref(n, 0))] {
            let Some(root) = root else { continue };
            if let Object::Dict(dict) = self.follow(from, &root)? {
                if dict.has(b"Pages") {
                    return Ok(Some(dict));
                }
            }
        }
        Ok(None)
    }

    /// The pages that were found, in the order they are in the file.
    pub fn pages(&self) -> Vec<u32> {
        let mut pages = self.found.as_ref().map_or(Vec::new(), |f| f.pages.clone());
        pages.sort_unstable();
        // One that was written again is where it was first.
        let mut seen = HashSet::new();
        pages.retain(|(_, _, n)| seen.insert(*n));
        pages.into_iter().map(|(_, _, n)| n).collect()
    }
}

/// The later one counts, if it has anything to say.
fn merge(trailer: &mut Dict, more: Option<&Dict>) {
    let Some(more) = more.filter(|d| d.has(b"Root")) else {
        return;
    };
    for name in [&b"Root"[..], b"Encrypt", b"ID"] {
        if more.has(name) {
            trailer.set(name, more.get(name).clone());
        }
    }
}

/// The number of the object whose `obj` comes next, and where that begins.
fn before(bytes: &[u8]) -> Option<(u32, usize)> {
    let back = |end: usize, is: fn(u8) -> bool| {
        let rest = bytes[..end].iter().rposition(|b| !is(*b));
        rest.map_or(0, |at| at + 1)
    };
    let digits = |b: u8| b.is_ascii_digit();
    let generation = back(bytes.len(), is_space);
    let gap = back(generation, digits);
    let number = back(gap, is_space);
    let begin = back(number, digits);
    let is_one = gap < generation && number < gap && begin < number && number - begin <= 10;
    let is_alone =
        begin == 0 || !is_regular(bytes[begin - 1]) || bytes[..begin].ends_with(b"endobj");
    if !is_one || !is_alone {
        return None;
    }
    let text = std::str::from_utf8(&bytes[begin..number]).ok()?;
    Some((text.parse().ok()?, begin))
}

fn peek_ends(from: &mut dyn Bytes, at: u64) -> Result<bool, Fault> {
    Ok(ends(&peek(from, at, 32)?))
}

/// Whether a stream ends here.
fn ends(bytes: &[u8]) -> bool {
    let space = bytes.iter().take_while(|b| is_space(**b)).count();
    space <= 4 && bytes[space..].starts_with(b"endstream")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::Walk;

    /// Bytes from memory that take a while, and how many of them were read.
    struct Slow {
        bytes: Vec<u8>,
        each: Duration,
        read: u64,
    }

    impl Slow {
        fn new(bytes: Vec<u8>) -> Slow {
            Slow {
                bytes,
                each: Duration::ZERO,
                read: 0,
            }
        }
    }

    impl Bytes for Slow {
        fn size(&self) -> u64 {
            self.bytes.len() as u64
        }

        fn read_at(&mut self, at: u64, into: &mut [u8]) -> Result<usize, Fault> {
            std::thread::sleep(self.each);
            let rest = self.bytes.get(at as usize..).unwrap_or_default();
            let got = rest.len().min(into.len());
            into[..got].copy_from_slice(&rest[..got]);
            self.read += got as u64;
            Ok(got)
        }
    }

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(5)
    }

    /// Pages with so many bytes each that are no objects, though they look like it.
    fn loose(pages: u32, each: usize, has_length: bool) -> Vec<u8> {
        let mut file = b"%PDF-1.4\n".to_vec();
        let fill = b"7 0 obj <</Type /Page>> endobj ".repeat(each / 31 + 1);
        for n in 0..pages {
            let (page, stream) = (10 + n * 2, 11 + n * 2);
            let length = if has_length { each } else { 1 };
            let more = format!(
                "{page} 0 obj<</Type /Page /MediaBox [0 0 {page} 9]>>endobj\n\
                 {stream} 0 obj\n<</Length {length}>>stream\n"
            );
            file.extend(more.as_bytes());
            file.extend(&fill[..each]);
            file.extend(b"\nendstream\nendobj\n");
        }
        file
    }

    #[test]
    fn what_is_in_a_stream_is_no_object_of_the_file() {
        for each in [100, 100_000, 3_000_000] {
            let mut from = Slow::new(loose(5, each, true));
            let file = File::open(&mut from, soon()).unwrap();
            assert_eq!(file.pages(), [10, 12, 14, 16, 18], "{each}");
            assert!(file.found.as_ref().unwrap().is_all);
            if each > 1_000_000 {
                assert!(from.read < from.size() / 2, "{}", from.read);
            }
        }
        // It says how long it is, and that is not so.
        let mut from = Slow::new(loose(3, 100, false));
        let file = File::open(&mut from, soon()).unwrap();
        assert_eq!(file.pages(), [10, 7, 12, 14]);
    }

    #[test]
    fn an_object_that_is_too_long_is_none() {
        for (length, is_there) in [(LONG - 100, true), (LONG + 100, false)] {
            let mut file = b"1 0 obj(".to_vec();
            file.resize(length, b' ');
            file.extend(b")endobj ");
            file.resize(LONG * 2, b' ');
            let found = reading(&mut Slow::new(file), 0, whole).unwrap();
            assert_eq!(found.is_some(), is_there, "{length}");
        }
    }

    #[test]
    fn a_slow_disk_gives_what_it_can_until_the_time_is_over() {
        let mut from = Slow::new(loose(2_000, 10_000, false));
        from.each = Duration::from_millis(20);
        let began = Instant::now();
        let file = File::open(&mut from, began + Duration::from_millis(300)).unwrap();
        assert!(
            began.elapsed() < Duration::from_millis(500),
            "{:?}",
            began.elapsed()
        );
        let found = file.pages().len();
        assert!((10..1_900).contains(&found), "{found}");
        assert!(!file.found.as_ref().unwrap().is_all);
    }

    #[test]
    fn the_size_of_a_file_does_not_say_how_much_of_it_is_read() {
        let mut file = b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n".to_vec();
        let mut places = vec![9];
        places.push(file.len());
        file.extend(b"2 0 obj<</Type/Pages/Count 1/Kids[3 0 R]>>endobj\n");
        places.push(file.len());
        file.extend(b"3 0 obj<</Type/Page/MediaBox[0 0 70 90]>>endobj\n");
        file.resize(64 << 20, b' ');
        let table = file.len();
        // A million objects more, of which nothing is wanted.
        file.extend(b"xref\n0 1000000\n0000000000 65535 f \n");
        for n in 1..1_000_000 {
            let at = places.get(n - 1).copied().unwrap_or(9);
            file.extend(format!("{at:010} 00000 n \n").as_bytes());
        }
        file.extend(b"trailer<</Size 1000000/Root 1 0 R>>\n");
        file.extend(format!("startxref\n{table}\n%%EOF").as_bytes());
        let mut from = Slow::new(file);
        let mut file = File::open(&mut from, soon()).unwrap();
        let mut walk = Walk::new(&mut file, &mut from).unwrap();
        while !walk.is_done {
            walk.step(&mut file, &mut from).unwrap();
        }
        assert!(walk.leaves.len() == 1 && walk.has_any() && file.found.is_none());
        assert!(from.read < 200 << 10, "{}", from.read);
        // Something that says it is another one is none.
        assert!(file.thing(&mut from, 500_000).unwrap().is_none() && file.is_wrong);
    }

    #[test]
    fn older_tables_are_there_as_well_and_the_last_one_counts() {
        let mut file = b"%PDF-1.4\n".to_vec();
        let mut table = |objects: &[(u32, &str)], more: &str| {
            let mut places = Vec::new();
            for (n, object) in objects {
                places.push((*n, file.len()));
                file.extend(format!("{n} 0 obj {object} endobj\n").as_bytes());
            }
            let at = file.len();
            file.extend(b"xref\n");
            for (n, at) in places {
                // One of them as it should not be, with one byte too few.
                let end = if n == 1 { "\n" } else { " \n" };
                file.extend(format!("{n} 1\n{at:010} 00000 n{end}").as_bytes());
            }
            file.extend(format!("trailer <</Size 9 {more}>>\n").as_bytes());
            file.extend(format!("startxref\n{at}\n%%EOF\n").as_bytes());
            at
        };
        let first = table(&[(1, "(one)"), (2, "(two)"), (3, "(three)")], "/Root 1 0 R");
        let second = table(&[(2, "(new)")], &format!("/Prev {first}"));
        // Around in a circle.
        table(&[(4, "(four)")], &format!("/Prev {second} /Root 4 0 R"));
        let mut from = Slow::new(file);
        let mut file = File::open(&mut from, soon()).unwrap();
        assert!(file.found.is_none());
        assert_eq!(*file.trailer.get(b"Root"), Object::Ref(4, 0));
        let mut text = |n: u32| {
            let thing = file.thing(&mut from, n).unwrap();
            thing.and_then(|t| Some(String::from_utf8_lossy(t.object.text()?).into_owned()))
        };
        assert_eq!(text(1).as_deref(), Some("one"));
        assert_eq!(text(2).as_deref(), Some("new"));
        assert_eq!(text(4).as_deref(), Some("four"));
        assert_eq!((text(5), text(4_000_000_000)), (None, None));
    }
}
