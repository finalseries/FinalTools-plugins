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

/// A number as a 7z has it, as short as it can be.
pub fn number(n: u64) -> Vec<u8> {
    let more = (0..8).find(|more| n >> (7 * more + 7) == 0).unwrap_or(8);
    let low = &n.to_le_bytes()[..more as usize];
    let first = !(0xFF_u32 >> more) as u8;
    let high = if more < 8 { (n >> (8 * more)) as u8 } else { 0 };
    [&[first | high], low].concat()
}

pub fn numbers(all: impl IntoIterator<Item = u64>) -> Vec<u8> {
    all.into_iter().flat_map(number).collect()
}

/// The first is the highest one of a byte.
pub fn bits(all: &[bool]) -> Vec<u8> {
    let byte = |some: &[bool]| (0..8).fold(0, |b, n| b << 1 | u8::from(some.get(n) == Some(&true)));
    all.chunks(8).map(byte).collect()
}

/// Something of all files, with how long that is.
pub fn column(what: u8, bytes: &[u8]) -> Vec<u8> {
    [&[what], &*number(bytes.len() as u64), bytes].concat()
}

/// A file of a 7z. Its content is only counted.
#[derive(Clone, Default)]
pub struct Seven {
    pub name: String,
    /// None for a folder.
    pub size: Option<u64>,
    /// So many of 100 nanoseconds since 1601.
    pub time: Option<u64>,
    pub attributes: Option<u32>,
}

pub fn seven(name: &str, size: Option<u64>) -> Seven {
    Seven {
        name: name.to_owned(),
        size,
        ..Seven::default()
    }
}

pub fn names(all: &[Seven]) -> Vec<u8> {
    let units = |one: &Seven| one.name.encode_utf16().chain([0]).collect::<Vec<_>>();
    let units = all.iter().flat_map(units);
    let mut bytes = vec![0];
    bytes.extend(units.flat_map(u16::to_le_bytes));
    column(0x11, &bytes)
}

/// The columns of these files, and the end of all of the index.
pub fn columns(all: &[Seven]) -> Vec<u8> {
    let mut index = [&[5][..], &number(all.len() as u64)].concat();
    let empty: Vec<_> = all.iter().map(|one| one.size.unwrap_or(0) == 0).collect();
    if empty.contains(&true) {
        index.extend(column(0x0E, &bits(&empty)));
        let empty = all.iter().filter(|one| one.size.unwrap_or(0) == 0);
        let files: Vec<_> = empty.map(|one| one.size.is_some()).collect();
        index.extend(column(0x0F, &bits(&files)));
    }
    // What is there to have the next one begin at an even place.
    index.extend(column(0x19, &[0; 3]));
    index.extend(names(all));
    let which = |has: &dyn Fn(&Seven) -> bool| {
        let which: Vec<_> = all.iter().map(has).collect();
        if which.contains(&false) {
            [vec![0], bits(&which), vec![0]].concat()
        } else {
            vec![1, 0]
        }
    };
    let mut times = which(&|one| one.time.is_some());
    times.extend(
        all.iter()
            .filter_map(|one| one.time)
            .flat_map(u64::to_le_bytes),
    );
    index.extend(column(0x14, &times));
    let mut attributes = which(&|one| one.attributes.is_some());
    let has = all.iter().filter_map(|one| one.attributes);
    attributes.extend(has.flat_map(u32::to_le_bytes));
    index.extend(column(0x15, &attributes));
    index.extend([0, 0]);
    index
}

/// The one coder of a group.
pub const STORED: &[u8] = &[1, 1, 0];
pub const DEFLATE: &[u8] = &[1, 3, 4, 1, 8];
/// Encrypted, and then packed: what comes out of the first goes into the other.
pub const LOCKED: &[u8] = &[
    2, 0x24, 6, 0xF1, 7, 1, 2, 0x13, 0, 0x23, 3, 1, 1, 5, 0x5D, 0, 0, 1, 0, 1, 0,
];

/// A group: its coders, how much of the archive it is, what comes out of each coder, and the files in it.
pub type Together<'a> = (&'a [u8], u64, &'a [u64], &'a [u64]);

