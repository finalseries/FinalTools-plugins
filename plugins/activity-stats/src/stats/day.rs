//! What is counted in a day, and what was counted since it was last kept: both are the same, and adding the one to the other is
//! all that keeping is. Nothing in it is ever less than before.

use std::collections::BTreeMap;
use std::ffi::OsString;

use serde::{Deserialize, Serialize};

use crate::time;

/// A day of the calendar at the place where the computer was: the days since 1970.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day(pub i32);

impl Day {
    pub const FIRST: Day = Day(0);
    /// The last of the year 9999.
    pub const LAST: Day = Day(2_932_896);

    pub fn is_sound(self) -> bool {
        (Day::FIRST..=Day::LAST).contains(&self)
    }

    pub fn month(self) -> Month {
        let (year, month, _) = time::date(self.0.into());
        Month(year as i32 * 12 + month as i32 - 1)
    }
}

impl std::fmt::Display for Day {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (year, month, day) = time::date(self.0.into());
        write!(f, "{year:04}-{month:02}-{day:02}")
    }
}

/// The months since the year 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Month(pub i32);

impl Month {
    pub fn is_sound(self) -> bool {
        (Day::FIRST.month()..=Day::LAST.month()).contains(&self)
    }
}

impl std::fmt::Display for Month {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:04}-{:02}",
            self.0.div_euclid(12),
            self.0.rem_euclid(12) + 1
        )
    }
}

/// What is counted of everything that is done with the keyboard and the mouse, of an hour or of a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Count {
    Keys,
    Left,
    Right,
    Middle,
    Back,
    Forward,
    /// In parts of 120 of a notch.
    ScrollUp,
    ScrollDown,
    ScrollLeft,
    ScrollRight,
    /// In thousandths of a millimetre.
    Distance,
    /// How long somebody was at the computer, in seconds.
    Used,
    /// How long the computer was on, in seconds. Of no program.
    On,
    /// How much of `Used` was of a program whose keys and clicks Windows does not tell, in seconds. Of no hour.
    Unheard,
}

pub const COUNTS: usize = Count::Unheard as usize + 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts(pub [u64; COUNTS]);

impl Counts {
    pub fn of(all: &[(Count, u64)]) -> Counts {
        let mut counts = Counts::default();
        all.iter().for_each(|(of, many)| counts.more(*of, *many));
        counts
    }

    pub fn get(&self, of: Count) -> u64 {
        self.0[of as usize]
    }

    pub fn more(&mut self, of: Count, many: u64) {
        more(&mut self.0[of as usize], many);
    }

    pub fn add(&mut self, other: &Counts) {
        self.0
            .iter_mut()
            .zip(other.0)
            .for_each(|(to, n)| more(to, n));
    }

    pub fn is_empty(&self) -> bool {
        *self == Counts::default()
    }
}

/// At the highest number there is it stays (AS-REQ-225).
fn more(to: &mut u64, many: u64) {
    *to = to.saturating_add(many);
}

/// What came and went by a network interface, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flow {
    pub down: u64,
    pub up: u64,
}

/// The first minute that is there twice: when clocks go back. The second time it is the minute of the day and this.
pub const AGAIN: u16 = 24 * 60;
/// All there can be.
pub const MINUTES: u16 = 2 * AGAIN;

/// Some of the minutes of a day, from each up to the next, in order and apart from each other.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Minutes(Vec<(u16, u16)>);

impl Minutes {
    /// None unless these are in order and apart.
    pub fn of(ranges: Vec<(u16, u16)>) -> Option<Minutes> {
        let fit = ranges.iter().all(|(from, to)| from < to && *to <= MINUTES);
        let apart = ranges.windows(2).all(|two| two[0].1 < two[1].0);
        (fit && apart).then_some(Minutes(ranges))
    }

    pub fn ranges(&self) -> &[(u16, u16)] {
        &self.0
    }

    pub fn has(&self, minute: u16) -> bool {
        self.0
            .iter()
            .any(|(from, to)| (*from..*to).contains(&minute))
    }

    pub fn many(&self) -> u64 {
        self.0.iter().map(|(from, to)| u64::from(to - from)).sum()
    }

    pub fn add(&mut self, from: u16, to: u16) {
        let to = to.min(MINUTES);
        if from >= to {
            return;
        }
        // Those that touch it become one with it.
        let first = self.0.partition_point(|r| r.1 < from);
        let after = self.0.partition_point(|r| r.0 <= to);
        let (mut new_from, mut new_to) = (from, to);
        if first < after {
            new_from = new_from.min(self.0[first].0);
            new_to = new_to.max(self.0[after - 1].1);
        }
        self.0.splice(first..after, [(new_from, new_to)]);
    }

