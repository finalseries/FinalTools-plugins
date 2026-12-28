//! What a program's file says of itself: its description, company, version and icon. All of it is a claim nobody has
//! checked, and the file may be damaged or made to do harm, so every length in it is looked at twice (SM-EDGE-314).

use super::outside::{Outside, SHORT};
use crate::source::{Lack, Shown};

/// A file, read in parts.
pub trait Bytes {
    /// Exactly that much, or nothing.
    fn read(&self, at: u64, long: usize) -> Option<Vec<u8>>;
}

/// What the file says. What it does not have at all is empty.
#[derive(Clone, Debug, PartialEq)]
pub struct Claims {
    pub description: Shown<Outside>,
    pub company: Shown<Outside>,
    pub version: Shown<Outside>,
    /// None when it has none.
    pub icon: Shown<Option<Icon>>,
}

/// Rows from the top, four bytes to a point: blue, green, red, how solid.
#[derive(Clone, PartialEq, Eq)]
pub struct Icon {
    pub side: u32,
    pub kind: Kind,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Kind {
    Points(Vec<u8>),
    /// A whole PNG, of that size by what it says; whoever draws it decodes it.
    Png(Vec<u8>),
}

impl std::fmt::Debug for Icon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Icon({})", self.side)
    }
}

const ICON: u32 = 3;
const ICON_GROUP: u32 = 14;
const VERSION: u32 = 16;

/// The most there may be of each. Real ones are far below.
const MOST_ENTRIES: usize = 4096;
const MOST_VERSION: usize = 256 << 10;
const MOST_ICON: usize = 1 << 20;
const MOST_SIDE: u32 = 256;

/// The side of the icon that is looked for, in points.
const WANTED: u32 = 32;

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

pub fn claims(file: &impl Bytes) -> Claims {
    let odd = Lack::Unreasonable;
    let Some(resources) = Resources::of(file) else {
        return Claims {
            description: Shown::Unavailable(odd),
            company: Shown::Unavailable(odd),
            version: Shown::Unavailable(odd),
            icon: Shown::Unavailable(odd),
        };
    };
    let icon = match resources.as_ref().map(|r| r.icon()) {
        None | Some(Ok(None)) => Shown::Value(None),
        Some(Ok(Some(icon))) => Shown::Value(Some(icon)),
        Some(Err(Damaged)) => Shown::Unavailable(odd),
    };
    let version = resources.map_or(Ok(None), |r| r.first(VERSION, None, MOST_VERSION));
    let told = match version {
        Ok(Some(block)) => Strings::of(&block).ok_or(Damaged),
        Ok(None) => Ok(Strings::default()),
        Err(damaged) => Err(damaged),
    };
    let told = told.map_err(|Damaged| odd);
    let of = |part: fn(&Strings) -> &Outside| {
        Shown::from(told.as_ref().map_err(|l| *l).map(|t| part(t).clone()))
    };
    Claims {
        description: of(|t| &t.description),
        company: of(|t| &t.company),
        version: of(|t| &t.version),
        icon,
    }
}

/// A length or a place in it leads out of it.
#[derive(Debug, PartialEq, Eq)]
struct Damaged;

struct Section {
    address: u32,
    /// How long it is once it is loaded.
    long: u32,
    /// Where it is in the file, and how much of it is there. Windows fills up the rest with zeros.
    at: u32,
    there: u32,
}

struct Resources<'a, F> {
    file: &'a F,
    sections: Vec<Section>,
    /// Where the tree of resources begins once it is loaded.
    root: u32,
}

