//! Archives made for the tests, byte by byte: the ones that are wrong nobody else would make.
#![allow(dead_code)]

use std::io::Write;

pub fn two(n: usize) -> [u8; 2] {
    (n as u16).to_le_bytes()
}

pub fn four(n: u64) -> [u8; 4] {
    (n as u32).to_le_bytes()
}

/// An entry of a ZIP. Its content is stored as it is, and may be claimed to be anything.
#[derive(Clone, Default)]
pub struct Zipped {
    pub name: Vec<u8>,
    pub flags: u16,
    pub content: Vec<u8>,
    /// Claimed, of the packed one and of what is in it.
    pub sizes: Option<(u32, u32)>,
    /// The date and the time of MS-DOS.
    pub time: (u16, u16),
    pub extra: Vec<u8>,
    /// Of which system the attributes are, and these.
    pub how: (u8, u32),
}

pub fn zipped(name: impl AsRef<[u8]>, content: impl AsRef<[u8]>) -> Zipped {
    Zipped {
        name: name.as_ref().to_vec(),
        content: content.as_ref().to_vec(),
        // 2024-05-06 07:08:10
        time: (44 << 9 | 5 << 5 | 6, 7 << 11 | 8 << 5 | 5),
        ..Zipped::default()
    }
}

impl Zipped {
    pub fn extra(mut self, id: u16, bytes: &[u8]) -> Zipped {
        self.extra.extend(id.to_le_bytes());
        self.extra.extend(two(bytes.len()));
        self.extra.extend(bytes);
        self
    }

    /// The name in Unicode besides, of `of`.
    pub fn unicode(self, of: &[u8], name: &str) -> Zipped {
        let mut bytes = vec![1];
        bytes.extend(crc32fast::hash(of).to_le_bytes());
        bytes.extend(name.as_bytes());
        self.extra(0x7075, &bytes)
    }

    fn sizes(&self) -> (u32, u32) {
        let long = self.content.len() as u32;
        self.sizes.unwrap_or((long, long))
    }

    fn local(&self) -> Vec<u8> {
        let mut all = b"PK\x03\x04\x14\0".to_vec();
        all.extend(self.flags.to_le_bytes());
        all.extend([0, 0]);
        all.extend(self.time.1.to_le_bytes());
        all.extend(self.time.0.to_le_bytes());
        all.extend(crc32fast::hash(&self.content).to_le_bytes());
        all.extend(self.sizes().0.to_le_bytes());
        all.extend(self.sizes().1.to_le_bytes());
        all.extend(two(self.name.len()));
        all.extend([0, 0]);
        all.extend(&self.name);
        all.extend(&self.content);
        all
    }

    pub fn central(&self, at: usize) -> Vec<u8> {
        let mut all = vec![b'P', b'K', 1, 2, 0x3F, self.how.0, 0x14, 0];
        all.extend(self.flags.to_le_bytes());
        all.extend([0, 0]);
        all.extend(self.time.1.to_le_bytes());
        all.extend(self.time.0.to_le_bytes());
        all.extend(crc32fast::hash(&self.content).to_le_bytes());
        all.extend(self.sizes().0.to_le_bytes());
        all.extend(self.sizes().1.to_le_bytes());
        all.extend(two(self.name.len()));
        all.extend(two(self.extra.len()));
        all.extend([0; 6]);
        all.extend(self.how.1.to_le_bytes());
        all.extend(four(at as u64));
        all.extend(&self.name);
        all.extend(&self.extra);
        all
    }
}

/// What comes before the end of a ZIP: the files, and where the index is with how long it is.
pub fn body(entries: &[Zipped]) -> (Vec<u8>, usize, usize) {
    let (mut all, mut index) = (Vec::new(), Vec::new());
    for entry in entries {
        index.extend(entry.central(all.len()));
        all.extend(entry.local());
    }
    let from = all.len();
    all.extend(&index);
    (all, from, index.len())
}

/// The end, of so many entries. `part` is the number of this part, and that of the one the index begins in.
pub fn end(count: usize, size: usize, from: usize, part: (usize, usize)) -> Vec<u8> {
    let mut end = b"PK\x05\x06".to_vec();
    end.extend(two(part.0));
    end.extend(two(part.1));
    end.extend(two(count));
    end.extend(two(count));
    end.extend(four(size as u64));
    end.extend(four(from as u64));
    end.extend([0, 0]);
    end
}

