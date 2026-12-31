//! A history that was never recorded: as long as a test wants it, and with values that can be told beforehand from the place
//! of a minute. And a second way to read one, which has nothing of the program's own in it but the order of the bytes as
//! `docs/system-monitor-m10.md` gives it: what a test says of what is on the disk is not to rest on what it tests.
#![allow(dead_code)]

pub mod seen;

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use system_monitor::history::segment::{About, Segment};
use system_monitor::history::shelf::name;
use system_monitor::history::{
    Busy, Cell, Charging, Gap, Key, Kind, Minute, Name, Part, Program, Time, Top,
};
use system_monitor::metrics::computer::Charge;
use system_monitor::metrics::outside::{Outside, LONG};

/// The one of the acceptance of the space (SM-REQ-1025).
pub const USUAL: Computer = Computer {
    disks: 4,
    networks: 4,
    cards: 2,
    battery: true,
    new: 5,
    letters: 32,
};
/// As many devices as SM-EDGE-1011 has.
pub const LARGE: Computer = Computer {
    disks: 32,
    networks: 64,
    ..USUAL
};
/// So many minutes are one hour of it.
pub const HOUR: u64 = 60;

#[derive(Clone, Copy)]
pub struct Computer {
    pub disks: u64,
    pub networks: u64,
    pub cards: u64,
    pub battery: bool,
    /// So many programs each minute that were in none before.
    pub new: u64,
    /// So long are their names.
    pub letters: usize,
}

/// The clock of the first minute, in milliseconds since 1970: 2026-12-01 00:00 in UTC.
pub const BEGAN: i64 = 1_796_083_200_000;

/// Which start of Windows it was then: when, in 100 ns since 1601.
fn started(place: u64) -> u64 {
    let day = place / (24 * HOUR);
    let at = BEGAN as u64 + day * (24 * HOUR + 10) * 60_000 - 30_000;
    (at + 11_644_473_600_000) * 10_000
}

fn called(text: &str) -> Name {
    Some(Arc::new(Outside::of(text, LONG)))
}

fn value(average: f64, most: f64) -> Cell {
    Cell::Value {
        average: average as f32,
        most: most as f32,
        seconds: 60,
    }
}

/// Between 0 and 1, and another for each place and each line.
fn wave(place: u64, of: u64) -> f64 {
    let slow = (place as f64 / (97. + of as f64 * 13.)).sin();
    let fast = (place as f64 * 0.7 + of as f64).sin();
    0.5 + 0.35 * slow + 0.1 * fast
}

/// The minute at that place. Each 1,000th from the 500th on has a peak of the processors, each from the 700th on they were
/// at nothing at all, and from the 900th on ten minutes of them are not known.
pub fn minute(place: u64, computer: Computer) -> Minute {
    let mut items = Vec::new();
    let mut part = |kind, id, text: &str, cells, more| {
        let key = match id {
            0 => Key::only(kind),
            id => Key {
                kind,
                id: id << 32 | 0x9e37,
            },
        };
        items.push(Part {
            key,
            name: if id == 0 { None } else { called(text) },
            cells,
            more,
        });
    };
    let busy = wave(place, 0);
    let processors = match place % 1000 {
        500 => value(0.9, 1.),
        700 => value(0., 0.),
        900..910 => Cell::Gap(Gap::Unavailable),
        _ => value(busy * 0.8, busy * 0.8 + 0.1),
    };
    part(Kind::Processors, 0, "", vec![processors], 0);
    let memory = (8. + 6. * wave(place, 1)) * (1u64 << 30) as f64;
    part(
        Kind::Memory,
        0,
        "",
        vec![value(memory, memory * 1.02)],
        32 << 30,
    );
    let rate = |of| wave(place, of).powi(4) * 40e6;
    for n in 0..computer.disks {
        let busy = wave(place, 10 + n);
        let letter = char::from(b'C' + (n % 24) as u8);
        let cells = vec![
            value(busy * 0.5, busy),
            value(rate(20 + n), rate(20 + n) * 3.),
            value(rate(30 + n), rate(30 + n) * 2.),
        ];
        let text = format!("Made Up Disk {} TB ({letter}:)", n + 1);
        part(Kind::Disk, n + 1, &text, cells, 0);
    }
    let both = |of| {
        vec![
            value(rate(of), rate(of) * 2.),
            value(rate(of + 1), rate(of + 1)),
        ]
    };
    part(Kind::Total, 0, "", both(40), 0);
    for n in 0..computer.networks {
        let text = format!("Made Up Ethernet Controller #{}", n + 1);
        part(Kind::Network, n + 1, &text, both(50 + n), 0);
    }
    for n in 0..computer.cards {
        let used = wave(place, 130 + n);
        let cells = vec![value(used * 0.6, used), value(used * 8e9, used * 8.5e9)];
        part(
            Kind::Card,
            n + 1,
            &format!("Made Up Graphics {}", n + 1),
            cells,
            0,
        );
    }
    if computer.battery {
        let state = match place / 180 % 2 {
            0 => Charge::OnBattery,
            _ => Charge::Charging,
        };
        let more = Charging {
            charge: Some(state),
            changed: place.is_multiple_of(180),
        };
        let level = (place % 360) as f64 / 180. - 1.;
        part(
            Kind::Battery,
            0,
            "",
            vec![value(level.abs(), level.abs())],
            more.number(),
        );
    }
    // Fifteen of the busiest: some that came in this minute, and the others that are always there.
    let fresh = |n: u64| {
        let number = place * computer.new + n;
        Program {
            pid: 1000 + (number % 60_000) as u32 * 4,
            created: started(place) + 300_000_000 + number * 7919,
            boot: started(place),
            name: called(&format!(
                "{number:0long$}.exe",
                long = computer.letters.saturating_sub(4)
            )),
        }
    };
    let old = |n: u64| Program {
        pid: 40 + n as u32 * 4,
        created: started(place) + 1000 + n,
        boot: started(place),
        name: called(&format!("always-{n}.exe")),
    };
    let programs = (0..computer.new).map(fresh);
    let programs: Vec<Program> = programs.chain((computer.new..15).map(old)).collect();
    let top = |first: u16, unit: f32| Top {
        all: (0..5)
            .map(|n| Busy {
                program: first + n,
                average: unit / f32::from(n + 2),
                seconds: 60,
            })
            .collect(),
        uncounted: (place % 3) as u16,
    };
    let day = place % (24 * HOUR);
    Minute {
        time: Time {
            // Each day it was on for 24 hours, and then off for ten minutes.
            at: BEGAN + (place + place / (24 * HOUR) * 10) as i64 * 60_000,
            minute: day as u32,
            run: 100 + (place / (24 * HOUR)) as u32,
            boot: started(place),
            seconds: 60,
            before: (day == 0 && place > 0).then_some(Gap::NotRunning),
        },
        items,
        programs,
        tops: [top(0, 1.), top(5, 4e9), top(10, 1e7)],
    }
}

