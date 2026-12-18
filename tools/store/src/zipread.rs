//! The package reader FinalTools installs with, so that what `ft-store` accepts is what FinalTools accepts. Ported
//! from the FinalTools repository, `crates/ft-plugin-store/src/zip.rs` at commit `9d56250` (the plug-in store's
//! branch, 2026-12-19), with these differences only:
//!
//! - `flate2` inflates instead of `miniz_oxide` (`flate2` is already this tool's dependency), in [`inflate`], which
//!   keeps `decompress_to_vec_with_limit`'s rules: the stream must reach its end and come to exactly the size.
//! - One check is ahead of that commit: a zip64 end-of-central-directory record or locator (`PK\x06\x06`,
//!   `PK\x06\x07`) in front of the classic record refuses the archive even when the classic record's own fields
//!   carry no zip64 marker (Python's `zipfile` writes such an archive when its file-count limit is passed).
//! - The writers are for the tests only, and [`inflates_too_much`] is a function of its own for them.
//!
//! When that file changes, port it again and update this note. What follows is the original's description.
//!
//! The archive a package comes in: a zip, read from its central directory with every limit the host wants and
//! nothing the host does not need. Entries are plain file names at the root, none of them a name Windows keeps for a
//! device; the methods are stored (0) and deflate (8); encryption, zip64, multi-volume archives and every other method
//! are refused. Sizes and the CRC-32 come from the central directory (a data descriptor, if a writer left one, is not
//! read), the inflated bytes must come to exactly the size announced, and the CRC-32 must match. The layout followed
//! is PKWARE's APPNOTE as read on 2026-12-19: the end-of-central-directory record (`PK\x05\x06`) closes the file with
//! a comment of up to 65,535 bytes after it, each central-directory header (`PK\x01\x02`) names a local header
//! (`PK\x03\x04`) whose own name and extra fields are skipped to reach the data. Zip64 is refused wherever it shows: the
//! record's `0xFFFF` and `0xFFFFFFFF` markers, a directory entry's or a local header's `0xFFFFFFFF` sizes, or the
//! zip64 extra field (`0x0001`) in either header. The local header must say what the
//! directory says: the same name, method and flags, and, unless the flags announce a data descriptor (bit 3, where
//! a writer may leave the local CRC and sizes at zero), the same CRC-32 and sizes.

use std::fmt;

/// What the reader refuses to go past; the package's limits are `LIMITS` in `main.rs`, the installer's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub entries: usize,
    /// One entry's uncompressed size.
    pub entry: u64,
    /// Every entry's uncompressed size, added.
    pub total: u64,
    /// Uncompressed over compressed, for a deflated entry: beyond this is a bomb.
    pub ratio: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No end-of-central-directory record, or one that names a directory outside the file.
    NotZip,
    /// Zip64 markers, or more than one disk.
    Zip64,
    /// A header is not where the directory says, or is not a header.
    Header,
    /// The local header of this entry does not say what the directory says.
    Local(String),
    TooManyEntries,
    /// Encryption, or a method other than stored and deflate.
    Method(String),
    /// A name that is not a plain file name at the root.
    Name(String),
    /// Two entries whose names differ at most in letter case.
    Repeated(String),
    /// One entry's uncompressed size over the limit.
    EntryTooLarge(String),
    TotalTooLarge,
    /// The compression ratio over the limit.
    Ratio(String),
    /// The data did not inflate, or not to the size announced.
    Data(String),
    Crc(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::NotZip => write!(f, "not a zip archive"),
            Refusal::Zip64 => write!(f, "zip64 or a multi-volume archive"),
            Refusal::Header => write!(f, "a header is not where the directory says"),
            Refusal::Local(n) => write!(f, "entry {n:?}'s local header differs from the directory"),
            Refusal::TooManyEntries => write!(f, "too many entries"),
            Refusal::Method(n) => write!(f, "entry {n:?} is encrypted or uses an unsupported method"),
            Refusal::Name(n) => write!(f, "entry {n:?} is not a plain file name at the root"),
            Refusal::Repeated(n) => write!(f, "entry {n:?} repeats a name"),
            Refusal::EntryTooLarge(n) => write!(f, "entry {n:?} is too large"),
            Refusal::TotalTooLarge => write!(f, "the entries together are too large"),
            Refusal::Ratio(n) => write!(f, "entry {n:?} inflates too much"),
            Refusal::Data(n) => write!(f, "entry {n:?} did not inflate to its announced size"),
            Refusal::Crc(n) => write!(f, "entry {n:?} fails its CRC-32"),
        }
    }
}

impl std::error::Error for Refusal {}