pub fn zip(entries: &[Zipped]) -> Vec<u8> {
    let (mut all, from, size) = body(entries);
    all.extend(end(entries.len(), size, from, (0, 0)));
    all
}

/// The same with the numbers of ZIP64, and `cipher` as what the index is encrypted with.
pub fn large_zip(entries: &[Zipped], cipher: Option<u16>) -> Vec<u8> {
    let (mut all, from, size) = body(entries);
    let at = all.len() as u64;
    all.extend(b"PK\x06\x06");
    all.extend(if cipher.is_some() { 72_u64 } else { 44 }.to_le_bytes());
    all.extend([0x3E, 0, 0x3E, 0]);
    all.extend([0; 8]);
    for n in [entries.len(), entries.len(), size, from] {
        all.extend((n as u64).to_le_bytes());
    }
    if let Some(cipher) = cipher {
        all.extend([0; 18]);
        all.extend(cipher.to_le_bytes());
        all.extend([0; 8]);
    }
    all.extend(b"PK\x06\x07\0\0\0\0");
    all.extend(at.to_le_bytes());
    all.extend([1, 0, 0, 0]);
    all.extend(end(
        0xFFFF,
        u32::MAX as usize,
        u32::MAX as usize,
        (0xFFFF, 0xFFFF),
    ));
    all
}

/// A header with these, whose sum is right.
pub fn header(name: &[u8], kind: u8, size: &[u8; 12], target: &[u8]) -> [u8; 512] {
    let mut block = [0; 512];
    block[..name.len()].copy_from_slice(name);
    block[100..108].copy_from_slice(b"0000644\0");
    block[124..136].copy_from_slice(size);
    // 2024-05-06 07:08:10 of the world's time.
    block[136..148].copy_from_slice(b"14616100732\0");
    block[156] = kind;
    block[157..157 + target.len()].copy_from_slice(target);
    block[257..265].copy_from_slice(b"ustar\x0000");
    sum(block)
}

/// With the sum it has to have.
pub fn sum(mut block: [u8; 512]) -> [u8; 512] {
    block[148..156].fill(b' ');
    let sum: u32 = block.iter().map(|b| u32::from(*b)).sum();
    block[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    block
}

pub fn octal(n: u64) -> [u8; 12] {
    format!("{n:011o}\0").as_bytes().try_into().unwrap()
}

/// As GNU writes one that is too long for that, or less than 0.
pub fn binary(n: i64) -> [u8; 12] {
    let mut field = [if n < 0 { 0xFF } else { 0 }; 12];
    field[4..].copy_from_slice(&n.to_be_bytes());
    field[0] |= 0x80;
    field
}

/// One entry of a TAR with its content.
pub fn tarred(name: impl AsRef<[u8]>, kind: u8, content: impl AsRef<[u8]>) -> Vec<u8> {
    let content = content.as_ref();
    let mut all = header(name.as_ref(), kind, &octal(content.len() as u64), b"").to_vec();
    all.extend(content);
    all.resize(all.len().next_multiple_of(512), 0);
    all
}

pub fn record(word: &str, value: impl AsRef<[u8]>) -> Vec<u8> {
    let rest = [b" ", word.as_bytes(), b"=", value.as_ref(), b"\n"].concat();
    let mut long = rest.len();
    while long != rest.len() + long.to_string().len() {
        long = rest.len() + long.to_string().len();
    }
    [long.to_string().as_bytes(), &rest].concat()
}

/// With the two empty blocks at the end.
pub fn tar(entries: &[Vec<u8>]) -> Vec<u8> {
    let mut all = entries.concat();
    all.resize(all.len() + 1_024, 0);
    all
}

pub fn gz(bytes: &[u8], name: Option<&[u8]>, time: u32) -> Vec<u8> {
    let mut made = flate2::GzBuilder::new().mtime(time);
    if let Some(name) = name {
        made = made.filename(name);
    }
    let mut to = made.write(Vec::new(), flate2::Compression::fast());
    to.write_all(bytes).unwrap();
    to.finish().unwrap()
}
