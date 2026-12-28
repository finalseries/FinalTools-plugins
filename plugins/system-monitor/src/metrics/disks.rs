//! The disks of this computer and their volumes. What stays the same as long as a disk is plugged in is asked once, and
//! what was refused not again before the disk has slept or was plugged in anew; nothing is asked of one that sleeps
//! (SM-REQ-315, 329, 330).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use super::outside::{Outside, SHORT};
use super::rate::{per_second, share_busy, Taken};
use super::sys::device::{self, Device, Performance, Power};
use super::sys::plug::Plugged;
use crate::source::{Lack, Shown};

/// What is asked once.
#[derive(Clone, Debug, PartialEq)]
enum Fixed<T> {
    Unasked,
    Known(T),
    Refused(Lack),
}

impl<T: Clone> Fixed<T> {
    /// `woke`: the disk has slept since the last time.
    fn ask(&mut self, woke: bool, ask: impl FnOnce() -> Result<T, Lack>) {
        let is_due = match self {
            Fixed::Unasked => true,
            Fixed::Known(_) => false,
            Fixed::Refused(_) => woke,
        };
        if is_due {
            *self = match ask() {
                Ok(value) => Fixed::Known(value),
                // It fell asleep just now, so it was not asked: it still has to be.
                Err(Lack::Asleep | Lack::SleepUnknown) => Fixed::Unasked,
                Err(lack) => Fixed::Refused(lack),
            };
        }
    }