const EOCD: &[u8; 4] = b"PK\x05\x06";
const CENTRAL: &[u8; 4] = b"PK\x01\x02";
const LOCAL: &[u8; 4] = b"PK\x03\x04";
const EOCD_LEN: usize = 22;
const CENTRAL_LEN: usize = 46;
const LOCAL_LEN: usize = 30;
const MAX_COMMENT: usize = 65_535;
pub const STORED: u16 = 0;
pub const DEFLATE: u16 = 8;
const ENCRYPTED: u16 = 1 | (1 << 6);
/// Bit 3: the CRC-32 and sizes follow the data in a descriptor; the local header may hold zeros for them.
const DESCRIPTOR: u16 = 1 << 3;
/// A name's longest form.
pub const MAX_NAME: usize = 128;

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(at)?, *b.get(at + 1)?]))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes([*b.get(at)?, *b.get(at + 1)?, *b.get(at + 2)?, *b.get(at + 3)?]))
}

/// A plain file name at the root: 1 to 128 bytes of ASCII letters, digits, `.`, `_` and `-`, not starting or ending
/// with `.`, and not a name Windows keeps for a device ([`is_device_name`]). Nothing with a separator, a drive, `..`
/// or a space passes.
pub fn is_plain_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_NAME
        && !s.starts_with('.')
        && !s.ends_with('.')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
        && !is_device_name(s)
}

/// The names Windows keeps for devices, in any letter case and with any extension after them (`con`, `NUL.txt`,
/// `com1.tar.gz`): CON, PRN, AUX, NUL, COM0 to COM9 and LPT0 to LPT9. The part before the first `.` is what counts.
pub fn is_device_name(s: &str) -> bool {
    let stem = s.split('.').next().unwrap_or(s).to_ascii_uppercase();
    match stem.as_bytes() {
        b"CON" | b"PRN" | b"AUX" | b"NUL" => true,
        [b'C', b'O', b'M', d] | [b'L', b'P', b'T', d] => d.is_ascii_digit(),
        _ => false,
    }
}

/// The end-of-central-directory record: the last one in the trailing [`MAX_COMMENT`] + 22 bytes whose comment length
/// reaches the end of the file exactly.
fn find_eocd(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < EOCD_LEN {
        return None;
    }
    let lowest = bytes.len().saturating_sub(EOCD_LEN + MAX_COMMENT);
    (lowest..=bytes.len() - EOCD_LEN).rev().find(|&at| &bytes[at..at + 4] == EOCD && u16_at(bytes, at + 20).map(usize::from) == Some(bytes.len() - at - EOCD_LEN))
}

/// Whether a deflated entry of `uncompressed` bytes from `compressed` is past `ratio` to one. Multiplied, not
/// divided: 1,005 bytes from 10 is 100.5 to one and is refused, where an integer quotient of 100 would let it by.
pub fn inflates_too_much(uncompressed: u64, compressed: u64, ratio: u64) -> bool {
    uncompressed > compressed.max(1).saturating_mul(ratio)
}

/// A zip64 end-of-central-directory record or its locator.
const ZIP64_EOCD: &[u8; 4] = b"PK\x06\x06";
const ZIP64_LOCATOR: &[u8; 4] = b"PK\x06\x07";
const ZIP64_LOCATOR_LEN: usize = 20;

