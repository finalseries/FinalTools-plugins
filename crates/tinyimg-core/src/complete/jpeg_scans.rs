//! Whether a JPEG is whole, down to its entropy-coded data, without computing a pixel. The decoder this crate
//! uses runs in its lenient mode (the `image` crate sets it so) and fills in whatever a scan lacks, so a file cut
//! off in a scan and closed with an `EOI` decodes to a picture whose lower part is grey. Here every scan's Huffman
//! codes are read through, block by block, by the decoding procedures of T.81:
//!
//! - the segments from `SOI` lie inside the file, one frame (baseline, extended or progressive Huffman; the
//!   lossless, hierarchical and arithmetic processes are refused) comes before the scans, and `EOI` ends the file;
//! - each scan's data holds every block the scan covers: running out of data before the last block, a code that
//!   is not in its table, a symbol of size 0 other than EOB and ZRL in a sequential scan, a DC category over 11 or
//!   an AC size over 10, a run past the end of a block, or a restart marker missing or out of order, is a failure;
//! - every restart interval, and every scan, ends with its last byte padded with 1-bits and then its marker, no
//!   byte between; no restart marker follows a scan's last interval or stands between segments, outside a scan;
//! - in a progressive file a component's first DC scan comes before its AC scans, and an end-of-band run stays in
//!   its restart interval and its scan;
//! - by `EOI` every coefficient of every component has been sent and, in a progressive file, refined down to its
//!   last bit (bit position 0), each scan in an order the progression allows.
//!
//! What a structure cannot show is not looked for: a file whose codes are all well formed but whose content is
//! wrong (bytes changed, or taken out where the codes fall back into step) passes. The answers checked come from
//! Tinify over HTTPS and never replace the original, and what a cut-off or short transfer leaves is refused.
//!
//! Written from ITU-T T.81 (the JPEG standard) alone; no other implementation's source code was consulted.
//! The syntax of markers, segments and byte stuffing is Annex B; Huffman tables are Annex C, decoded with the
//! tables of F.2.2.3 (MAXCODE, VALPTR); the order of blocks in a scan, interleaved or not, is A.2; the sequential
//! process's coefficients are F.2.2.1 and F.2.2.2; the progressive process's spectral selection and successive
//! approximation are G.1.1 for which scans may follow which, G.1.2.1 for DC, G.1.2.2 for first AC scans and
//! G.1.2.3 for AC refinement; the end of a segment is F.1.2.3 (byte stuffing and the 1-bit padding before a marker)
//! with B.1.1.2 (fill bytes before a marker).

use crate::{MAX_PIXELS, MAX_SIDE};

type Check<T> = Result<T, &'static str>;

const CUT: &str = "JPEG cut off";
const SHORT: &str = "JPEG scan data runs short of its blocks";
const BAD_CODE: &str = "JPEG scan data holds a code its table lacks";
const OVERRUN: &str = "JPEG scan data runs past the end of a block";
const NO_TABLE: &str = "JPEG scan uses a Huffman table not defined";
const EXTRA: &str = "JPEG scan data has bytes left before a marker";
const EOB_RUN: &str = "JPEG end-of-band run past its restart interval or scan";