/// `count` minutes in the folder of all data, as if `agreed` was the range that was chosen.
pub fn record(data: &Path, count: u64, computer: Computer, agreed: Option<u32>) {
    record_at(data, count, computer, agreed, |_| 0);
}

/// The same with the clock of each one so many milliseconds off.
pub fn record_at(
    data: &Path,
    count: u64,
    computer: Computer,
    agreed: Option<u32>,
    off: impl Fn(u64) -> i64 + Sync,
) {
    let folder = data.join("history");
    std::fs::create_dir_all(&folder).unwrap();
    let hours: Vec<u64> = (0..count).step_by(HOUR as usize).collect();
    let (folder, off) = (&folder, &off);
    std::thread::scope(|threads| {
        for own in hours.chunks(hours.len().div_ceil(8).max(1)) {
            threads.spawn(move || {
                for first in own {
                    let mut segment = Segment::new(About {
                        first: *first,
                        salt: [7; 16],
                        agreed,
                        after: None,
                    });
                    for place in *first..count.min(first + HOUR) {
                        let mut minute = minute(place, computer);
                        minute.time.at += off(place);
                        segment.push(minute);
                    }
                    std::fs::write(folder.join(name(*first)), segment.bytes()).unwrap();
                }
            });
        }
    });
}

/// One minute as the second way finds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    pub at: i64,
    pub minute: u32,
    pub run: u32,
    pub seconds: u8,
    /// The number of why there is nothing between the one before and this.
    pub before: u8,
    /// Of everything there is of it: the same only when nothing of it is another.
    pub sum: u64,
    /// The names of the programs that were the busiest.
    pub programs: Vec<String>,
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, long: usize) -> &'a [u8] {
        let (own, rest) = self.0.split_at(long);
        self.0 = rest;
        own
    }
    fn number(&mut self, long: usize) -> u64 {
        let own = self.take(long).iter().rev();
        own.fold(0, |n, b| n << 8 | u64::from(*b))
    }
    fn text(&mut self) -> Vec<u16> {
        let how = self.number(1);
        if how == 4 {
            return vec![0xffff];
        }
        let each = if how & 2 == 0 { 1 } else { 2 };
        let long = self.number(2);
        (0..long).map(|_| self.number(each) as u16).collect()
    }
}

/// What the numbers are that say what an item is, and how much there is of each of its minutes.
fn long_of(kind: u64) -> (usize, usize) {
    match kind {
        1 => (1, 0),
        2 | 7 => (1, 8),
        3 => (3, 0),
        4 => (2, 8),
        5 | 6 => (2, 0),
        other => panic!("an item of the kind {other}"),
    }
}

/// What it is called, and all there is of it in one minute.
type Item = (Vec<u16>, Vec<u8>);