impl<'a, F: Bytes> Resources<'a, F> {
    /// None when it is no program; nothing inside when it is one without resources.
    fn of(file: &'a F) -> Option<Option<Resources<'a, F>>> {
        let start = file.read(0, 64)?;
        if !start.starts_with(b"MZ") {
            return None;
        }
        let header = u64::from(u32_at(&start, 60)?);
        let head = file.read(header, 24)?;
        if !head.starts_with(b"PE\0\0") {
            return None;
        }
        let (count, long) = (u16_at(&head, 6)?, u16_at(&head, 20)?);
        let optional = file.read(header + 24, long.into())?;
        let tables = match u16_at(&optional, 0)? {
            0x10b => 92,
            0x20b => 108,
            _ => return None,
        };
        let address = match u32_at(&optional, tables)? {
            3.. => u32_at(&optional, tables + 4 + 2 * 8)?,
            _ => 0,
        };
        if address == 0 {
            return Some(None);
        }
        let table = file.read(header + 24 + u64::from(long), usize::from(count) * 40)?;
        let section = |s: &[u8; 40]| {
            Some(Section {
                long: u32_at(s, 8)?,
                address: u32_at(s, 12)?,
                there: u32_at(s, 16)?,
                at: u32_at(s, 20)?,
            })
        };
        let sections = table
            .as_chunks::<40>()
            .0
            .iter()
            .map(section)
            .collect::<Option<_>>()?;
        let all = Resources {
            file,
            sections,
            root: address,
        };
        all.place(address, 16)?;
        Some(Some(all))
    }

    /// Where in the file that is which is at `address` once it is loaded, if all of it is there.
    fn place(&self, address: u32, long: usize) -> Option<u64> {
        let of = |s: &&Section| {
            let by = address.checked_sub(s.address);
            by.is_some_and(|by| by < s.long.max(s.there))
        };
        let section = self.sections.iter().find(of)?;
        let by = u64::from(address - section.address);
        (by + long as u64 <= section.there.into()).then_some(u64::from(section.at) + by)
    }

    fn read(&self, address: u32, long: usize) -> Result<Vec<u8>, Damaged> {
        let at = self.place(address, long).ok_or(Damaged)?;
        self.file.read(at, long).ok_or(Damaged)
    }

    /// Of the tree, in which places are counted from its root.
    fn read_tree(&self, at: u32, long: usize) -> Result<Vec<u8>, Damaged> {
        self.read(self.root.checked_add(at).ok_or(Damaged)?, long)
    }

    /// The entries of the part of the tree there: a number, or none for a name, and where it leads.
    fn entries(&self, at: u32) -> Result<Vec<(Option<u32>, u32)>, Damaged> {
        let head = self.read_tree(at, 16)?;
        let count = |at| u16_at(&head, at).map(usize::from).ok_or(Damaged);
        let count = count(12)? + count(14)?;
        if count > MOST_ENTRIES {
            return Err(Damaged);
        }
        let all = self.read_tree(at.checked_add(16).ok_or(Damaged)?, count * 8)?;
        let entry = |e: &[u8; 8]| {
            let (name, to) = (u32_at(e, 0)?, u32_at(e, 4)?);
            Some(((name & BRANCH == 0).then_some(name), to))
        };
        all.as_chunks::<8>()
            .0
            .iter()
            .map(entry)
            .collect::<Option<_>>()
            .ok_or(Damaged)
    }

    /// The first resource of a kind, in whatever language, or the one of that number.
    fn first(
        &self,
        kind: u32,
        number: Option<u32>,
        most: usize,
    ) -> Result<Option<Vec<u8>>, Damaged> {
        let kinds = self.entries(0)?;
        let Some((_, to)) = kinds.into_iter().find(|(k, _)| *k == Some(kind)) else {
            return Ok(None);
        };
        let names = self.entries(branch(to)?)?;
        let wanted = |(n, _): &(Option<u32>, u32)| number.is_none() || *n == number;
        let Some((_, to)) = names.into_iter().find(wanted) else {
            return Ok(None);
        };
        let languages = self.entries(branch(to)?)?;
        let Some((_, leaf)) = languages.first() else {
            return Err(Damaged);
        };
        if leaf & BRANCH != 0 {
            return Err(Damaged);
        }
        let leaf = self.read_tree(*leaf, 16)?;
        let long = u32_at(&leaf, 4).ok_or(Damaged)? as usize;
        let at = u32_at(&leaf, 0).ok_or(Damaged)?;
        if long > most {
            return Err(Damaged);
        }
        self.read(at, long).map(Some)
    }

    fn icon(&self) -> Result<Option<Icon>, Damaged> {
        let Some(group) = self.first(ICON_GROUP, None, MOST_VERSION)? else {
            return Ok(None);
        };
        let count = u16_at(&group, 4).ok_or(Damaged)?;
        let one = |n: u16| {
            let e = group.get(6 + usize::from(n) * 14..)?.first_chunk::<14>()?;
            // 0 stands for 256, for which a byte is too short.
            let side = if e[0] == 0 { 256 } else { u32::from(e[0]) };
            Some((side, u16_at(e, 6)?, u16_at(e, 12)?))
        };
        let all = (0..count)
            .map(one)
            .collect::<Option<Vec<_>>>()
            .ok_or(Damaged)?;
        // The smallest that is large enough, or else the largest; of those the one with the most colours.
        let best = all.into_iter().min_by_key(|(side, colours, _)| {
            let far = match side.checked_sub(WANTED) {
                Some(more) => more,
                None => 1000 - side,
            };
            (far, u16::MAX - colours)
        });
        let (_, _, number) = best.ok_or(Damaged)?;
        let icon = self.first(ICON, Some(number.into()), MOST_ICON)?;
        icon.and_then(|i| picture(&i)).map(Some).ok_or(Damaged)
    }
}

/// The bit of an entry that says it leads to more entries, or that it has a name.
const BRANCH: u32 = 1 << 31;

fn branch(to: u32) -> Result<u32, Damaged> {
    match to & BRANCH {
        0 => Err(Damaged),
        _ => Ok(to & !BRANCH),
    }
}

/// An icon as it is in a file: a PNG, or a bitmap of twice its height whose lower half says what is to be seen through.
fn picture(bytes: &[u8]) -> Option<Icon> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let side = |at| Some(u32::from_be_bytes(*bytes.get(at..)?.first_chunk()?));
        let (wide, high) = (side(16)?, side(20)?);
        let is_one =
            bytes.get(12..16)? == b"IHDR" && wide == high && (1..=MOST_SIDE).contains(&wide);
        return is_one.then(|| Icon {
            side: wide,
            kind: Kind::Png(bytes.to_vec()),
        });
    }
    let head = u32_at(bytes, 0)? as usize;
    let (wide, high) = (u32_at(bytes, 4)?, u32_at(bytes, 8)?);
    let (bits, packed) = (u16_at(bytes, 14)?, u32_at(bytes, 16)?);
    if head != 40 || !(1..=MOST_SIDE).contains(&wide) || high != wide * 2 || packed != 0 {
        return None;
    }
    let colours = match (bits, u32_at(bytes, 32)?) {
        (1 | 4 | 8, 0) => 1 << bits,
        (1 | 4 | 8, count @ 1..=256) => count as usize,
        // Of no use here, and still between the head and the points.
        (24 | 32, count) => count as usize,
        _ => return None,
    };
    let side = wide as usize;
    let row = |bits: usize| (side * bits).div_ceil(32) * 4;
    let table = bytes.get(head..head + colours * 4)?;
    let points = bytes.get(head + table.len()..)?;
    let (row_long, mask_long) = (row(bits.into()), row(1));
    let mask = points.get(row_long * side..);
    let points = points.get(..row_long * side)?;
    let mut out = Vec::with_capacity(side * side * 4);
    let mut is_solid_said = false;
    for y in (0..side).rev() {
        let row = &points[y * row_long..][..row_long];
        for x in 0..side {
            let entry = |bits: usize| {
                let byte = row[x * bits / 8];
                let by = 8 - bits - x * bits % 8;
                usize::from(byte >> by & ((1_u16 << bits) - 1) as u8) * 4
            };
            let (from, at) = match bits {
                24 => (row, x * 3),
                32 => (row, x * 4),
                bits => (table, entry(bits.into())),
            };
            out.extend(from.get(at..at + 3)?);
            let solid = if bits == 32 { from[at + 3] } else { 0 };
            is_solid_said |= solid != 0;
            out.push(solid);
        }
    }
    if !is_solid_said {
        let mask = mask?.get(..mask_long * side)?;
        for (n, point) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = (n % side, side - 1 - n / side);
            let is_clear = mask[y * mask_long + x / 8] >> (7 - x % 8) & 1 != 0;
            point[3] = if is_clear { 0 } else { 255 };
        }
    }
    Some(Icon {
        side: wide,
        kind: Kind::Points(out),
    })
}

