//! Makes minutes of what is read. A reading stands for the time since the one before it, as in the curves, and where it goes
//! over the end of a minute each has its seconds of it (SM-REQ-1006, 1008, 1013). A minute is one by the time that passed
//! since the recording began and never by the clock, so that none comes twice or goes missing when that is set.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{Busy, Cell, Charging, Gap, Key, Minute, Name, Part, Program, Time, Top, BUSIEST};
use super::{Kind, MEASURES};
use crate::metrics::computer::{Battery, Charge};
use crate::metrics::outside::Outside;
use crate::metrics::processes::Process;
use crate::metrics::sys::plug::Plugged;
use crate::source::{Read, Shown};

pub const MINUTE: Duration = Duration::from_secs(60);
/// So long after its end a minute waits for a source that does not answer.
const LATE: Duration = Duration::from_secs(16);
/// What Windows says of the time asleep moves by a few 100 ns with nothing having happened.
const SLEPT: u64 = 10_000;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Processors,
    Memory,
    Battery,
    Network,
    Disk(Plugged),
    Card(Plugged),
    Processes,
}

/// The minutes a reading has to do with.
#[derive(Clone, Debug, PartialEq)]
pub struct Covered {
    /// Those it stands for, each with so many seconds. None after what does not belong together.
    spans: Vec<(u32, f64)>,
    /// The one it was made in.
    at: Option<u32>,
}

impl Covered {
    fn all(&self) -> impl Iterator<Item = u32> + '_ {
        let spans = self.spans.iter().map(|(n, _)| *n);
        let at = self.at.filter(|at| self.spans.iter().all(|(n, _)| n != at));
        spans.chain(at)
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Sum {
    /// The value times its seconds.
    sum: f64,
    seconds: f64,
    most: f64,
}

impl Sum {
    fn add(&mut self, value: f64, seconds: f64) {
        // One that stands for no time says nothing of the minute.
        if seconds <= 0. {
            return;
        }
        self.sum += value * seconds;
        self.seconds += seconds;
        self.most = self.most.max(value);
    }

    fn average(&self) -> Option<f64> {
        (self.seconds > 0.).then(|| self.sum / self.seconds)
    }

    /// Whole ones. Less than one is not nothing.
    fn told(&self) -> u8 {
        self.seconds.round().clamp(1., 60.) as u8
    }
}

#[derive(Default)]
struct Line {
    sum: Sum,
    /// For how long there was none because of what.
    lacks: BTreeMap<Gap, f64>,
}

impl Line {
    fn cell(&self) -> Cell {
        match self.sum.average() {
            Some(average) => Cell::Value {
                average: average as f32,
                most: self.sum.most as f32,
                seconds: self.sum.told(),
            },
            None => {
                let longest = self.lacks.iter().max_by(|a, b| a.1.total_cmp(b.1));
                Cell::Gap(longest.map_or(Gap::Unknown, |(gap, _)| *gap))
            }
        }
    }
}

struct Item {
    name: Name,
    lines: Vec<Line>,
    more: u64,
}

struct Used {
    name: Arc<Outside>,
    by: [Sum; MEASURES],
}

struct Open {
    number: u32,
    at: i64,
    items: BTreeMap<Key, Item>,
    programs: HashMap<(u32, u64), Used>,
    /// Every number a process had, and by which measures there was a value of it. Those that are not counted are told by
    /// their numbers alone, and one that had a value for any that had it is none of them (SM-REQ-1008).
    seen: HashMap<u32, [bool; MEASURES]>,
}

pub struct Recorder {
    began: Instant,
    /// The number of the one that began then.
    first: u32,
    boot: u64,
    /// The last reading of each.
    last: HashMap<Source, Read>,
    /// How the battery was last, and in which minute that was.
    charge: Option<(u32, Option<Charge>)>,
    /// Those that are not done, one after the other.
    open: VecDeque<Open>,
    /// Those before it are done.
    next: u32,
}

impl Recorder {
    /// `first` is by the time that passed since the run began, and none before had it.
    pub fn new(began: Instant, first: u32, boot: u64) -> Recorder {
        Recorder {
            began,
            first,
            boot,
            last: HashMap::new(),
            charge: None,
            open: VecDeque::new(),
            next: first,
        }
    }

