//! The disks of this computer and their volumes. What stays the same as long as a disk is plugged in is asked once, and
//! what was refused not again before the disk has slept or was plugged in anew; nothing is asked of one that sleeps
//! (SM-REQ-315, 329, 330).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::lately::Lately;
use super::outside::{Outside, SHORT};
use super::rate::{per_second, share_busy, Taken};
use super::sys::device::{self, Device, Performance, Power, Temperature};
use super::sys::plug::{Plugged, Volume};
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
    pub bus: Option<u32>,
    /// The version of what the disk itself runs.
    pub revision: Option<Outside>,
    /// The number it has to itself, or nothing. Only to tell it from others: it is neither shown nor kept.
    pub own: Shown<Outside>,
    pub kind: Shown<Kind>,
    /// In bytes.
    pub size: Shown<u64>,
    /// Bytes a second.
    pub read: Shown<f64>,
    pub written: Shown<f64>,
    /// How much of the time it was not idle, from 0 to 1.
    pub active: Shown<f64>,
    pub temperature: Shown<Temperature>,
}

/// A disk, as far as [`DiskReader`] has to do with it.
pub trait Asked {
    fn power(&self) -> Power;
    fn number(&self) -> Result<u32, Lack>;
    fn name(&self) -> Result<device::Descriptor, Lack>;
    fn seeks(&self) -> Result<bool, Lack>;
    fn size(&self) -> Result<u64, Lack>;
    fn performance(&self) -> Result<(Performance, Taken), Lack>;
    fn temperature(&self) -> Result<Temperature, Lack>;
}

impl Asked for Device {
    fn power(&self) -> Power {
        Device::power(self)
    }
    fn number(&self) -> Result<u32, Lack> {
        Device::number(self)
    }
    fn name(&self) -> Result<device::Descriptor, Lack> {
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
    fn temperature(&self) -> Result<Temperature, Lack> {
        Device::temperature(self)
    }
}

/// The numbers of the disks that are there, as far as they are known: they say on which a volume is.
#[derive(Clone, Default)]
pub struct Numbers(Arc<Mutex<HashMap<Plugged, Option<u32>>>>);

impl Numbers {
    fn with<T>(&self, of: impl FnOnce(&mut HashMap<Plugged, Option<u32>>) -> T) -> T {
        of(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Which disks there are now. Before that nothing is kept of them.
    pub fn keep<'a>(&self, there: impl IntoIterator<Item = &'a Plugged>) {
        self.with(|all| {
            let mut before = std::mem::take(all);
            let of = |disk: &Plugged| (disk.clone(), before.remove(disk).flatten());
            *all = there.into_iter().map(of).collect();
        });
    }

    /// One that was unplugged while it was asked is none any more: another may have its number.
    fn set(&self, disk: &Plugged, number: u32) {
        self.with(|all| {
            if let Some(of) = all.get_mut(disk) {
                *of = Some(number);
            }
        });
    }

    fn of(&self, number: u32) -> Option<Plugged> {
        let is = |(disk, n): (&Plugged, &Option<u32>)| (*n == Some(number)).then(|| disk.clone());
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

/// What it says of itself, from one answer.
#[derive(Clone)]
struct Described {
    name: Outside,
    own: Outside,
    bus: Option<u32>,
    revision: Option<Outside>,
}

pub struct DiskReader {
    number: Fixed<u32>,
    name: Fixed<Described>,
    kind: Fixed<Kind>,
    size: Fixed<u64>,
    before: Option<(Performance, Taken)>,
    lately: Lately,
    temperature: Fixed<Temperature>,
    /// When it was asked for. That stays so while it sleeps.
    asked: Option<Instant>,
    /// Nobody is shown it.
    is_brief: bool,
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
            lately: Lately::default(),
            temperature: Fixed::Unasked,
            asked: None,
            is_brief: false,
            slept: false,
        }
    }
}

impl DiskReader {
    /// It changes slowly, and each time the disk itself has to answer.
    const TEMPERATURE_STAYS: Duration = Duration::from_secs(10);

    /// Without the temperature.
    pub fn brief() -> DiskReader {
        DiskReader {
            is_brief: true,
            ..Default::default()
        }
    }

