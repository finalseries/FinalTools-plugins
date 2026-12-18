//! Whether a JPEG is whole, down to its entropy-coded data, without computing a pixel. The decoder this crate
//! uses runs in its lenient mode (the `image` crate sets it so) and fills in whatever a scan lacks, so a file cut
//! off in a scan and closed with an `EOI` decodes to a picture whose lower part is grey. Here every scan's Huffman
//! codes are read through, block by block, as a decoder reads them:
//!
//! - the segments from `SOI` lie inside the file, one frame (baseline, extended or progressive Huffman; the
//!   lossless, hierarchical and arithmetic processes are refused) comes before the scans, and `EOI` ends the file;
//! - each scan's data holds every block the scan covers: running out of data before the last block, a code that
//!   is not in its table, a run past the end of a block, or a restart marker missing or out of order, is a failure;
//! - by `EOI` every coefficient of every component has been sent and, in a progressive file, refined down to its
//!   last bit (bit position 0), each scan in an order the progression allows.
//!
//! The rules are ITU-T T.81 (the JPEG standard), Annex F for the sequential process and Annex G for the
//! progressive one; refinement follows libjpeg's `decode_mcu_AC_refine`. Bytes left in a scan after its last
//! block, which a decoder skips, are let by: they are not what a cut-off transfer leaves.

use crate::{MAX_PIXELS, MAX_SIDE};

type Check<T> = Result<T, &'static str>;

const CUT: &str = "JPEG cut off";
const SHORT: &str = "JPEG scan data runs short of its blocks";
const BAD_CODE: &str = "JPEG scan data holds a code its table lacks";
const OVERRUN: &str = "JPEG scan data runs past the end of a block";
const NO_TABLE: &str = "JPEG scan uses a Huffman table not defined";

pub(super) fn check(bytes: &[u8]) -> Check<()> {
    let n = bytes.len();
    let mut at = 2;
    let mut frame: Option<Frame> = None;
    let mut dc: [Option<Huffman>; 4] = Default::default();
    let mut ac: [Option<Huffman>; 4] = Default::default();
    let mut restart = 0usize;
    let mut scans = 0usize;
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
                if scans == 0 || frame.components.iter().any(|c| c.known.iter().any(|&k| k != Some(0))) {
                    return Err("JPEG ends before all its scans");
                }
                return Ok(());
            }
            0xD8 => return Err("a second SOI"),
            0x01 | 0xD0..=0xD7 => continue,
            _ => {}
        }
        let len = usize::from(u16::from_be_bytes([*bytes.get(at).ok_or(CUT)?, *bytes.get(at + 1).ok_or(CUT)?]));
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
                let [hi, lo] = segment else { return Err("JPEG restart interval of a wrong length") };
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
                scans += 1;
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
        let [precision, h1, h0, w1, w0, count, rest @ ..] = s else { return Err("JPEG frame header cut short") };
        if *precision != 8 {
            return Err("a JPEG of other than 8-bit samples");
        }
        let (height, width) = (u32::from(u16::from_be_bytes([*h1, *h0])), u32::from(u16::from_be_bytes([*w1, *w0])));
        if height == 0 || width == 0 {
            return Err("a JPEG without a height or width in its frame");
        }
        if width > MAX_SIDE || height > MAX_SIDE || u64::from(width) * u64::from(height) > MAX_PIXELS {
            return Err("a JPEG over the size limits");
        }
        let count = usize::from(*count);
        if !(1..=4).contains(&count) || rest.len() != count * 3 {
            return Err("JPEG frame header of a wrong length");
        }
        let mut sampling = Vec::with_capacity(count);
        for c in rest.as_chunks::<3>().0 {
            let (h, v) = (usize::from(c[1] >> 4), usize::from(c[1] & 15));
            if !(1..=4).contains(&h) || !(1..=4).contains(&v) || sampling.iter().any(|&(id, _, _)| id == c[0]) {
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
                    nonzero: if progressive { vec![0; stride * mcus_down * v] } else { Vec::new() },
                }
            })
            .collect();
        Ok(Frame { progressive, components, mcus_across, mcus_down })
    }
}