#[derive(Default)]
struct Strings {
    description: Outside,
    company: Outside,
    version: Outside,
}

/// One block of the version: its name, the units and bytes of its value, and what is in it.
struct Block<'a> {
    name: Vec<u16>,
    value: &'a [u8],
    inner: &'a [u8],
}

/// Blocks begin at every fourth byte of the whole, so they are cut from one that begins at such a byte.
fn blocks(mut bytes: &[u8]) -> Option<Vec<Block<'_>>> {
    let mut all = Vec::new();
    while bytes.len() >= 6 {
        let (long, value, kind) = (u16_at(bytes, 0)?, u16_at(bytes, 2)?, u16_at(bytes, 4)?);
        // Some have zeros at the end.
        if long == 0 {
            break;
        }
        let block = bytes.get(..long.into()).filter(|b| b.len() >= 6)?;
        let units = block[6..].as_chunks::<2>().0.iter();
        let name: Vec<u16> = units
            .map(|u| u16::from_le_bytes(*u))
            .take_while(|u| *u != 0)
            .collect();
        let from = (6 + (name.len() + 1) * 2)
            .next_multiple_of(4)
            .min(block.len());
        let value = usize::from(value);
        // Of text it is the number of units, though some write that of bytes.
        let value = match kind {
            1 => value * 2,
            _ if value > block.len() - from => return None,
            _ => value,
        };
        let end = (from + value).min(block.len());
        all.push(Block {
            name,
            value: &block[from..end],
            inner: block.get(end.next_multiple_of(4)..).unwrap_or_default(),
        });
        if all.len() > MOST_ENTRIES {
            return None;
        }
        bytes = bytes
            .get(usize::from(long).next_multiple_of(4)..)
            .unwrap_or_default();
    }
    Some(all)
}

