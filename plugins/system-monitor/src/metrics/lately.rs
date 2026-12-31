//! Whether anybody else uses a device now. What asks its driver keeps it awake, so that is only done while something else
//! does so anyway: it falls asleep no later than half a minute after it would have (SM-REQ-331, SM-SAFE-13).

use std::time::{Duration, Instant};

use crate::source::{Lack, Shown};

const LONG: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct Lately {
    counted: Option<u64>,
    used: Option<Instant>,
}

impl Lately {
    /// `count` stays what it is while nobody uses the device.
    pub fn look(&mut self, count: u64, now: Instant) -> Shown<()> {
        match self.counted.replace(count) {
            None => return Shown::Reading,
            Some(old) if old != count => self.used = Some(now),
            Some(_) => {}
        }
        let is_used = |at| now.saturating_duration_since(at) < LONG;
        match self.used.is_some_and(is_used) {
            true => Shown::Value(()),
            false => Shown::Unavailable(Lack::Unused),
        }
    }

    /// What it counts from now on has nothing to do with what it was.
    pub fn forget(&mut self) {
        *self = Lately::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_nobody_uses_is_left_alone() {
        let (mut lately, from) = (Lately::default(), Instant::now());
        let at = |seconds| from + Duration::from_secs(seconds);
        let unused = Shown::Unavailable(Lack::Unused);
        assert_eq!(lately.look(5, at(0)), Shown::Reading);
        assert_eq!(lately.look(5, at(1)), unused);
        assert_eq!(lately.look(6, at(2)), Shown::Value(()));
        assert_eq!(lately.look(6, at(31)), Shown::Value(()));
        assert_eq!(lately.look(6, at(32)), unused);
        // It counts from 0 again: something was done.
        assert_eq!(lately.look(0, at(33)), Shown::Value(()));
        lately.forget();
        assert_eq!(lately.look(9, at(34)), Shown::Reading);
    }
}
