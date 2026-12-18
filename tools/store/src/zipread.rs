//! The package reader FinalTools installs with, so that what `ft-store` accepts is exactly what FinalTools
//! accepts. Ported from the FinalTools repository, `crates/ft-plugin-store/src/zip.rs` at commit
//! `10f78c2cb36ede17e2f05ea6ed5562fd4cc686f2` (branch `yohaneowob/plugin-store`, 2026-12-19), with `flate2`
//! inflating instead of `miniz_oxide` (the same algorithm; `flate2` is already this tool's dependency). One check
//! is ahead of that commit: the local headers are refused for zip64 (the extra field `0x0001`, or a size of
//! `0xFFFFFFFF`) as the directory is; the installer gets the same fix through FinalTools #60. When that file
//! changes, port it again and update this note.
//!
//! A zip is read from its central directory with every limit the host wants and nothing the host does not need.
//! Entries are plain file names at the root; the methods are stored (0) and deflate (8); encryption, zip64,
//! multi-volume archives and every other method are refused. Sizes and the CRC-32 come from the central directory
//! alone (a data descriptor, if a writer left one, is not read), the inflated bytes must come to exactly the size
//! announced, and the CRC-32 must match. The layout followed is PKWARE's APPNOTE as read on 2026-12-19: the
//! end-of-central-directory record (`PK\x05\x06`) closes the file with a comment of up to 65,535 bytes after it,
//! each central-directory header (`PK\x01\x02`) names a local header (`PK\x03\x04`) whose own name and extra fields
//! are skipped to reach the data.

use std::fmt;

/// What the reader refuses to go past.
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
/// A name's longest form.
pub const MAX_NAME: usize = 128;

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(at)?, *b.get(at + 1)?]))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes([*b.get(at)?, *b.get(at + 1)?, *b.get(at + 2)?, *b.get(at + 3)?]))
}

/// A plain file name at the root: 1 to 128 bytes of ASCII letters, digits, `.`, `_` and `-`, not starting with `.`.
/// Nothing with a separator, a drive, `..` or a space passes.
pub fn is_plain_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_NAME && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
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
        let l_compressed = u32_at(bytes, local_at + 18).ok_or(Refusal::Header)?;
        let l_uncompressed = u32_at(bytes, local_at + 22).ok_or(Refusal::Header)?;
        let l_name = usize::from(u16_at(bytes, local_at + 26).ok_or(Refusal::Header)?);
        let l_extra = usize::from(u16_at(bytes, local_at + 28).ok_or(Refusal::Header)?);
        let data_at = local_at + LOCAL_LEN + l_name + l_extra;
        if data_at > dir_at {
            return Err(Refusal::Header);
        }
        // The local header is checked for zip64 as the directory is: a writer may mark it in one place only.
        let l_extra_at = local_at + LOCAL_LEN + l_name;
        if l_compressed == 0xFFFF_FFFF || l_uncompressed == 0xFFFF_FFFF || has_zip64_extra(&bytes[l_extra_at..data_at]) {
            return Err(Refusal::Zip64);
        }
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

