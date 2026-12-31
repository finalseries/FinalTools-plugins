//! Whether anybody else uses a device now. What asks its driver keeps it awake, so that is only done while something else
//! does so anyway: it falls asleep no later than half a minute after it would have (SM-REQ-331, SM-SAFE-13).

use std::time::{Duration, Instant};

use crate::source::{Lack, Shown};

const LONG: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct Lately {
    counted: Option<(u64, Instant)>,
    used: Option<Instant>,
}

impl Lately {
    /// `count` grows while somebody uses the device. When in between that was is not known, so it was right after the last
    /// look; and after too long without one, or when it counts from the beginning again, nothing is known of it.
    pub fn look(&mut self, count: u64, now: Instant) -> Shown<()> {
        let is_recent = |at| now.saturating_duration_since(at) < LONG;
        match self.counted.replace((count, now)) {
            Some((old, at)) if is_recent(at) && old <= count => {
                if old < count {
                    self.used = Some(at);
                }
            }
            _ => {
                self.used = None;
                return Shown::Reading;
            }
        }
        match self.used.is_some_and(is_recent) {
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
        // It was used at some time after the first second.
        assert_eq!(lately.look(6, at(30)), Shown::Value(()));
        assert_eq!(lately.look(6, at(31)), unused);
        // It counts from 0 again: when that was is not known.
        assert_eq!(lately.look(0, at(32)), Shown::Reading);
        assert_eq!(lately.look(0, at(33)), unused);
        // Nobody looked for a while, as after a pause: that may have been long ago.
        assert_eq!(lately.look(1, at(63)), Shown::Reading);
        assert_eq!(lately.look(1, at(64)), unused);
        lately.forget();
        assert_eq!(lately.look(9, at(65)), Shown::Reading);
    }
}