    pub fn add_all(&mut self, other: &Minutes) {
        other.0.iter().for_each(|(from, to)| self.add(*from, *to));
    }
}

/// What is known of a minute. What is in none of them was not recorded: so nothing has to be written for the time in which
/// the program was paused or not there, and nothing says why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    /// Anything at all was recorded.
    Recorded,
    /// Each of these only while its switch was on.
    Keys,
    Programs,
    Network,
    On,
    /// Windows did not tell what was done with it.
    NoKeyboard,
    NoMouse,
    Sleep,
    /// The clock may have been wrong (AS-REQ-216).
    Doubtful,
}

impl Of {
    pub const ALL: [Of; 9] = [
        Of::Recorded,
        Of::Keys,
        Of::Programs,
        Of::Network,
        Of::On,
        Of::NoKeyboard,
        Of::NoMouse,
        Of::Sleep,
        Of::Doubtful,
    ];
}

/// The number of a program or a network interface in the list of them.
pub type Id = u32;

/// What was done in no program that is known, or in one that was deleted.
pub const NO_PROGRAM: Id = 0;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Net {
    pub hours: BTreeMap<u8, Flow>,
    /// When it could not be read.
    pub missed: Minutes,
}

impl Net {
    fn add(&mut self, later: &Net) {
        for (hour, flow) in &later.hours {
            let to = self.hours.entry(*hour).or_default();
            more(&mut to.down, flow.down);
            more(&mut to.up, flow.up);
        }
        self.missed.add_all(&later.missed);
    }
}

/// When the computer was turned on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Began {
    At(Day, u16),
    /// Nothing was recorded then, and so not this either.
    NotRecorded,
    /// Windows does not say.
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// It goes on, or nobody has written down how it ended.
    Not,
    /// The computer was turned off or started anew.
    Off,
    /// The program was ended before the computer was.
    Left,
    /// And not as it should be.
    Broken,
}

/// What there is on one day of the time from when the computer was turned on until it was turned off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Boot {
    pub began: Began,
    pub ended: Ended,
    /// The first and the last minute of the day that are known of it.
    pub from: u16,
    pub to: u16,
    /// In seconds.
    pub on: u64,
    pub slept: u64,
}

/// All of a day but the single keys, which are kept apart, as they are kept at other times ([`Keys`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    /// By the hour, 0 to 23. One that there was twice is one (AS-REQ-215).
    pub hours: BTreeMap<u8, Counts>,
    pub programs: BTreeMap<Id, Counts>,
    pub nets: BTreeMap<Id, Net>,
    pub minutes: [Minutes; Of::ALL.len()],
    /// By their number: they are counted from the first on.
    pub boots: BTreeMap<u32, Boot>,
}

impl Totals {
    pub fn of(&self, of: Of) -> &Minutes {
        &self.minutes[of as usize]
    }

    pub fn of_mut(&mut self, of: Of) -> &mut Minutes {
        &mut self.minutes[of as usize]
    }

    /// What came after it.
    pub fn add(&mut self, later: &Totals) {
        for (hour, counts) in &later.hours {
            self.hours.entry(*hour).or_default().add(counts);
        }
        for (id, counts) in &later.programs {
            self.programs.entry(*id).or_default().add(counts);
        }
        for (id, net) in &later.nets {
            self.nets.entry(*id).or_default().add(net);
        }
        for (to, more) in self.minutes.iter_mut().zip(&later.minutes) {
            to.add_all(more);
        }
        for (number, boot) in &later.boots {
            self.boots
                .entry(*number)
                .and_modify(|to| {
                    to.ended = boot.ended;
                    to.from = to.from.min(boot.from);
                    to.to = to.to.max(boot.to);
                    more(&mut to.on, boot.on);
                    more(&mut to.slept, boot.slept);
                })
                .or_insert(*boot);
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Totals::default()
    }

    /// Of all hours.
    pub fn whole(&self) -> Counts {
        let mut whole = Counts::default();
        self.hours.values().for_each(|h| whole.add(h));
        whole
    }
}

/// How often each key was pressed on a day, by its number: never in which program, and never at which time of the day
/// (AS-SAFE-06).
pub type Keys = BTreeMap<u16, u64>;

pub fn add_keys(to: &mut Keys, later: &Keys) {
    for (key, many) in later {
        more(to.entry(*key).or_default(), *many);
    }
}

/// A program that was used. None of it is trusted: it is only ever shown (AS-SAFE-16).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Program {
    pub name: OsString,
    pub file: OsString,
    pub product: OsString,
    /// Where it was last. Empty when Windows does not say.
    pub path: OsString,
    /// Of one from the Store.
    pub package: OsString,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Interface {
    pub name: OsString,
    /// What Windows knows it by, which is not the address of the hardware.
    pub guid: u128,
    pub kind: u32,
    pub is_hardware: bool,
}

/// What the numbers in the days stand for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    pub programs: BTreeMap<Id, Program>,
    pub nets: BTreeMap<Id, Interface>,
}