    /// Which minute of the run `at` is in: what is read as one ends is still of that one.
    pub fn number(&self, at: Instant) -> u32 {
        let since = at.saturating_duration_since(self.began);
        self.first + since.as_nanos().div_ceil(MINUTE.as_nanos()).max(1) as u32 - 1
    }

    fn begins(&self, number: u32) -> Instant {
        self.began + MINUTE * (number - self.first)
    }

    fn end(&self, number: u32) -> Instant {
        self.begins(number) + MINUTE
    }

    /// The number of one that begins at `at` and has nothing to do with these.
    pub fn after(&self, at: Instant) -> u32 {
        self.next.max(self.number(at) + 1)
    }

    /// The one with the number, unless it is done. `clock` is what the clock says at `now`.
    fn open(&mut self, number: u32, (now, clock): (Instant, i64)) -> Option<&mut Open> {
        if number < self.next {
            return None;
        }
        let at = self.open.partition_point(|o| o.number < number);
        if self.open.get(at).is_none_or(|o| o.number != number) {
            let begins = self.begins(number);
            let ago = now.saturating_duration_since(begins).as_millis() as i64;
            let open = Open {
                number,
                at: clock - ago,
                items: BTreeMap::new(),
                programs: HashMap::new(),
                seen: HashMap::new(),
            };
            self.open.insert(at, open);
        }
        self.open.get_mut(at)
    }

    /// Something was read. None when that is known already.
    pub fn read(&mut self, of: Source, read: Read, now: (Instant, i64)) -> Option<Covered> {
        let before = self.last.insert(of, read);
        if before.is_some_and(|b| b.at == read.at) {
            return None;
        }
        let before = before.filter(|b| {
            let apart = read.at.saturating_duration_since(b.at);
            apart <= read.gap && read.slept.saturating_sub(b.slept) <= SLEPT
        });
        let at = Some(self.number(read.at)).filter(|n| *n >= self.next);
        let mut covered = Covered {
            spans: Vec::new(),
            at,
        };
        if let Some(before) = before {
            for number in self.number(before.at)..=self.number(read.at) {
                let begins = self.begins(number);
                let (from, to) = (before.at.max(begins), read.at.min(self.end(number)));
                let seconds = to.saturating_duration_since(from).as_secs_f64();
                if seconds > 0. && number >= self.next {
                    covered.spans.push((number, seconds));
                }
            }
        }
        for number in covered.all().collect::<Vec<_>>() {
            self.open(number, now);
        }
        Some(covered)
    }

    /// What was read of one item. `more` is made of what there is of it in that minute so far.
    pub fn item(
        &mut self,
        covered: &Covered,
        key: Key,
        name: Option<&Outside>,
        values: &[Shown<f64>],
        more: impl Fn(u64) -> u64,
    ) {
        debug_assert_eq!(values.len(), key.kind.lines());
        for number in covered.all() {
            let open = self.open.iter_mut().find(|o| o.number == number);
            let Some(open) = open else { continue };
            let item = open.items.entry(key).or_insert_with(|| Item {
                name: None,
                lines: values.iter().map(|_| Line::default()).collect(),
                more: 0,
            });
            if let Some(name) = name {
                if item.name.as_deref() != Some(name) {
                    item.name = Some(Arc::new(name.clone()));
                }
            }
            item.more = more(item.more);
            let span = covered.spans.iter().find(|(n, _)| *n == number);
            let seconds = span.map_or(0., |(_, seconds)| *seconds);
            for (line, value) in item.lines.iter_mut().zip(values) {
                match *value {
                    Shown::Value(value) => line.sum.add(value.max(0.), seconds),
                    Shown::Unavailable(lack) => {
                        *line.lacks.entry(lack.into()).or_default() += seconds;
                    }
                    Shown::Reading => {}
                }
            }
        }
    }