impl Strings {
    fn of(bytes: &[u8]) -> Option<Strings> {
        let is = |b: &Block, name: &str| b.name.iter().copied().eq(name.encode_utf16());
        let all = blocks(bytes)?;
        let whole = all.first().filter(|b| is(b, "VS_VERSION_INFO"))?;
        let mut told = Strings::default();
        for part in blocks(whole.inner)?
            .iter()
            .filter(|b| is(b, "StringFileInfo"))
        {
            for table in blocks(part.inner)? {
                for text in blocks(table.inner)? {
                    let to = match &text {
                        t if is(t, "FileDescription") => &mut told.description,
                        t if is(t, "CompanyName") => &mut told.company,
                        t if is(t, "FileVersion") => &mut told.version,
                        _ => continue,
                    };
                    // The first language that says it.
                    if to.is_empty() {
                        let units = text.value.as_chunks::<2>().0.iter();
                        let units: Vec<u16> = units
                            .map(|u| u16::from_le_bytes(*u))
                            .take_while(|u| *u != 0)
                            .collect();
                        *to = Outside::new(&units, SHORT);
                    }
                }
            }
        }
        // `VS_FIXEDFILEINFO`, for a file that has its version only as numbers.
        if told.version.is_empty() && u32_at(whole.value, 0) == Some(0xfeef_04bd) {
            let (high, low) = (u32_at(whole.value, 8)?, u32_at(whole.value, 12)?);
            let parts = [high >> 16, high & 0xffff, low >> 16, low & 0xffff];
            let parts = parts.map(|p| p.to_string());
            told.version = Outside::of(&parts.join("."), SHORT);
        }
        Some(told)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Bytes for Vec<u8> {
        fn read(&self, at: u64, long: usize) -> Option<Vec<u8>> {
            let at = usize::try_from(at).ok()?;
            self.get(at..at.checked_add(long)?).map(<[u8]>::to_vec)
        }
    }

    fn explorer() -> Vec<u8> {
        let windows = std::env::var("SystemRoot").unwrap();
        std::fs::read(format!(r"{windows}\explorer.exe")).unwrap()
    }

    fn text(of: &Shown<Outside>) -> String {
        of.as_ref().value().expect("a value").shown()
    }

    #[test]
    fn a_program_of_windows_says_who_it_is() {
        let of = claims(&explorer());
        assert_eq!(text(&of.description), "Windows Explorer");
        assert_eq!(text(&of.company), "Microsoft Corporation");
        assert!(text(&of.version).starts_with("10.0."));
        let icon = of.icon.value().flatten().expect("an icon");
        assert_eq!(icon.side, WANTED);
        if let Kind::Points(points) = &icon.kind {
            assert_eq!(points.len(), 32 * 32 * 4);
            let solid = points.chunks(4).filter(|p| p[3] == 255).count();
            assert!((200..1024).contains(&solid), "{solid}");
        }
    }

    #[test]
    fn this_test_has_nothing_to_say_and_is_not_damaged() {
        let own = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let of = claims(&own);
        assert_eq!(of.description, Shown::Value(Outside::default()));
        assert_eq!(of.icon, Shown::Value(None));
    }

    /// Whatever is wrong in it: no end other than an answer.
    #[test]
    fn damage_is_no_trouble() {
        let whole = explorer();
        for no_program in [
            Vec::new(),
            b"MZ".to_vec(),
            vec![0; 4096],
            whole[..500].to_vec(),
        ] {
            let of = claims(&no_program);
            assert_eq!(of.description, Shown::Unavailable(Lack::Unreasonable));
            assert_eq!(of.icon, Shown::Unavailable(Lack::Unreasonable));
        }
        // In the headers, in the tree and in what it leads to.
        let resources = Resources::of(&whole).unwrap().unwrap();
        let root = resources.place(resources.root, 16).unwrap() as usize;
        let block = resources
            .first(VERSION, None, MOST_VERSION)
            .unwrap()
            .unwrap();
        let version = whole.windows(block.len()).position(|w| w == block).unwrap();
        let mut seed = 1_u32;
        let mut next = |below: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as usize % below
        };
        for (from, long) in [(0, 1024), (root, 2048), (version, block.len())] {
            let mut broken = whole.clone();
            for _ in 0..300 {
                let places: Vec<_> = (0..1 + next(4)).map(|_| from + next(long)).collect();
                for at in &places {
                    broken[*at] = next(256) as u8;
                }
                claims(&broken);
                for at in places {
                    broken[at] = whole[at];
                }
            }
        }
        let mut long = whole.clone();
        long[version..version + 2].copy_from_slice(&[0xff, 0xff]);
        assert_eq!(
            claims(&long).description,
            Shown::Unavailable(Lack::Unreasonable)
        );
        assert!(
            claims(&long).icon.value().is_some(),
            "the icon is not damaged"
        );
    }