    pub fn read(&mut self, disk: &Plugged, numbers: &Numbers, gap: Duration) -> Result<Disk, Lack> {
        #[cfg(feature = "trial")]
        if let Some(made) = crate::trial::fake::disk(disk) {
            return made;
        }
        let device = Device::open(&disk.path).inspect_err(|_| self.before = None)?;
        let read = self.look(&device, &disk.path, gap, Instant::now());
        if let Fixed::Known(number) = self.number {
            numbers.set(disk, number);
        }
        Ok(read)
    }

    fn look(&mut self, disk: &impl Asked, path: &str, gap: Duration, now: Instant) -> Disk {
        let power = disk.power();
        let (rates, temperature) = match power.is_on() {
            Ok(()) => {
                let woke = std::mem::take(&mut self.slept);
                self.number.ask(woke, || disk.number());
                self.name.ask(woke, || {
                    let info = disk.name()?;
                    Ok(Described {
                        name: Outside::new(&info.name, SHORT),
                        own: Outside::new(&info.number, SHORT),
                        bus: info.bus,
                        revision: (!info.revision.is_empty())
                            .then(|| Outside::new(&info.revision, SHORT)),
                    })
                });
                self.kind.ask(woke, || {
                    Ok(match disk.seeks()? {
                        true => Kind::Hard,
                        false => Kind::SolidState,
                    })
                });
                self.size.ask(woke, || disk.size());
                let performance = super::read("disks", path, || disk.performance());
                let temperature = match &performance {
                    Ok((of, _)) => self.temperature(disk, of, now),
                    Err(lack) => Shown::Unavailable(*lack),
                };
                (self.rates(performance, gap), temperature)
            }
            Err(lack) => {
                if power == Power::Asleep {
                    self.slept = true;
                    self.temperature = Fixed::Unasked;
                }
                self.lately.forget();
                (self.rates(Err(lack), gap), Shown::Unavailable(lack))
            }
        };
        let [read, written, active] = rates;
        let descriptor = self.name.shown(power);
        Disk {
            number: self.number.shown(power),
            bus: descriptor.as_ref().value().and_then(|d| d.bus),
            revision: descriptor.as_ref().value().and_then(|d| d.revision.clone()),
            name: descriptor.as_ref().map(|d| d.name.clone()),
            own: descriptor.map(|d| d.own),
            kind: self.kind.shown(power),
            size: self.size.shown(power),
            read,
            written,
            active,
            temperature,
        }
    }

