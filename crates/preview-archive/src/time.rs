//! When a file in an archive was written: as the clock of whoever packed it said, or as a moment.

/// 100 ns since 1601, as Windows counts.
const UNIX: i64 = 116_444_736_000_000_000;
const SECOND: i64 = 10_000_000;
/// The last one of the year 9999. No later one is taken for a time.
const LAST: u64 = 2_650_467_743_999_999_999;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Time {
    /// Nobody knows of which time zone: it is shown as it is.
    Local(Clock),
    /// In units of 100 ns since 1601, of the world's time.
    World(u64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl Clock {
    /// None if there is no such day, or no such time of the day.
    pub fn check(self) -> Option<Clock> {
        let leap = self.year.is_multiple_of(4)
            && (!self.year.is_multiple_of(100) || self.year.is_multiple_of(400));
        let days = match self.month {
            2 => 28 + u8::from(leap),
            4 | 6 | 9 | 11 => 30,
            1..=12 => 31,
            _ => return None,
        };
        let is_day = (1..=days).contains(&self.day);
        (is_day && self.hour < 24 && self.minute < 60 && self.second < 60).then_some(self)
    }
}

impl Time {
    /// The two numbers MS-DOS has for it.
    /// <https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-dosdatetimetofiletime>
    pub(crate) fn of_dos(date: u16, time: u16) -> Option<Time> {
        let bits = |of: u16, from: u32, long: u32| ((of >> from) & ((1 << long) - 1)) as u8;
        let clock = Clock {
            year: 1980 + (date >> 9),
            month: bits(date, 5, 4),
            day: bits(date, 0, 5),
            hour: bits(time, 11, 5),
            minute: bits(time, 5, 6),
            second: bits(time, 0, 5) * 2,
        };
        clock.check().map(Time::Local)
    }

    pub(crate) fn of_unix(seconds: i64) -> Option<Time> {
        let units = seconds.checked_mul(SECOND)?.checked_add(UNIX)?;
        Time::of_windows(u64::try_from(units).ok()?)
    }

    /// None for 0, which is how it is said that nobody knows.
    pub(crate) fn of_windows(units: u64) -> Option<Time> {
        (1..=LAST).contains(&units).then_some(Time::World(units))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_a_time_is_one() {
        let dos = |y: u16, m: u16, d: u16, h: u16, min: u16, s: u16| {
            Time::of_dos((y - 1980) << 9 | m << 5 | d, h << 11 | min << 5 | (s / 2))
        };
        let clock = |year, month, day, hour, minute, second| {
            Some(Time::Local(Clock {
                year,
                month,
                day,
                hour,
                minute,
                second,
            }))
        };
        assert_eq!(dos(2024, 2, 29, 23, 59, 58), clock(2024, 2, 29, 23, 59, 58));
        assert_eq!(dos(1980, 1, 1, 0, 0, 0), clock(1980, 1, 1, 0, 0, 0));
        for (y, m, d, h, min, s) in [
            (2023, 2, 29, 0, 0, 0),
            (2100, 2, 29, 0, 0, 0),
            (2024, 13, 1, 0, 0, 0),
            (2024, 0, 1, 0, 0, 0),
            (2024, 1, 0, 0, 0, 0),
            (2024, 4, 31, 0, 0, 0),
            (2024, 1, 1, 24, 0, 0),
            (2024, 1, 1, 0, 60, 0),
            (2024, 1, 1, 0, 0, 60),
        ] {
            assert_eq!(dos(y, m, d, h, min, s), None, "{y}-{m}-{d} {h}:{min}:{s}");
        }
        assert_eq!(Time::of_dos(0, 0), None);
    }

    #[test]
    fn moments_are_counted_from_1601() {
        assert_eq!(Time::of_unix(0), Some(Time::World(UNIX as u64)));
        // The first second of the year 2000.
        let units = 125_911_584_000_000_000;
        assert_eq!(Time::of_unix(946_684_800), Some(Time::World(units)));
        assert!(Time::of_unix(253_402_300_799).is_some());
        for no in [253_402_300_800, -11_644_473_600, i64::MAX, i64::MIN] {
            assert_eq!(Time::of_unix(no), None, "{no}");
        }
        assert_eq!(Time::of_windows(0), None);
        assert_eq!(Time::of_windows(LAST + 1), None);
    }
}