/// A Huffman table as a decoder holds it: the codes of up to 8 bits looked up at once, longer ones by length.
struct Huffman {
    /// For each 8-bit prefix, `length << 8 | symbol` of the code it starts with, or 0 for a longer code.
    fast: Vec<u16>,
    /// The largest code of each length (index 1 to 16), -1 for none.
    max_code: [i32; 17],
    /// What turns a code of each length into its index in `values`.
    offset: [i32; 17],
    values: Vec<u8>,
}

impl Huffman {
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
        Ok(Huffman { fast, max_code, offset, values: values.to_vec() })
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
                return self.values.get((code + self.offset[len]) as usize).copied().ok_or(BAD_CODE);
            }
        }
        Err(BAD_CODE)
    }
}

fn define_tables(mut s: &[u8], dc: &mut [Option<Huffman>; 4], ac: &mut [Option<Huffman>; 4]) -> Check<()> {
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

/// The bits of a scan's data, stuffed zeros taken out. Past the data's end, or at a marker, the reader goes on with
/// zero bits as a decoder does, and counts them: taking one is running short.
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
        Bits { data, at: 0, buffer: 0, count: 0, made_up: 0 }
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

    /// The restart marker `RST<m>` next, after the bits left in the current byte and any bytes a decoder would
    /// skip; the reader starts afresh after it.
    fn restart(&mut self, m: u8) -> Check<()> {
        (self.buffer, self.count, self.made_up) = (0, 0, 0);
        loop {
            match (self.data.get(self.at), self.data.get(self.at + 1)) {
                (Some(0xFF), Some(0x00)) => self.at += 2,
                (Some(0xFF), Some(0xFF)) => self.at += 1,
                (Some(0xFF), Some(&r)) if r == 0xD0 + m => {
                    self.at += 2;
                    return Ok(());
                }
                (Some(0xFF), _) | (None, _) => return Err("JPEG restart marker missing or out of order"),
                (Some(_), _) => self.at += 1,
            }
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

fn scan(frame: &mut Frame, s: &[u8], data: &[u8], dc: &[Option<Huffman>; 4], ac: &[Option<Huffman>; 4], restart: usize) -> Check<()> {
    const WRONG: &str = "JPEG scan header of a wrong length";
    let count = usize::from(*s.first().ok_or(WRONG)?);
    if !(1..=4).contains(&count) || s.len() != 1 + 2 * count + 3 {
        return Err(WRONG);
    }
    let (ss, se, ah, al) = (usize::from(s[1 + 2 * count]), usize::from(s[2 + 2 * count]), s[3 + 2 * count] >> 4, s[3 + 2 * count] & 15);
    let kind = match (frame.progressive, ss, ah) {
        (false, _, _) if ss == 0 && se == 63 && ah == 0 && al == 0 => Kind::Sequential,
        (false, _, _) => return Err("JPEG sequential scan with a spectral or bit range"),
        (true, 0, _) if se != 0 => return Err("JPEG progressive scan mixes DC and AC"),
        (true, _, _) if se > 63 || ss > se || al > 13 || (ah != 0 && ah != al + 1) => return Err("JPEG progressive scan with a wrong range"),
        (true, 0, 0) => Kind::DcFirst,
        (true, 0, _) => Kind::DcRefine,
        (true, _, _) if count != 1 => return Err("JPEG AC scan of more than one component"),
        (true, _, 0) => Kind::AcFirst,
        (true, _, _) => Kind::AcRefine,
    };
    // The scan's components, their tables, and what the scan sends of each.
    let mut units: Vec<(usize, Option<&Huffman>, Option<&Huffman>)> = Vec::with_capacity(count);
    for pair in s[1..1 + 2 * count].as_chunks::<2>().0 {
        let c = frame.components.iter().position(|c| c.id == pair[0]).ok_or("JPEG scan of a component not in the frame")?;
        if units.iter().any(|u| u.0 == c) {
            return Err("JPEG scan repeats a component");
        }
        let (d, a) = match (dc.get(usize::from(pair[1] >> 4)), ac.get(usize::from(pair[1] & 15))) {
            (Some(d), Some(a)) => (d.as_ref(), a.as_ref()),
            _ => return Err(NO_TABLE),
        };
        if (matches!(kind, Kind::Sequential | Kind::DcFirst) && d.is_none()) || (matches!(kind, Kind::Sequential | Kind::AcFirst | Kind::AcRefine) && a.is_none()) {
            return Err(NO_TABLE);
        }
        let known = &mut frame.components[c].known;
        for k in &mut known[ss..=se] {
            *k = match (*k, ah) {
                (None, 0) => Some(al),
                (Some(sent), _) if ah != 0 && sent == ah => Some(al),
                _ => return Err("JPEG scans out of order or repeated"),
            };
        }
        units.push((c, d, a));
    }
    if count > 1 && units.iter().map(|u| frame.components[u.0].h * frame.components[u.0].v).sum::<usize>() > 10 {
        return Err("JPEG MCU of more than 10 blocks");
    }
    let mut bits = Bits::new(data);
    let mut eob_run = 0u32;
    let mut spare = 0u64;
    let mcus_across = frame.mcus_across;
    let mcus = if count == 1 { frame.components[units[0].0].across * frame.components[units[0].0].down } else { mcus_across * frame.mcus_down };
    for m in 0..mcus {
        if restart > 0 && m > 0 && m % restart == 0 {
            bits.restart(((m / restart - 1) % 8) as u8)?;
            eob_run = 0;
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
    Ok(())
}

/// One block's codes in a scan of `kind` over coefficients `ss..=se`.
#[allow(clippy::too_many_arguments)]
fn block(kind: Kind, bits: &mut Bits, dc: Option<&Huffman>, ac: Option<&Huffman>, nonzero: &mut u64, eob_run: &mut u32, ss: usize, se: usize) -> Check<()> {
    match kind {
        Kind::Sequential | Kind::DcFirst => {
            let size = dc.ok_or(NO_TABLE)?.decode(bits)?;
            if size > 15 {
                return Err(BAD_CODE);
            }
            bits.take(u32::from(size))?;
            if kind == Kind::DcFirst {
                return Ok(());
            }
            let ac = ac.ok_or(NO_TABLE)?;
            let mut k = 1;
            while k < 64 {
                let rs = ac.decode(bits)?;
                let (run, size) = (usize::from(rs >> 4), rs & 15);
                if size == 0 {
                    if run != 15 {
                        break;
                    }
                    k += 16;
                    if k > 64 {
                        return Err(OVERRUN);
                    }
                    continue;
                }
                k += run;
                if k > 63 {
                    return Err(OVERRUN);
                }
                bits.take(u32::from(size))?;
                k += 1;
            }
        }
        Kind::DcRefine => {
            bits.take(1)?;
        }
        Kind::AcFirst => {
            if *eob_run > 0 {
                *eob_run -= 1;
                return Ok(());
            }
            let ac = ac.ok_or(NO_TABLE)?;
            let mut k = ss;
            while k <= se {
                let rs = ac.decode(bits)?;
                let (run, size) = (usize::from(rs >> 4), rs & 15);
                if size == 0 {
                    if run < 15 {
                        *eob_run = (1 << run) - 1 + bits.take(run as u32)?;
                        break;
                    }
                    k += 16;
                    if k > se + 1 {
                        return Err(OVERRUN);
                    }
                    continue;
                }
                k += run;
                if k > se {
                    return Err(OVERRUN);
                }
                bits.take(u32::from(size))?;
                *nonzero |= 1 << k;
                k += 1;
            }
        }
        Kind::AcRefine => {
            let mut k = ss;
            if *eob_run == 0 {
                let ac = ac.ok_or(NO_TABLE)?;
                while k <= se {
                    let rs = ac.decode(bits)?;
                    let (mut run, size) = (rs >> 4, rs & 15);
                    if size != 0 {
                        if size != 1 {
                            return Err(BAD_CODE);
                        }
                        bits.take(1)?;
                    } else if run != 15 {
                        *eob_run = (1 << run) + bits.take(u32::from(run))?;
                        break;
                    }
                    // Pass `run` coefficients still zero, a correction bit for each non-zero one on the way.
                    while k <= se {
                        if *nonzero & (1 << k) != 0 {
                            bits.take(1)?;
                        } else if run == 0 {
                            break;
                        } else {
                            run -= 1;
                        }
                        k += 1;
                    }
                    if size != 0 {
                        if k > se {
                            return Err(OVERRUN);
                        }
                        *nonzero |= 1 << k;
                    }
                    k += 1;
                }
            }
            if *eob_run > 0 {
                for k in k..=se {
                    if *nonzero & (1 << k) != 0 {
                        bits.take(1)?;
                    }
                }
                *eob_run -= 1;
            }
        }
    }
    Ok(())
}