    #[test]
    fn what_windows_fills_with_zeros_is_not_read_from_the_file() {
        let file: Vec<u8> = (0..64).collect();
        let section = |address, long, at, there| Section {
            address,
            long,
            at,
            there,
        };
        let all = Resources {
            file: &file,
            sections: vec![section(0x1000, 32, 0, 16), section(0x2000, 16, 16, 32)],
            root: 0,
        };
        assert_eq!(all.read(0x1008, 8), Ok((8..16).collect()));
        // Over the end of what is there, and wholly in what is not: after it in the file is another section.
        assert_eq!(all.read(0x1008, 9), Err(Damaged));
        assert_eq!(all.read(0x1010, 1), Err(Damaged));
        assert_eq!(all.read(0x2000, 32), Ok((16..48).collect()));
        assert_eq!(all.read(0x3000, 1), Err(Damaged));
    }

    fn bitmap(bits: u16, colours: &[[u8; 4]], points: &[u8], mask: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for n in [40, 2, 4, u32::from(bits) << 16 | 1, 0, 0, 0, 0] {
            out.extend(u32::to_le_bytes(n));
        }
        out.extend(u32::to_le_bytes(colours.len() as u32));
        out.extend([0; 4]);
        out.extend(colours.as_flattened());
        out.extend(points);
        out.extend(mask);
        out
    }