/// Every entry of the archive, inflated and checked, in directory order.
pub fn read(bytes: &[u8], limits: &Limits) -> Result<Vec<Entry>, Refusal> {
    let eocd = find_eocd(bytes).ok_or(Refusal::NotZip)?;
    let disk = u16_at(bytes, eocd + 4).ok_or(Refusal::NotZip)?;
    let dir_disk = u16_at(bytes, eocd + 6).ok_or(Refusal::NotZip)?;
    let count_here = u16_at(bytes, eocd + 8).ok_or(Refusal::NotZip)?;
    let count = u16_at(bytes, eocd + 10).ok_or(Refusal::NotZip)?;
    let dir_size = u32_at(bytes, eocd + 12).ok_or(Refusal::NotZip)?;
    let dir_at = u32_at(bytes, eocd + 16).ok_or(Refusal::NotZip)?;
    if disk != 0 || dir_disk != 0 || count_here != count {
        return Err(Refusal::Zip64);
    }
    if count == 0xFFFF || dir_size == 0xFFFF_FFFF || dir_at == 0xFFFF_FFFF {
        return Err(Refusal::Zip64);
    }
    let dir_at = dir_at as usize;
    let dir_end = dir_at.checked_add(dir_size as usize).ok_or(Refusal::NotZip)?;
    if dir_end > eocd {
        return Err(Refusal::NotZip);
    }
    // Ahead of the installer's commit: a zip64 locator right before the record, or a zip64 record right after the
    // directory, is zip64 though the classic record's fields fit. The locator counts only past the directory's end:
    // the 20 bytes before the record may be the last entry's comment.
    let locator = eocd.checked_sub(ZIP64_LOCATOR_LEN).filter(|&at| at >= dir_end).and_then(|at| bytes.get(at..at + 4));
    if locator == Some(&ZIP64_LOCATOR[..]) || bytes.get(dir_end..dir_end + 4) == Some(&ZIP64_EOCD[..]) {
        return Err(Refusal::Zip64);
    }
    if usize::from(count) > limits.entries {
        return Err(Refusal::TooManyEntries);
    }
    let mut out = Vec::with_capacity(usize::from(count));
    let mut lower: Vec<String> = Vec::with_capacity(usize::from(count));
    let mut total = 0u64;
    let mut at = dir_at;
    for _ in 0..count {
        if at + CENTRAL_LEN > dir_end || &bytes[at..at + 4] != CENTRAL {
            return Err(Refusal::Header);
        }
        let flags = u16_at(bytes, at + 8).ok_or(Refusal::Header)?;
        let method = u16_at(bytes, at + 10).ok_or(Refusal::Header)?;
        let crc = u32_at(bytes, at + 16).ok_or(Refusal::Header)?;
        let compressed = u32_at(bytes, at + 20).ok_or(Refusal::Header)?;
        let uncompressed = u32_at(bytes, at + 24).ok_or(Refusal::Header)?;
        let name_len = usize::from(u16_at(bytes, at + 28).ok_or(Refusal::Header)?);
        let extra_len = usize::from(u16_at(bytes, at + 30).ok_or(Refusal::Header)?);
        let comment_len = usize::from(u16_at(bytes, at + 32).ok_or(Refusal::Header)?);
        let entry_disk = u16_at(bytes, at + 34).ok_or(Refusal::Header)?;
        let local_at = u32_at(bytes, at + 42).ok_or(Refusal::Header)?;
        let name_at = at + CENTRAL_LEN;
        let next = name_at.checked_add(name_len).and_then(|n| n.checked_add(extra_len)).and_then(|n| n.checked_add(comment_len)).ok_or(Refusal::Header)?;
        if next > dir_end {
            return Err(Refusal::Header);
        }
        let name_bytes = &bytes[name_at..name_at + name_len];
        let name = std::str::from_utf8(name_bytes).map_err(|_| Refusal::Name(String::from_utf8_lossy(name_bytes).into_owned()))?.to_string();
        if !is_plain_name(&name) {
            return Err(Refusal::Name(name));
        }
        if compressed == 0xFFFF_FFFF || uncompressed == 0xFFFF_FFFF || local_at == 0xFFFF_FFFF || entry_disk != 0 || has_zip64_extra(&bytes[name_at + name_len..name_at + name_len + extra_len]) {
            return Err(Refusal::Zip64);
        }
        if flags & ENCRYPTED != 0 || (method != STORED && method != DEFLATE) {
            return Err(Refusal::Method(name));
        }
        let folded = name.to_ascii_lowercase();
        if lower.contains(&folded) {
            return Err(Refusal::Repeated(name));
        }
        if u64::from(uncompressed) > limits.entry {
            return Err(Refusal::EntryTooLarge(name));
        }
        total += u64::from(uncompressed);
        if total > limits.total {
            return Err(Refusal::TotalTooLarge);
        }
        if method == DEFLATE && inflates_too_much(u64::from(uncompressed), u64::from(compressed), limits.ratio) {
            return Err(Refusal::Ratio(name));
        }
        // The local header, whose own name and extra lengths place the data.
        let local_at = local_at as usize;
        if local_at + LOCAL_LEN > dir_at || &bytes[local_at..local_at + 4] != LOCAL {
            return Err(Refusal::Header);
        }
        let l_flags = u16_at(bytes, local_at + 6).ok_or(Refusal::Header)?;
        let l_method = u16_at(bytes, local_at + 8).ok_or(Refusal::Header)?;
        let l_crc = u32_at(bytes, local_at + 14).ok_or(Refusal::Header)?;
        let l_compressed = u32_at(bytes, local_at + 18).ok_or(Refusal::Header)?;
        let l_uncompressed = u32_at(bytes, local_at + 22).ok_or(Refusal::Header)?;
        let l_name = usize::from(u16_at(bytes, local_at + 26).ok_or(Refusal::Header)?);
        let l_extra = usize::from(u16_at(bytes, local_at + 28).ok_or(Refusal::Header)?);
        let l_name_at = local_at + LOCAL_LEN;
        if l_name_at + l_name + l_extra > dir_at {
            return Err(Refusal::Header);
        }
        // Zip64 in the local header alone is zip64 too: its markers in the sizes (with a descriptor or not) or its
        // extra field.
        if l_compressed == 0xFFFF_FFFF || l_uncompressed == 0xFFFF_FFFF || has_zip64_extra(&bytes[l_name_at + l_name..l_name_at + l_name + l_extra]) {
            return Err(Refusal::Zip64);
        }
        if bytes[l_name_at..l_name_at + l_name] != *name_bytes || l_method != method || l_flags != flags {
            return Err(Refusal::Local(name));
        }
        if flags & DESCRIPTOR == 0 && (l_crc != crc || l_compressed != compressed || l_uncompressed != uncompressed) {
            return Err(Refusal::Local(name));
        }
        let data_at = l_name_at + l_name + l_extra;
        let data_end = data_at.checked_add(compressed as usize).ok_or(Refusal::Header)?;
        if data_end > dir_at {
            return Err(Refusal::Header);
        }
        let raw = &bytes[data_at..data_end];
        let data = match method {
            STORED => {
                if raw.len() != uncompressed as usize {
                    return Err(Refusal::Data(name));
                }
                raw.to_vec()
            }
            _ => match inflate(raw, uncompressed as usize) {
                Some(d) => d,
                None => return Err(Refusal::Data(name)),
            },
        };
        if crc32(&data) != crc {
            return Err(Refusal::Crc(name));
        }
        lower.push(folded);
        out.push(Entry { name, data });
        at = next;
    }
    if at != dir_end {
        return Err(Refusal::Header);
    }
    Ok(out)
}