pub(super) fn check(bytes: &[u8]) -> Check<()> {
    let n = bytes.len();
    let mut at = 2;
    let mut frame: Option<Frame> = None;
    let mut dc: [Option<Huffman>; 4] = Default::default();
    let mut ac: [Option<Huffman>; 4] = Default::default();
    let mut restart = 0usize;
    loop {
        if *bytes.get(at).ok_or(CUT)? != 0xFF {
            return Err("JPEG segment does not start with a marker");
        }
        // Fill bytes before a marker are allowed.
        while bytes.get(at + 1) == Some(&0xFF) {
            at += 1;
        }
        let marker = *bytes.get(at + 1).ok_or(CUT)?;
        at += 2;
        match marker {
            0xD9 => {
                if at != n {
                    return Err("bytes after EOI");
                }
                let frame = frame.ok_or("JPEG without a frame")?;
                if frame
                    .components
                    .iter()
                    .any(|c| c.known.iter().any(|&k| k != Some(0)))
                {
                    return Err("JPEG ends before all its scans");
                }
                return Ok(());
            }
            0xD8 => return Err("a second SOI"),
            // B.2.1: a restart marker stands only between the restart intervals of a scan's data, where the scan
            // reads it; one between segments is not part of any scan.
            0xD0..=0xD7 => return Err("a JPEG restart marker outside a scan"),
            // TEM, a marker on its own with no segment (B.1.1.3).
            0x01 => continue,
            _ => {}
        }
        let len = usize::from(u16::from_be_bytes([
            *bytes.get(at).ok_or(CUT)?,
            *bytes.get(at + 1).ok_or(CUT)?,
        ]));
        if len < 2 {
            return Err("JPEG segment length under 2");
        }
        let end = at.checked_add(len).filter(|&e| e <= n).ok_or(CUT)?;
        let segment = &bytes[at + 2..end];
        at = end;
        match marker {
            0xC0..=0xC2 => {
                if frame.is_some() {
                    return Err("a second JPEG frame");
                }
                frame = Some(Frame::parse(segment, marker == 0xC2)?);
            }
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF | 0xCC => {
                return Err("a lossless, hierarchical or arithmetic-coded JPEG");
            }
            0xC4 => define_tables(segment, &mut dc, &mut ac)?,
            0xDD => {
                let [hi, lo] = segment else {
                    return Err("JPEG restart interval of a wrong length");
                };
                restart = usize::from(u16::from_be_bytes([*hi, *lo]));
            }
            0xDC => return Err("a JPEG whose height comes after its first scan (DNL)"),
            0xDA => {
                let frame = frame.as_mut().ok_or("JPEG scan before its frame")?;
                // Entropy-coded data runs to the next marker that is not a stuffed zero or a restart.
                let start = at;
                loop {
                    match (bytes.get(at), bytes.get(at + 1)) {
                        (Some(0xFF), Some(0x00 | 0xD0..=0xD7)) => at += 2,
                        (Some(0xFF), Some(0xFF)) => at += 1,
                        (Some(0xFF), Some(_)) => break,
                        (Some(_), _) => at += 1,
                        (None, _) => return Err(CUT),
                    }
                }
                scan(frame, segment, &bytes[start..at], &dc, &ac, restart)?;
            }
            _ => {}
        }
    }
}

struct Component {
    id: u8,
    h: usize,
    v: usize,
    /// The component's own blocks across and down, which a scan of it alone covers.
    across: usize,
    down: usize,
    /// Blocks across in the store, which is padded to whole MCUs.
    stride: usize,
    /// Per coefficient (in zig-zag order), the lowest bit position sent so far; `None` before its first scan.
    known: [Option<u8>; 64],
    /// Per block of a progressive frame, its AC coefficients (bit `k` for zig-zag position `k`) found non-zero so
    /// far, which decide where a refinement scan carries correction bits.
    nonzero: Vec<u64>,
}

struct Frame {
    progressive: bool,
    components: Vec<Component>,
    mcus_across: usize,
    mcus_down: usize,
}

impl Frame {
    fn parse(s: &[u8], progressive: bool) -> Check<Frame> {
        let [precision, h1, h0, w1, w0, count, rest @ ..] = s else {
            return Err("JPEG frame header cut short");
        };
        if *precision != 8 {
            return Err("a JPEG of other than 8-bit samples");
        }
        let (height, width) = (
            u32::from(u16::from_be_bytes([*h1, *h0])),
            u32::from(u16::from_be_bytes([*w1, *w0])),
        );
        if height == 0 || width == 0 {
            return Err("a JPEG without a height or width in its frame");
        }
        if width > MAX_SIDE
            || height > MAX_SIDE
            || u64::from(width) * u64::from(height) > MAX_PIXELS
        {
            return Err("a JPEG over the size limits");
        }
        let count = usize::from(*count);
        if !(1..=4).contains(&count) || rest.len() != count * 3 {
            return Err("JPEG frame header of a wrong length");
        }
        let mut sampling = Vec::with_capacity(count);
        for c in rest.as_chunks::<3>().0 {
            let (h, v) = (usize::from(c[1] >> 4), usize::from(c[1] & 15));
            if !(1..=4).contains(&h)
                || !(1..=4).contains(&v)
                || sampling.iter().any(|&(id, _, _)| id == c[0])
            {
                return Err("JPEG frame component with a wrong sampling or a repeated id");
            }
            sampling.push((c[0], h, v));
        }
        let h_max = sampling.iter().map(|c| c.1).max().unwrap_or(1);
        let v_max = sampling.iter().map(|c| c.2).max().unwrap_or(1);
        let (width, height) = (width as usize, height as usize);
        let mcus_across = width.div_ceil(8 * h_max);
        let mcus_down = height.div_ceil(8 * v_max);
        let components = sampling
            .into_iter()
            .map(|(id, h, v)| {
                let stride = mcus_across * h;
                Component {
                    id,
                    h,
                    v,
                    across: (width * h).div_ceil(h_max).div_ceil(8),
                    down: (height * v).div_ceil(v_max).div_ceil(8),
                    stride,
                    known: [None; 64],
                    nonzero: if progressive {
                        vec![0; stride * mcus_down * v]
                    } else {
                        Vec::new()
                    },
                }
            })
            .collect();
        Ok(Frame {
            progressive,
            components,
            mcus_across,
            mcus_down,
        })
    }
}