fn read(file: &[u8]) -> (u64, Vec<Told>) {
    let mut head = Bytes(file);
    assert_eq!(head.take(8), b"SMHISTRY");
    assert_eq!(head.number(4), 1);
    let count = head.number(4) as usize;
    let mut sections = Vec::new();
    for _ in 0..count {
        let (at, long) = (head.number(4) as usize, head.number(4) as usize);
        let own = &file[at..at + long];
        assert_eq!(head.number(4), u64::from(crc32fast::hash(own)));
        sections.push(own);
    }
    let first = Bytes(sections[0]).number(8);
    let mut boots = Bytes(&sections[0][8 + 16 + 4 + 1..]);
    let boots: Vec<u64> = (0..boots.number(4)).map(|_| boots.number(8)).collect();

    let mut times = Bytes(sections[1]);
    let minutes = times.number(4) as usize;
    let mut sums: Vec<DefaultHasher> = Vec::new();
    let mut all = Vec::new();
    for _ in 0..minutes {
        let (at, minute, run) = (times.number(8), times.number(4), times.number(4));
        let boot = boots[times.number(2) as usize];
        let (seconds, before) = (times.number(1) as u8, times.number(1) as u8);
        let mut sum = DefaultHasher::new();
        (at, minute, run, boot, seconds, before).hash(&mut sum);
        sums.push(sum);
        all.push(Told {
            at: at as i64,
            minute: minute as u32,
            run: run as u32,
            seconds,
            before,
            sum: 0,
            programs: Vec::new(),
        });
    }

    let mut items = Bytes(sections[2]);
    assert_eq!(items.number(4) as usize, count - 5);
    // In no order of their own: when a minute goes, another item may be the first that came.
    let mut own: Vec<BTreeMap<(u64, u64), Item>> = vec![BTreeMap::new(); minutes];
    for values in &sections[5..] {
        let (kind, id, name) = (items.number(1), items.number(8), items.text());
        let (lines, more) = long_of(kind);
        assert_eq!(values.len(), minutes * (lines * 9 + more));
        let (cells, rest) = values.split_at(minutes * lines * 9);
        for (n, own) in own.iter_mut().enumerate() {
            let cells = &cells[n * lines * 9..(n + 1) * lines * 9];
            // Nothing at all was there of it then.
            if cells.chunks(9).all(|c| c[8] == 128 + 10) {
                continue;
            }
            let all = [cells, &rest[n * more..(n + 1) * more]].concat();
            let is_new = own.insert((kind, id), (name.clone(), all)).is_none();
            assert!(is_new);
        }
    }

    let mut from = Bytes(sections[3]);
    let (count, names) = (from.number(4), from.number(4));
    let names: Vec<Vec<u16>> = (0..names).map(|_| from.text()).collect();
    let mut programs = Vec::new();
    for _ in 0..count {
        let (pid, created) = (from.number(4), from.number(8));
        let boot = boots[from.number(2) as usize];
        programs.push((pid, created, boot, &names[from.number(2) as usize]));
    }
    let mut tops = Bytes(sections[4]);
    for (n, told) in all.iter_mut().enumerate() {
        own[n].hash(&mut sums[n]);
        for _ in 0..3 {
            let (uncounted, count) = (tops.number(2), tops.number(1));
            (uncounted, count).hash(&mut sums[n]);
            for _ in 0..count {
                let program = &programs[tops.number(2) as usize];
                (program, tops.take(5)).hash(&mut sums[n]);
                told.programs.push(String::from_utf16_lossy(program.3));
            }
        }
        told.sum = sums[n].finish();
    }
    assert!(tops.0.is_empty());
    (first, all)
}

/// The files of a history in order. None when the folder is not there, and only then.
pub fn files(folder: &Path) -> Vec<PathBuf> {
    let all = match std::fs::read_dir(folder) {
        Ok(all) => all,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => panic!("{}: {e}", folder.display()),
    };
    let mut all: Vec<PathBuf> = all.map(|e| e.unwrap().path()).collect();
    all.retain(|p| p.extension().is_some_and(|e| e == "bin"));
    all.sort();
    all
}

/// Every minute there is, by its place. `folder` is that of the history itself. Whoever has a file just now is waited for.
pub fn told(folder: &Path) -> BTreeMap<u64, Told> {
    let files = files(folder);
    let of = |path: &PathBuf| {
        for _ in 0..200 {
            match std::fs::read(path) {
                Ok(bytes) => return Some(read(&bytes)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(10)),
            }
        }
        panic!("{} cannot be read", path.display());
    };
    let of = &of;
    let mut all = BTreeMap::new();
    std::thread::scope(|threads| {
        let parts = files.chunks(files.len().div_ceil(8).max(1));
        let parts = parts.map(|own| threads.spawn(move || own.iter().filter_map(of).collect()));
        for part in parts.collect::<Vec<_>>() {
            let part: Vec<(u64, Vec<Told>)> = part.join().unwrap();
            for (first, minutes) in part {
                for (n, minute) in minutes.into_iter().enumerate() {
                    let is_new = all.insert(first + n as u64, minute).is_none();
                    assert!(is_new, "one place is there twice");
                }
            }
        }
    });
    all
}

/// So much room its files take.
pub fn bytes(folder: &Path) -> u64 {
    let unit = system_monitor::metrics::sys::device::unit(folder).unwrap();
    let of = |p: &PathBuf| std::fs::metadata(p).unwrap().len().next_multiple_of(unit);
    files(folder).iter().map(of).sum()
}