    /// `power` is why it was not asked yet, if it was not.
    fn shown(&self, power: Power) -> Shown<T> {
        match self {
            Fixed::Known(value) => Shown::Value(value.clone()),
            Fixed::Refused(lack) => Shown::Unavailable(*lack),
            Fixed::Unasked => match power.is_on() {
                Ok(()) => Shown::Reading,
                Err(lack) => Shown::Unavailable(lack),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Hard,
    SolidState,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Disk {
    pub number: Shown<u32>,
    pub name: Shown<Outside>,
    pub kind: Shown<Kind>,
    /// In bytes.
    pub size: Shown<u64>,
    /// Bytes a second.
    pub read: Shown<f64>,
    pub written: Shown<f64>,
    /// How much of the time it was not idle, from 0 to 1.
    pub active: Shown<f64>,
}

/// A disk, as far as [`DiskReader`] has to do with it.
pub trait Asked {
    fn power(&self) -> Power;
    fn number(&self) -> Result<u32, Lack>;
    fn name(&self) -> Result<Vec<u16>, Lack>;
    fn seeks(&self) -> Result<bool, Lack>;
    fn size(&self) -> Result<u64, Lack>;
    fn performance(&self) -> Result<(Performance, Taken), Lack>;
}

impl Asked for Device {
    fn power(&self) -> Power {
        Device::power(self)
    }
    fn number(&self) -> Result<u32, Lack> {
        Device::number(self)
    }
    fn name(&self) -> Result<Vec<u16>, Lack> {
        Device::name(self)
    }
    fn seeks(&self) -> Result<bool, Lack> {
        Device::seeks(self)
    }
    fn size(&self) -> Result<u64, Lack> {
        Device::size(self)
    }
    fn performance(&self) -> Result<(Performance, Taken), Lack> {
        Device::performance(self)
    }
}

/// The numbers of the disks, as far as they are known: they say on which a volume is.
#[derive(Clone, Default)]
pub struct Numbers(Arc<Mutex<HashMap<Plugged, u32>>>);

impl Numbers {
    fn with<T>(&self, of: impl FnOnce(&mut HashMap<Plugged, u32>) -> T) -> T {
        of(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn keep(&self, there: impl Fn(&Plugged) -> bool) {
        self.with(|all| all.retain(|disk, _| there(disk)));
    }

    fn set(&self, disk: &Plugged, number: u32) {
        self.with(|all| {
            all.insert(disk.clone(), number);
        });
    }

    fn of(&self, number: u32) -> Option<Plugged> {
        let is = |(disk, n): (&Plugged, &u32)| (*n == number).then(|| disk.clone());
        self.with(|all| all.iter().find_map(is))
    }

    /// The disk of that number. All disks are asked at once when the program starts: it is waited for the one that is
    /// asked at this moment, and no longer.
    fn wait_for(&self, number: u32) -> Option<Plugged> {
        for _ in 0..20 {
            if let Some(disk) = self.of(number) {
                return Some(disk);
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        None
    }
}

pub struct DiskReader {
    number: Fixed<u32>,
    name: Fixed<Outside>,
    kind: Fixed<Kind>,
    size: Fixed<u64>,
    before: Option<(Performance, Taken)>,
    slept: bool,
}

impl Default for DiskReader {
    fn default() -> DiskReader {
        DiskReader {
            number: Fixed::Unasked,
            name: Fixed::Unasked,
            kind: Fixed::Unasked,
            size: Fixed::Unasked,
            before: None,
            slept: false,
        }
    }
}

impl DiskReader {
    pub fn read(&mut self, disk: &Plugged, numbers: &Numbers, gap: Duration) -> Result<Disk, Lack> {
        let device = Device::open(&disk.path).inspect_err(|_| self.before = None)?;
        let read = self.look(&device, &disk.path, gap);
        if let Fixed::Known(number) = self.number {
            numbers.set(disk, number);
        }
        Ok(read)
    }

    fn look(&mut self, disk: &impl Asked, path: &str, gap: Duration) -> Disk {
        let power = disk.power();
        let rates = match power.is_on() {
            Ok(()) => {
                let woke = std::mem::take(&mut self.slept);
                self.number.ask(woke, || disk.number());
                self.name
                    .ask(woke, || Ok(Outside::new(&disk.name()?, SHORT)));
                self.kind.ask(woke, || {
                    Ok(match disk.seeks()? {
                        true => Kind::Hard,
                        false => Kind::SolidState,
                    })
                });
                self.size.ask(woke, || disk.size());
                self.rates(super::read("disks", path, || disk.performance()), gap)
            }
            Err(lack) => {
                self.slept |= power == Power::Asleep;
                self.rates(Err(lack), gap)
            }
        };
        let [read, written, active] = rates;
        Disk {
            number: self.number.shown(power),
            name: self.name.shown(power),
            kind: self.kind.shown(power),
            size: self.size.shown(power),
            read,
            written,
            active,
        }
    }

    fn rates(&mut self, now: Result<(Performance, Taken), Lack>, gap: Duration) -> [Shown<f64>; 3] {
        let before = self.before.take();
        let (now, taken) = match now {
            Ok(now) => now,
            Err(lack) => return [Shown::Unavailable(lack); 3],
        };
        self.before = Some((now, taken));
        let before = before.and_then(|(old, at)| Some((old, taken.since(&at, gap)?)));
        let Some((old, span)) = before else {
            return [Shown::Reading; 3];
        };
        [
            per_second(old.read, now.read, span),
            per_second(old.written, now.written, span),
            share_busy(old.idle, now.idle, span),
        ]
    }
}

/// In bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Space {
    pub size: Shown<u64>,
    pub free: Shown<u64>,
}

/// On which disks each volume is, once that is known, by the name of its device.
#[derive(Clone, Default)]
pub struct Places(Arc<Mutex<HashMap<String, Vec<Plugged>>>>);

impl Places {
    fn with<T>(&self, of: impl FnOnce(&mut HashMap<String, Vec<Plugged>>) -> T) -> T {
        of(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn keep(&self, there: impl Fn(&str) -> bool) {
        self.with(|all| all.retain(|volume, _| there(volume)));
    }

    /// Whether a file on the volume may be read now.
    pub fn power(&self, volume: &str) -> Power {
        let Some(disks) = self.with(|all| all.get(volume).cloned()) else {
            return Power::Unknown;
        };
        power(&open(&disks).0)
    }
}

/// What can be opened of `disks`, and whether that is all.
fn open(disks: &[Plugged]) -> (Vec<Device>, bool) {
    let all: Vec<Device> = disks
        .iter()
        .filter_map(|d| Device::open(&d.path).ok())
        .collect();
    let is_all = all.len() == disks.len();
    (if is_all { all } else { Vec::new() }, is_all)
}

/// Of all of them together: on only if each is.
fn power(disks: &[Device]) -> Power {
    let mut all = if disks.is_empty() {
        Power::Unknown
    } else {
        Power::On
    };
    for disk in disks {
        match disk.power() {
            Power::On => {}
            Power::Asleep => return Power::Asleep,
            Power::Unknown => all = Power::Unknown,
        }
    }
    all
}

/// The space of one volume. Its disks are not known at first, only those it may be on.
pub struct VolumeReader {
    volume: String,
    candidates: Vec<Plugged>,
    numbers: Numbers,
    places: Places,
    extents: Fixed<Vec<u32>>,
    size: Option<u64>,
    slept: bool,
}

impl VolumeReader {
    pub fn new(
        volume: String,
        candidates: Vec<Plugged>,
        numbers: Numbers,
        places: Places,
    ) -> VolumeReader {
        VolumeReader {
            volume,
            candidates,
            numbers,
            places,
            extents: Fixed::Unasked,
            size: None,
            slept: false,
        }
    }

    pub fn read(&mut self) -> Result<Space, Lack> {
        let free = super::read("volumes", &self.volume.clone(), || self.free());
        if let Err(Lack::Asleep) = free {
            self.slept = true;
        }
        Ok(Space {
            // As large as it was when it was last awake.
            size: match (self.size, free) {
                (Some(size), _) => Shown::Value(size),
                (None, Err(lack)) => Shown::Unavailable(lack),
                (None, Ok(_)) => Shown::Unavailable(Lack::Unknown),
            },
            free: free.into(),
        })
    }

    fn free(&mut self) -> Result<u64, Lack> {
        if !matches!(self.extents, Fixed::Known(_)) {
            let (may_be, _) = open(&self.candidates);
            power(&may_be).is_on()?;
            let woke = std::mem::take(&mut self.slept);
            let volume = &self.volume;
            self.extents.ask(woke, || {
                Device::open(&device::volume_path(volume))?.extents(&may_be)
            });
        }
        let on = match &self.extents {
            Fixed::Known(on) => on,
            Fixed::Refused(lack) => return Err(*lack),
            Fixed::Unasked => return Err(Lack::SleepUnknown),
        };
        let on: Option<Vec<Plugged>> = on.iter().map(|n| self.numbers.wait_for(*n)).collect();
        let on = on.ok_or(Lack::SleepUnknown)?;
        let (disks, _) = open(&on);
        self.places.with(|all| all.insert(self.volume.clone(), on));
        let (size, free) = device::space(&self.volume, &disks)?;
        self.size = Some(size);
        Ok(free)
    }
}

#[cfg(feature = "trial")]
impl super::Counters for (Performance, Taken) {
    fn counters(&mut self) -> Vec<&mut u64> {
        vec![&mut self.0.read, &mut self.0.written, &mut self.0.idle]
    }
}

#[cfg(feature = "trial")]
impl super::Counters for u64 {
    fn counters(&mut self) -> Vec<&mut u64> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::super::rate::tests::{Clock, GAP};
    use super::*;

    /// A disk that notes what it is asked.
    struct Fake {
        clock: Clock,
        at: Cell<u64>,
        power: Cell<Power>,
        fails: Cell<bool>,
        performance: Cell<Performance>,
        asked: RefCell<Vec<&'static str>>,
    }

    impl Fake {
        fn new(power: Power) -> Fake {
            Fake {
                clock: Clock::start(),
                at: Cell::new(0),
                power: Cell::new(power),
                fails: Cell::new(false),
                performance: Cell::default(),
                asked: RefCell::default(),
            }
        }

        fn say<T>(&self, what: &'static str, answer: T) -> Result<T, Lack> {
            assert_eq!(self.power.get(), Power::On, "asked while it sleeps: {what}");
            self.asked.borrow_mut().push(what);
            match self.fails.get() {
                true => Err(Lack::Unknown),
                false => Ok(answer),
            }
        }

        /// A second later. What it was asked but its performance.
        fn look(&self, reader: &mut DiskReader) -> (Disk, Vec<&'static str>) {
            self.at.set(self.at.get() + 1000);
            let disk = reader.look(self, "", GAP);
            let mut asked = self.asked.take();
            let count = asked.len();
            asked.retain(|a| *a != "performance");
            assert_eq!(
                count - asked.len(),
                usize::from(self.power.get() == Power::On)
            );
            (disk, asked)
        }
    }

    impl Asked for Fake {
        fn power(&self) -> Power {
            self.power.get()
        }
        fn number(&self) -> Result<u32, Lack> {
            self.say("number", 3)
        }
        fn name(&self) -> Result<Vec<u16>, Lack> {
            self.say("name", vec![65])
        }
        fn seeks(&self) -> Result<bool, Lack> {
            self.say("seeks", true)
        }
        fn size(&self) -> Result<u64, Lack> {
            self.say("size", 500)
        }
        fn performance(&self) -> Result<(Performance, Taken), Lack> {
            let of = (self.performance.get(), self.clock.at(self.at.get()));
            self.say("performance", of)
        }
    }

    const ALL: [&str; 4] = ["number", "name", "seeks", "size"];
    const ASLEEP: Shown<f64> = Shown::Unavailable(Lack::Asleep);

    #[test]
    fn what_stays_the_same_is_asked_once() {
        let (disk, mut reader) = (Fake::new(Power::On), DiskReader::default());
        let (shown, asked) = disk.look(&mut reader);
        assert_eq!(asked, ALL);
        assert_eq!(
            (shown.kind, shown.size),
            (Shown::Value(Kind::Hard), Shown::Value(500))
        );
        assert_eq!(shown.read, Shown::Reading);
        disk.performance.set(Performance {
            read: 100,
            written: 0,
            idle: 2_500_000,
        });
        let (shown, asked) = disk.look(&mut reader);
        assert!(asked.is_empty());
        assert_eq!(
            (shown.read, shown.written),
            (Shown::Value(100.), Shown::Value(0.))
        );
        assert_eq!(shown.active, Shown::Value(0.75));
    }

    /// One that sleeps when the program starts, wakes and refuses once, sleeps again and wakes (SM-REQ-330).
    #[test]
    fn one_that_sleeps_is_asked_nothing_and_once_when_it_wakes() {
        let (disk, mut reader) = (Fake::new(Power::Asleep), DiskReader::default());
        for _ in 0..3 {
            let (shown, asked) = disk.look(&mut reader);
            assert!(asked.is_empty());
            assert_eq!((shown.read, shown.active), (ASLEEP, ASLEEP));
            assert_eq!(shown.name, Shown::Unavailable(Lack::Asleep));
        }
        disk.power.set(Power::On);
        disk.fails.set(true);
        assert_eq!(disk.look(&mut reader).1, ALL);
        disk.fails.set(false);
        for _ in 0..3 {
            let (shown, asked) = disk.look(&mut reader);
            assert!(asked.is_empty(), "not again while it is awake");
            assert_eq!(shown.size, Shown::Unavailable(Lack::Unknown));
        }
        disk.power.set(Power::Asleep);
        disk.look(&mut reader);
        disk.power.set(Power::On);
        assert_eq!(disk.look(&mut reader).1, ALL);
        assert!(disk.look(&mut reader).1.is_empty());
        // What was read is still shown when it sleeps, and nothing of what it does.
        disk.power.set(Power::Asleep);
        let (shown, _) = disk.look(&mut reader);
        assert_eq!((shown.size, shown.read), (Shown::Value(500), ASLEEP));
        // What went on before it slept is no part of what comes after.
        disk.power.set(Power::On);
        assert_eq!(disk.look(&mut reader).0.read, Shown::Reading);
    }

    #[test]
    fn one_that_does_not_say_whether_it_sleeps_is_asked_nothing() {
        let (disk, mut reader) = (Fake::new(Power::Unknown), DiskReader::default());
        let (shown, asked) = disk.look(&mut reader);
        assert!(asked.is_empty());
        assert_eq!(shown.read, Shown::Unavailable(Lack::SleepUnknown));
        assert_eq!(shown.name, Shown::Unavailable(Lack::SleepUnknown));
        disk.power.set(Power::On);
        assert_eq!(disk.look(&mut reader).1, ALL);
    }

    #[test]
    fn what_was_refused_is_not_asked_again_after_a_power_that_is_unknown() {
        let (disk, mut reader) = (Fake::new(Power::On), DiskReader::default());
        disk.fails.set(true);
        disk.look(&mut reader);
        disk.fails.set(false);
        disk.power.set(Power::Unknown);
        disk.look(&mut reader);
        disk.power.set(Power::On);
        assert!(
            disk.look(&mut reader).1.is_empty(),
            "it is not known to have slept"
        );
    }

    #[test]
    fn this_computers_disk_is_read() {
        use super::super::sys::plug;
        let (numbers, places) = (Numbers::default(), Places::default());
        let disks = plug::disks().unwrap();
        let mut readers = Vec::new();
        for disk in &disks {
            let mut reader = DiskReader::default();
            let read = reader.read(&disk.plugged, &numbers, GAP).unwrap();
            readers.push((disk, reader, read));
        }
        let system = std::env::var("SystemDrive").unwrap();
        let all = plug::volumes().unwrap();
        let own = all.iter().find(|v| system.starts_with(v.letter)).unwrap();
        assert_eq!(places.power(&own.device), Power::Unknown, "not known yet");
        let candidates = plug::candidates(own, &disks);
        let candidates = candidates.iter().map(|d| d.plugged.clone()).collect();
        let mut volume = VolumeReader::new(
            own.device.clone(),
            candidates,
            numbers.clone(),
            places.clone(),
        );
        let space = volume.read().unwrap();
        let (size, free) = (space.size.value().unwrap(), space.free.value().unwrap());
        assert!(free > 0 && free < size);
        assert_eq!(places.power(&own.device), Power::On);
        let on = places.with(|all| all[&own.device].clone());
        let (disk, reader, first) = readers
            .iter_mut()
            .find(|(d, ..)| on.contains(&d.plugged))
            .unwrap();
        assert!(first.size.value().unwrap() >= size);
        assert!(!first.name.as_ref().value().unwrap().is_empty());
        std::thread::sleep(Duration::from_millis(100));
        let then = reader.read(&disk.plugged, &numbers, GAP).unwrap();
        assert!(then.read.value().is_some() && then.active.value().is_some());
    }
}