/// A Huffman table as F.2.2.3 decodes with it (the largest code of each length, and where its values start),
/// with the codes of up to 8 bits also looked up at once.
struct Huffman {
    /// For each 8-bit prefix, `length << 8 | symbol` of the code it starts with, or 0 for a longer code.
    fast: Vec<u16>,
    /// The largest code of each length (index 1 to 16), -1 for none.
    max_code: [i32; 17],
    /// VALPTR less MINCODE for each length: what turns a code of that length into its index in `values`.
    offset: [i32; 17],
    values: Vec<u8>,
}

impl Huffman {
    /// The codes assigned as Annex C assigns them (Figures C.1 and C.2): in order of length, each one more than the
    /// last, doubled at each new length.
    fn new(counts: &[u8], values: &[u8]) -> Check<Huffman> {
        let mut fast = vec![0u16; 256];
        let mut max_code = [-1i32; 17];
        let mut offset = [0i32; 17];
        let (mut code, mut k) = (0u32, 0usize);
        for len in 1..=16 {
            let n = usize::from(counts[len - 1]);
            offset[len] = k as i32 - code as i32;
            for _ in 0..n {
                if code >= 1 << len {
                    return Err("JPEG Huffman table has more codes than fit");
                }
                if len <= 8 {
                    let shift = 8 - len;
                    let entry = ((len as u16) << 8) | u16::from(values[k]);
                    fast[(code << shift) as usize..((code + 1) << shift) as usize].fill(entry);
                }
                code += 1;
                k += 1;
            }
            if n > 0 {
                max_code[len] = code as i32 - 1;
            }
            code <<= 1;
        }
        Ok(Huffman {
            fast,
            max_code,
            offset,
            values: values.to_vec(),
        })
    }

    fn decode(&self, bits: &mut Bits) -> Check<u8> {
        let peek = bits.peek16();
        let entry = self.fast[usize::from(peek >> 8)];
        if entry != 0 {
            bits.consume(u32::from(entry >> 8))?;
            return Ok(entry as u8);
        }
        for len in 9..=16 {
            let code = i32::from(peek >> (16 - len));
            if code <= self.max_code[len] {
                bits.consume(len as u32)?;
                return self
                    .values
                    .get((code + self.offset[len]) as usize)
                    .copied()
                    .ok_or(BAD_CODE);
            }
        }
        Err(BAD_CODE)
    }
}

fn define_tables(
    mut s: &[u8],
    dc: &mut [Option<Huffman>; 4],
    ac: &mut [Option<Huffman>; 4],
) -> Check<()> {
    const WRONG: &str = "JPEG Huffman table segment of a wrong length";
    while let [class_id, rest @ ..] = s {
        let (class, id) = (class_id >> 4, usize::from(class_id & 15));
        if class > 1 || id > 3 {
            return Err("JPEG Huffman table of an unknown class or id");
        }
        let counts = rest.get(..16).ok_or(WRONG)?;
        let total: usize = counts.iter().map(|&c| usize::from(c)).sum();
        let values = rest.get(16..16 + total).ok_or(WRONG)?;
        let table = Huffman::new(counts, values)?;
        let slot = if class == 0 { &mut dc[id] } else { &mut ac[id] };
        *slot = Some(table);
        s = &rest[16 + total..];
    }
    Ok(())
}

