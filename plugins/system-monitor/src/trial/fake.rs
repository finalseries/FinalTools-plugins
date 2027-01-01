//! A computer that is made up: as long as there is a file `made-up.json`, everything the page of performance shows comes from
//! that, and no device of this computer is asked. The file has when it began (microseconds since 1970) and what each device
//! says from which moment on, in milliseconds since then: `[[0, [0.5]], [20000, [0]], [40000, "none"], [60000, "hangs"]]`.
//! With `every` it begins again after so many. The names are numbers of UTF-16, so that any can be given.
//!
//!   processors   for each group, for each of its logical processors: the share
//!   memory       the share that is in use
//!   battery      the percent
//!   disks        `name`, and `now`: the share of the time, what is read and what is written each second
//!   volumes      `letter`, and `on`: the places of its disks among them, or null if that is not known
//!   networks     `name`, `hardware`, and `now`: what is received and what is sent each second
//!   cards        `name`, and `now`: the share, the memory of its own and what is shared
//!
//! `{"once": [0.5]}` is there the first time it is read, and then it does not answer. Instead of numbers: `none`, `reading`, `asleep`, `denied`, `hangs` (it does not answer), `away` (it is not plugged in).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use serde::Deserialize;

use super::{now, place, say};
use crate::metrics::cards::Load;
use crate::metrics::computer::{Battery, Charge, Network, Networks, Processors};
use crate::metrics::disks::{Disk, Kind, Space};
use crate::metrics::outside::{Outside, SHORT};
use crate::metrics::rate::sum;
use crate::metrics::sys::card::{About, Engine, Kind as Of, Sensors};
use crate::metrics::sys::chip::{Chip, Cores};
use crate::metrics::sys::computer::{Memory, Running};
use crate::metrics::sys::device::Temperature;
use crate::metrics::sys::plug::{By, Card, Disk as There, Plugged, Volume};
use crate::performance::plot::Plot;
use crate::source::{Lack, Shown};

const DISK: &str = "made-up-disk-";
const CARD: &str = "made-up-card-";

#[derive(Deserialize)]
#[serde(untagged)]
enum What {
    Is(Vec<f64>),
    Once {
        once: Vec<f64>,
        #[serde(skip)]
        is_read: AtomicBool,
    },
    Not(String),
}

type Times = Vec<(u64, What)>;

#[derive(Deserialize)]
struct Device {
    name: Vec<u16>,
    now: Times,
    #[serde(default)]
    hardware: bool,
}

#[derive(Deserialize)]
struct OnDisks {
    letter: char,
    on: Option<Vec<usize>>,
}

#[derive(Deserialize)]
struct Made {
    began: u64,
    every: Option<u64>,
    #[serde(default)]
    processors: Vec<Vec<Times>>,
    #[serde(default)]
    memory: Times,
    #[serde(default)]
    battery: Times,
    #[serde(default)]
    disks: Vec<Device>,
    #[serde(default)]
    volumes: Vec<OnDisks>,
    #[serde(default)]
    networks: Vec<Device>,
    #[serde(default)]
    cards: Vec<Device>,
}

/// Whether there is a computer that is made up. What is not in it is not to come from the real one.
pub fn is_there() -> bool {
    made().is_some()
}

fn made() -> Option<Arc<Made>> {
    static LAST: Mutex<Option<(SystemTime, Arc<Made>)>> = Mutex::new(None);
    let path = place()?.join("made-up.json");
    let written = std::fs::metadata(&path).ok()?.modified().ok()?;
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((of, made)) = &*last {
        if *of == written {
            return Some(made.clone());
        }
    }
    let made = serde_json::from_slice(&std::fs::read(&path).ok()?);
    let made: Made = made.expect("made-up.json is not as it should be");
    let made = Arc::new(made);
    *last = Some((written, made.clone()));
    Some(made)
}

impl Made {
    fn at<'a>(&self, of: &'a Times) -> &'a What {
        const AWAY: &What = &What::Not(String::new());
        let passed = now().saturating_sub(self.began.into()) as u64 / 1000;
        let passed = self.every.map_or(passed, |every| passed % every);
        let is = of.iter().rev().find(|(from, _)| *from <= passed);
        is.map_or(AWAY, |(_, what)| what)
    }

    fn is_away(&self, of: &Times) -> bool {
        matches!(self.at(of), What::Not(why) if why.is_empty() || why == "away")
    }

    /// Its numbers, or why there are none. It is waited for one that does not answer.
    fn read(&self, of: &Times) -> [Shown<f64>; 3] {
        let is_silent = |what: &What| match what {
            What::Is(_) => false,
            What::Once { is_read, .. } => is_read.swap(true, Ordering::Relaxed),
            What::Not(why) => why == "hangs",
        };
        let what = loop {
            let what = self.at(of);
            if !is_silent(what) {
                break what;
            }
            std::thread::sleep(Duration::from_millis(20));
            // Another computer is made up: what this one would have said is of no use any more.
            if !made().is_some_and(|made| std::ptr::eq(&*made, self)) {
                return [Shown::Reading; 3];
            }
        };
        match what {
            What::Is(all) | What::Once { once: all, .. } => {
                let number = |n: usize| Shown::Value(all.get(n).copied().unwrap_or(0.));
                [number(0), number(1), number(2)]
            }
            What::Not(why) => {
                let lack = match why.as_str() {
                    "reading" => return [Shown::Reading; 3],
                    "asleep" => Lack::Asleep,
                    "denied" => Lack::Denied,
                    _ => Lack::Unknown,
                };
                [Shown::Unavailable(lack); 3]
            }
        }
    }
}

