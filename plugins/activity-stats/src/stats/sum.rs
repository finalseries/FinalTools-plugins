//! What all of a content comes to, of each kind: two contents of which these are the same are the same for the person
//! (AS-REQ-219, AS-REQ-221, AS-REQ-222).

use super::day::{Counts, Day, Flow, Keys, Of, Totals, COUNTS};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sum {
    pub counts: [u128; COUNTS],
    /// Of all programs, which may be less than that when those were not recorded.
    pub programs: [u128; COUNTS],
    pub down: u128,
    pub up: u128,
    /// Of the single keys.
    pub keys: u128,
    pub minutes: [u128; Of::ALL.len()],
    pub on: u128,
    pub slept: u128,
    pub boots: u128,
    pub days: u64,
    pub days_with_keys: u64,
    pub first: Option<Day>,
    pub last: Option<Day>,
}

fn add(to: &mut [u128; COUNTS], counts: &Counts) {
    to.iter_mut()
        .zip(counts.0)
        .for_each(|(to, n)| *to += u128::from(n));
}

impl Sum {
    pub fn add_day(&mut self, day: Day, of: &Totals) {
        self.reaches(day);
        self.days += 1;
        of.hours.values().for_each(|c| add(&mut self.counts, c));
        of.programs
            .values()
            .for_each(|c| add(&mut self.programs, c));
        for Flow { down, up } in of.nets.values().flat_map(|n| n.hours.values()) {
            self.down += u128::from(*down);
            self.up += u128::from(*up);
        }
        for (to, minutes) in self.minutes.iter_mut().zip(&of.minutes) {
            *to += u128::from(minutes.many());
        }
        for boot in of.boots.values() {
            self.on += u128::from(boot.on);
            self.slept += u128::from(boot.slept);
            self.boots += 1;
        }
    }

    pub fn add_keys(&mut self, day: Day, of: &Keys) {
        self.reaches(day);
        self.days_with_keys += 1;
        self.keys += of.values().map(|n| u128::from(*n)).sum::<u128>();
    }

    fn reaches(&mut self, day: Day) {
        self.first = Some(self.first.map_or(day, |d| d.min(day)));
        self.last = self.last.max(Some(day));
    }
}