impl Names {
    /// Later ones take the place of those before.
    pub fn add(&mut self, later: &Names) {
        self.programs
            .extend(later.programs.iter().map(|(i, p)| (*i, p.clone())));
        self.nets
            .extend(later.nets.iter().map(|(i, n)| (*i, n.clone())));
    }

    pub fn is_empty(&self) -> bool {
        self.programs.is_empty() && self.nets.is_empty()
    }
}

/// What was counted since it was last kept.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct News {
    pub days: BTreeMap<Day, Totals>,
    pub keys: BTreeMap<Day, Keys>,
    pub names: Names,
}

impl News {
    pub fn add(&mut self, later: &News) {
        for (day, totals) in &later.days {
            self.days.entry(*day).or_default().add(totals);
        }
        for (day, keys) in &later.keys {
            add_keys(self.keys.entry(*day).or_default(), keys);
        }
        self.names.add(&later.names);
    }

    pub fn is_empty(&self) -> bool {
        self.days.is_empty() && self.keys.is_empty() && self.names.is_empty()
    }

    /// For another content than the one it was counted for, whose lists have other numbers for the same names. `names` are
    /// those its numbers are of, and `to` those of the other content.
    pub fn rebase(&mut self, names: &Names, to: &Names) {
        let mut all = names.clone();
        all.add(&self.names);
        let programs = renumber(
            &all.programs,
            &to.programs,
            self.days.values().flat_map(|d| d.programs.keys()),
        );
        let nets = renumber(
            &all.nets,
            &to.nets,
            self.days.values().flat_map(|d| d.nets.keys()),
        );
        for day in self.days.values_mut() {
            let was = std::mem::take(&mut day.programs);
            for (id, counts) in was {
                // One without a name is of no program that is known.
                let id = programs.get(&id).copied().unwrap_or(NO_PROGRAM);
                day.programs.entry(id).or_default().add(&counts);
            }
            let was = std::mem::take(&mut day.nets);
            for (id, net) in was {
                // Two that were the same but for their number are one.
                if let Some(id) = nets.get(&id) {
                    day.nets.entry(*id).or_default().add(&net);
                }
            }
        }
        let of = |id: &Id| all.programs.get(id).cloned();
        self.names.programs = programs
            .iter()
            .filter_map(|(was, id)| Some((*id, of(was)?)))
            .collect();
        self.names
            .programs
            .retain(|id, of| to.programs.get(id) != Some(of));
        let of = |id: &Id| all.nets.get(id).cloned();
        self.names.nets = nets
            .iter()
            .filter_map(|(was, id)| Some((*id, of(was)?)))
            .collect();
        self.names.nets.retain(|id, of| to.nets.get(id) != Some(of));
    }
}