/// What is packed, up to the end of it.
pub fn streams(groups: &[Together]) -> Vec<u8> {
    let count = number(groups.len() as u64);
    let each = |of: &dyn Fn(&Together) -> Vec<u8>| groups.iter().flat_map(of).collect::<Vec<_>>();
    let parts = each(&|g| numbers(g.3.iter().rev().skip(1).rev().copied()));
    [
        &[6, 0][..],
        &count,
        &[9],
        &each(&|g| number(g.1)),
        &[0, 7, 11],
        &count,
        &[0],
        &each(&|g| g.0.to_vec()),
        &[12],
        &each(&|g| numbers(g.2.iter().copied())),
        &[0, 8, 13],
        &each(&|g| number(g.3.len() as u64)),
        &[9],
        &parts,
        &[0, 0],
    ]
    .concat()
}

/// All of the index of these, stored one by one.
pub fn seven_index(all: &[Seven]) -> Vec<u8> {
    let sizes: Vec<_> = all
        .iter()
        .filter_map(|one| one.size.filter(|n| *n > 0))
        .collect();
    let mut groups: Vec<Together> = Vec::new();
    for size in &sizes {
        let one = std::slice::from_ref(size);
        groups.push((STORED, *size, one, one));
    }
    [&[1, 4][..], &streams(&groups), &columns(all)].concat()
}

/// With the front of a 7z: `packed` comes behind that, and then the index.
pub fn with_front(packed: &[u8], index: &[u8]) -> Vec<u8> {
    let mut rest = (packed.len() as u64).to_le_bytes().to_vec();
    rest.extend((index.len() as u64).to_le_bytes());
    rest.extend(crc32fast::hash(index).to_le_bytes());
    let sum = crc32fast::hash(&rest).to_le_bytes();
    [b"7z\xBC\xAF\x27\x1C\0\x04", &sum[..], &rest, packed, index].concat()
}

/// Where the sum of an index is written down that is packed.
#[derive(Clone, Copy, PartialEq)]
pub enum Sum {
    Group(u32),
    /// As that of the only file in the group.
    File(u32),
    /// Of what is packed, before it is unpacked.
    Packed(u32),
}

/// The index says where another one is, of so many bytes and this sum, and how to unpack it.
pub fn packed_index(coder: &[u8], packed: &[u8], size: u64, sum: u32) -> Vec<u8> {
    packed_index_so(coder, packed, size, Sum::Group(sum))
}

pub fn packed_index_so(coder: &[u8], packed: &[u8], size: u64, sum: Sum) -> Vec<u8> {
    let of = |sum: u32| [&[10, 1][..], &sum.to_le_bytes()].concat();
    let (mut before, mut group, mut file) = (vec![], vec![], vec![]);
    match sum {
        Sum::Group(sum) => group = of(sum),
        Sum::File(sum) => file = [&[8][..], &of(sum), &[0]].concat(),
        Sum::Packed(sum) => before = of(sum),
    }
    let index = [
        &[0x17, 6, 0, 1, 9][..],
        &number(packed.len() as u64),
        &before,
        &[0, 7, 11, 1, 0],
        coder,
        &[12],
        // One for each coder.
        &number(size).repeat(coder[0].into()),
        &group,
        &[0],
        &file,
        &[0],
    ];
    with_front(packed, &index.concat())
}

fn options(back: u32) -> lzma_rust2::LzmaOptions {
    let mut options = lzma_rust2::LzmaOptions::with_preset(0);
    options.dict_size = back;
    options
}

/// The coder and what it made of it, with the way back that is claimed.
pub fn lzma(bytes: &[u8], back: u32) -> (Vec<u8>, Vec<u8>) {
    let options = options(1 << 16);
    let mut to = lzma_rust2::LzmaWriter::new_no_header(Vec::new(), &options, false).unwrap();
    to.write_all(bytes).unwrap();
    let mut coder = vec![1, 0x23, 3, 1, 1, 5, options.get_props()];
    coder.extend(back.to_le_bytes());
    (coder, to.finish().unwrap())
}

pub fn lzma2(bytes: &[u8], back: u8) -> (Vec<u8>, Vec<u8>) {
    let options = lzma_rust2::Lzma2Options {
        lzma_options: options(1 << 16),
        ..Default::default()
    };
    let mut to = lzma_rust2::Lzma2Writer::new(Vec::new(), options);
    to.write_all(bytes).unwrap();
    (vec![1, 0x21, 0x21, 1, back], to.finish().unwrap())
}

/// All of a 7z whose index is packed with LZMA, as most are.
pub fn seven_of(index: &[u8]) -> Vec<u8> {
    let (coder, packed) = lzma(index, 1 << 16);
    packed_index(&coder, &packed, index.len() as u64, crc32fast::hash(index))
}
