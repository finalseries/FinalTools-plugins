//! What a shortcut has written in it ([MS-SHLLINK]). Only its bytes are read: the target is not looked for, and nothing is
//! mended or asked (SM-EDGE-708). They are another program's, so every length is looked at.

/// The most of a shortcut that is read. Real ones are far below.
pub const MOST: u64 = 1 << 20;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Link {
    /// As it is written, names between `%` too. None when it leads to something that is no file, or that only Windows could
    /// say.
    pub target: Option<Vec<u16>>,
    pub arguments: Vec<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Damaged;

/// The length of the head, and the number of its kind, that each begins with.
const HEAD: [u8; 20] = [
    0x4c, 0, 0, 0, 0x01, 0x14, 0x02, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46,
];
const HAS_LIST: u32 = 1;
const HAS_INFO: u32 = 1 << 1;
/// The texts, in the order in which they come: a name, the way from the shortcut, a folder, arguments, an icon.
const TEXTS: [u32; 5] = [1 << 2, 1 << 3, 1 << 4, ARGUMENTS, 1 << 6];
const ARGUMENTS: u32 = 1 << 5;
const IS_WIDE: u32 = 1 << 7;
const WITHOUT_INFO: u32 = 1 << 8;
const HAS_NAMES: u32 = 1 << 9;
/// The block with them does not count.
const WITHOUT_NAMES: u32 = 1 << 20;
/// Windows' installer says where it is, and may install it first.
const HAS_INSTALLER: u32 = 1 << 12;
/// The block with a target that has names between `%`.
const NAMES: u32 = 0xa000_0001;

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, long: usize) -> Result<&'a [u8], Damaged> {
        let (taken, rest) = self.0.split_at_checked(long).ok_or(Damaged)?;
        self.0 = rest;
        Ok(taken)
    }

    fn short(&mut self) -> Result<usize, Damaged> {
        let of = self.take(2)?.first_chunk().ok_or(Damaged)?;
        Ok(u16::from_le_bytes(*of).into())
    }

    fn long(&mut self) -> Result<u32, Damaged> {
        let of = self.take(4)?.first_chunk().ok_or(Damaged)?;
        Ok(u32::from_le_bytes(*of))
    }
}

fn wide(bytes: &[u8]) -> Vec<u16> {
    let units = bytes.as_chunks::<2>().0.iter();
    units.map(|u| u16::from_le_bytes(*u)).collect()
}

/// Up to the 0 at its end.
fn wide_until(bytes: &[u8]) -> Result<Vec<u16>, Damaged> {
    let mut units = wide(bytes);
    let end = units.iter().position(|u| *u == 0).ok_or(Damaged)?;
    units.truncate(end);
    Ok(units)
}

fn until_end(bytes: &[u8]) -> Result<&[u8], Damaged> {
    let end = bytes.iter().position(|b| *b == 0).ok_or(Damaged)?;
    Ok(&bytes[..end])
}

/// `letters` reads a text in the letters of this computer's language, as older programs write them.
pub fn read(bytes: &[u8], letters: impl Fn(&[u8]) -> Vec<u16>) -> Result<Link, Damaged> {
    let mut rest = Bytes(bytes);
    if rest.take(HEAD.len())? != HEAD {
        return Err(Damaged);
    }
    let flags = rest.long()?;
    rest.take(76 - 24)?;
    let has = |flag: u32| flags & flag != 0;
    if has(HAS_LIST) {
        let long = rest.short()?;
        rest.take(long)?;
    }
    let mut target = None;
    if has(HAS_INFO) {
        let long = Bytes(rest.0).long()? as usize;
        let info = rest.take(long)?;
        if !has(WITHOUT_INFO) {
            target = place(info, &letters)?;
        }
    }
    let mut arguments = Vec::new();
    for text in TEXTS.into_iter().filter(|t| has(*t)) {
        let long = rest.short()?;
        let of = match has(IS_WIDE) {
            true => wide(rest.take(long * 2)?),
            false => letters(rest.take(long)?),
        };
        if text == ARGUMENTS {
            arguments = of;
        }
    }
    // What follows may be cut off without harm to what came before.
    while has(HAS_NAMES) && !has(WITHOUT_NAMES) {
        let Ok(long @ 8..) = rest.long().map(|l| l as usize) else {
            break;
        };
        let Ok(block) = rest.take(long - 4) else {
            break;
        };
        if block[..4] == NAMES.to_le_bytes() {
            let (old, new) = block[4..].split_at_checked(260).ok_or(Damaged)?;
            let of = wide_until(new.get(..520).ok_or(Damaged)?)?;
            // Older programs write the first alone.
            let of = match of.is_empty() {
                true => letters(until_end(old)?),
                false => of,
            };
            if !of.is_empty() {
                target = Some(of);
            }
        }
    }
    if has(HAS_INSTALLER) {
        target = None;
    }
    Ok(Link { target, arguments })
}