/// The number each of `used` has in `to`, or gets there.
fn renumber<'a, T: PartialEq>(
    names: &BTreeMap<Id, T>,
    to: &BTreeMap<Id, T>,
    used: impl Iterator<Item = &'a Id>,
) -> BTreeMap<Id, Id> {
    let mut next = to.last_key_value().map_or(NO_PROGRAM, |(id, _)| *id) + 1;
    let (mut numbers, mut new) = (BTreeMap::new(), Vec::new());
    for id in used {
        let Some(name) = names.get(id) else { continue };
        if numbers.contains_key(id) {
            continue;
        }
        let known = to.iter().map(|(id, of)| (*id, of));
        let known = known.chain(new.iter().copied()).find(|(_, of)| *of == name);
        let number = known.map_or(next, |(id, _)| id);
        if known.is_none() {
            new.push((next, name));
            next += 1;
        }
        numbers.insert(*id, number);
    }
    numbers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_months_have_their_names() {
        assert_eq!(Day(0).to_string(), "1970-01-01");
        assert_eq!(Day::LAST.to_string(), "9999-12-31");
        assert_eq!(Day(20_819).month().to_string(), "2027-01");
        assert!(!Day(-1).is_sound() && !Day(Day::LAST.0 + 1).is_sound());
    }

    #[test]
    fn minutes_become_one_where_they_touch() {
        let mut of = Minutes::default();
        for (from, to) in [(10, 20), (30, 40), (50, 60), (70, 80)] {
            of.add(from, to);
        }
        of.add(40, 50);
        assert_eq!(of.ranges(), [(10, 20), (30, 60), (70, 80)]);
        of.add(0, 5);
        of.add(15, 75);
        assert_eq!(of.ranges(), [(0, 5), (10, 80)]);
        of.add(9, 9);
        of.add(2000, 9999);
        assert_eq!(of.ranges(), [(0, 5), (10, 80), (2000, MINUTES)]);
        assert!(of.has(79) && !of.has(80));
        assert_eq!(of.many(), 5 + 70 + 880);
        assert!(Minutes::of(vec![(0, 5), (5, 6)]).is_none(), "they touch");
        assert!(Minutes::of(vec![(6, 5)]).is_none());
        assert!(Minutes::of(vec![(0, MINUTES + 1)]).is_none());
    }

    /// The same as one minute after the other, in any order.
    #[test]
    fn minutes_are_those_that_were_added() {
        let mut number = 7u32;
        let mut next = move || {
            number = number.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (number >> 16) as u16
        };
        for _ in 0..200 {
            let (mut of, mut plain) = (Minutes::default(), vec![false; MINUTES as usize]);
            for _ in 0..30 {
                let from = next() % MINUTES;
                let to = (from + next() % 90).min(MINUTES);
                of.add(from, to);
                plain[from as usize..to as usize].fill(true);
            }
            assert!((0..MINUTES).all(|m| of.has(m) == plain[m as usize]));
            assert_eq!(Minutes::of(of.ranges().to_vec()), Some(of));
        }
    }

    #[test]
    fn a_count_stays_at_the_highest_number() {
        let mut counts = Counts::of(&[(Count::Keys, 1_000_000_000_000_000 - 5)]);
        (0..10).for_each(|_| counts.more(Count::Keys, 1));
        assert_eq!(counts.get(Count::Keys), 1_000_000_000_000_005);
        let mut counts = Counts::of(&[(Count::Keys, u64::MAX - 3)]);
        (0..10).for_each(|_| counts.more(Count::Keys, 1));
        assert_eq!(counts.get(Count::Keys), u64::MAX);
        let mut keys = Keys::from([(4, u64::MAX)]);
        add_keys(&mut keys, &Keys::from([(4, 10), (5, 1)]));
        assert_eq!(keys, Keys::from([(4, u64::MAX), (5, 1)]));
    }

    #[test]
    fn what_was_counted_for_one_content_is_added_to_another() {
        let program = |name: &str| Program {
            name: name.into(),
            ..Program::default()
        };
        let keys = |n| Counts::of(&[(Count::Keys, n)]);
        let before = Names {
            programs: [(1, program("a")), (2, program("b")), (3, program("c"))].into(),
            ..Names::default()
        };
        let after = Names {
            programs: [(1, program("b")), (9, program("z"))].into(),
            ..Names::default()
        };
        let mut news = News::default();
        let day = news.days.entry(Day(1)).or_default();
        day.programs = [
            (0, keys(1)),
            (2, keys(2)),
            (3, keys(4)),
            (4, keys(8)),
            (7, keys(16)),
        ]
        .into();
        news.names.programs.insert(4, program("d"));
        news.rebase(&before, &after);
        let expected: BTreeMap<_, _> =
            [(0, keys(17)), (1, keys(2)), (10, keys(4)), (11, keys(8))].into();
        assert_eq!(news.days[&Day(1)].programs, expected);
        assert_eq!(
            news.names.programs,
            [(10, program("c")), (11, program("d"))].into()
        );
    }

    #[test]
    fn two_that_become_one_are_added_up() {
        let net = |hour, down, missed| {
            let mut net = Net::default();
            net.hours.insert(hour, Flow { down, up: 1 });
            net.missed.add(missed, missed + 1);
            net
        };
        let of = |ids: &[Id]| Names {
            nets: ids.iter().map(|id| (*id, Interface::default())).collect(),
            programs: ids.iter().map(|id| (*id, Program::default())).collect(),
        };
        for to in [of(&[7]), Names::default()] {
            let mut news = News::default();
            let day = news.days.entry(Day(1)).or_default();
            day.nets = [(1, net(5, 10, 3)), (2, net(5, u64::MAX, 8))].into();
            let keys = Counts::of(&[(Count::Keys, 2)]);
            day.programs = [(1, keys), (2, keys)].into();
            news.rebase(&of(&[1, 2]), &to);
            let day = &news.days[&Day(1)];
            let nets: Vec<_> = day.nets.values().collect();
            let mut expected = net(5, u64::MAX, 3);
            expected.hours.get_mut(&5).unwrap().up = 2;
            expected.missed.add(8, 9);
            assert_eq!(nets, [&expected]);
            let keys: Vec<_> = day.programs.values().map(|c| c.get(Count::Keys)).collect();
            assert_eq!(keys, [4]);
        }
    }
}
