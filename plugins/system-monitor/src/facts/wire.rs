//! The form in which they go over the pipe: as many bytes as of anything else the service says, how many processes and bytes
//! follow, and these. Each time there are only those that were not told yet; mostly that is none.

use std::io::{self, Read};

use super::{Facts, Whose};
use crate::flows::wire::{lack, number, HEAD, MARK};
use crate::metrics::sys::process::Account;
use crate::source::Lack;

pub const KIND: u8 = 5;
/// More are not believed, nor told.
const MOST: usize = 1 << 16;
const MOST_BYTES: usize = 16 << 20;
/// Of a path, in units. There are none longer.
const LONGEST: usize = 1 << 15;

/// And how many of them had room in it, from the first on.
pub fn written(all: &[(Whose, Facts)]) -> (Vec<u8>, usize) {
    within(all, MOST, MOST_BYTES)
}

fn within(all: &[(Whose, Facts)], most: usize, bytes: usize) -> (Vec<u8>, usize) {
    let mut of = Vec::new();
    let mut count = 0_u32;
    for ((pid, created), facts) in all.iter().take(most) {
        let before = of.len();
        of.extend(pid.to_le_bytes());
        of.extend(created.to_le_bytes());
        let path = match &facts.path {
            Ok(path) if path.len() > LONGEST => Err(Lack::Unknown),
            path => path.as_ref().map_err(|lack| *lack),
        };
        write(&mut of, path, |of, path| {
            of.extend((path.len() as u32).to_le_bytes());
            of.extend(path.iter().flat_map(|unit| unit.to_le_bytes()));
        });
        write(&mut of, facts.account.as_ref().map_err(|l| *l), |of, a| {
            of.extend((a.words().len() as u32).to_le_bytes());
            of.extend(a.words().iter().flat_map(|word| word.to_le_bytes()));
        });
        write(&mut of, facts.integrity, |of, level| {
            of.extend(level.to_le_bytes())
        });
        write(&mut of, facts.critical, |of, is| of.push(is.into()));
        if of.len() > bytes {
            of.truncate(before);
            break;
        }
        count += 1;
    }
    let mut out = [&MARK[..], &[KIND, 0, 0, 0]].concat();
    out.extend(count.to_le_bytes());
    out.extend((of.len() as u32).to_le_bytes());
    out.extend(of);
    (out, count as usize)
}

fn write<T>(to: &mut Vec<u8>, what: Result<T, Lack>, how: impl FnOnce(&mut Vec<u8>, T)) {
    match what {
        Ok(what) => {
            to.push(0);
            how(to, what);
        }
        Err(lack) => to.push(number(lack)),
    }
}

/// An error also for what is not in this form.
pub fn read(from: &mut impl Read) -> io::Result<Vec<(Whose, Facts)>> {
    let odd = || io::Error::from(io::ErrorKind::InvalidData);
    let mut head = [0; HEAD + 8];
    from.read_exact(&mut head)?;
    if head[..4] != MARK || head[4] != KIND {
        return Err(odd());
    }
    let mut rest = Rest(&head[HEAD..]);
    let count = rest.word().ok_or_else(odd)? as usize;
    let long = rest.word().ok_or_else(odd)? as usize;
    if count > MOST || long > MOST_BYTES {
        return Err(odd());
    }
    let mut of = vec![0; long];
    from.read_exact(&mut of)?;
    let mut rest = Rest(&of);
    let all: Option<Vec<_>> = (0..count).map(|_| rest.one()).collect();
    all.filter(|_| rest.0.is_empty()).ok_or_else(odd)
}

/// What was not read yet.
struct Rest<'a>(&'a [u8]);

impl Rest<'_> {
    fn take(&mut self, long: usize) -> Option<&[u8]> {
        let (of, rest) = self.0.split_at_checked(long)?;
        self.0 = rest;
        Some(of)
    }

    fn word(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(*self.take(4)?.first_chunk()?))
    }

    /// None when it is not in this form.
    fn or_lack<T>(&mut self, what: impl FnOnce(&mut Self) -> Option<T>) -> Option<Result<T, Lack>> {
        match self.take(1)?[0] {
            0 => what(self).map(Ok),
            why => lack(why).map(Err),
        }
    }

    fn one(&mut self) -> Option<(Whose, Facts)> {
        let pid = self.word()?;
        let created = u64::from_le_bytes(*self.take(8)?.first_chunk()?);
        let path = |of: &mut Self| {
            let long = of.word()? as usize;
            let units = of.take(long.checked_mul(2)?)?.as_chunks::<2>().0;
            Some(units.iter().map(|u| u16::from_le_bytes(*u)).collect())
        };
        let account = |of: &mut Self| {
            let long = of.word()? as usize;
            let words = of.take(long.checked_mul(4)?)?.as_chunks::<4>().0;
            Account::of(words.iter().map(|w| u32::from_le_bytes(*w)).collect())
        };
        let facts = Facts {
            path: self.or_lack(path)?,
            account: self.or_lack(account)?,
            integrity: self.or_lack(|of| of.word())?,
            critical: self.or_lack(|of| match of.take(1)?[0] {
                0 => Some(false),
                1 => Some(true),
                _ => None,
            })?,
        };
        Some(((pid, created), facts))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::sys::process::tests::account;

    fn some() -> Vec<(Whose, Facts)> {
        let path: Vec<u16> = r"\Device\HarddiskVolume3\系统\a.exe"
            .encode_utf16()
            .collect();
        let all = Facts {
            path: Ok(path),
            account: Ok(account(5, &[18])),
            integrity: Ok(0x4000),
            critical: Ok(true),
        };
        let some = Facts {
            integrity: Ok(0),
            critical: Ok(false),
            ..Facts::lacking(Lack::Denied)
        };
        let none = Facts::lacking(Lack::Administrator);
        vec![((4, 1), all), ((u32::MAX, u64::MAX), some), ((8, 2), none)]
    }

    #[test]
    fn what_was_written_is_read() {
        for all in [some(), Vec::new()] {
            let (of, count) = written(&all);
            assert_eq!(count, all.len());
            let mut from = &of[..];
            assert_eq!(read(&mut from).unwrap(), all);
            assert!(from.is_empty());
        }
    }

    #[test]
    fn what_has_no_room_is_not_said_to_be_written() {
        let all = some();
        let long = |count: usize| within(&all[..count], 9, MOST_BYTES).0.len() - HEAD - 8;
        for (most, bytes, count) in [
            (2, MOST_BYTES, 2),
            (0, MOST_BYTES, 0),
            (9, long(2), 2),
            (9, long(2) - 1, 1),
            (9, 0, 0),
        ] {
            let (of, told) = within(&all, most, bytes);
            assert_eq!(told, count);
            assert_eq!(read(&mut &of[..]).unwrap(), all[..count]);
        }
    }

    #[test]
    fn what_is_not_in_this_form_is_not_believed() {
        let (of, _) = written(&some());
        for long in 0..of.len() {
            assert!(read(&mut &of[..long]).is_err(), "{long}");
        }
        // Whatever one byte says: an answer or none, and never more than there is.
        for at in 0..of.len() {
            for other in [0, 1, 6, 0x7f, 0xff] {
                let mut of = of.clone();
                of[at] = other;
                let _ = read(&mut &of[..]);
            }
        }
        let mut long = of.clone();
        long[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(read(&mut &long[..]).is_err());
    }
}