    /// The percentage as any other; its state is the last one of the minute it was read in (SM-REQ-1007).
    pub fn battery(&mut self, covered: &Covered, battery: Shown<Battery>) {
        let percent = battery.and_then(|b| b.percent);
        let percent = percent.map(|p| f64::from(p) / 100.);
        let key = Key::only(Kind::Battery);
        self.item(covered, key, None, &[percent], |more| more);
        let charge = battery.and_then(|b| b.charge).value();
        let Some(number) = covered.at else { return };
        // One that cannot be read for a moment is no other than it was.
        let before = match charge {
            Some(_) => self.charge.replace((number, charge)),
            None => None,
        };
        let open = self.open.iter_mut().find(|o| o.number == number);
        if let Some(item) = open.and_then(|o| o.items.get_mut(&key)) {
            let is_other = before.is_some_and(|(of, was)| of == number && was != charge);
            let changed = is_other || Charging::of(item.more).changed;
            item.more = Charging { charge, changed }.number();
        }
    }

    pub fn processes(&mut self, covered: &Covered, all: &[Process]) {
        for number in covered.all() {
            let open = self.open.iter_mut().find(|o| o.number == number);
            let Some(open) = open else { continue };
            let span = covered.spans.iter().find(|(n, _)| *n == number);
            let seconds = span.map_or(0., |(_, seconds)| *seconds);
            for process in all {
                let counted = open.seen.entry(process.id.pid).or_default();
                let Some(created) = process.id.created.filter(|_| seconds > 0.) else {
                    continue;
                };
                let private = Shown::Value(process.private as f64);
                let values = [process.processor, private, process.moved];
                let used = open.programs.entry((process.id.pid, created));
                let used = used.or_insert_with(|| Used {
                    name: process.name.clone(),
                    by: [Sum::default(); MEASURES],
                });
                for (n, value) in values.into_iter().enumerate() {
                    if let Shown::Value(value) = value {
                        used.by[n].add(value.max(0.), seconds);
                        counted[n] = true;
                    }
                }
            }
        }
    }

    /// Of what there is something in those that are not done.
    pub fn keys(&self) -> impl Iterator<Item = Key> + '_ {
        self.open.iter().flat_map(|o| o.items.keys().copied())
    }

    /// Only these are there now: it is not waited for the others.
    pub fn keep(&mut self, is_there: impl Fn(&Source) -> bool) {
        self.last.retain(|source, _| is_there(source));
    }

    /// When the oldest that is not done is so whatever comes.
    pub fn due(&self) -> Option<Instant> {
        self.open.front().map(|o| self.end(o.number) + LATE)
    }

    /// The oldest that all has come for, or is not waited for any more. Nothing is said yet of what was before it, and of
    /// which run it is.
    pub fn take(&mut self, now: Instant) -> Option<Minute> {
        loop {
            let end = self.end(self.open.front()?.number);
            let is_done = now >= end + LATE || self.last.values().all(|r| r.at >= end);
            if now < end || !is_done {
                return None;
            }
            let open = self.open.pop_front()?;
            self.next = open.number + 1;
            if let Some(minute) = self.minute(open, 60) {
                return Some(minute);
            }
        }
    }

    /// All there is up to now. What is read later has nothing to do with what was before, and goes into another minute.
    pub fn cut(&mut self, now: Instant) -> Vec<Minute> {
        let mut all = Vec::new();
        for open in std::mem::take(&mut self.open) {
            let begins = self.begins(open.number);
            let long = now.saturating_duration_since(begins).as_secs_f64();
            self.next = open.number + 1;
            all.extend(self.minute(open, long.round().clamp(1., 60.) as u8));
        }
        self.last.clear();
        self.charge = None;
        all
    }

