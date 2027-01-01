//! The processes and the processors as Windows lists them, each in one call and without opening any process.

use std::collections::HashMap;
use std::ffi::c_void;

use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS};
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::{GetActiveProcessorCount, GetActiveProcessorGroupCount};

use super::super::rate::Taken;
use super::{lack_of, taken};
use crate::source::Lack;

const PROCESSES: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(5);
const PROCESSORS: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(8);
/// `SystemBasicProcessInformation` in winternl.h of SDK 10.0.26100: from build 26100.4770 on.
const BASIC: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(252);

windows_core::link!("ntdll.dll" "system" fn NtQuerySystemInformationEx(class: SYSTEM_INFORMATION_CLASS, of: *const c_void, of_length: u32, out: *mut c_void, length: u32, needed: *mut u32) -> NTSTATUS);

/// The answer of `class`, in words, so that it is aligned.
fn query(class: SYSTEM_INFORMATION_CLASS) -> Result<Vec<u64>, NTSTATUS> {
    let mut words = vec![0_u64; 128 << 10];
    loop {
        let mut needed = 0;
        let length = (words.len() * 8) as u32;
        // SAFETY: the buffer is that long and outlives the call.
        let status = unsafe {
            NtQuerySystemInformation(class, words.as_mut_ptr().cast(), length, &mut needed)
        };
        match status {
            STATUS_SUCCESS => return Ok(words),
            STATUS_INFO_LENGTH_MISMATCH if words.len() < 32 << 20 => {
                let least = needed as usize / 8 + (16 << 10);
                words = vec![0; least.max(words.len() * 2)];
            }
            status => return Err(status),
        }
    }
}

/// Where each entry begins, in bytes. `long` is the least one has.
fn entries(words: &[u64], long: usize) -> impl Iterator<Item = usize> + '_ {
    let mut next = Some(0);
    std::iter::from_fn(move || {
        let at = next.filter(|at| at % 8 == 0 && at + long <= words.len() * 8)?;
        let step = words[at / 8] as u32 as usize;
        next = (step != 0).then_some(at + step);
        Some(at)
    })
}

/// The `UNICODE_STRING` at `at`, whose text is in the same buffer.
fn name(words: &[u64], at: usize) -> Vec<u16> {
    let units = usize::from(words[at / 8] as u16) / 2;
    let start = words.as_ptr() as usize;
    let Some(from) = (words[at / 8 + 1] as usize).checked_sub(start) else {
        return Vec::new();
    };
    if from % 2 != 0 || from + units * 2 > words.len() * 8 {
        return Vec::new();
    }
    let unit = |n: usize| (words[(from + n * 2) / 8] >> ((from + n * 2) % 8 * 8)) as u16;
    (0..units).map(unit).collect()
}

/// A process at one moment.
#[derive(Clone, Debug, Default)]
pub struct Raw {
    pub pid: u32,
    /// The number of the one that started it, which may be another's by now.
    pub parent: u32,
    /// In 100 ns since 1601, by the clock as it was then. 0 when Windows does not say.
    pub created: u64,
    /// Of processors, in 100 ns.
    pub time: u64,
    /// The private working set, in bytes.
    pub private: u64,
    /// Bytes read, written and otherwise moved. The last has what goes over the network: a socket is neither read nor
    /// written for Windows (docs/system-monitor-m2.md).
    pub moved: u64,
    pub threads: u32,
    pub session: u32,
    pub name: Vec<u16>,
}

/// All that Windows says are running. The one that stands for idle time is none.
pub fn processes() -> Result<(Vec<Raw>, Taken), Lack> {
    #[cfg(feature = "trial")]
    if let (Some(made), at) = taken(crate::trial::processes::list) {
        return Ok((made, at));
    }
    let (words, taken) = taken(|| query(PROCESSES));
    let words = words.map_err(lack_of)?;
    let read = |at: usize| words[at / 8];
    let all = entries(&words, 256).map(|at| Raw {
        threads: (read(at) >> 32) as u32,
        private: read(at + 8),
        created: read(at + 32),
        time: read(at + 40).wrapping_add(read(at + 48)),
        name: name(&words, at + 56),
        pid: read(at + 80) as u32,
        parent: read(at + 88) as u32,
        session: (read(at + 96) >> 32) as u32,
        moved: (read(at + 232))
            .wrapping_add(read(at + 240))
            .wrapping_add(read(at + 248)),
    });
    let mut all: Vec<Raw> = all.collect();
    all.retain(|p| p.pid != 0);
    #[cfg(feature = "trial")]
    crate::trial::hide_created(&mut all);
    if all.is_empty() {
        return Err(Lack::Unreasonable);
    }
    Ok((all, taken))
}

/// Which start of Windows this is: another number at the next, whatever the clock says then. It is when the first process
/// began, which stays as it was written down.
pub fn boot() -> u64 {
    const FIRST: u64 = 4;
    let words = query(PROCESSES).unwrap_or_default();
    let first = entries(&words, 256).find(|at| words[(at + 80) / 8] == FIRST);
    first.map_or(0, |at| words[(at + 32) / 8])
}

