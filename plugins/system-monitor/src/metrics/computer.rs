//! The processors, the memory, the battery and the network of the whole computer.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use super::outside::Outside;
use super::rate::{per_second, share_busy, sum, Span, Sum, Taken};
use super::sys::chip::{self, Chip, Counted, Speed};
use super::sys::computer::{self, Battery as Said, Memory};
use super::sys::list::{self, Groups, Processor};
use super::sys::network::{self, Interface};
use super::sys::taken;
use crate::source::{Lack, Shown};

/// From 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Processors {
    pub all: Shown<f64>,
    /// Each logical one, by its group.
    pub each: Vec<Vec<Shown<f64>>>,
    /// In hertz, on average of those that work.
    pub clock: Shown<u64>,
    /// In degrees, of the whole of it.
    pub warmth: Shown<f64>,
    pub chip: Arc<Chip>,
}

#[derive(Default)]
pub struct ProcessorReader {
    before: Option<(Groups, Taken)>,
    /// Only how much is done.
    is_brief: bool,
    chip: Option<Arc<Chip>>,
    speed: Option<Speed>,
    counted: Option<(Counted, Taken)>,
}

impl ProcessorReader {
    pub fn brief() -> ProcessorReader {
        ProcessorReader {
            is_brief: true,
            ..Default::default()
        }
    }

    pub fn read(&mut self, gap: Duration) -> Result<Processors, Lack> {
        #[cfg(feature = "trial")]
        if let Some(made) = crate::trial::fake::processors() {
            return made;
        }
        let read = super::read("processors", "", || Ok(list::processors()));
        let (groups, taken) = read.inspect_err(|_| self.before = None)?;
        let mut processors = self.take(groups, taken, gap);
        if !self.is_brief {
            // What could not be read is asked for again.
            let chip = self.chip.take().filter(|c| c.is_all());
            let chip = chip.unwrap_or_else(|| Arc::new(chip::chip()));
            processors.chip = self.chip.insert(chip).clone();
            processors.clock = self.clock(gap);
            processors.warmth = crate::heat::client::now();
        }
        Ok(processors)
    }

    fn clock(&mut self, gap: Duration) -> Shown<u64> {
        let before = self.counted.take();
        let speed = match self.speed.take().map_or_else(Speed::open, Ok) {
            Ok(speed) => &*self.speed.insert(speed),
            Err(lack) => return Shown::Unavailable(lack),
        };
        let (now, taken) = taken(|| speed.read());
        let now = match now {
            Ok(now) => now,
            Err(lack) => return Shown::Unavailable(lack),
        };
        self.counted = Some((now, taken));
        match before.filter(|(_, at)| taken.since(at, gap).is_some()) {
            None => Shown::Reading,
            Some((before, _)) => match chip::between(before, now) {
                Some(clock) => Shown::Value(clock),
                None => Shown::Unavailable(Lack::Unreasonable),
            },
        }
    }

    fn take(&mut self, groups: Groups, taken: Taken, gap: Duration) -> Processors {
        let before = self.before.replace((groups.clone(), taken));
        let before = before.filter(|(_, at)| taken.since(at, gap).is_some());
        let one = |old: Option<&Processor>, now: &Processor| match old {
            None => Shown::Reading,
            Some(old) => busy(old, now),
        };
        let mut each = Vec::with_capacity(groups.len());
        // One group that cannot be read leaves nothing to say of all (SM-EDGE-308).
        let mut lack = None;
        for (n, group) in groups.iter().enumerate() {
            let group = match group {
                Ok(group) => group,
                Err(why) => {
                    lack = Some(*why);
                    each.push(Vec::new());
                    continue;
                }
            };
            let old = before
                .as_ref()
                .and_then(|(old, _)| old.get(n)?.as_ref().ok());
            let old = old.filter(|old| old.len() == group.len());
            let of = |(n, now)| one(old.map(|old| &old[n]), now);
            each.push(group.iter().enumerate().map(of).collect());
        }
        let parts: Vec<Shown<f64>> = each.iter().flatten().copied().collect();
        let of = sum(parts.iter().copied());
        let all = match (lack, parts.len()) {
            (Some(lack), _) => Shown::Unavailable(lack),
            (None, 0) => Shown::Unavailable(Lack::Unreasonable),
            // Not of those that are left either.
            _ if of.missing > 0 => parts
                .iter()
                .find(|p| p.value().is_none())
                .copied()
                .unwrap_or(Shown::Reading),
            (None, count) => of.sum.map(|sum| sum / count as f64),
        };
        Processors {
            all,
            each,
            clock: Shown::Unavailable(Lack::NotProvided),
            warmth: Shown::Unavailable(Lack::NotProvided),
            chip: Arc::default(),
        }
    }
}

