//! The processes as Windows lists them, read in one call and without opening any of them.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::time::Instant;

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: u32, out: *mut c_void, len: u32, needed: *mut u32) -> i32;
}

const PROCESSES: u32 = 5;
/// `SystemBasicProcessInformation` in winternl.h of SDK 10.0.26100: from build 26100.4770 on.
const BASIC: u32 = 252;
const TOO_SMALL: i32 = 0xC000_0004_u32 as i32;

/// The answer of `class`, in words, so that it is aligned. The error is the NTSTATUS.
fn query(class: u32) -> Result<Vec<u64>, i32> {
    let mut words = vec![0_u64; 128 << 10];
    loop {
        let mut needed = 0;
        let len = (words.len() * 8) as u32;
        // SAFETY: the buffer is `len` bytes long and outlives the call.
        match unsafe {
            NtQuerySystemInformation(class, words.as_mut_ptr().cast(), len, &mut needed)
        } {
            0 => return Ok(words),
            TOO_SMALL => words.resize((needed as usize / 8 + (16 << 10)).max(words.len() * 2), 0),
            status => return Err(status),
        }
    }
}

/// Where each entry begins, in bytes.
fn entries(words: &[u64]) -> impl Iterator<Item = usize> + '_ {
    let mut next = Some(0);
    std::iter::from_fn(move || {
        let at = next?;
        let step = words[at / 8] as u32 as usize;
        next = (step != 0).then_some(at + step);
        Some(at)
    })
}

/// The `UNICODE_STRING` at `at`, whose text is in the same buffer.
fn name(words: &[u64], at: usize) -> String {
    let len = words[at / 8] as u16 as usize / 2;
    let text = words[at / 8 + 1] as usize;
    let start = words.as_ptr() as usize;
    if len == 0 || text < start || text + len * 2 > start + words.len() * 8 {
        return String::new();
    }
    // SAFETY: just checked to lie within the buffer, which Windows filled; u16 needs no more alignment than it has.
    let units = unsafe { std::slice::from_raw_parts(text as *const u16, len) };
    String::from_utf16_lossy(units)
}

pub struct Process {
    pub name: String,
    pub pid: u32,
    pub parent: u32,
    pub created: u64,
    /// In 100 ns.
    pub time: u64,
    pub private: u64,
    pub moved: u64,
}

pub fn processes() -> Result<Vec<Process>, i32> {
    let words = query(PROCESSES)?;
    let read = |at: usize| words[at / 8];
    Ok(entries(&words)
        .map(|at| Process {
            private: read(at + 8),
            created: read(at + 32),
            time: read(at + 40) + read(at + 48),
            name: name(&words, at + 56),
            pid: read(at + 80) as u32,
            parent: read(at + 88) as u32,
            moved: read(at + 232) + read(at + 240),
        })
        .collect())
}

/// Each process's number and its sequence number.
#[allow(dead_code)]
pub fn sequence() -> Result<HashMap<u32, u64>, i32> {
    let words = query(BASIC)?;
    Ok(entries(&words)
        .map(|at| (words[at / 8 + 1] as u32, words[at / 8 + 3]))
        .collect())
}

/// A line of the table, as text: what costs time in the real thing is done here, off the window's thread.
#[derive(Clone)]
pub struct Row {
    pub pid: u32,
    pub depth: usize,
    pub cells: [String; 5],
}

#[derive(Default)]
pub struct Reader {
    last: HashMap<(u32, u64), (u64, u64)>,
    at: Option<Instant>,
}

impl Reader {
    /// The processes, busiest first, and made-up ones until there are `rows`.
    pub fn read(&mut self, rows: usize) -> Vec<Row> {
        let Ok(list) = processes() else {
            return Vec::new();
        };
        let now = Instant::now();
        let passed = self.at.replace(now).map(|t| (now - t).as_secs_f64());
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
        let pids: HashSet<u32> = list.iter().map(|p| p.pid).filter(|p| *p != 0).collect();
        let mut seen = HashMap::new();
        let mut out: Vec<(f64, Row)> = Vec::with_capacity(rows);
        for p in list.iter().filter(|p| p.pid != 0) {
            let key = (p.pid, p.created);
            seen.insert(key, (p.time, p.moved));
            let rate = self.last.get(&key).zip(passed).map(|((time, moved), s)| {
                let cpu = (p.time.saturating_sub(*time)) as f64 / 1e5 / s / cores;
                (cpu, p.moved.saturating_sub(*moved) as f64 / s / 1e3)
            });
            let cells = [
                p.name.clone(),
                p.pid.to_string(),
                rate.map_or("读取中".into(), |r| format!("{:.1}%", r.0)),
                format!("{:.1} MB", p.private as f64 / 1048576.),
                rate.map_or("读取中".into(), |r| format!("{:.0} KB/s", r.1)),
            ];
            let row = Row {
                pid: p.pid,
                depth: usize::from(pids.contains(&p.parent)),
                cells,
            };
            out.push((rate.map_or(0., |r| r.0), row));
        }
        self.last = seen;
        out.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.pid.cmp(&b.1.pid)));
        let mut out: Vec<Row> = out.into_iter().map(|r| r.1).collect();
        for n in out.len()..rows {
            let pid = 1_000_000 + n as u32;
            let tick = self.at.map_or(0, |_| self.last.len()) + n;
            out.push(Row {
                pid,
                depth: n % 4,
                cells: [
                    format!("假程序-{n}.exe"),
                    pid.to_string(),
                    format!("{}.{}%", tick % 3, tick % 10),
                    format!("{} MB", n % 900),
                    format!("{} KB/s", tick % 77),
                ],
            });
        }
        out
    }
}