/// The number that no two processes of one start of Windows share, by the process's number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sequences {
    Of(HashMap<u32, u64>),
    /// An older Windows.
    Unsupported,
    Refused,
}

pub fn sequences() -> Result<Sequences, Lack> {
    #[cfg(feature = "trial")]
    if crate::trial::wants("sequences-unsupported") {
        return Ok(Sequences::Unsupported);
    }
    #[cfg(feature = "trial")]
    if let Some(made) = crate::trial::processes::sequences() {
        return Ok(Sequences::Of(made));
    }
    match query(BASIC) {
        Ok(words) => {
            let of = entries(&words, 48).map(|at| (words[at / 8 + 1] as u32, words[at / 8 + 3]));
            #[cfg_attr(not(feature = "trial"), allow(unused_mut))]
            let mut of: HashMap<u32, u64> = of.collect();
            #[cfg(feature = "trial")]
            crate::trial::hide_sequence(&mut of);
            Ok(Sequences::Of(of))
        }
        Err(STATUS_INVALID_INFO_CLASS | STATUS_NOT_IMPLEMENTED) => Ok(Sequences::Unsupported),
        Err(STATUS_ACCESS_DENIED) => Ok(Sequences::Refused),
        Err(status) => Err(lack_of(status)),
    }
}

/// What one logical processor has done since Windows started, in 100 ns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Processor {
    pub idle: u64,
    /// With the idle time.
    pub all: u64,
}

/// Those of each group (SM-EDGE-308).
pub type Groups = Vec<Result<Vec<Processor>, Lack>>;

pub fn processors() -> (Groups, Taken) {
    taken(|| {
        // SAFETY: a call by value.
        let groups = unsafe { GetActiveProcessorGroupCount() };
        (0..groups).map(group).collect()
    })
}

/// How many logical processors there are.
pub fn processor_count() -> u32 {
    const ALL_GROUPS: u16 = 0xffff;
    // SAFETY: a call by value.
    unsafe { GetActiveProcessorCount(ALL_GROUPS) }.max(1)
}

fn group(number: u16) -> Result<Vec<Processor>, Lack> {
    // SAFETY: a call by value.
    let count = unsafe { GetActiveProcessorCount(number) } as usize;
    // Six words for each: idle, kernel with idle, user, and three of no use here.
    let mut words = vec![0_u64; count * 6];
    let mut needed = 0;
    // SAFETY: both buffers are as long as said and outlive the call.
    let status = unsafe {
        NtQuerySystemInformationEx(
            PROCESSORS,
            (&raw const number).cast(),
            size_of::<u16>() as u32,
            words.as_mut_ptr().cast(),
            (words.len() * 8) as u32,
            &mut needed,
        )
    };
    if status != STATUS_SUCCESS {
        return Err(lack_of(status));
    }
    if count == 0 || needed as usize != words.len() * 8 {
        return Err(Lack::Unreasonable);
    }
    let of = |w: &[u64]| Processor {
        idle: w[0],
        all: w[1].wrapping_add(w[2]),
    };
    Ok(words.as_chunks::<6>().0.iter().map(|w| of(w)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_is_in_both_lists() {
        let (all, _) = processes().unwrap();
        let own = all.iter().find(|p| p.pid == std::process::id()).unwrap();
        let name = std::env::current_exe().unwrap();
        let name = name.file_name().unwrap().to_str().unwrap();
        assert_eq!(String::from_utf16(&own.name).unwrap(), name);
        assert_eq!(own.created, crate::system::own_process().began);
        assert!(own.threads >= 1 && own.private > 100_000);
        assert!(all.iter().all(|p| p.pid != 0));
        match sequences().unwrap() {
            Sequences::Of(of) => assert!(of.contains_key(&own.pid)),
            // It has none, or does not say them to everybody.
            Sequences::Unsupported | Sequences::Refused => {}
        }
    }

    #[test]
    fn every_processor_is_listed_and_goes_on() {
        let count = processor_count() as usize;
        let first = processors().0;
        let all: Vec<_> = first.iter().flat_map(|g| g.clone().unwrap()).collect();
        assert_eq!(all.len(), count);
        assert!(all.iter().all(|p| p.idle <= p.all));
        std::thread::sleep(std::time::Duration::from_millis(100));
        let then: u64 = all.iter().map(|p| p.all).sum();
        let now = processors().0;
        let now: u64 = now
            .into_iter()
            .flat_map(Result::unwrap)
            .map(|p| p.all)
            .sum();
        assert!(now > then);
    }

    #[test]
    fn a_list_that_is_cut_short_ends_there() {
        let words = [16, 0, 1 << 20, 0, 0, 0];
        assert_eq!(entries(&words, 16).collect::<Vec<_>>(), [0, 16]);
        assert_eq!(entries(&words, 48).collect::<Vec<_>>(), [0]);
        // A name that is not in the buffer.
        assert!(name(&[6, 12345], 0).is_empty());
        assert!(name(&[6, u64::MAX], 0).is_empty());
    }
}