fn only(of: Shown<f64>) -> Result<f64, Lack> {
    match of {
        Shown::Value(value) => Ok(value),
        Shown::Unavailable(lack) => Err(lack),
        Shown::Reading => Err(Lack::Unknown),
    }
}

pub fn processors() -> Option<Result<Processors, Lack>> {
    let made = made()?;
    let mut lack = None;
    let mut of = |group: &Vec<Times>| -> Vec<Shown<f64>> {
        let each: Vec<_> = group.iter().map(|p| made.read(p)[0]).collect();
        // A group is read as a whole.
        if let Some(Shown::Unavailable(why)) = each.first() {
            lack = Some(*why);
            return Vec::new();
        }
        each
    };
    let each: Vec<Vec<_>> = made.processors.iter().map(&mut of).collect();
    let parts: Vec<_> = each.iter().flatten().copied().collect();
    let of = sum(parts.iter().copied());
    let all = match lack {
        Some(lack) => Shown::Unavailable(lack),
        // As with the real ones: not of those that are left.
        None if of.missing > 0 => Shown::Reading,
        None => of.sum.map(|sum| sum / parts.len() as f64),
    };
    let chip = Chip {
        name: Some(Outside::of("Example Processor 12", SHORT)),
        cores: Shown::Value(Cores {
            all: 12,
            saving: 4,
            threads: 20,
        }),
        base: Some(3_600_000_000),
    };
    Some(Ok(Processors {
        clock: all.map(|share| 2_400_000_000 + (share * 2e9) as u64),
        warmth: crate::heat::client::now(),
        all,
        each,
        chip: Arc::new(chip),
    }))
}

pub fn memory() -> Option<Result<Memory, Lack>> {
    let made = made()?;
    const TOTAL: u64 = 1 << 34;
    Some(only(made.read(&made.memory)[0]).map(|share| {
        let used = (share * TOTAL as f64) as u64;
        Memory {
            total: TOTAL,
            available: TOTAL - used,
            committed: used,
            limit: TOTAL,
            running: Running {
                processes: 168,
                threads: 2431,
                up: Duration::from_secs(22_320),
            },
        }
    }))
}

pub fn battery() -> Option<Result<Option<Battery>, Lack>> {
    let made = made()?;
    if made.is_away(&made.battery) {
        return Some(Ok(None));
    }
    Some(Ok(Some(Battery {
        percent: made.read(&made.battery)[0].map(|n| n as u8),
        charge: Shown::Value(Charge::OnBattery),
    })))
}

pub fn network() -> Option<Result<Networks, Lack>> {
    let made = made()?;
    let mut each = Vec::new();
    for (n, of) in made.networks.iter().enumerate() {
        if made.is_away(&of.now) {
            continue;
        }
        let [received, sent, _] = made.read(&of.now);
        each.push(Network {
            key: (n as u64, n as u128 + 1),
            name: Outside::new(&of.name, SHORT),
            kind: Outside::default(),
            is_hardware: of.hardware,
            received,
            sent,
        });
    }
    let of = |part: fn(&Network) -> Shown<f64>| {
        let all = each.iter().filter(|n| n.is_hardware);
        sum(all.map(part))
    };
    Some(Ok(Networks {
        received: of(|n| n.received),
        sent: of(|n| n.sent),
        each,
    }))
}

fn plugged(of: &str, n: usize) -> Plugged {
    Plugged {
        // So that they are in the order of their numbers.
        path: format!("{of}{n:03}"),
        since: 0,
    }
}

/// The disks, the volumes and the cards that are there.
pub fn devices() -> Option<(Vec<There>, Vec<Volume>, Vec<Card>)> {
    let made = made()?;
    let there = |all: &[Device], is: &str| -> Vec<(usize, Plugged)> {
        let all = all.iter().enumerate();
        all.filter(|(_, d)| !made.is_away(&d.now))
            .map(|(n, _)| (n, plugged(is, n)))
            .collect()
    };
    let disks = there(&made.disks, DISK).into_iter();
    let volumes = made.volumes.iter().map(|v| Volume {
        letter: v.letter,
        device: format!("made-up-volume-{}", v.letter),
        path: None,
    });
    let cards = there(&made.cards, CARD)
        .into_iter()
        .map(|(n, plugged)| Card {
            plugged,
            node: String::new(),
            number: n as u64,
            name: Outside::new(&made.cards[n].name, SHORT),
            by: By::Itself,
        });
    let disks = disks.map(|(_, plugged)| There {
        plugged,
        mark: None,
        by: By::Itself,
    });
    Some((disks.collect(), volumes.collect(), cards.collect()))
}