/// The time it was not idle, of the time it counted itself: both are counted at the same moment.
fn busy(before: &Processor, now: &Processor) -> Shown<f64> {
    let passed = now.all.checked_sub(before.all).map(|p| p as f64 / 1e7);
    match passed {
        // Time does not stand still: it does not count (SM-EDGE-305), and that is not the same as being idle.
        None | Some(0.) => Shown::Unavailable(Lack::Unreasonable),
        Some(passed) => {
            let span = Span {
                least: passed,
                likely: passed,
                most: passed,
            };
            share_busy(before.idle, now.idle, span)
        }
    }
}

pub fn memory() -> Result<Memory, Lack> {
    #[cfg(feature = "trial")]
    if let Some(made) = crate::trial::fake::memory() {
        return made;
    }
    let memory = super::read("memory", "", computer::memory)?;
    match memory {
        // Nor is there a computer with 256 TB.
        Memory { total, .. } if total == 0 || total >> 48 != 0 => Err(Lack::Unreasonable),
        m if m.available > m.total || m.committed > m.limit => Err(Lack::Unreasonable),
        memory => Ok(memory),
    }
}

impl Memory {
    pub fn used(&self) -> u64 {
        self.total - self.available
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Charge {
    Charging,
    OnBattery,
    PluggedIn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub percent: Shown<u8>,
    pub charge: Shown<Charge>,
}

/// None on a computer without one (SM-EDGE-311).
pub fn battery() -> Result<Option<Battery>, Lack> {
    #[cfg(feature = "trial")]
    if let Some(made) = crate::trial::fake::battery() {
        return made;
    }
    super::read("battery", "", computer::battery).map(of_battery)
}

fn of_battery(said: Said) -> Option<Battery> {
    const UNKNOWN: u8 = 255;
    const NONE: u8 = 1 << 7;
    const CHARGING: u8 = 1 << 3;
    if said.flag != UNKNOWN && said.flag & NONE != 0 {
        return None;
    }
    let percent = match said.percent {
        percent @ 0..=100 => Shown::Value(percent),
        UNKNOWN => Shown::Unavailable(Lack::Unknown),
        _ => Shown::Unavailable(Lack::Unreasonable),
    };
    let charge = match (said.line, said.flag) {
        (0, _) => Shown::Value(Charge::OnBattery),
        (1, UNKNOWN) => Shown::Unavailable(Lack::Unknown),
        (1, flag) if flag & CHARGING != 0 => Shown::Value(Charge::Charging),
        (1, _) => Shown::Value(Charge::PluggedIn),
        _ => Shown::Unavailable(Lack::Unknown),
    };
    Some(Battery { percent, charge })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Network {
    pub key: (u64, u128),
    pub name: Outside,
    pub kind: Outside,
    pub is_hardware: bool,
    /// Bytes a second.
    pub received: Shown<f64>,
    pub sent: Shown<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Networks {
    pub each: Vec<Network>,
    /// Of the hardware alone: what goes through a virtual one goes through that too (SM-REQ-317).
    pub received: Sum,
    pub sent: Sum,
}

#[derive(Default)]
pub struct NetworkReader {
    seen: HashMap<(u64, u128), (u64, u64)>,
    taken: Option<Taken>,
}

impl NetworkReader {
    pub fn read(&mut self, gap: Duration) -> Result<Networks, Lack> {
        #[cfg(feature = "trial")]
        if let Some(made) = crate::trial::fake::network() {
            return made;
        }
        let read = super::read("network", "", network::interfaces);
        let (all, taken) = read.inspect_err(|_| self.taken = None)?;
        Ok(self.take(all, taken, gap))
    }

    fn take(&mut self, all: Vec<Interface>, taken: Taken, gap: Duration) -> Networks {
        let span = self.taken.and_then(|before| taken.since(&before, gap));
        self.taken = Some(taken);
        let now = all.iter().map(|i| (i.key, (i.received, i.sent))).collect();
        let before = std::mem::replace(&mut self.seen, now);
        let of = |i: Interface| {
            let rate = |old: fn(&(u64, u64)) -> u64, now| match (before.get(&i.key), span) {
                (Some(before), Some(span)) => per_second(old(before), now, span),
                _ => Shown::Reading,
            };
            Network {
                received: rate(|b| b.0, i.received),
                sent: rate(|b| b.1, i.sent),
                key: i.key,
                name: i.name,
                kind: i.kind,
                is_hardware: i.is_hardware,
            }
        };
        let each: Vec<Network> = all.into_iter().map(of).collect();
        let of_hardware =
            |part: fn(&Network) -> Shown<f64>| sum(each.iter().filter(|n| n.is_hardware).map(part));
        Networks {
            received: of_hardware(|n| n.received),
            sent: of_hardware(|n| n.sent),
            each,
        }
    }
}

#[cfg(feature = "trial")]
mod trial {
    use super::super::Counters;
    use super::*;

    impl Counters for (Groups, Taken) {
        fn counters(&mut self) -> Vec<&mut u64> {
            let all = self.0.iter_mut().flatten().flatten();
            all.flat_map(|p| [&mut p.idle, &mut p.all]).collect()
        }
    }

    impl Counters for (Vec<Interface>, Taken) {
        fn counters(&mut self) -> Vec<&mut u64> {
            let all = self.0.iter_mut();
            all.flat_map(|i| [&mut i.received, &mut i.sent]).collect()
        }
    }

    impl Counters for Memory {
        fn counters(&mut self) -> Vec<&mut u64> {
            vec![&mut self.total, &mut self.available]
        }
    }

    impl Counters for Said {
        fn counters(&mut self) -> Vec<&mut u64> {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::rate::tests::{Clock, GAP};
    use super::*;

    const ODD: Shown<f64> = Shown::Unavailable(Lack::Unreasonable);

    fn group(of: &[(u64, u64)]) -> Result<Vec<Processor>, Lack> {
        Ok(of
            .iter()
            .map(|(idle, all)| Processor {
                idle: *idle,
                all: *all,
            })
            .collect())
    }

    #[test]
    fn processors_are_busy_when_they_are_not_idle() {
        let (clock, mut reader) = (Clock::start(), ProcessorReader::default());
        let mut take = |at, groups| reader.take(groups, clock.at(at), GAP);
        let first = take(0, vec![group(&[(0, 0), (0, 0)]), group(&[(0, 0)])]);
        assert_eq!(first.all, Shown::Reading);
        assert_eq!(first.each.iter().map(Vec::len).collect::<Vec<_>>(), [2, 1]);
        let then = take(
            1000,
            vec![group(&[(50, 100), (100, 100)]), group(&[(0, 100)])],
        );
        assert_eq!(
            then.each,
            [
                vec![Shown::Value(0.5), Shown::Value(0.)],
                vec![Shown::Value(1.)]
            ]
        );
        assert_eq!(then.all, Shown::Value(0.5));
        // A group is missing: nothing of the rest stands for all.
        let then = take(
            2000,
            vec![group(&[(50, 200), (100, 200)]), Err(Lack::Denied)],
        );
        assert_eq!(then.all, Shown::Unavailable(Lack::Denied));
        assert_eq!(then.each[0], [Shown::Value(1.), Shown::Value(1.)]);
        let then = take(
            3000,
            vec![group(&[(50, 300), (100, 300)]), group(&[(0, 300)])],
        );
        assert_eq!(then.all, Shown::Reading);
    }

    #[test]
    fn processors_that_do_not_count_are_not_idle() {
        let (clock, mut reader) = (Clock::start(), ProcessorReader::default());
        let mut take = |at, of| reader.take(vec![group(&[of])], clock.at(at), GAP).all;
        take(0, (100, 1000));
        assert_eq!(take(1000, (100, 1000)), ODD);
        assert_eq!(take(2000, (100, 1000)), ODD);
        assert_eq!(take(3000, (150, 1100)), Shown::Value(0.5));
        assert_eq!(take(4000, (0, 0)), ODD);
        assert_eq!(take(5000, (100, 100)), Shown::Value(0.));
        // Idle for longer than there was: half a percent is rounding, five are not.
        assert_eq!(take(6000, (1105, 1105 - 5)), Shown::Value(0.));
        assert_eq!(take(7000, (2155, 2100)), ODD);
    }

    #[test]
    fn a_battery_says_what_is_known_and_no_more() {
        let of = |line, flag, percent| {
            of_battery(Said {
                line,
                flag,
                percent,
            })
        };
        assert_eq!(of(1, 128, 255), None);
        let unknown = of(255, 255, 255).unwrap();
        assert_eq!(unknown.percent, Shown::Unavailable(Lack::Unknown));
        assert_eq!(unknown.charge, Shown::Unavailable(Lack::Unknown));
        let empty = of(0, 4, 0).unwrap();
        assert_eq!(
            (empty.percent, empty.charge),
            (Shown::Value(0), Shown::Value(Charge::OnBattery))
        );
        assert_eq!(of(1, 8, 50).unwrap().charge, Shown::Value(Charge::Charging));
        assert_eq!(
            of(1, 0, 80).unwrap().charge,
            Shown::Value(Charge::PluggedIn)
        );
        assert_eq!(
            of(1, 0, 101).unwrap().percent,
            Shown::Unavailable(Lack::Unreasonable)
        );
    }

    #[test]
    fn only_hardware_counts_for_the_whole_network() {
        let (clock, mut reader) = (Clock::start(), NetworkReader::default());
        let of = |key, is_hardware, received| Interface {
            key: (key, 0),
            name: Outside::default(),
            kind: Outside::default(),
            is_hardware,
            received,
            sent: 0,
        };
        let mut take = |at, all| reader.take(all, clock.at(at), GAP);
        let first = take(0, vec![of(1, true, 0), of(2, false, 0)]);
        assert_eq!(first.received.sum, Shown::Reading);
        let then = take(1000, vec![of(1, true, 100), of(2, false, 90)]);
        assert_eq!(then.each[1].received, Shown::Value(90.));
        assert_eq!(
            then.received,
            Sum {
                sum: Shown::Value(100.),
                missing: 0
            }
        );
        assert_eq!(then.sent.sum, Shown::Value(0.), "nothing was sent");
        // One that is new begins, one that was reset is missing once.
        let then = take(2000, vec![of(1, true, 0), of(3, true, 70)]);
        assert_eq!(
            (then.each[0].received, then.each[1].received),
            (ODD, Shown::Reading)
        );
        assert_eq!(then.received.missing, 2);
        let none = take(3000, vec![of(2, false, 0)]);
        assert_eq!(none.received.sum, Shown::Unavailable(Lack::NotProvided));
    }

    #[test]
    fn this_computer_has_memory_and_says_so() {
        let memory = memory().unwrap();
        assert!(memory.used() > 0 && memory.used() < memory.total);
        battery().unwrap();
        network::interfaces().unwrap();
    }
}
