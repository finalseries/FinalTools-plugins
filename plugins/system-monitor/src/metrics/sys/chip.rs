//! What the processor is called, how many cores it has and how fast it runs. The speed is counted by the kernel, which
//! is asked for that by itself: the ways through Windows' library for all counters may ask a disk too.

use std::mem::size_of;

use windows::core::{w, GUID};
use windows::Win32::Foundation::*;
use windows::Win32::System::Performance::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::*;

use super::super::outside::{Outside, SHORT};
use super::lack;
use crate::source::{Lack, Shown};

/// What stays the same as long as the computer runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Chip {
    pub name: Option<Outside>,
    pub cores: Shown<Cores>,
    /// In hertz.
    pub base: Option<u64>,
}

impl Default for Chip {
    fn default() -> Chip {
        Chip {
            name: None,
            cores: Shown::Reading,
            base: None,
        }
    }
}

impl Chip {
    /// Whether nothing would be won by asking again.
    pub fn is_all(&self) -> bool {
        self.name.is_some() && self.base.is_some() && matches!(self.cores, Shown::Value(_))
    }
}

/// How many there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cores {
    pub all: u32,
    /// Of those, the ones made to save power, where there are two kinds.
    pub saving: u32,
    pub threads: u32,
}

const KEY: windows::core::PCWSTR = w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0");

pub fn chip() -> Chip {
    let mut name = [0_u16; 128];
    let mut size = size_of_val(&name) as u32;
    let (mut megahertz, mut long) = (0_u32, size_of::<u32>() as u32);
    // SAFETY: the buffers are as long as said, and all outlive the calls.
    let (named, clocked) = unsafe {
        let value = w!("ProcessorNameString");
        let to = Some(name.as_mut_ptr().cast());
        let named = RegGetValueW(
            HKEY_LOCAL_MACHINE,
            KEY,
            value,
            RRF_RT_REG_SZ,
            None,
            to,
            Some(&mut size),
        );
        let (value, to) = (w!("~MHz"), Some((&raw mut megahertz).cast()));
        let kind = RRF_RT_REG_DWORD;
        let clocked = RegGetValueW(
            HKEY_LOCAL_MACHINE,
            KEY,
            value,
            kind,
            None,
            to,
            Some(&mut long),
        );
        (named == ERROR_SUCCESS, clocked == ERROR_SUCCESS)
    };
    let end = name.iter().position(|u| *u == 0).unwrap_or(name.len());
    let text = String::from_utf16_lossy(&name[..end]);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    Chip {
        name: (named && !text.is_empty()).then(|| Outside::of(&text, SHORT)),
        cores: cores().and_then(|kinds| counts(&kinds)).into(),
        base: (clocked && (1..20_000).contains(&megahertz)).then(|| hertz(megahertz.into())),
    }
}

fn hertz(megahertz: u64) -> u64 {
    megahertz * 1_000_000
}

/// No computer is without any: then the answer was not understood.
fn counts(kinds: &[(u8, u32)]) -> Result<Cores, Lack> {
    let fastest = kinds.iter().map(|(class, _)| *class).max();
    let fastest = fastest.ok_or(Lack::Unreasonable)?;
    let saving = kinds.iter().filter(|(class, _)| *class != fastest);
    Ok(Cores {
        all: kinds.len() as u32,
        saving: saving.count() as u32,
        threads: kinds.iter().map(|(_, threads)| threads).sum(),
    })
}

/// Of each core its kind, by a number that is the higher the more it does, and how many threads it has.
fn cores() -> Result<Vec<(u8, u32)>, Lack> {
    topology(RelationProcessorCore, parts)
}

fn topology<T>(
    kind: LOGICAL_PROCESSOR_RELATIONSHIP,
    parse: impl FnOnce(&[u8]) -> T,
) -> Result<T, Lack> {
    let mut long = 0;
    // SAFETY: without a buffer it only says how long that has to be.
    let _ = unsafe { GetLogicalProcessorInformationEx(kind, None, &mut long) };
    if long == 0 {
        return Err(Lack::Unreasonable);
    }
    let mut words = vec![0_u64; (long as usize).div_ceil(8)];
    let buffer = Some(words.as_mut_ptr().cast());
    // SAFETY: the buffer is as long as said, aligned, and outlives the call.
    unsafe { GetLogicalProcessorInformationEx(kind, buffer, &mut long) }
        .map_err(|e| lack(e.code()))?;
    // SAFETY: the same buffer, which has no gaps.
    let bytes: &[u8] = unsafe { std::slice::from_raw_parts(words.as_ptr().cast(), long as usize) };
    Ok(parse(bytes))
}

/// Windows returns one relationship per cache, even when different core types share it.
pub fn caches() -> Option<[u64; 3]> {
    topology(RelationCache, cache_sizes).ok().flatten()
}

