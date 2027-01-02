//! Whole contents in one file each: what the program makes by itself on every day on which something is saved
//! (AS-REQ-222), and before it makes another of what there is (AS-REQ-221).
//!
//! A file has the same bytes as the files of the content it is of, one after the other, so it has nothing that is not there,
//! and as little of the order in which keys were pressed.

use std::io::{self, BufReader, ErrorKind, Read};

use super::code::{self, sound, Bad, Check, Kind, Reader, Writer, VERSION};
use super::day::Day;
use super::set::{self, look, look_in, Index, Part, Whole, LONGEST_INDEX};
use super::sum::Sum;
use crate::disk::Folder;

/// So many of those the program makes by itself are kept.
pub const KEPT: usize = 3;

const FIRST: &str = "copy-";
const LAST: &str = ".dat";
/// What is in front of the index: what it is, its number, why, when, the day, and how long the index is.
const FRONT: usize = 10 + 8 + 1 + 8 + 4 + 4;
const CHECK: u64 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// By itself, once a day.
    Daily,
    /// Before what there is was made one of a later version.
    Converts,
    /// Before another was put in the place of what there was (AS-REQ-1021).
    Restores,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    /// They are counted, so that which came first does not hang on the clock.
    pub number: u64,
    pub why: Why,
    /// In minutes since 1970.
    pub made: u64,
    pub day: Day,
}

fn name(number: u64) -> String {
    format!("{FIRST}{number}{LAST}")
}

fn number(of: &str) -> Option<u64> {
    let number = of.strip_prefix(FIRST)?.strip_suffix(LAST)?.parse().ok()?;
    (name(number) == of).then_some(number)
}

pub fn is_own(of: &str) -> bool {
    number(of).is_some()
}

impl Head {
    pub fn name(&self) -> String {
        name(self.number)
    }

    fn bytes(&self, index: usize) -> Vec<u8> {
        let mut bytes = Writer::new(Kind::Copy).open();
        bytes.extend(self.number.to_le_bytes());
        bytes.push(self.why as u8);
        bytes.extend(self.made.to_le_bytes());
        bytes.extend(self.day.0.to_le_bytes());
        bytes.extend((index as u32).to_le_bytes());
        bytes
    }

    /// And how long the index is.
    fn read(front: &[u8; FRONT]) -> Result<(Head, u64), Bad> {
        if code::version(front, Kind::Copy)? > VERSION {
            return Err(Bad::Later);
        }
        let mut from = Reader::inside(&front[10..], VERSION);
        let number = from.fixed()?;
        let why = match from.bytes(1)? {
            [0] => Why::Daily,
            [1] => Why::Converts,
            [2] => Why::Restores,
            _ => return Err(Bad::Damaged),
        };
        let made = from.fixed()?;
        let mut four = || Ok::<_, Bad>(from.bytes(4)?.try_into().expect("as long as that"));
        let day = Day(i32::from_le_bytes(four()?));
        let long = u32::from_le_bytes(four()?).into();
        sound(day.is_sound() && long <= LONGEST_INDEX)?;
        let head = Head {
            number,
            why,
            made,
            day,
        };
        Ok((head, long))
    }
}

/// The bytes of it, which are read from the files of the content as they are asked for.
struct Bytes<'a> {
    now: Vec<u8>,
    at: usize,
    folder: &'a Folder,
    rest: std::vec::IntoIter<Part>,
    check: Option<Check>,
}

impl Read for Bytes<'_> {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        while self.at == self.now.len() {
            let Some(check) = &mut self.check else {
                return Ok(0);
            };
            check.add(&self.now);
            self.at = 0;
            self.now = match self.rest.next() {
                Some(part) => set::read(self.folder, &part.name(), part.long)
                    .ok()
                    .flatten()
                    .filter(|b| b.len() as u64 == part.long)
                    .ok_or(ErrorKind::InvalidData)?,
                None => self
                    .check
                    .take()
                    .expect("looked at above")
                    .done()
                    .to_le_bytes()
                    .into(),
            };
        }
        let many = to.len().min(self.now.len() - self.at);
        to[..many].copy_from_slice(&self.now[self.at..][..many]);
        self.at += many;
        Ok(many)
    }
}