fn number(of: &Plugged, is: &str) -> Option<usize> {
    of.path.strip_prefix(is)?.parse().ok()
}

pub fn disk(of: &Plugged) -> Option<Result<Disk, Lack>> {
    let n = number(of, DISK)?;
    let Some(made) = made() else {
        return Some(Err(Lack::Unknown));
    };
    let device = made.disks.get(n)?;
    let [active, read, written] = made.read(&device.now);
    Some(Ok(Disk {
        bus: Some(17),
        revision: None,
        number: Shown::Value(n as u32),
        name: Shown::Value(Outside::new(&device.name, SHORT)),
        own: Shown::Value(Outside::default()),
        kind: Shown::Value(Kind::SolidState),
        size: Shown::Value(1 << 40),
        read,
        written,
        active,
        temperature: active.map(|share| Temperature {
            now: (38. + share * 10.).round(),
            warning: Some(82.),
        }),
    }))
}

/// And the disks it is on, if that is known.
pub fn volume(of: &str) -> Option<(Space, Option<Vec<Plugged>>)> {
    let made = made()?;
    let is = |v: &&OnDisks| of == format!("made-up-volume-{}", v.letter);
    let volume = made.volumes.iter().find(is)?;
    let space = Space {
        size: Shown::Value(1 << 40),
        free: Shown::Value(1 << 39),
        format: Some("NTFS"),
    };
    let on = |on: &Vec<usize>| on.iter().map(|n| plugged(DISK, *n)).collect();
    Some((space, volume.on.as_ref().map(on)))
}

pub fn card(of: &Plugged) -> Option<Result<Load, Lack>> {
    let n = number(of, CARD)?;
    let Some(made) = made() else {
        return Some(Err(Lack::Unknown));
    };
    let device = made.cards.get(n)?;
    let [usage, dedicated, shared] = made.read(&device.now);
    // The last one is a card by itself, and those before it are in the processor.
    let is_separate = n + 1 == made.cards.len();
    let about = About {
        kind: match is_separate {
            true => Of::Separate,
            false => Of::BuiltIn,
        },
        engines: vec![Engine::Draw, Engine::Copy, Engine::Encode, Engine::Decode],
        dedicated: Some(if is_separate { 8 << 30 } else { 128 << 20 }),
        shared: Some(8 << 30),
    };
    // Those in the processor measure nothing.
    let sensors = usage.map(|share| match is_separate {
        true => Sensors {
            fan: Some(1200),
            memory_clock: Some(1_500_000_000),
            temperature: Some((45. + share * 30.).round()),
            hottest: Some(88.),
            clock: Some(1_400_000_000 + (share * 1e9) as u64),
            fastest: Some(2_600_000_000),
            power: Some(0.1 + share * 0.7),
        },
        false => Sensors::default(),
    });
    let part = |by: f64| usage.map(|share| share * by);
    let engines = vec![
        (Engine::Draw, usage),
        (Engine::Copy, part(0.2)),
        (Engine::Encode, part(0.)),
        (Engine::Decode, part(0.4)),
    ];
    Some(only(dedicated).and_then(|dedicated| {
        Ok(Load {
            is_software: false,
            about: Arc::new(about),
            usage,
            engines,
            dedicated: dedicated as u64,
            shared: only(shared)? as u64,
            sensors,
            processes: super::processes::on_card(n),
        })
    }))
}

/// What was painted of a chart, if a file `draws` is there: when it was, how long before that its right end is, how much of
/// the time and how much is at the top, and for each line its runs and its gaps, all from 0 to 1.
pub fn drew(name: &str, time: (Duration, Instant), wide: f32, top: f64, plots: &[Plot]) {
    if !super::wants("draws") {
        return;
    }
    let (range, at) = time;
    let point = |(x, y): &(f32, f32)| format!("{:.5},{:.5}", x / wide, y);
    let run = |run: &Vec<(f32, f32)>| run.iter().map(point).collect::<Vec<_>>().join(" ");
    let line = |plot: &Plot| {
        let runs: Vec<_> = plot.runs.iter().map(run).collect();
        let gap = |(from, to): &(f32, f32)| format!("{:.5},{:.5}", from / wide, to / wide);
        let gaps: Vec<_> = plot.gaps.iter().map(gap).collect();
        format!("{}|{}", runs.join(";"), gaps.join(" "))
    };
    let lines: Vec<_> = plots.iter().map(line).collect();
    let line = format!(
        "{}/{}/{name}/{}/{top}/{}",
        now(),
        // The same may be painted again later.
        at.elapsed().as_micros(),
        range.as_secs_f64(),
        lines.join("/")
    );
    say("drawn.txt", &line);
}