    /// Only asked for while others read or write there: it would keep the disk from falling asleep.
    fn temperature(
        &mut self,
        disk: &impl Asked,
        of: &Performance,
        now: Instant,
    ) -> Shown<Temperature> {
        if self.is_brief {
            return Shown::Unavailable(Lack::NotProvided);
        }
        let count = of.read.wrapping_add(of.written);
        self.lately.look(count, now).and_then(|()| {
            let is_old = |at| now.saturating_duration_since(at) >= Self::TEMPERATURE_STAYS;
            // What it refused once is asked no more before it has slept.
            let is_refused = matches!(self.temperature, Fixed::Refused(_));
            if !is_refused && self.asked.is_none_or(is_old) {
                self.asked = Some(now);
                self.temperature = Fixed::Unasked;
                self.temperature.ask(false, || disk.temperature());
            }
            self.temperature.shown(Power::On)
        })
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
    /// How files are kept there, such as `NTFS`.
    pub format: Option<&'static str>,
}

/// A volume and the disks it may be on: other disks make it another one, whatever it is called.
pub type OnDisks = (Volume, Vec<Plugged>);

/// On which disks each volume is, once that is known, by the name of its device.
#[derive(Clone, Default)]
pub struct Places(Arc<Mutex<Known>>);

#[derive(Default)]
struct Known {
    all: HashMap<String, Place>,
    /// How many there were. Each has its own number: two may have one name, one after the other.
    count: u64,
}

struct Place {
    number: u64,
    path: Option<String>,
    may_be: Vec<Plugged>,
    on: Option<Vec<Plugged>>,
}

impl Places {
    fn with<T>(&self, of: impl FnOnce(&mut Known) -> T) -> T {
        of(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Which volumes there are now. Nothing is known any more of one that is another by now.
    pub fn keep(&self, there: &[OnDisks]) {
        self.with(|known| {
            let mut before = std::mem::take(&mut known.all);
            for (volume, may_be) in there {
                // One may have two letters.
                if known.all.contains_key(&volume.device) {
                    continue;
                }
                let is_same = |p: &Place| p.path == volume.path && p.may_be == *may_be;
                let place = before.remove(&volume.device).filter(is_same);
                let place = place.unwrap_or_else(|| {
                    known.count += 1;
                    Place {
                        number: known.count,
                        path: volume.path.clone(),
                        may_be: may_be.clone(),
                        on: None,
                    }
                });
                known.all.insert(volume.device.clone(), place);
            }
        });
    }

    fn number(&self, volume: &str) -> u64 {
        self.with(|known| known.all.get(volume).map_or(0, |p| p.number))
    }

    fn set(&self, volume: &str, number: u64, on: Vec<Plugged>) {
        self.with(|known| {
            if let Some(place) = known.all.get_mut(volume).filter(|p| p.number == number) {
                place.on = Some(on);
            }
        });
    }

    #[cfg(any(test, feature = "trial"))]
    pub fn give(&self, volume: &str, on: Vec<Plugged>) {
        self.set(volume, self.number(volume), on);
    }

    pub fn on(&self, volume: &str) -> Option<Vec<Plugged>> {
        self.with(|known| known.all.get(volume)?.on.clone())
    }

    /// Whether a file on the volume may be read now.
    pub fn power(&self, volume: &str) -> Power {
        self.on(volume)
            .map_or(Power::Unknown, |disks| power(&open(&disks)))
    }
}

/// All of `disks`, or none if one cannot be opened.
fn open(disks: &[Plugged]) -> Vec<Device> {
    let all: Result<_, _> = disks.iter().map(|d| Device::open(&d.path)).collect();
    all.unwrap_or_default()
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
    /// Its own in `places`.
    number: u64,
    candidates: Vec<Plugged>,
    numbers: Numbers,
    places: Places,
    extents: Fixed<Vec<u32>>,
    size: Option<u64>,
    format: Fixed<&'static str>,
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
            number: places.number(&volume),
            volume,
            candidates,
            numbers,
            places,
            extents: Fixed::Unasked,
            size: None,
            format: Fixed::Unasked,
            slept: false,
        }
    }

    pub fn read(&mut self) -> Result<Space, Lack> {
        #[cfg(feature = "trial")]
        if let Some((space, on)) = crate::trial::fake::volume(&self.volume) {
            if let Some(on) = on {
                self.places.give(&self.volume, on);
            }
            return Ok(space);
        }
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
            format: self.format.shown(Power::Unknown).value(),
        })
    }

