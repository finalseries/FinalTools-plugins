//! How fast it is now. Windows hands over what came about once a second and not evenly, so a speed is of the last few
//! times together: otherwise one that is even would seem to stop and to be twice as fast by turns.

use std::collections::VecDeque;
use std::time::Duration;

use super::wire::Heard;
use super::{Sums, Tally};

const TIMES: usize = 3;

/// In bytes a second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Speed {
    pub received: f64,
    pub sent: f64,
}

impl Speed {
    pub fn add(&mut self, more: Speed) {
        self.received += more.received;
        self.sent += more.sent;
    }

    pub fn both(&self) -> f64 {
        self.received + self.sent
    }
}

#[derive(Default)]
pub struct Recent(VecDeque<Heard>);

impl Recent {
    pub fn add(&mut self, heard: Heard) {
        self.0.push_back(heard);
        if self.0.len() > TIMES {
            self.0.pop_front();
        }
    }

    /// What came before is not of now: it was not heard for a while.
    pub fn begin_again(&mut self) {
        self.0.clear();
    }

    /// None as long as nothing was heard.
    pub fn now(&self) -> Option<Now> {
        let over: Duration = self.0.iter().map(|heard| heard.over).sum();
        if over.is_zero() {
            return None;
        }
        let mut tally = Tally::default();
        self.0.iter().for_each(|heard| tally.join(&heard.tally));
        Some(Now {
            tally,
            over,
            is_short: self.0.iter().any(|heard| heard.is_short),
        })
    }
}

/// All there is at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Now {
    pub tally: Tally,
    pub over: Duration,
    /// Less than there was: to be said beside it.
    pub is_short: bool,
}

impl Now {
    pub fn of(&self, sums: Sums) -> Speed {
        let over = self.over.as_secs_f64();
        Speed {
            received: sums.received as f64 / over,
            sent: sums.sent as f64 / over,
        }
    }

    /// Of everything that came into the computer or left it.
    pub fn outside(&self) -> Speed {
        self.of(self.tally.outside)
    }

    /// Of a process, by its number.
    pub fn owner(&self, pid: u32) -> Speed {
        self.of(self.tally.owners.get(&pid).copied().unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(received: u64, millis: u64) -> Heard {
        let mut heard = Heard::default();
        let sums = Sums { received, sent: 10 };
        heard.tally.owners.insert(7, sums);
        heard.tally.outside = sums;
        heard.over = Duration::from_millis(millis);
        heard
    }

    #[test]
    fn what_comes_unevenly_is_even() {
        let mut recent = Recent::default();
        assert_eq!(recent.now(), None);
        for (received, millis) in [(9_000_000, 1000), (0, 1000), (2000, 1000), (1000, 2000)] {
            recent.add(heard(received, millis));
        }
        // The first is too long ago.
        let now = recent.now().unwrap();
        assert_eq!(now.owner(7).received, 750.);
        assert_eq!(now.outside().sent, 7.5);
        assert_eq!(now.owner(8), Speed::default());
        recent.begin_again();
        assert_eq!(recent.now(), None);
    }

    #[test]
    fn what_is_too_low_is_said_to_be_as_long_as_it_counts() {
        let mut recent = Recent::default();
        let mut short = heard(1, 1000);
        short.is_short = true;
        recent.add(short);
        for is_short in [true, true, false] {
            recent.add(heard(1, 1000));
            assert_eq!(recent.now().unwrap().is_short, is_short);
        }
    }

    #[test]
    fn nothing_is_divided_by_no_time() {
        let mut recent = Recent::default();
        recent.add(heard(5, 0));
        assert_eq!(recent.now(), None);
    }
}