fn cache_sizes(mut bytes: &[u8]) -> Option<[u64; 3]> {
    let mut totals = [0u64; 3];
    while !bytes.is_empty() {
        let len = u32::from_le_bytes(*bytes.get(4..8)?.first_chunk()?) as usize;
        let (entry, rest) = bytes.split_at_checked(len)?;
        // The eight-byte header is followed by CACHE_RELATIONSHIP, including its size in bytes.
        let level = entry.get(8)?.checked_sub(1)?;
        let size = u32::from_le_bytes(*entry.get(12..16)?.first_chunk()?);
        if let Some(total) = totals.get_mut(usize::from(level)) {
            *total += u64::from(size);
        }
        bytes = rest;
    }
    Some(totals)
}

/// Each entry has what it is, its length, and then of a core: flags, its kind, 20 bytes of nothing, in how many groups it is,
/// and of each of those the mask of its threads and eight bytes more.
fn parts(mut bytes: &[u8]) -> Vec<(u8, u32)> {
    let mut all = Vec::new();
    while let Some(long) = bytes.get(4..8).and_then(|b| b.first_chunk()) {
        let long = u32::from_le_bytes(*long) as usize;
        let Some(entry) = bytes.get(..long).filter(|e| e.len() >= 32) else {
            break;
        };
        let groups = usize::from(u16::from_le_bytes([entry[30], entry[31]]));
        let masks = entry[32..].as_chunks::<16>().0.iter().take(groups);
        let threads = masks.map(|m| {
            m.first_chunk()
                .map_or(0, |m| u64::from_le_bytes(*m).count_ones())
        });
        all.push((entry[9], threads.sum()));
        bytes = &bytes[long..];
    }
    all
}

/// `Processor Information`, which the kernel gives itself.
const PROCESSORS: GUID = GUID::from_u128(0xb4fc721a_0378_476f_89ba_a5a79f810b36);
/// `Actual Frequency`: a number that grows, and another; how much the one grew by the other is the speed in MHz.
const SPEED: u32 = 33;
const SPEED_BASE: u32 = 34;

/// A question to the kernel that is put again and again.
pub struct Speed(HANDLE);

// SAFETY: a handle is the process's and not a thread's.
unsafe impl Send for Speed {}

impl Drop for Speed {
    fn drop(&mut self) {
        // SAFETY: nothing else closes it.
        unsafe { PerfCloseQueryHandle(self.0) };
    }
}

/// The two numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counted {
    pub speed: u64,
    pub base: u32,
}

#[repr(C, align(8))]
struct Asked {
    of: PERF_COUNTER_IDENTIFIER,
    name: [u16; 8],
}

impl Speed {
    pub fn open() -> Result<Speed, Lack> {
        let mut handle = HANDLE::default();
        let failed = |code: u32| lack(WIN32_ERROR(code).to_hresult());
        // SAFETY: a place that outlives the call; what was opened is closed by `Speed`.
        match unsafe { PerfOpenQueryHandle(None, &mut handle) } {
            0 => {}
            code => return Err(failed(code)),
        }
        let speed = Speed(handle);
        const ANY: u32 = u32::MAX;
        let mut name = [0; 8];
        // All processors together.
        for (to, unit) in name.iter_mut().zip("_Total".encode_utf16()) {
            *to = unit;
        }
        let long = size_of::<Asked>() as u32;
        let mut asked = Asked {
            of: PERF_COUNTER_IDENTIFIER {
                CounterSetGuid: PROCESSORS,
                Size: long,
                CounterId: ANY,
                InstanceId: ANY,
                ..Default::default()
            },
            name,
        };
        // SAFETY: the name comes right after what it is of, with its end, and is counted in its length.
        match unsafe { PerfAddCounters(handle, (&raw mut asked).cast(), long) } {
            0 if asked.of.Status == 0 => Ok(speed),
            0 => Err(failed(asked.of.Status)),
            code => Err(failed(code)),
        }
    }

    pub fn read(&self) -> Result<Counted, Lack> {
        let mut words = [0_u64; 512];
        let mut long = 0;
        // SAFETY: the buffer is as long as said and outlives the call.
        let asked = unsafe {
            let to = words.as_mut_ptr().cast();
            PerfQueryCounterData(self.0, Some(to), size_of_val(&words) as u32, &mut long)
        };
        if asked != 0 {
            return Err(lack(WIN32_ERROR(asked).to_hresult()));
        }
        let long = (long as usize).min(size_of_val(&words));
        // SAFETY: a part of the buffer, which has no gaps.
        counted(unsafe { std::slice::from_raw_parts(words.as_ptr().cast(), long) })
    }
}