/// CRC-32 (IEEE 802.3, the polynomial zip uses, reflected `0xEDB88320`), by table.
pub fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (n, entry) in table.iter_mut().enumerate() {
        let mut c = n as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *entry = c;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = table[((crc ^ u32::from(b)) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

/// Writes an archive of `entries` by hand, for the tests: the method chosen per entry, flag bits set on every entry
/// and an extra field on every entry. Names are taken as given, so a test can write what the reader must refuse.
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

    fn write(entries: &[(&str, &[u8])], deflate: bool) -> Vec<u8> {
        write_with(entries, |_| if deflate { DEFLATE } else { STORED }, 0, &[])
    }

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
        let mut z = write(&[("a.txt", b"a")], false);
        let len = z.len();
        z[len - 2..].copy_from_slice(&5u16.to_le_bytes());
        z.extend_from_slice(b"hello");
        assert_eq!(names(&read(&z, &WIDE).unwrap()), ["a.txt"], "a comment after the record is allowed");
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
    fn names_that_differ_only_in_case_are_a_repeat() {
        let z = write(&[("Plugin.json", b"{}"), ("plugin.json", b"{}")], false);
        assert_eq!(read(&z, &WIDE), Err(Refusal::Repeated("plugin.json".into())));
        let z = write(&[("a.txt", b"1"), ("a.txt", b"2")], false);
        assert_eq!(read(&z, &WIDE), Err(Refusal::Repeated("a.txt".into())), "the very same name twice");
        for bad in ["dir/a.txt", "dir\\a.txt", "../a.txt", "..", ".hidden", "a b.txt", "回声.wasm", "", &"a".repeat(MAX_NAME + 1)] {
            assert_eq!(read(&write(&[(bad, b"x")], false), &WIDE), Err(Refusal::Name(bad.to_string())), "{bad:?}");
        }
    }

    /// Regression: only the central directory was looked at, so a zip whose local headers alone carry the zip64
    /// extra field (Python's `zipfile` with `force_zip64=True`) or the 0xFFFFFFFF size markers was read.
    #[test]
    fn zip64_in_the_local_header_alone_is_refused() {
        let zip64 = [0x01, 0x00, 16, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0];
        let z = write_split(&[("LICENSE", b"MIT")], |_| STORED, 0, &zip64, &[]);
        assert_eq!(read(&z, &WIDE), Err(Refusal::Zip64), "the zip64 extra field in the local header");
        let other_then_zip64: Vec<u8> = [0x55, 0x54, 1, 0, 7].iter().chain(zip64.iter()).copied().collect();
        let z = write_split(&[("LICENSE", b"MIT")], |_| STORED, 0, &other_then_zip64, &[]);
        assert_eq!(read(&z, &WIDE), Err(Refusal::Zip64), "after another field");
        let z = write_split(&[("LICENSE", b"MIT")], |_| STORED, 0, &[0x55, 0x54, 1, 0, 7], &[]);
        assert!(read(&z, &WIDE).is_ok(), "another local extra field is fine");
        // The size markers in the local header.
        for at in [18, 22] {
            let mut z = write(&[("LICENSE", b"MIT")], false);
            z[at..at + 4].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
            assert_eq!(read(&z, &WIDE), Err(Refusal::Zip64), "marker at local offset {at}");
        }
    }

    #[test]
    fn the_ratio_is_judged_by_multiplication() {
        assert!(inflates_too_much(1_005, 10, 100), "100.5 to one");
        assert!(!inflates_too_much(1_000, 10, 100), "exactly 100 to one");
        assert!(inflates_too_much(1_001, 10, 100));
        assert!(!inflates_too_much(1, 0, 100) && inflates_too_much(101, 0, 100), "zero compressed bytes count as one");
        assert!(!inflates_too_much(u64::MAX, u64::MAX, 100), "no overflow");
        let zeros = vec![0u8; 1 << 20];
        let z = write(&[("zeros.bin", &zeros)], true);
        assert_eq!(read(&z, &WIDE), Err(Refusal::Ratio("zeros.bin".into())));
        assert!(read(&z, &Limits { ratio: 10_000, ..WIDE }).is_ok());
        assert!(read(&write(&[("zeros.bin", &zeros)], false), &WIDE).is_ok(), "stored entries have no ratio");
    }

    #[test]
    fn the_announced_size_and_the_crc_must_hold() {
        let z = write(&[("a.txt", b"hello world")], true);
        assert_eq!(read(&z, &WIDE).unwrap()[0].data, b"hello world");
        let dir = z.len() - EOCD_LEN - (CENTRAL_LEN + 5);
        let mut bad = z.clone();
        bad[dir + 16] ^= 1;
        assert_eq!(read(&bad, &WIDE), Err(Refusal::Crc("a.txt".into())));
        let mut bad = z.clone();
        let n = u32_at(&bad, dir + 24).unwrap() - 1;
        bad[dir + 24..dir + 28].copy_from_slice(&n.to_le_bytes());
        assert_eq!(read(&bad, &WIDE), Err(Refusal::Data("a.txt".into())), "one byte short of the announcement");
        let mut bad = z.clone();
        let n = u32_at(&bad, dir + 24).unwrap() + 1;
        bad[dir + 24..dir + 28].copy_from_slice(&n.to_le_bytes());
        assert_eq!(read(&bad, &WIDE), Err(Refusal::Data("a.txt".into())), "one byte over");
        let z = write(&[("a.txt", b"hello")], false);
        let dir = z.len() - EOCD_LEN - (CENTRAL_LEN + 5);
        let mut bad = z.clone();
        bad[dir + 10] = DEFLATE as u8;
        assert_eq!(read(&bad, &WIDE), Err(Refusal::Data("a.txt".into())), "garbage as deflate");
        // A stream flushed but never finished: every byte is there, the final block is not. The host's inflater
        // refuses it, so this one does too.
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

    #[test]
    fn encryption_other_methods_zip64_and_more_disks_are_refused() {
        let z = write_with(&[("a.txt", b"a")], |_| STORED, 1, &[]);
        assert_eq!(read(&z, &WIDE), Err(Refusal::Method("a.txt".into())));
        for m in [1u16, 6, 9, 12, 14, 93, 95, 98] {
            let z = write_with(&[("a.txt", b"a")], |_| m, 0, &[]);
            assert_eq!(read(&z, &WIDE), Err(Refusal::Method("a.txt".into())), "method {m}");
        }
        let z = write_with(&[("a.txt", b"a")], |_| DEFLATE, 1 << 3, &[]);
        assert!(read(&z, &WIDE).is_ok(), "a data descriptor flag alone is fine: the directory holds the sizes");
        let z = write_with(&[("a.txt", b"a")], |_| STORED, 0, &[1, 0, 0, 0]);
        assert_eq!(read(&z, &WIDE), Err(Refusal::Zip64), "the zip64 extra field, even empty");
        let z = write_with(&[("a.txt", b"a")], |_| STORED, 0, &[0x55, 0x54, 1, 0, 7, 1, 0, 8, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(read(&z, &WIDE), Err(Refusal::Zip64), "the zip64 field after another field");
        let z = write_with(&[("a.txt", b"a")], |_| STORED, 0, &[0x55, 0x54, 1, 0, 7]);
        assert!(read(&z, &WIDE).is_ok(), "another extra field is ignored");
        let z = write(&[("a.txt", b"a")], false);
        let len = z.len();
        let mut bad = z.clone();
        bad[len - 14..len - 10].copy_from_slice(&[0xFF; 4]);
        assert_eq!(read(&bad, &WIDE), Err(Refusal::Zip64), "zip64 markers in the record");
        let mut bad = z.clone();
        bad[len - 18] = 1;
        assert_eq!(read(&bad, &WIDE), Err(Refusal::Zip64), "disk 1");
        let mut bad = z.clone();
        bad[len - 12] = 2;
        assert_eq!(read(&bad, &WIDE), Err(Refusal::Zip64), "entries here differ from entries in all");
        let mut bad = z.clone();
        let dir = len - EOCD_LEN - (CENTRAL_LEN + 5);
        bad[dir + 20..dir + 24].copy_from_slice(&[0xFF; 4]);
        assert_eq!(read(&bad, &WIDE), Err(Refusal::Zip64), "a marker in an entry's size");
    }

    #[test]
    fn a_directory_that_does_not_line_up_is_a_bad_header() {
        let z = write(&[("a.txt", b"a"), ("b.txt", b"b")], false);
        let len = z.len();
        let mut bad = z.clone();
        let dir2 = len - EOCD_LEN - (CENTRAL_LEN + 5);
        bad[dir2 + 42..dir2 + 46].copy_from_slice(&3u32.to_le_bytes());
        assert_eq!(read(&bad, &WIDE), Err(Refusal::Header));
        let mut bad = z.clone();
        bad[len - 14..len - 12].copy_from_slice(&1u16.to_le_bytes());
        bad[len - 12..len - 10].copy_from_slice(&1u16.to_le_bytes());
        assert_eq!(read(&bad, &WIDE), Err(Refusal::Header));
        assert_eq!(read(b"", &WIDE), Err(Refusal::NotZip));
        assert_eq!(read(&[0u8; 100], &WIDE), Err(Refusal::NotZip));
    }
}