/// The bits of a scan's data, stuffed zeros taken out (B.1.1.5). By F.2.2.5 (NEXTBIT) a marker met while a code
/// still needs bits is an error; this reader looks ahead, so past the data's end or at a marker it goes on with
/// zero bits and counts them, and taking one is that error: the data runs short.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    buffer: u64,
    /// Bits in `buffer`, the oldest highest.
    count: u32,
    /// How many of the lowest bits in `buffer` are made up.
    made_up: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Bits<'a> {
        Bits {
            data,
            at: 0,
            buffer: 0,
            count: 0,
            made_up: 0,
        }
    }

    fn fill(&mut self) {
        while self.count <= 56 {
            let byte = match self.data.get(self.at) {
                Some(0xFF) if self.data.get(self.at + 1) == Some(&0) => {
                    self.at += 2;
                    0xFF
                }
                Some(0xFF) | None => {
                    self.made_up += 8;
                    0
                }
                Some(&b) => {
                    self.at += 1;
                    b
                }
            };
            self.buffer = (self.buffer << 8) | u64::from(byte);
            self.count += 8;
        }
    }

    fn peek16(&mut self) -> u16 {
        if self.count < 16 {
            self.fill();
        }
        (self.buffer >> (self.count - 16)) as u16
    }

    fn consume(&mut self, n: u32) -> Check<()> {
        self.count -= n;
        if self.count < self.made_up {
            return Err(SHORT);
        }
        Ok(())
    }

    fn take(&mut self, n: u32) -> Check<u32> {
        if n == 0 {
            return Ok(0);
        }
        let v = u32::from(self.peek16() >> (16 - n));
        self.consume(n)?;
        Ok(v)
    }

    /// The end of an entropy-coded segment (a restart interval, or a scan's last one), right after its last block.
    /// F.1.2.3: a segment is byte-aligned before the marker that ends it by padding its last byte with 1-bits; so
    /// what is left of the data is fewer than 8 bits, all 1, and then a marker (B.1.1.2 lets fill bytes `FF` come
    /// before it). Afterwards the reader is at that marker, or at the data's end.
    fn end_of_segment(&mut self) -> Check<()> {
        let left = self.count - self.made_up;
        if left >= 8 {
            return Err(EXTRA);
        }
        let mask = (1u64 << left) - 1;
        if (self.buffer >> self.made_up) & mask != mask {
            return Err("JPEG scan data padded with other than 1-bits");
        }
        (self.buffer, self.count, self.made_up) = (0, 0, 0);
        while self.data.get(self.at) == Some(&0xFF)
            && matches!(self.data.get(self.at + 1), Some(0xFF) | None)
        {
            self.at += 1;
        }
        match (self.data.get(self.at), self.data.get(self.at + 1)) {
            (None, _) => Ok(()),
            (Some(0xFF), Some(&b)) if b != 0 => Ok(()),
            _ => Err(EXTRA),
        }
    }

    /// The end of a restart interval: its segment ends as [`Bits::end_of_segment`] says, and the marker there is
    /// `RST<m>` (B.2.1, E.1.4: the markers count 0 to 7 and around again). The reader starts afresh after it.
    fn restart(&mut self, m: u8) -> Check<()> {
        self.end_of_segment()?;
        if self.data.get(self.at..self.at + 2) != Some(&[0xFF, 0xD0 + m]) {
            return Err("JPEG restart marker missing or out of order");
        }
        self.at += 2;
        Ok(())
    }

    /// The end of the scan: its last segment ends as [`Bits::end_of_segment`] says, and nothing is left before the
    /// marker after the scan, a restart marker least of all, since no interval follows.
    fn finish(&mut self) -> Check<()> {
        self.end_of_segment()?;
        match self.data.get(self.at..) {
            Some([]) | None => Ok(()),
            Some([0xFF, 0xD0..=0xD7, ..]) => {
                Err("a JPEG restart marker after the scan's last interval")
            }
            Some(_) => Err(EXTRA),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Sequential,
    DcFirst,
    DcRefine,
    AcFirst,
    AcRefine,
}

fn scan(
    frame: &mut Frame,
    s: &[u8],
    data: &[u8],
    dc: &[Option<Huffman>; 4],
    ac: &[Option<Huffman>; 4],
    restart: usize,
) -> Check<()> {
    const WRONG: &str = "JPEG scan header of a wrong length";
    let count = usize::from(*s.first().ok_or(WRONG)?);
    if !(1..=4).contains(&count) || s.len() != 1 + 2 * count + 3 {
        return Err(WRONG);
    }
    let (ss, se, ah, al) = (
        usize::from(s[1 + 2 * count]),
        usize::from(s[2 + 2 * count]),
        s[3 + 2 * count] >> 4,
        s[3 + 2 * count] & 15,
    );
    let kind = match (frame.progressive, ss, ah) {
        (false, _, _) if ss == 0 && se == 63 && ah == 0 && al == 0 => Kind::Sequential,
        (false, _, _) => return Err("JPEG sequential scan with a spectral or bit range"),
        (true, 0, _) if se != 0 => return Err("JPEG progressive scan mixes DC and AC"),
        (true, _, _) if se > 63 || ss > se || al > 13 || (ah != 0 && ah != al + 1) => {
            return Err("JPEG progressive scan with a wrong range")
        }
        (true, 0, 0) => Kind::DcFirst,
        (true, 0, _) => Kind::DcRefine,
        (true, _, _) if count != 1 => return Err("JPEG AC scan of more than one component"),
        (true, _, 0) => Kind::AcFirst,
        (true, _, _) => Kind::AcRefine,
    };
    // The scan's components, their tables, and what the scan sends of each.
    let mut units: Vec<(usize, Option<&Huffman>, Option<&Huffman>)> = Vec::with_capacity(count);
    for pair in s[1..1 + 2 * count].as_chunks::<2>().0 {
        let c = frame
            .components
            .iter()
            .position(|c| c.id == pair[0])
            .ok_or("JPEG scan of a component not in the frame")?;
        if units.iter().any(|u| u.0 == c) {
            return Err("JPEG scan repeats a component");
        }
        let (d, a) = match (
            dc.get(usize::from(pair[1] >> 4)),
            ac.get(usize::from(pair[1] & 15)),
        ) {
            (Some(d), Some(a)) => (d.as_ref(), a.as_ref()),
            _ => return Err(NO_TABLE),
        };
        if (matches!(kind, Kind::Sequential | Kind::DcFirst) && d.is_none())
            || (matches!(kind, Kind::Sequential | Kind::AcFirst | Kind::AcRefine) && a.is_none())
        {
            return Err(NO_TABLE);
        }
        let known = &mut frame.components[c].known;
        // G.1.1.1: a component's DC coefficients come first, in a scan of their own, before any of its AC bands.
        if ss > 0 && known[0].is_none() {
            return Err("JPEG AC scan before the component's first DC scan");
        }
        for k in &mut known[ss..=se] {
            *k = match (*k, ah) {
                (None, 0) => Some(al),
                (Some(sent), _) if ah != 0 && sent == ah => Some(al),
                _ => return Err("JPEG scans out of order or repeated"),
            };
        }
        units.push((c, d, a));
    }
    if count > 1
        && units
            .iter()
            .map(|u| frame.components[u.0].h * frame.components[u.0].v)
            .sum::<usize>()
            > 10
    {
        return Err("JPEG MCU of more than 10 blocks");
    }
    let mut bits = Bits::new(data);
    let mut eob_run = 0u32;
    let mut spare = 0u64;
    let mcus_across = frame.mcus_across;
    let mcus = if count == 1 {
        frame.components[units[0].0].across * frame.components[units[0].0].down
    } else {
        mcus_across * frame.mcus_down
    };
    for m in 0..mcus {
        if restart > 0 && m > 0 && m % restart == 0 {
            // G.1.2.2: an end-of-band run counts blocks of its own restart interval only.
            if eob_run > 0 {
                return Err(EOB_RUN);
            }
            bits.restart(((m / restart - 1) % 8) as u8)?;
        }
        if count == 1 {
            let (ci, d, a) = units[0];
            let c = &mut frame.components[ci];
            let index = m / c.across * c.stride + m % c.across;
            let nonzero = c.nonzero.get_mut(index).unwrap_or(&mut spare);
            block(kind, &mut bits, d, a, nonzero, &mut eob_run, ss, se)?;
        } else {
            let (mx, my) = (m % mcus_across, m / mcus_across);
            for &(ci, d, a) in &units {
                let c = &mut frame.components[ci];
                for v in 0..c.v {
                    for h in 0..c.h {
                        let index = (my * c.v + v) * c.stride + mx * c.h + h;
                        let nonzero = c.nonzero.get_mut(index).unwrap_or(&mut spare);
                        block(kind, &mut bits, d, a, nonzero, &mut eob_run, ss, se)?;
                    }
                }
            }
        }
    }
    // A run that says more blocks than the scan has left.
    if eob_run > 0 {
        return Err(EOB_RUN);
    }
    bits.finish()
}

/// One block's codes in a scan of `kind` over the zig-zag positions `ss..=se`.
#[allow(clippy::too_many_arguments)]
fn block(
    kind: Kind,
    bits: &mut Bits,
    dc: Option<&Huffman>,
    ac: Option<&Huffman>,
    nonzero: &mut u64,
    eob_run: &mut u32,
    ss: usize,
    se: usize,
) -> Check<()> {
    match kind {
        Kind::Sequential => {
            dc_difference(bits, dc.ok_or(NO_TABLE)?)?;
            sequential_ac(bits, ac.ok_or(NO_TABLE)?)
        }
        Kind::DcFirst => dc_difference(bits, dc.ok_or(NO_TABLE)?),
        // G.1.2.1: a DC refinement scan carries the next bit of each block's DC value, uncoded.
        Kind::DcRefine => bits.take(1).map(|_| ()),
        Kind::AcFirst => first_ac(bits, ac.ok_or(NO_TABLE)?, nonzero, eob_run, ss, se),
        Kind::AcRefine => refine_ac(bits, ac.ok_or(NO_TABLE)?, nonzero, eob_run, ss, se),
    }
}

/// The largest DC difference category and AC coefficient size with 8-bit samples (F.1.2.1, Table F.1: categories 0
/// to 11; F.1.2.2, Table F.2: sizes 1 to 10). Frames of other precisions are refused before this.
const MAX_DC_CATEGORY: u8 = 11;
const MAX_AC_SIZE: u8 = 10;

/// F.2.2.1: the DC difference is a category `SSSS` from the DC table, then `SSSS` more bits (RECEIVE). The same
/// in a first DC scan of a progressive frame (G.1.2.1).
fn dc_difference(bits: &mut Bits, table: &Huffman) -> Check<()> {
    let category = table.decode(bits)?;
    if category > MAX_DC_CATEGORY {
        return Err(BAD_CODE);
    }
    bits.take(u32::from(category)).map(|_| ())
}

/// F.2.2.2 (Figure F.13): the 63 AC coefficients, each symbol `RS` a run `RRRR` of zero coefficients and a size
/// `SSSS` (1 to 10) of the next one, whose `SSSS` bits follow. Of the symbols with `SSSS` = 0 only two are defined
/// (F.1.2.2.1): `RS` = 0x00, EOB, ends the block, and 0xF0, ZRL, is sixteen zeros. A symbol that would put a
/// coefficient, or sixteen zeros, past position 63 is refused.
fn sequential_ac(bits: &mut Bits, table: &Huffman) -> Check<()> {
    let mut next = 1;
    while next <= 63 {
        let rs = table.decode(bits)?;
        let (zeros, size) = (usize::from(rs >> 4), rs & 15);
        match size {
            0 if zeros == 15 => next += 16,
            0 if zeros == 0 => return Ok(()),
            0 => return Err(BAD_CODE),
            _ if size > MAX_AC_SIZE => return Err(BAD_CODE),
            _ => {
                next += zeros;
                if next > 63 {
                    return Err(OVERRUN);
                }
                bits.take(u32::from(size))?;
                next += 1;
            }
        }
    }
    if next > 64 {
        return Err(OVERRUN);
    }
    Ok(())
}

/// G.1.2.2: a first AC scan of the band `ss..=se`. As in the sequential case each `RS` is a run of zeros and a
/// size, with ZRL for sixteen zeros, but `SSSS` = 0 with `RRRR` = n below 15 is EOBn (Table G.1): this block's band
/// ends and so do the bands of the next 2^n - 1 + (n appended bits) blocks, which carry no bits at all. Positions
/// found non-zero are recorded for the refinement scans.
fn first_ac(
    bits: &mut Bits,
    table: &Huffman,
    nonzero: &mut u64,
    eob_run: &mut u32,
    ss: usize,
    se: usize,
) -> Check<()> {
    if *eob_run > 0 {
        *eob_run -= 1;
        return Ok(());
    }
    let mut next = ss;
    while next <= se {
        let rs = table.decode(bits)?;
        let (zeros, size) = (rs >> 4, rs & 15);
        if size == 0 {
            if zeros == 15 {
                next += 16;
                if next > se + 1 {
                    return Err(OVERRUN);
                }
                continue;
            }
            // This block is the first of the run of 2^n + extra blocks.
            *eob_run = (1u32 << zeros) + bits.take(u32::from(zeros))? - 1;
            return Ok(());
        }
        if size > MAX_AC_SIZE {
            return Err(BAD_CODE);
        }
        next += usize::from(zeros);
        if next > se {
            return Err(OVERRUN);
        }
        bits.take(u32::from(size))?;
        *nonzero |= 1 << next;
        next += 1;
    }
    Ok(())
}

/// G.1.2.3: a refinement AC scan of the band `ss..=se`. The band's coefficients are of two kinds: those with a
/// history (non-zero after the earlier scans), each of which gets one correction bit whenever the coding passes
/// it, and those without, which stay zero or become plus or minus one now. A symbol's `RRRR` counts only the
/// second kind:
///
/// - `SSSS` = 1: pass `RRRR` coefficients without a history; the next one without a history becomes non-zero.
///   The sign bit follows the code, then the correction bits of the coefficients with a history passed on the way.
/// - ZRL (`RRRR` = 15, `SSSS` = 0): pass sixteen coefficients without a history, the correction bits of those with
///   a history among them following.
/// - EOBn (`RRRR` = n below 15, `SSSS` = 0): n appended bits give the run as in [`first_ac`]; the rest of this
///   band, and the whole band of each further block in the run, carry only the correction bits of their
///   coefficients with a history.
///
/// Any other `SSSS` is not a refinement symbol, and running past the band's end before a symbol is done is
/// refused.
fn refine_ac(
    bits: &mut Bits,
    table: &Huffman,
    nonzero: &mut u64,
    eob_run: &mut u32,
    ss: usize,
    se: usize,
) -> Check<()> {
    let has_history = |nonzero: u64, k: usize| nonzero & (1 << k) != 0;
    let mut next = ss;
    if *eob_run == 0 {
        while next <= se {
            let rs = table.decode(bits)?;
            let (zeros, size) = (rs >> 4, rs & 15);
            let becomes_nonzero = match (zeros, size) {
                (_, 1) => {
                    bits.take(1)?; // the sign
                    true
                }
                (15, 0) => false,
                (n, 0) => {
                    *eob_run = (1u32 << n) + bits.take(u32::from(n))?;
                    break;
                }
                _ => return Err(BAD_CODE),
            };
            // How many coefficients without a history to pass before the one the symbol is about: the new
            // non-zero one, or for ZRL the sixteenth zero itself.
            let mut to_pass = if becomes_nonzero { zeros } else { 15 };
            loop {
                if next > se {
                    return Err(OVERRUN);
                }
                if has_history(*nonzero, next) {
                    bits.take(1)?; // its correction bit
                } else if to_pass == 0 {
                    break;
                } else {
                    to_pass -= 1;
                }
                next += 1;
            }
            if becomes_nonzero {
                *nonzero |= 1 << next;
            }
            next += 1;
        }
    }
    if *eob_run > 0 {
        for k in next..=se {
            if has_history(*nonzero, k) {
                bits.take(1)?;
            }
        }
        *eob_run -= 1;
    }
    Ok(())
}