/// The path in the part that says where the target is.
fn place(info: &[u8], letters: impl Fn(&[u8]) -> Vec<u16>) -> Result<Option<Vec<u16>>, Damaged> {
    let number = |at: usize| Bytes(info.get(at..).ok_or(Damaged)?).long();
    let from = |at: u32| info.get(at as usize..).ok_or(Damaged);
    let until = |bytes: &[u8]| Ok(letters(until_end(bytes)?));
    let (head, flags) = (number(4)?, number(8)?);
    let has_wide = head >= 0x24;
    // The first of the two is there in the newer form alone.
    let text = |at_wide: usize, at: usize| match has_wide.then(|| number(at_wide)).transpose()? {
        Some(at @ 1..) => wide_until(from(at)?),
        _ => until(from(number(at)?)?),
    };
    let mut path = if flags & 1 != 0 {
        text(28, 16)?
    } else if flags & 2 != 0 {
        // It says how long it is itself, and what is behind it is something else.
        let network = from(number(20)?)?;
        let long = Bytes(network).long()? as usize;
        let network = network.get(..long).ok_or(Damaged)?;
        let number = |at: usize| Bytes(network.get(at..).ok_or(Damaged)?).long();
        let from = |at: u32| network.get(at as usize..).ok_or(Damaged);
        // Only behind a longer head is there a second one.
        let name = number(8)?;
        match (name > 0x14).then(|| number(20)).transpose()? {
            Some(at @ 1..) => wide_until(from(at)?)?,
            _ => until(from(name)?)?,
        }
    } else {
        return Ok(None);
    };
    let more = text(32, 24)?;
    if !more.is_empty() {
        if path.last() != Some(&u16::from(b'\\')) {
            path.push(b'\\'.into());
        }
        path.extend(more);
    }
    Ok((!path.is_empty()).then_some(path))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn bytes(text: &str) -> Vec<u8> {
        units(text).iter().flat_map(|u| u.to_le_bytes()).collect()
    }

    fn head(flags: u32) -> Vec<u8> {
        let mut out = HEAD.to_vec();
        out.extend(flags.to_le_bytes());
        out.resize(76, 0);
        out
    }

    /// A shortcut to `target` with these arguments, in the newer form.
    pub fn to(target: &str, arguments: &str) -> Vec<u8> {
        let mut out = head(HAS_INFO | ARGUMENTS | IS_WIDE);
        let path = [bytes(target), vec![0; 2]].concat();
        let end = 0x24 + path.len() as u32;
        let numbers = [end + 2, 0x24, 1, 0, end, 0, end, 0x24, end];
        out.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
        out.extend(path);
        out.extend([0; 2]);
        out.extend((units(arguments).len() as u16).to_le_bytes());
        out.extend(bytes(arguments));
        out
    }

    fn read(bytes: &[u8]) -> Result<Link, Damaged> {
        super::read(bytes, |b| b.iter().map(|b| u16::from(*b)).collect())
    }

    fn link(target: &str, arguments: &str) -> Result<Link, Damaged> {
        Ok(Link {
            target: Some(units(target)),
            arguments: units(arguments),
        })
    }

    #[test]
    fn a_target_is_what_is_written() {
        let of = to("D:\\\u{4e0d}\u{5728}\\gone.exe", "--quiet");
        assert_eq!(read(&of), link("D:\\\u{4e0d}\u{5728}\\gone.exe", "--quiet"));
        // Every part of it that is cut off, or nothing at all.
        for long in 0..of.len() {
            let _ = read(&of[..long]);
        }
        assert_eq!(read(&of[..of.len() - 1]), Err(Damaged));
        assert_eq!(read(b"no shortcut"), Err(Damaged));
    }

    #[test]
    fn any_byte_may_be_wrong() {
        let of = to(r"C:\a.exe", "x");
        for at in 0..of.len() {
            for wrong in [0, 1, 0x7f, 0xff] {
                let mut of = of.clone();
                of[at] = wrong;
                let _ = read(&of);
            }
        }
    }

    #[test]
    fn one_of_another_computer_and_one_in_older_letters() {
        let mut out = head(HAS_INFO);
        let network = 0x1c;
        let name = b"\\\\server\\share\0";
        let suffix = network + 0x14 + name.len() as u32;
        let end = suffix + 6;
        let numbers = [end, 0x1c, 2, 0, 0, network, suffix];
        out.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
        let numbers = [0x14 + name.len() as u32, 0, 0x14, 0, 0];
        out.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
        out.extend(name);
        out.extend(b"a.exe\0");
        assert_eq!(read(&out), link(r"\\server\share\a.exe", ""));
    }

    #[test]
    fn the_name_on_the_network_is_read_in_full() {
        let mut out = head(HAS_INFO);
        let (old, new) = (
            b"\\\\s\\?\0",
            [bytes("\\\\s\\\u{4e0d}"), vec![0; 2]].concat(),
        );
        let long = 0x1c + old.len() as u32 + new.len() as u32;
        let numbers = [0x1c + long + 6, 0x1c, 2, 0, 0, 0x1c, 0x1c + long];
        out.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
        let numbers = [long, 0, 0x1c, 0, 0, 0x1c + old.len() as u32, 0];
        out.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
        out.extend(old);
        out.extend(new);
        out.extend(b"a.exe\0");
        assert_eq!(read(&out), link("\\\\s\\\u{4e0d}\\a.exe", ""));
        // A name behind the end of that part is a piece of something else.
        let part = 76 + 0x1c;
        out[part + 20..part + 24].copy_from_slice(&long.to_le_bytes());
        out.extend([0; 2]);
        out[76] += 2;
        assert_eq!(read(&out), Err(Damaged));
    }

    #[test]
    fn names_in_older_letters_count_where_there_are_no_others() {
        let mut of = to(r"C:\old.exe", "");
        of[21] |= (HAS_NAMES >> 8) as u8;
        of.extend(788_u32.to_le_bytes());
        of.extend(NAMES.to_le_bytes());
        let mut names = br"%ProgramFiles%\a.exe".to_vec();
        names.resize(260 + 520, 0);
        of.extend(names);
        of.extend([0; 4]);
        assert_eq!(read(&of), link(r"%ProgramFiles%\a.exe", ""));
    }

    #[test]
    fn names_go_before_the_place_and_the_installer_before_both() {
        let mut of = to(r"C:\old.exe", "");
        let set = |of: &mut Vec<u8>, flag: u32| {
            let flags = u32::from_le_bytes(of[20..24].try_into().unwrap()) | flag;
            of[20..24].copy_from_slice(&flags.to_le_bytes());
        };
        set(&mut of, HAS_NAMES);
        of.extend(788_u32.to_le_bytes());
        of.extend(NAMES.to_le_bytes());
        of.extend([0; 260]);
        let mut names = bytes(r"%ProgramFiles%\a.exe");
        names.resize(520, 0);
        of.extend(names);
        of.extend([0; 4]);
        assert_eq!(read(&of), link(r"%ProgramFiles%\a.exe", ""));
        let mut without = of.clone();
        set(&mut without, WITHOUT_NAMES);
        assert_eq!(read(&without), link(r"C:\old.exe", ""));
        set(&mut of, HAS_INSTALLER);
        assert_eq!(read(&of), Ok(Link::default()));
        // To something that is no file: only a list that Windows alone can read.
        let list = [head(HAS_LIST), vec![2, 0, 0, 0]].concat();
        assert_eq!(read(&list), Ok(Link::default()));
    }
}