/// Reads on, and adds what it read to the check.
struct Checked<R> {
    from: R,
    check: Check,
}

impl<R: Read> Checked<R> {
    /// That many bytes. What is not there is not made room for.
    fn next(&mut self, many: u64) -> Result<Vec<u8>, Bad> {
        let mut bytes = Vec::new();
        let done = self.from.by_ref().take(many).read_to_end(&mut bytes);
        sound(done.is_ok() && bytes.len() as u64 == many)?;
        self.check.add(&bytes);
        Ok(bytes)
    }
}

/// Looks at a whole copy. `see` gets each file of the content it is of, and the index when all of it is known to be whole.
fn read_all(
    number: u64,
    from: impl Read,
    mut see: impl FnMut(Option<&Part>, &[u8]) -> Result<(), Bad>,
) -> Result<(Head, Whole), Bad> {
    let mut from = Checked {
        from: BufReader::new(from),
        check: Check::new(),
    };
    let front = from.next(FRONT as u64)?;
    let (head, long) = Head::read(front.as_slice().try_into().expect("as long as that"))?;
    // Before anything of it is given away.
    sound(head.number == number)?;
    let index = from.next(long)?;
    let whole = look(&index, |part| {
        let bytes = from.next(part.long)?;
        see(Some(part), &bytes)?;
        Ok(bytes)
    })?;
    let check = from.check.done().to_le_bytes();
    sound(from.next(CHECK)? == check && from.from.read(&mut [0]).is_ok_and(|n| n == 0))?;
    see(None, &index)?;
    Ok((head, whole))
}

/// The folder that has them.
pub struct Copies(pub Folder);

impl Copies {
    /// Those that are there, the oldest first, by what each says of itself: whether all of it can be read is only known from
    /// [`Copies::look`]. None for one that does not even say that.
    pub fn all(&self) -> io::Result<Vec<(u64, Option<Head>)>> {
        let Some(held) = self.0.held()? else {
            return Ok(Vec::new());
        };
        let head = |n: u64| {
            let mut front = [0; FRONT];
            let mut file = std::fs::File::open(held.path().join(name(n))).ok()?;
            file.read_exact(&mut front).ok()?;
            Head::read(&front)
                .ok()
                .map(|(head, _)| head)
                .filter(|h| h.number == n)
        };
        let mut all: Vec<_> = held.names()?.iter().filter_map(|n| number(n)).collect();
        all.sort();
        Ok(all.into_iter().map(|n| (n, head(n))).collect())
    }

    /// What all of it comes to, when it is whole.
    pub fn look(&self, number: u64) -> Result<(Head, Index, Sum), Bad> {
        let (head, whole) = self.read(number, |_, _| Ok(()))?;
        Ok((head, whole.index, whole.sum))
    }

    fn read(
        &self,
        number: u64,
        see: impl FnMut(Option<&Part>, &[u8]) -> Result<(), Bad>,
    ) -> Result<(Head, Whole), Bad> {
        let path = self.0.path().join(name(number));
        let file = std::fs::File::open(path).map_err(|_| Bad::Damaged)?;
        read_all(number, file, see)
    }

    /// Writes the files of it into another folder, the index last. Gives what all of it comes to.
    pub fn unpack(&self, number: u64, to: &Folder) -> Result<Sum, Failed> {
        let mut failed = None;
        let read = self.read(number, |part, bytes| {
            let done = match part {
                Some(part) => to.write_new(&part.name(), bytes),
                None => to.stage(set::INDEX, bytes).and_then(|s| s.put_for_good()),
            };
            done.map_err(|e| {
                failed = Some(e);
                Bad::Damaged
            })
        });
        match (read, failed) {
            (_, Some(e)) => Err(Failed::Io(e)),
            (Ok((_, whole)), None) => Ok(whole.sum),
            (Err(bad), None) => Err(Failed::Bad(bad)),
        }
    }