/// A raw deflate stream inflated as the host's `miniz_oxide::inflate::decompress_to_vec_with_limit(raw, size)`
/// followed by its length check does: the stream must reach its end, and come to exactly `size` bytes. One byte of
/// room past `size` catches a stream that goes on; a stream cut short of its final block is refused even when the
/// bytes so far are all there.
fn inflate(raw: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut out = vec![0u8; size + 1];
    let mut d = flate2::Decompress::new(false);
    let status = d.decompress(raw, &mut out, flate2::FlushDecompress::Finish).ok()?;
    if status != flate2::Status::StreamEnd || d.total_out() != size as u64 {
        return None;
    }
    out.truncate(size);
    Some(out)
}

/// Whether an extra field carries the zip64 extended information (id `0x0001`).
fn has_zip64_extra(mut extra: &[u8]) -> bool {
    while extra.len() >= 4 {
        let id = u16::from_le_bytes([extra[0], extra[1]]);
        let len = usize::from(u16::from_le_bytes([extra[2], extra[3]]));
        if id == 0x0001 {
            return true;
        }
        extra = extra.get(4 + len..).unwrap_or(&[]);
    }
    false
}

/// CRC-32 (IEEE 802.3, the polynomial zip uses, reflected `0xEDB88320`), bitwise; a package is read once.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Writes an archive of `entries` as a writer would, for tests and the local store tool: deflated when `deflate`,
/// stored otherwise. Names are taken as given, so a test can write what the reader must refuse.
#[cfg(test)]
pub fn write(entries: &[(&str, &[u8])], deflate: bool) -> Vec<u8> {
    write_with(entries, |_| if deflate { DEFLATE } else { STORED }, 0, &[])
}

/// [`write`] with the method chosen per entry, flag bits set on every entry and an extra field on every entry.
#[cfg(test)]
pub fn write_with(entries: &[(&str, &[u8])], method: impl Fn(&str) -> u16, flags: u16, extra: &[u8]) -> Vec<u8> {
    write_split(entries, method, flags, extra, extra)
}