    /// None when nothing at all was read in it, not even that something cannot be had.
    fn minute(&self, open: Open, seconds: u8) -> Option<Minute> {
        let part = |(key, item): (Key, Item)| Part {
            key,
            name: item.name,
            cells: item.lines.iter().map(Line::cell).collect(),
            more: item.more,
        };
        let items: Vec<Part> = open.items.into_iter().map(part).collect();
        let is_nothing = |c: &Cell| *c == Cell::Gap(Gap::Unknown);
        if items.iter().flat_map(|i| &i.cells).all(is_nothing) {
            return None;
        }
        let mut all: Vec<((u32, u64), Used)> = open.programs.into_iter().collect();
        // The first of two that are alike has the smaller number, then the earlier beginning (SM-REQ-1008).
        all.sort_by_key(|(id, _)| *id);
        let (mut programs, mut places) = (Vec::new(), HashMap::new());
        let mut top = |by: usize| {
            let average = |of: &Used| of.by[by].average();
            let mut order: Vec<usize> = (0..all.len())
                .filter(|n| average(&all[*n].1).is_some())
                .collect();
            order.sort_by(|a, b| {
                let [a, b] = [a, b].map(|n| average(&all[*n].1).unwrap_or_default());
                b.total_cmp(&a)
            });
            let busy = order.iter().take(BUSIEST).map(|n| {
                let ((pid, created), used) = &all[*n];
                let program = *places.entry(*n).or_insert_with(|| {
                    programs.push(Program {
                        pid: *pid,
                        created: *created,
                        boot: self.boot,
                        name: Some(used.name.clone()),
                    });
                    programs.len() as u16 - 1
                });
                Busy {
                    program,
                    average: average(used).unwrap_or_default() as f32,
                    seconds: used.by[by].told(),
                }
            });
            let uncounted = open.seen.values().filter(|counted| !counted[by]).count();
            Top {
                all: busy.collect(),
                uncounted: uncounted.try_into().unwrap_or(u16::MAX),
            }
        };
        let tops = [top(0), top(1), top(2)];
        Some(Minute {
            time: Time {
                at: open.at,
                minute: open.number,
                run: 0,
                boot: self.boot,
                seconds,
                before: None,
            },
            items,
            programs,
            tops,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::identity::{Identity, Sequence};
    use crate::source::Lack;

    const SECOND: Duration = Duration::from_secs(1);
    const NONE: Shown<f64> = Shown::Unavailable(Lack::Denied);

    struct Test {
        recorder: Recorder,
        began: Instant,
        slept: u64,
    }

    impl Test {
        fn new() -> Test {
            let began = Instant::now();
            Test {
                recorder: Recorder::new(began, 0, 2),
                began,
                slept: 0,
            }
        }

        fn at(&self, seconds: f64) -> Instant {
            self.began + Duration::from_secs_f64(seconds)
        }

        fn read(&mut self, of: Source, at: f64) -> Covered {
            let read = Read {
                at: self.at(at),
                slept: self.slept,
                gap: SECOND * 15,
            };
            let clock = 1_000_000 + (at * 1000.) as i64;
            let covered = self.recorder.read(of, read, (self.at(at), clock));
            covered.unwrap()
        }

        fn processor(&mut self, at: f64, value: Shown<f64>) {
            let covered = self.read(Source::Processors, at);
            let key = Key::only(Kind::Processors);
            self.recorder.item(&covered, key, None, &[value], |m| m);
        }

        fn take(&mut self, at: f64) -> Option<Minute> {
            self.recorder.take(self.at(at))
        }
    }

    fn first(minute: &Minute) -> Cell {
        minute.items[0].cells[0]
    }

    fn value(average: f32, most: f32, seconds: u8) -> Cell {
        Cell::Value {
            average,
            most,
            seconds,
        }
    }

    #[test]
    fn a_reading_counts_for_the_time_since_the_one_before() {
        let mut test = Test::new();
        test.processor(0., Shown::Reading);
        (1..=30).for_each(|n| test.processor(f64::from(n), Shown::Value(1.)));
        (4..=6).for_each(|n| test.processor(f64::from(n * 10), Shown::Value(0.)));
        assert_eq!(test.take(59.9), None);
        let minute = test.take(60.).unwrap();
        assert_eq!(first(&minute), value(0.5, 1., 60));
        assert_eq!((minute.time.at, minute.time.seconds), (1_000_000, 60));
        // Then half of it cannot be had, and what can is not held against what cannot.
        (7..=9).for_each(|n| test.processor(f64::from(n * 10), Shown::Value(1.)));
        (10..=12).for_each(|n| test.processor(f64::from(n * 10), NONE));
        assert_eq!(first(&test.take(120.).unwrap()), value(1., 1., 30));
        // None at all is a gap, and nothing is a value.
        (13..=18).for_each(|n| test.processor(f64::from(n * 10), NONE));
        let gap = Cell::Gap(Gap::Unavailable);
        assert_eq!(first(&test.take(180.).unwrap()), gap);
        (19..=24).for_each(|n| test.processor(f64::from(n * 10), Shown::Value(0.)));
        assert_eq!(first(&test.take(240.).unwrap()), value(0., 0., 60));
    }

    #[test]
    fn one_over_the_end_of_a_minute_counts_in_both() {
        let mut test = Test::new();
        for n in 0..=5 {
            test.processor(f64::from(n * 10) + 4., Shown::Value(0.));
        }
        test.processor(64., Shown::Value(0.6));
        let minute = test.take(64.).unwrap();
        let Cell::Value {
            average,
            most,
            seconds,
        } = first(&minute)
        else {
            panic!("there is a value");
        };
        assert!((f64::from(average) - 0.6 * 6. / 56.).abs() < 1e-6);
        assert_eq!((most, seconds), (0.6, 56));
        (7..=12).for_each(|n| test.processor(f64::from(n * 10) + 4., Shown::Value(0.)));
        let Cell::Value { average, .. } = first(&test.take(124.).unwrap()) else {
            panic!("there is a value");
        };
        assert!((f64::from(average) - 0.6 * 4. / 60.).abs() < 1e-6);
    }

    #[test]
    fn nothing_goes_on_over_a_sleep_and_no_minute_is_made_up_for_it() {
        let mut test = Test::new();
        (0..=2).for_each(|n| test.processor(f64::from(n * 10), Shown::Value(0.)));
        // Asleep for less than two readings may be apart, and later for long.
        test.slept = 50_000_000;
        test.processor(30., Shown::Value(1.));
        test.processor(40., Shown::Value(0.));
        test.slept += 3_000_000_000;
        test.processor(340., Shown::Value(1.));
        test.processor(350., Shown::Value(0.5));
        test.processor(360., Shown::Value(0.5));
        let all: Vec<_> = std::iter::from_fn(|| test.take(360.)).collect();
        let told: Vec<_> = all.iter().map(|m| (m.time.minute, first(m))).collect();
        assert_eq!(told, [(0, value(0., 0., 30)), (5, value(0.5, 0.5, 20))]);
    }

    #[test]
    fn a_silent_source_is_waited_for_only_so_long() {
        let mut test = Test::new();
        for n in 0..=7 {
            test.processor(f64::from(n * 10), Shown::Value(0.));
            if n < 4 {
                let covered = test.read(Source::Memory, f64::from(n * 10));
                let key = Key::only(Kind::Memory);
                let used = [Shown::Value(5.)];
                test.recorder.item(&covered, key, None, &used, |_| 9);
            }
        }
        assert_eq!(test.take(75.9), None);
        let minute = test.take(76.).unwrap();
        assert_eq!(minute.items[1].cells[0], value(5., 5., 30));
        assert_eq!(minute.items[1].more, 9);
        // One that was unplugged is not waited for.
        (8..=12).for_each(|n| test.processor(f64::from(n * 10), Shown::Value(0.)));
        assert_eq!(test.take(120.), None);
        test.recorder.keep(|s| *s != Source::Memory);
        assert!(test.take(120.).is_some());
    }

    #[test]
    fn what_is_cut_off_is_told_and_no_minute_comes_twice() {
        let mut test = Test::new();
        (0..=8).for_each(|n| test.processor(f64::from(n * 10), Shown::Value(1.)));
        let all = test.recorder.cut(test.at(85.));
        let told: Vec<_> = all
            .iter()
            .map(|m| (m.time.minute, m.time.seconds))
            .collect();
        assert_eq!(told, [(0, 60), (1, 25)]);
        assert_eq!(first(&all[1]), value(1., 1., 20));
        // It goes on in the same minute, and then in the next.
        (9..=13).for_each(|n| test.processor(f64::from(n * 10), Shown::Value(1.)));
        let rest = test.recorder.cut(test.at(130.));
        let told: Vec<_> = rest.iter().map(|m| (m.time.minute, first(m))).collect();
        assert_eq!(told, [(2, value(1., 1., 10))]);
        // Nothing was read yet but once.
        test.processor(200., Shown::Value(1.));
        assert!(test.recorder.cut(test.at(201.)).is_empty());
    }

    #[test]
    fn a_battery_has_the_last_state_and_that_there_was_another() {
        let mut test = Test::new();
        let states = [Charge::Charging, Charge::Charging, Charge::OnBattery];
        for n in 0..=12_u32 {
            let covered = test.read(Source::Battery, f64::from(n * 10));
            let charge = *states.get(n as usize).unwrap_or(&Charge::OnBattery);
            let battery = Battery {
                percent: Shown::Value(50),
                charge: Shown::Value(charge),
            };
            test.recorder.battery(&covered, Shown::Value(battery));
        }
        let told = |minute: Minute| Charging::of(minute.items[0].more);
        let of = |changed| Charging {
            charge: Some(Charge::OnBattery),
            changed,
        };
        assert_eq!(told(test.take(120.).unwrap()), of(true));
        assert_eq!(told(test.take(120.).unwrap()), of(false));
        // It could not be read for a while, and was the same before and after that.
        for after in [Charge::Charging, Charge::OnBattery] {
            let mut test = Test::new();
            for n in 0..=6_u32 {
                let covered = test.read(Source::Battery, f64::from(n * 10));
                let charge = match n {
                    0..=2 => Shown::Value(Charge::Charging),
                    3 => Shown::Unavailable(Lack::Denied),
                    _ => Shown::Value(after),
                };
                let battery = Battery {
                    percent: Shown::Value(50),
                    charge,
                };
                test.recorder.battery(&covered, Shown::Value(battery));
            }
            let one = told(test.take(60.).unwrap());
            assert_eq!(
                (one.charge, one.changed),
                (Some(after), after != Charge::Charging)
            );
        }
        // One that was another in the minute before, and never in this one.
        let mut test = Test::new();
        for n in 0..=12_u32 {
            let covered = test.read(Source::Battery, f64::from(n * 10));
            let charge = [Charge::Charging, Charge::OnBattery][usize::from(n > 6)];
            let battery = Battery {
                percent: Shown::Value(50),
                charge: Shown::Value(charge),
            };
            test.recorder.battery(&covered, Shown::Value(battery));
        }
        assert!(!told(test.take(120.).unwrap()).changed);
        assert_eq!(told(test.take(120.).unwrap()), of(false));
    }

    fn process(pid: u32, created: Option<u64>, by: [Shown<f64>; 2], private: u64) -> Process {
        Process {
            id: Identity {
                pid,
                created,
                sequence: Sequence::Unread,
            },
            name: Arc::new(Outside::of("a.exe", 100)),
            parent: 0,
            threads: 1,
            private,
            processor: by[0],
            moved: by[1],
            title: Shown::Reading,
        }
    }

    #[test]
    fn the_busiest_are_by_their_average_and_the_rest_is_counted() {
        let mut test = Test::new();
        for n in 0..=6 {
            let covered = test.read(Source::Processes, f64::from(n * 10));
            let steady = [Shown::Value(0.3), Shown::Value(1.)];
            let peak = Shown::Value(if n == 3 { 1. } else { 0. });
            let mut all = vec![
                process(8, Some(80), steady, 100),
                process(7, Some(71), steady, 100),
                process(9, Some(90), [peak, NONE], 1 << 40),
                process(10, None, [NONE, NONE], 1 << 50),
                // It has begun just now.
                process(20 + n, Some(1), [Shown::Reading; 2], 1),
            ];
            // One number, two programs, one after the other.
            let used = [Shown::Value(0.3), Shown::Value(0.)];
            all.push(process(6, Some(60 + u64::from(n / 4)), used, 2));
            test.recorder.processes(&covered, &all);
        }
        // By itself that is no minute of the computer.
        test.processor(50., Shown::Value(0.));
        test.processor(60., Shown::Value(0.));
        let minute = test.take(60.).unwrap();
        let told = |top: &Top| {
            let of = |b: &Busy| {
                let program = &minute.programs[usize::from(b.program)];
                (program.pid, program.created, b.seconds)
            };
            top.all.iter().map(of).collect::<Vec<_>>()
        };
        let [processor, memory, moved] = &minute.tops;
        let expected = [
            (6, 60, 30),
            (6, 61, 30),
            (7, 71, 60),
            (8, 80, 60),
            (9, 90, 60),
        ];
        assert_eq!(told(processor), expected);
        assert!((processor.all[4].average - 1. / 6.).abs() < 1e-6);
        assert_eq!(told(memory)[0], (9, 90, 60));
        assert_eq!(told(moved)[..2], [(7, 71, 60), (8, 80, 60)]);
        // Of ten nothing is known, of the new ones only their memory but for the very first, and of nine what it moved.
        assert_eq!(processor.uncounted, 8);
        assert_eq!((memory.uncounted, moved.uncounted), (2, 9));
    }
}