    /// Makes one of the content in `of`, and takes it only when it can be read and comes to the same.
    pub fn make(&self, of: &Folder, why: Why, made: u64, day: Day) -> Result<Head, Failed> {
        let bad = |of| Failed::Bad(of);
        let (whole, index) = look_in(of).map_err(bad)?.ok_or(Failed::Bad(Bad::Damaged))?;
        let last = self.all()?.last().map_or(0, |(n, _)| *n);
        // The program itself never comes that far.
        let taken = || io::Error::from(ErrorKind::AlreadyExists);
        let number = last.checked_add(1).ok_or_else(taken)?;
        let head = Head {
            number,
            why,
            made,
            day,
        };
        let mut bytes = Bytes {
            now: [head.bytes(index.len()), index].concat(),
            at: 0,
            folder: of,
            rest: whole.index.parts.clone().into_iter(),
            check: Some(Check::new()),
        };
        let made = self.0.made()?;
        made.stage_from(&head.name(), &mut bytes)?.put_for_good()?;
        match self.look(head.number) {
            Ok((_, _, sum)) if sum == whole.sum => Ok(head),
            other => {
                let _ = made.remove(&head.name());
                Err(Failed::Bad(other.err().unwrap_or(Bad::Damaged)))
            }
        }
    }

    /// Removes the oldest of those the program makes by itself, so that the newest [`KEPT`] stay. Only those that are whole
    /// count, and one that is not, or cannot be read now, is not removed either.
    pub fn thin_out(&self) -> io::Result<()> {
        let Some(held) = self.0.held()? else {
            return Ok(());
        };
        let all = self.all()?;
        let daily = all
            .iter()
            .filter(|(_, h)| h.is_some_and(|h| h.why == Why::Daily));
        let daily: Vec<_> = daily.map(|(n, _)| *n).collect();
        if daily.len() <= KEPT {
            return Ok(());
        }
        let whole = daily.iter().rev().filter(|n| self.look(**n).is_ok());
        whole.skip(KEPT).try_for_each(|n| held.remove(&name(*n)))
    }

    pub fn remove(&self, number: u64) -> io::Result<()> {
        match self.0.held()? {
            Some(held) => held.remove(&name(number)),
            None => Ok(()),
        }
    }
}

#[derive(Debug)]
pub enum Failed {
    /// What it was to be made of, or what came of it.
    Bad(Bad),
    Io(io::Error),
}