    #[test]
    fn a_version_whose_numbers_are_cut_off_is_damaged() {
        let block = |value: u16, there: usize| {
            let name = "VS_VERSION_INFO\0"
                .encode_utf16()
                .flat_map(u16::to_le_bytes);
            let mut out = [[0, 0], value.to_le_bytes(), [0, 0]].concat();
            out.extend(name);
            out.resize(40 + there, 0);
            let long = (out.len() as u16).to_le_bytes();
            out[..2].copy_from_slice(&long);
            out
        };
        assert!(Strings::of(&block(52, 0)).is_none());
        assert!(Strings::of(&block(52, 51)).is_none());
        assert!(Strings::of(&block(52, 52)).is_some());
        assert!(Strings::of(&block(0, 0)).is_some());
    }

    #[test]
    fn icons_of_every_kind_are_read() {
        let points = |bytes: Vec<u8>| match picture(&bytes).map(|i| i.kind) {
            Some(Kind::Points(points)) => points,
            _ => panic!("no points"),
        };
        // Two by two, from the bottom. The mask hides the one at the bottom on the left.
        let mask = [0x80, 0, 0, 0, 0, 0, 0, 0];
        let (red, blue) = ([0, 0, 255, 0], [255, 0, 0, 0]);
        let expected = [255, 0, 0, 255, 0, 0, 255, 255, 0, 0, 255, 0, 255, 0, 0, 255];
        let one = [0x40, 0, 0, 0, 0x80, 0, 0, 0];
        assert_eq!(points(bitmap(1, &[red, blue], &one, &mask)), expected);
        let four = [0x01, 0, 0, 0, 0x10, 0, 0, 0];
        assert_eq!(points(bitmap(4, &[red, blue], &four, &mask)), expected);
        let eight = [0, 1, 0, 0, 1, 0, 0, 0];
        assert_eq!(points(bitmap(8, &[red, blue], &eight, &mask)), expected);
        let full = [0, 0, 255, 255, 0, 0, 0, 0, 255, 0, 0, 0, 0, 255, 0, 0];
        assert_eq!(points(bitmap(24, &[], &full, &mask)), expected);
        let whole = [red, blue, blue, red].concat();
        assert_eq!(points(bitmap(32, &[], &whole, &mask)), expected);
        // Colours to draw it with where there are few: the points come after them.
        assert_eq!(points(bitmap(24, &[red, blue], &full, &mask)), expected);
        assert_eq!(points(bitmap(32, &[blue], &whole, &mask)), expected);
        // One that says how solid each point is needs no mask.
        let half = [[0, 0, 255, 9], blue, blue, red].concat();
        assert_eq!(points(bitmap(32, &[], &half, &[]))[8..12], [0, 0, 255, 9]);
        for broken in [
            bitmap(32, &[], &whole[..8], &mask),
            bitmap(1, &[red, blue], &one, &[]),
            bitmap(16, &[], &whole, &mask),
            // A colour that is not in the table.
            bitmap(8, &[red], &eight, &mask),
        ] {
            assert!(picture(&broken).is_none());
        }
    }
}