/// The two in an answer: a head of 48 bytes; of what was asked its state, its kind, its length and nothing; how long the
/// list of numbers is and how many are in it; and then each value, with its length and how far it is to the next.
fn counted(answer: &[u8]) -> Result<Counted, Lack> {
    let number = |of: &[u8], at: usize| {
        let four = of.get(at..).and_then(|b| b.first_chunk());
        four.map(|b| u32::from_le_bytes(*b))
            .ok_or(Lack::Unreasonable)
    };
    let of = answer.get(48..).ok_or(Lack::Unreasonable)?;
    match number(of, 0)? {
        0 => {}
        // There is no such thing in this Windows.
        code => return Err(lack(WIN32_ERROR(code).to_hresult())),
    }
    let of = of.get(16..).ok_or(Lack::Unreasonable)?;
    let (mut at, count) = (number(of, 0)? as usize, number(of, 4)? as usize);
    let (mut speed, mut base) = (None, None);
    for n in 0..count {
        let id = number(of, 8 + n * 4)?;
        let (long, step) = (number(of, at)? as usize, number(of, at + 4)? as usize);
        let value = of.get(at + 8..at + 8 + long).ok_or(Lack::Unreasonable)?;
        match id {
            SPEED => speed = value.first_chunk().map(|b| u64::from_le_bytes(*b)),
            SPEED_BASE => base = value.first_chunk().map(|b| u32::from_le_bytes(*b)),
            _ => {}
        }
        at += step;
    }
    match (speed, base) {
        (Some(speed), Some(base)) => Ok(Counted { speed, base }),
        _ => Err(Lack::NotProvided),
    }
}

/// In hertz, between the two. None when nothing was counted, as between two that are too close.
pub fn between(before: Counted, now: Counted) -> Option<u64> {
    let more = now.speed.checked_sub(before.speed)?;
    // It has only 32 bits, and begins again every few days.
    let of = u64::from(now.base.wrapping_sub(before.base));
    let speed = more.checked_div(of)?;
    (1..20_000).contains(&speed).then(|| more * 1_000_000 / of)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caches_count_each_relationship_once() {
        let mut entry = [0u8; 56];
        entry[4] = 56;
        entry[8] = 2;
        entry[12..16].copy_from_slice(&(2u32 << 20).to_le_bytes());
        let mut bytes = entry.repeat(2);
        entry[8] = 3;
        entry[12..16].copy_from_slice(&(25u32 << 20).to_le_bytes());
        bytes.extend(entry);
        assert_eq!(super::cache_sizes(&bytes), Some([0, 4 << 20, 25 << 20]));
        assert_eq!(super::cache_sizes(&bytes[..166]), None);
        bytes[4] = 0;
        assert_eq!(super::cache_sizes(&bytes), None);
    }

    #[test]
    fn the_speed_is_what_the_one_grew_by_the_other() {
        let of = |speed, base| Counted { speed, base };
        assert_eq!(between(of(1000, 10), of(43_000, 20)), Some(4_200_000_000));
        // The second has begun again.
        assert_eq!(between(of(0, u32::MAX), of(42_000, 9)), Some(4_200_000_000));
        assert_eq!(between(of(5, 5), of(5, 5)), None);
        assert_eq!(between(of(5, 5), of(4, 9)), None);
        assert_eq!(between(of(0, 0), of(1 << 40, 1)), None);
    }

    #[test]
    fn an_answer_that_is_cut_short_is_unreasonable() {
        for long in [0, 48, 60, 70] {
            assert_eq!(counted(&vec![0; long]), Err(Lack::Unreasonable), "{long}");
        }
    }

    #[test]
    fn a_core_has_a_kind_and_threads() {
        let core = |class: u8, mask: u64| {
            let mut entry = vec![0; 48];
            entry[4] = 48;
            entry[9] = class;
            entry[30] = 1;
            entry[32..40].copy_from_slice(&mask.to_le_bytes());
            entry
        };
        let all = [core(1, 0b11), core(0, 0b100)].concat();
        assert_eq!(parts(&all), [(1, 2), (0, 1)]);
        assert_eq!(parts(&all[..60]), [(1, 2)]);
        let of = Cores {
            all: 2,
            saving: 1,
            threads: 3,
        };
        assert_eq!(counts(&parts(&all)), Ok(of));
        // Not that there are none.
        assert_eq!(counts(&[]), Err(Lack::Unreasonable));
    }

    #[test]
    fn this_computers_processor_is_known() {
        let chip = chip();
        assert!(chip.is_all());
        let cores = chip.cores.value().unwrap();
        assert!(cores.all > 0 && cores.threads >= cores.all && cores.saving < cores.all);
        assert_eq!(cores.threads, super::super::list::processor_count());
        let speed = Speed::open().unwrap();
        // Not every Windows counts it.
        if let Ok(first) = speed.read() {
            std::thread::sleep(std::time::Duration::from_millis(200));
            assert!(between(first, speed.read().unwrap()).is_some());
        }
    }
}