impl From<io::Error> for Failed {
    fn from(e: io::Error) -> Failed {
        Failed::Io(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::tests::Temp;
    use crate::stats::set::tests::{a_set, news_of};
    use crate::stats::set::Found;

    fn copies(temp: &Temp) -> Copies {
        Copies(Folder::new(temp.0.join("copies")))
    }

    fn is_there(copies: &Copies) -> Vec<u64> {
        copies.all().unwrap().iter().map(|(n, _)| *n).collect()
    }

    #[test]
    fn a_copy_comes_to_the_same_and_gives_the_same_back() {
        let temp = Temp::new();
        let set = a_set(&temp, 70);
        let copies = copies(&temp);
        let before = look_in(set.folder()).unwrap().unwrap();
        let head = copies.make(set.folder(), Why::Daily, 5, Day(99)).unwrap();
        assert_eq!(copies.all().unwrap(), [(1, Some(head))]);
        assert_eq!(copies.look(1).unwrap().2, before.0.sum);
        let to = Folder::new(temp.0.join("to")).made().unwrap();
        assert_eq!(copies.unpack(1, &to).unwrap(), before.0.sum);
        let after = look_in(&to).unwrap().unwrap();
        assert_eq!(after.1, before.1, "byte for byte");
        // It changed nothing of what it is of.
        assert_eq!(look_in(set.folder()).unwrap().unwrap().1, before.1);
    }

    #[test]
    fn a_copy_that_was_changed_is_not_taken() {
        let temp = Temp::new();
        let set = a_set(&temp, 3);
        let copies = copies(&temp);
        copies.make(set.folder(), Why::Daily, 5, Day(99)).unwrap();
        let path = temp.0.join("copies").join(name(1));
        let bytes = std::fs::read(&path).unwrap();
        for at in 0..bytes.len() {
            let mut other = bytes.clone();
            other[at] ^= 0x10;
            std::fs::write(&path, &other).unwrap();
            assert!(copies.look(1).is_err(), "{at}");
        }
        for of in [&bytes[..bytes.len() - 1], &[&bytes[..], &[0]].concat()] {
            std::fs::write(&path, of).unwrap();
            assert!(copies.look(1).is_err());
        }
        std::fs::write(&path, &bytes).unwrap();
        assert!(copies.look(1).is_ok());
    }

    #[test]
    fn only_the_newest_of_its_own_stay() {
        let temp = Temp::new();
        let set = a_set(&temp, 3);
        let copies = copies(&temp);
        for (day, why) in (1..).zip([
            Why::Converts,
            Why::Daily,
            Why::Daily,
            Why::Restores,
            Why::Daily,
            Why::Daily,
        ]) {
            copies.make(set.folder(), why, 0, Day(day)).unwrap();
        }
        copies.thin_out().unwrap();
        assert_eq!(is_there(&copies), [1, 3, 4, 5, 6]);
        // One that nothing is known of is nobody's to remove.
        std::fs::write(temp.0.join("copies").join(name(2)), "x").unwrap();
        copies.thin_out().unwrap();
        assert_eq!(is_there(&copies), [1, 2, 3, 4, 5, 6]);
    }

    /// AS-REQ-222: one that broke behind its first bytes takes the place of none that is whole.
    #[test]
    fn what_is_not_whole_does_not_count() {
        let temp = Temp::new();
        let set = a_set(&temp, 3);
        let copies = copies(&temp);
        let make = |day| {
            copies.make(set.folder(), Why::Daily, 0, Day(day)).unwrap();
        };
        (1..=4).for_each(make);
        let path = temp.0.join("copies").join(name(4));
        let bytes = std::fs::read(&path).unwrap();
        std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
        copies.thin_out().unwrap();
        assert_eq!(is_there(&copies), [1, 2, 3, 4]);
        make(5);
        copies.thin_out().unwrap();
        assert_eq!(is_there(&copies), [2, 3, 4, 5]);
    }

    /// One under the number of another is not taken, and nothing of it is written.
    #[test]
    fn a_copy_with_the_name_of_another_gives_nothing() {
        let temp = Temp::new();
        let set = a_set(&temp, 3);
        let copies = copies(&temp);
        copies.make(set.folder(), Why::Daily, 0, Day(1)).unwrap();
        let of = |n| temp.0.join("copies").join(name(n));
        std::fs::rename(of(1), of(2)).unwrap();
        let to = Folder::new(temp.0.join("to")).made().unwrap();
        assert!(copies.unpack(2, &to).is_err());
        assert!(to.names().unwrap().is_empty());
    }

    #[test]
    fn after_the_last_number_there_is_no_other() {
        let temp = Temp::new();
        let set = a_set(&temp, 3);
        let copies = copies(&temp);
        std::fs::create_dir(temp.0.join("copies")).unwrap();
        std::fs::write(temp.0.join("copies").join(name(u64::MAX)), "").unwrap();
        let done = copies.make(set.folder(), Why::Daily, 0, Day(1));
        assert!(matches!(done, Err(Failed::Io(_))));
        assert_eq!(is_there(&copies), [u64::MAX]);
    }

    /// AS-REQ-222: what is not there, or is not whole, is no reason to remove one that is.
    #[test]
    fn without_a_whole_content_there_is_no_copy() {
        let temp = Temp::new();
        let mut set = a_set(&temp, 3);
        set.save(&news_of(3, 1), true, |_| {}).unwrap();
        let copies = copies(&temp);
        let part = set.index().0.parts[1].name();
        let path = set.folder().path().join(part);
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[20] ^= 1;
        std::fs::write(&path, bytes).unwrap();
        assert!(copies.make(set.folder(), Why::Daily, 0, Day(1)).is_err());
        assert!(is_there(&copies).is_empty());
        assert!(matches!(
            set::Set::open(set.folder().clone()),
            Found::Bad(Bad::Damaged)
        ));
    }
}