/// [`write_with`] with one extra field for the local headers and another for the central directory, as a writer
/// that puts zip64 information in the local header alone (Python's `zipfile` with `force_zip64=True`) does.
#[cfg(test)]
pub fn write_split(entries: &[(&str, &[u8])], method: impl Fn(&str) -> u16, flags: u16, local_extra: &[u8], extra: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let method = method(name);
        let packed = if method == DEFLATE {
            let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::new(6));
            e.write_all(data).unwrap();
            e.finish().unwrap()
        } else {
            data.to_vec()
        };
        let crc = crc32(data);
        let local_at = out.len() as u32;
        out.extend_from_slice(LOCAL);
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(packed.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&(local_extra.len() as u16).to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(local_extra);
        out.extend_from_slice(&packed);
        central.extend_from_slice(CENTRAL);
        central.extend_from_slice(&[20, 0, 20, 0]);
        central.extend_from_slice(&flags.to_le_bytes());
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&[0, 0, 0, 0]);
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(packed.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&(extra.len() as u16).to_le_bytes());
        central.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        central.extend_from_slice(&local_at.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
        central.extend_from_slice(extra);
    }
    let dir_at = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(EOCD);
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&dir_at.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: Limits = Limits { entries: 32, entry: 64 << 20, total: 96 << 20, ratio: 100 };

    fn names(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn crc32_matches_the_known_vector() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn stored_and_deflated_entries_come_back_whole_in_directory_order() {
        let wasm = b"\0asm\x01\0\0\0";
        let mut x = 0x2545_F491u32;
        let big: Vec<u8> = (0..100_000u32)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x >> 24) as u8
            })
            .collect();
        for deflate in [false, true] {
            let z = write(&[("plugin.json", b"{}"), ("echo.wasm", wasm), ("big.bin", &big)], deflate);
            let entries = read(&z, &WIDE).unwrap();
            assert_eq!(names(&entries), ["plugin.json", "echo.wasm", "big.bin"]);
            assert_eq!(entries[1].data, wasm);
            assert_eq!(entries[2].data, big);
        }
        // A comment after the record is allowed.
        let mut z = write(&[("a.txt", b"a")], false);
        let len = z.len();
        z[len - 2..].copy_from_slice(&5u16.to_le_bytes());
        z.extend_from_slice(b"hello");
        assert_eq!(names(&read(&z, &WIDE).unwrap()), ["a.txt"]);
        assert_eq!(read(&write(&[], false), &WIDE).unwrap(), []);
    }

    #[test]
    fn what_is_not_a_zip_is_refused_before_anything_is_read() {
        assert_eq!(read(b"", &WIDE), Err(Refusal::NotZip));
        assert_eq!(read(b"PK\x03\x04 not whole", &WIDE), Err(Refusal::NotZip));
        assert_eq!(read(&[0u8; 100], &WIDE), Err(Refusal::NotZip));
        let mut z = write(&[("a.txt", b"a")], false);
        let len = z.len();
        // The directory offset points past the record.
        z[len - 6..len - 2].copy_from_slice(&(len as u32).to_le_bytes());
        assert_eq!(read(&z, &WIDE), Err(Refusal::NotZip));
    }

    #[test]
    fn entry_names_are_plain_file_names_at_the_root() {
        for bad in ["dir/a.txt", "dir\\a.txt", "../a.txt", "..", "C:a.txt", "/a.txt", ".hidden", "a b.txt", "a.txt ", "回声.wasm", "", "a/", "a.", "LICENSE.", &"a".repeat(MAX_NAME + 1)] {
            let z = write(&[(bad, b"x")], false);
            assert_eq!(read(&z, &WIDE), Err(Refusal::Name(bad.to_string())), "{bad:?}");
        }
        for ok in ["plugin.json", "echo.wasm", "LICENSE", "README.md", "a_b-c.1.png", &"a".repeat(MAX_NAME)] {
            assert!(is_plain_name(ok), "{ok:?}");
        }
    }

    #[test]
    fn names_windows_keeps_for_devices_are_refused_in_any_case_and_with_any_extension() {
        for bad in ["CON", "con", "Con.txt", "PRN", "aux.wasm", "NUL", "nul.tar.gz", "COM1", "com9.png", "LPT1", "lpt5.json", "COM0", "lpt0.txt"] {
            assert!(is_device_name(bad), "{bad:?}");
            let z = write(&[(bad, b"x")], false);
            assert_eq!(read(&z, &WIDE), Err(Refusal::Name(bad.to_string())), "{bad:?}");
        }
        for ok in ["console.txt", "conx", "co.n", "nul_x.txt", "com10", "com", "lpt", "comA.txt", "aux-1.wasm", "plugin.json", "printer.png", "x.con"] {
            assert!(!is_device_name(ok), "{ok:?}");
            assert!(read(&write(&[(ok, b"x")], false), &WIDE).is_ok(), "{ok:?}");
        }
    }

    #[test]
    fn a_local_header_that_differs_from_the_directory_is_refused() {
        // The offsets of the one entry `a.txt` (name 5 bytes), stored, at the start of the file.
        let z = write(&[("a.txt", b"hello")], false);
        assert!(read(&z, &WIDE).is_ok());
        let local = |at: usize, bytes: &[u8]| {
            let mut bad = z.clone();
            bad[at..at + bytes.len()].copy_from_slice(bytes);
            read(&bad, &WIDE)
        };
        let refused = Err(Refusal::Local("a.txt".into()));
        assert_eq!(local(LOCAL_LEN, b"b"), refused, "another name in the local header");
        assert_eq!(local(LOCAL_LEN, b"A"), refused, "the name in another case");
        assert_eq!(local(8, &DEFLATE.to_le_bytes()), refused, "another method");
        assert_eq!(local(6, &(1u16 << 1).to_le_bytes()), refused, "other flags");
        assert_eq!(local(14, &0u32.to_le_bytes()), refused, "another CRC-32 without a descriptor");
        assert_eq!(local(18, &4u32.to_le_bytes()), refused, "another compressed size without a descriptor");
        assert_eq!(local(22, &6u32.to_le_bytes()), refused, "another size without a descriptor");
        // A local name of another length: the data would be read from elsewhere.
        assert_eq!(local(26, &4u16.to_le_bytes()), refused);
        // The descriptor flag in both headers: the local CRC-32 and sizes are zeros, the directory's are used.
        let z = write_with(&[("a.txt", b"hello")], |_| DEFLATE, DESCRIPTOR, &[]);
        let mut zeroed = z.clone();
        zeroed[14..26].copy_from_slice(&[0; 12]);
        assert_eq!(read(&zeroed, &WIDE).unwrap()[0].data, b"hello");
        // With the descriptor flag the directory's CRC-32 still has to hold.
        let mut bad = zeroed.clone();
        let dir = bad.len() - EOCD_LEN - (CENTRAL_LEN + 5);
        bad[dir + 16] ^= 1;
        assert_eq!(read(&bad, &WIDE), Err(Refusal::Crc("a.txt".into())));
        // Zip64 in the local header only: its extra field, or its size markers (with a descriptor too).
        let z = write(&[("a.txt", b"hello")], false);
        let local_only = |extra: &[u8]| {
            // The local header rebuilt with `extra`, the directory left without it and its offset moved along.
            let mut out = z[..LOCAL_LEN].to_vec();
            out[28..30].copy_from_slice(&(extra.len() as u16).to_le_bytes());
            out.extend_from_slice(b"a.txt");
            out.extend_from_slice(extra);
            out.extend_from_slice(b"hello");
            let dir_at = out.len() as u32;
            let tail = &z[LOCAL_LEN + 5 + 5..];
            out.extend_from_slice(tail);
            let len = out.len();
            out[len - 6..len - 2].copy_from_slice(&dir_at.to_le_bytes());
            out
        };
        assert_eq!(read(&local_only(&[0x55, 0x54, 1, 0, 7]), &WIDE).unwrap()[0].data, b"hello", "another extra field in the local header is fine");
        assert_eq!(read(&local_only(&[1, 0, 16, 0, 5, 0, 0, 0, 0, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0]), &WIDE), Err(Refusal::Zip64), "the zip64 extra field in the local header");
        assert_eq!(read(&local_only(&[0x55, 0x54, 1, 0, 7, 1, 0, 0, 0]), &WIDE), Err(Refusal::Zip64), "after another field");
        let z = write_with(&[("a.txt", b"hello")], |_| STORED, DESCRIPTOR, &[]);
        let mut bad = z.clone();
        bad[18..22].copy_from_slice(&[0xFF; 4]);
        assert_eq!(read(&bad, &WIDE), Err(Refusal::Zip64), "a local compressed-size marker, with a descriptor");
        let mut bad = z.clone();
        bad[22..26].copy_from_slice(&[0xFF; 4]);
        assert_eq!(read(&bad, &WIDE), Err(Refusal::Zip64), "a local size marker, with a descriptor");
        let z = write_with(&[("a.txt", b"hello")], |_| DEFLATE, DESCRIPTOR, &[]);
        // The flag in the directory only: the flags differ.
        let mut bad = z.clone();
        bad[6..8].copy_from_slice(&0u16.to_le_bytes());
        assert_eq!(read(&bad, &WIDE), Err(Refusal::Local("a.txt".into())));
    }

    #[test]
    fn names_that_differ_only_in_case_are_a_repeat() {
        let z = write(&[("Plugin.json", b"{}"), ("plugin.json", b"{}")], false);
        assert_eq!(read(&z, &WIDE), Err(Refusal::Repeated("plugin.json".into())));
        let z = write(&[("a.txt", b"1"), ("a.txt", b"2")], false);
        assert_eq!(read(&z, &WIDE), Err(Refusal::Repeated("a.txt".into())));
    }

    #[test]
    fn too_many_entries_and_sizes_over_the_limits_are_refused() {
        let small = Limits { entries: 2, entry: 10, total: 15, ratio: 100 };
        let z = write(&[("a.txt", b"1"), ("b.txt", b"2"), ("c.txt", b"3")], false);
        assert_eq!(read(&z, &small), Err(Refusal::TooManyEntries));
        let z = write(&[("a.txt", &[0u8; 11])], false);
        assert_eq!(read(&z, &small), Err(Refusal::EntryTooLarge("a.txt".into())));
        let z = write(&[("a.txt", &[0u8; 10]), ("b.txt", &[0u8; 6])], false);
        assert_eq!(read(&z, &small), Err(Refusal::TotalTooLarge));
        let z = write(&[("a.txt", &[0u8; 10]), ("b.txt", &[0u8; 5])], false);
        assert!(read(&z, &small).is_ok(), "exactly at the limits");
    }

    #[test]
    fn an_entry_that_inflates_beyond_the_ratio_is_a_bomb() {
        // A megabyte of zeros deflates to a few hundred bytes: thousands to one.
        let zeros = vec![0u8; 1 << 20];
        let z = write(&[("zeros.bin", &zeros)], true);
        assert_eq!(read(&z, &WIDE), Err(Refusal::Ratio("zeros.bin".into())));
        assert!(read(&z, &Limits { ratio: 10_000, ..WIDE }).is_ok());
        // Stored entries have no ratio.
        let z = write(&[("zeros.bin", &zeros)], false);
        assert!(read(&z, &WIDE).is_ok());
    }

    /// `z` (one entry `a.txt`, at the start) with `bytes` written into the same field of both headers: the local
    /// one at `local`, the directory's at `central`, so the two still agree.
    fn both(z: &[u8], local: usize, central: usize, bytes: &[u8]) -> Vec<u8> {
        let mut bad = z.to_vec();
        let dir = bad.len() - EOCD_LEN - (CENTRAL_LEN + 5);
        bad[local..local + bytes.len()].copy_from_slice(bytes);
        bad[dir + central..dir + central + bytes.len()].copy_from_slice(bytes);
        bad
    }

    #[test]
    fn the_announced_size_and_the_crc_must_hold() {
        let z = write(&[("a.txt", b"hello world")], true);
        let entries = read(&z, &WIDE).unwrap();
        assert_eq!(entries[0].data, b"hello world");
        let dir = z.len() - EOCD_LEN - (CENTRAL_LEN + 5);
        // The CRC changed in both headers.
        let crc = u32_at(&z, dir + 16).unwrap() ^ 1;
        assert_eq!(read(&both(&z, 14, 16, &crc.to_le_bytes()), &WIDE), Err(Refusal::Crc("a.txt".into())));
        // The uncompressed size one short in both.
        let n = u32_at(&z, dir + 24).unwrap() - 1;
        assert_eq!(read(&both(&z, 22, 24, &n.to_le_bytes()), &WIDE), Err(Refusal::Data("a.txt".into())));
        // A stored entry whose data is shorter than both headers say.
        let z = write(&[("a.txt", b"hello")], false);
        assert_eq!(read(&both(&z, 22, 24, &6u32.to_le_bytes()), &WIDE), Err(Refusal::Data("a.txt".into())));
        // Stored bytes announced as deflated in both: garbage to inflate.
        assert_eq!(read(&both(&z, 8, 10, &DEFLATE.to_le_bytes()), &WIDE), Err(Refusal::Data("a.txt".into())));
    }

    #[test]
    fn encryption_other_methods_zip64_and_more_disks_are_refused() {
        let z = write_with(&[("a.txt", b"a")], |_| STORED, 1, &[]);
        assert_eq!(read(&z, &WIDE), Err(Refusal::Method("a.txt".into())));
        let z = write_with(&[("a.txt", b"a")], |_| STORED, 1 << 6, &[]);
        assert_eq!(read(&z, &WIDE), Err(Refusal::Method("a.txt".into())), "strong encryption");
        for m in [1u16, 6, 9, 12, 14, 93, 95, 98] {
            let z = write_with(&[("a.txt", b"a")], |_| m, 0, &[]);
            assert_eq!(read(&z, &WIDE), Err(Refusal::Method("a.txt".into())), "method {m}");
        }
        // A data descriptor flag alone is fine: the directory holds the sizes.
        let z = write_with(&[("a.txt", b"a")], |_| DEFLATE, 1 << 3, &[]);
        assert!(read(&z, &WIDE).is_ok());
        // The zip64 extra field.
        let z = write_with(&[("a.txt", b"a")], |_| STORED, 0, &[1, 0, 0, 0]);
        assert_eq!(read(&z, &WIDE), Err(Refusal::Zip64));
        // Another extra field is ignored.
        let z = write_with(&[("a.txt", b"a")], |_| STORED, 0, &[0x55, 0x54, 1, 0, 7]);
        assert!(read(&z, &WIDE).is_ok());
        // The zip64 markers in the record, and a second disk.
        let z = write(&[("a.txt", b"a")], false);
        let len = z.len();
        let mut bad = z.clone();
        bad[len - 14..len - 10].copy_from_slice(&[0xFF; 4]);
        assert_eq!(read(&bad, &WIDE), Err(Refusal::Zip64));
        let mut bad = z.clone();
        bad[len - 18] = 1;
        assert_eq!(read(&bad, &WIDE), Err(Refusal::Zip64), "disk 1");
        let mut bad = z.clone();
        bad[len - 12] = 2;
        assert_eq!(read(&bad, &WIDE), Err(Refusal::Zip64), "entries here differ from entries in all");
        // A marker in an entry's size.
        let mut bad = z.clone();
        let dir = len - EOCD_LEN - (CENTRAL_LEN + 5);
        bad[dir + 20..dir + 24].copy_from_slice(&[0xFF; 4]);
        assert_eq!(read(&bad, &WIDE), Err(Refusal::Zip64));
    }

    #[test]
    fn a_directory_that_does_not_line_up_is_a_bad_header() {
        let z = write(&[("a.txt", b"a"), ("b.txt", b"b")], false);
        let len = z.len();
        // The local offset of the second entry points into the first's data.
        let mut bad = z.clone();
        let dir2 = len - EOCD_LEN - (CENTRAL_LEN + 5);
        bad[dir2 + 42..dir2 + 46].copy_from_slice(&3u32.to_le_bytes());
        assert_eq!(read(&bad, &WIDE), Err(Refusal::Header));
        // The directory says one entry fewer than it holds: the walk ends before the directory does.
        let mut bad = z.clone();
        bad[len - 14..len - 12].copy_from_slice(&1u16.to_le_bytes());
        bad[len - 12..len - 10].copy_from_slice(&1u16.to_le_bytes());
        assert_eq!(read(&bad, &WIDE), Err(Refusal::Header));
        // The directory signature is damaged.
        let mut bad = z.clone();
        bad[dir2] = b'Q';
        assert_eq!(read(&bad, &WIDE), Err(Refusal::Header));
        // The local header signature is damaged.
        let mut bad = z.clone();
        bad[0] = b'Q';
        assert_eq!(read(&bad, &WIDE), Err(Refusal::Header));
    }

    // The tests below are this port's own, for what it does differently or ahead.

    #[test]
    fn the_ratio_is_judged_by_multiplication() {
        assert!(inflates_too_much(1_005, 10, 100), "100.5 to one");
        assert!(!inflates_too_much(1_000, 10, 100), "exactly 100 to one");
        assert!(inflates_too_much(1_001, 10, 100));
        assert!(!inflates_too_much(1, 0, 100) && inflates_too_much(101, 0, 100), "zero compressed bytes count as one");
        assert!(!inflates_too_much(u64::MAX, u64::MAX, 100), "no overflow");
    }

    /// A stream flushed but never finished: every byte is there, the final block is not. The installer's
    /// `miniz_oxide` refuses it, so `flate2` here must too.
    #[test]
    fn a_deflate_stream_without_its_end_is_refused_as_the_installer_does() {
        let mut c = flate2::Compress::new(flate2::Compression::new(6), false);
        let mut cut = vec![0u8; 256];
        c.compress(b"hello world", &mut cut, flate2::FlushCompress::Sync).unwrap();
        cut.truncate(c.total_out() as usize);
        assert_eq!(inflate(&cut, 11), None, "no final block");
        let mut whole = vec![0u8; 256];
        let mut c = flate2::Compress::new(flate2::Compression::new(6), false);
        c.compress(b"hello world", &mut whole, flate2::FlushCompress::Finish).unwrap();
        whole.truncate(c.total_out() as usize);
        assert_eq!(inflate(&whole, 11).as_deref(), Some(&b"hello world"[..]));
        assert_eq!(inflate(&whole, 10), None, "more than announced");
        assert_eq!(inflate(&whole, 12), None, "less than announced");
    }

    /// Regression: an archive whose classic record fits but which carries a zip64 end-of-central-directory record
    /// and locator (Python's `zipfile` with `ZIP_FILECOUNT_LIMIT = 1` and three entries) was read.
    #[test]
    fn a_zip64_end_record_or_locator_is_refused_though_the_classic_record_fits() {
        let entries: [(&str, &[u8]); 3] = [("a.txt", b"a"), ("b.txt", b"b"), ("c.txt", b"c")];
        let z = write(&entries, false);
        assert!(read(&z, &WIDE).is_ok());
        // Python's layout: the directory, then the zip64 record (56 bytes), the locator (20), the classic record.
        let eocd = z.len() - EOCD_LEN;
        let dir_at = u32_at(&z, eocd + 16).unwrap() as usize;
        let dir_size = u32_at(&z, eocd + 12).unwrap() as u64;
        let dir_end = eocd;
        let mut record = ZIP64_EOCD.to_vec();
        record.extend_from_slice(&44u64.to_le_bytes());
        record.extend_from_slice(&[45, 0, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        record.extend_from_slice(&3u64.to_le_bytes());
        record.extend_from_slice(&3u64.to_le_bytes());
        record.extend_from_slice(&dir_size.to_le_bytes());
        record.extend_from_slice(&(dir_at as u64).to_le_bytes());
        let mut locator = ZIP64_LOCATOR.to_vec();
        locator.extend_from_slice(&[0, 0, 0, 0]);
        locator.extend_from_slice(&(dir_end as u64).to_le_bytes());
        locator.extend_from_slice(&1u32.to_le_bytes());
        let mut both = z[..dir_end].to_vec();
        both.extend_from_slice(&record);
        both.extend_from_slice(&locator);
        both.extend_from_slice(&z[eocd..]);
        assert_eq!(read(&both, &WIDE), Err(Refusal::Zip64), "record and locator");
        let mut only_locator = z[..dir_end].to_vec();
        only_locator.extend_from_slice(&locator);
        only_locator.extend_from_slice(&z[eocd..]);
        assert_eq!(read(&only_locator, &WIDE), Err(Refusal::Zip64), "the locator alone");
        let mut only_record = z[..dir_end].to_vec();
        only_record.extend_from_slice(&record);
        only_record.extend_from_slice(&z[eocd..]);
        assert_eq!(read(&only_record, &WIDE), Err(Refusal::Zip64), "the record alone");
    }

    /// Regression: a plain archive whose last entry's comment is a locator signature and 16 more bytes, so that the
    /// 20 bytes before the end record looked like a zip64 locator, was refused. The locator counts only past the
    /// directory's end.
    #[test]
    fn a_comment_that_looks_like_a_locator_is_not_one() {
        let z = write(&[("a.txt", b"a")], false);
        let eocd = z.len() - EOCD_LEN;
        let dir_at = u32_at(&z, eocd + 16).unwrap() as usize;
        let mut comment = ZIP64_LOCATOR.to_vec();
        comment.extend_from_slice(&[b'a'; 16]);
        let mut with = z[..eocd].to_vec();
        with[dir_at + 32..dir_at + 34].copy_from_slice(&(comment.len() as u16).to_le_bytes());
        with.extend_from_slice(&comment);
        let mut record = z[eocd..].to_vec();
        let dir_size = u32_at(&record, 12).unwrap() + comment.len() as u32;
        record[12..16].copy_from_slice(&dir_size.to_le_bytes());
        with.extend_from_slice(&record);
        assert_eq!(&with[with.len() - EOCD_LEN - 20..with.len() - EOCD_LEN - 16], ZIP64_LOCATOR);
        assert_eq!(names(&read(&with, &WIDE).unwrap()), ["a.txt"]);
    }
}