    fn free(&mut self) -> Result<u64, Lack> {
        if !matches!(self.extents, Fixed::Known(_)) {
            let may_be = open(&self.candidates);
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
        let disks = open(&on);
        self.places.set(&self.volume, self.number, on);
        let (size, free) = device::space(&self.volume, &disks)?;
        self.size = Some(size);
        // Its disks have just answered.
        self.format
            .ask(false, || device::format(&self.volume, &disks));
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
        has_temperature: Cell<bool>,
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
                has_temperature: Cell::new(true),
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
            let now = self.clock.at(self.at.get()).from.at;
            let disk = reader.look(self, "", GAP, now);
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
        fn name(&self) -> Result<device::Descriptor, Lack> {
            self.say(
                "name",
                device::Descriptor {
                    name: vec![65],
                    number: vec![66],
                    bus: Some(17),
                    revision: vec![67],
                },
            )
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
        fn temperature(&self) -> Result<Temperature, Lack> {
            let of = Temperature {
                now: 40.,
                warning: None,
            };
            let answer = self.say("temperature", of)?;
            let has_one = self.has_temperature.get();
            has_one.then_some(answer).ok_or(Lack::NotProvided)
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
        assert_eq!(shown.name, Shown::Value(Outside::of("A", SHORT)));
        assert_eq!(shown.own, Shown::Value(Outside::of("B", SHORT)));
        assert_eq!(shown.read, Shown::Reading);
        disk.performance.set(Performance {
            read: 100,
            written: 0,
            idle: 2_500_000,
        });
        let (shown, asked) = disk.look(&mut reader);
        assert_eq!(asked, ["temperature"]);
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

    /// A disk that answers is awake for it: that is no more often than others use it anyway (SM-REQ-331).
    #[test]
    fn the_temperature_is_asked_for_only_while_others_use_the_disk() {
        let (disk, mut reader) = (Fake::new(Power::On), DiskReader::default());
        let mut read = 0;
        let mut look = |is_used: bool| {
            read += u64::from(is_used);
            disk.performance.set(Performance {
                read,
                ..Default::default()
            });
            let (shown, asked) = disk.look(&mut reader);
            let is_asked = asked.contains(&"temperature");
            (shown.temperature.map(|t| t.now), is_asked)
        };
        let unused = (Shown::Unavailable(Lack::Unused), false);
        assert_eq!(look(true), (Shown::Reading, false));
        assert_eq!(look(false), unused);
        assert_eq!(look(true), (Shown::Value(40.), true));
        for n in 1..29 {
            assert_eq!(look(false), (Shown::Value(40.), n % 10 == 0), "{n}");
        }
        for _ in 0..60 {
            assert_eq!(look(false), unused);
        }
        // One that does not know it is asked no more.
        disk.has_temperature.set(false);
        let none = Shown::Unavailable(Lack::NotProvided);
        assert_eq!(look(true), (none, true));
        for _ in 0..20 {
            assert_eq!(look(true), (none, false));
        }
        disk.has_temperature.set(true);
        disk.power.set(Power::Asleep);
        assert_eq!(look(false), (Shown::Unavailable(Lack::Asleep), false));
        disk.power.set(Power::On);
        assert_eq!(look(true), (Shown::Reading, false));
        assert_eq!(look(true), (Shown::Value(40.), true));
        // Also when it has slept in between it is not asked again so soon.
        disk.power.set(Power::Asleep);
        assert_eq!(look(false), (Shown::Unavailable(Lack::Asleep), false));
        disk.power.set(Power::On);
        for n in 2..10 {
            assert_eq!(look(true), (Shown::Reading, false), "{n}");
        }
        assert_eq!(look(true), (Shown::Value(40.), true));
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
    fn what_comes_late_from_one_that_is_gone_is_not_of_the_next() {
        let disk = |path: &str| Plugged {
            path: path.to_owned(),
            since: 1,
        };
        let (old, new) = (disk("old"), disk("new"));
        let numbers = Numbers::default();
        numbers.keep([&old]);
        numbers.set(&old, 1);
        assert_eq!(numbers.of(1), Some(old.clone()));
        numbers.keep([&new]);
        numbers.set(&old, 1);
        assert_eq!(numbers.of(1), None);
        numbers.set(&new, 1);
        numbers.keep([&new]);
        assert_eq!(numbers.of(1), Some(new.clone()));

        let volume = |letter| Volume {
            letter,
            device: "volume".into(),
            path: None,
        };
        let places = Places::default();
        places.keep(&[(volume('C'), vec![old.clone()])]);
        let first = places.number("volume");
        places.set("volume", first, vec![old.clone()]);
        // A second letter makes it no other.
        let of = |on: &Plugged| {
            [
                (volume('C'), vec![on.clone()]),
                (volume('D'), vec![on.clone()]),
            ]
        };
        places.keep(&of(&old));
        places.keep(&of(&old));
        assert_eq!(places.on("volume"), Some(vec![old.clone()]));
        places.keep(&of(&new));
        assert_eq!(places.on("volume"), None);
        places.set("volume", first, vec![old.clone()]);
        assert_eq!(places.on("volume"), None);
        places.set("volume", places.number("volume"), vec![new.clone()]);
        assert_eq!(places.on("volume"), Some(vec![new]));
        // It comes back with the name and the disks it had.
        places.keep(&[]);
        places.keep(&of(&old));
        places.set("volume", first, vec![old]);
        assert_eq!(places.on("volume"), None);
    }

    #[test]
    fn this_computers_disk_is_read() {
        use super::super::sys::plug;
        let (numbers, places) = (Numbers::default(), Places::default());
        let disks = plug::disks().unwrap();
        let mut readers = Vec::new();
        numbers.keep(disks.iter().map(|d| &d.plugged));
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
        let candidates: Vec<_> = candidates.iter().map(|d| d.plugged.clone()).collect();
        places.keep(&[(own.clone(), candidates.clone())]);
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
        let on = places.on(&own.device).unwrap();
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
