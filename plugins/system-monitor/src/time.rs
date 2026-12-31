//! Points in time, as text. For people and the log only: nothing is decided by the clock.

use std::time::{SystemTime, UNIX_EPOCH};

/// Milliseconds since 1970, before it too.
pub fn now() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(since) => since.as_millis() as i64,
        Err(before) => -(before.duration().as_millis() as i64),
    }
}

/// Milliseconds since 1970 of tenths of microseconds since 1601, by which Windows counts.
pub fn since_1970(ticks: u64) -> i64 {
    (ticks / 10_000) as i64 - 11_644_473_600_000
}

/// `2026-12-28 09:30:05` of the milliseconds since 1970, in the zone they are of.
pub fn text(milliseconds: i64) -> String {
    let seconds = milliseconds.div_euclid(1000);
    let (days, of_day) = (seconds.div_euclid(86400), seconds.rem_euclid(86400));
    // Years begin in March here, so that a leap day is the last of one.
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let of_era = days.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    let (h, m, s) = (of_day / 3600, of_day / 60 % 60, of_day % 60);
    format!("{year:04}-{month:02}-{day:02} {h:02}:{m:02}:{s:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_counts_from_an_older_day() {
        assert_eq!(since_1970(0), -11_644_473_600_000);
        assert_eq!(since_1970(116_444_736_000_000_000), 0);
    }

    #[test]
    fn days_are_those_of_the_calendar() {
        assert_eq!(text(0), "1970-01-01 00:00:00");
        assert_eq!(text(-1), "1969-12-31 23:59:59");
        assert_eq!(text(951_782_400_000), "2000-02-29 00:00:00");
        assert_eq!(text(1_798_450_205_999), "2026-12-28 09:30:05");
        assert_eq!(text(4_107_542_399_000), "2100-02-28 23:59:59");
        assert_eq!(text(4_107_542_400_000), "2100-03-01 00:00:00");
    }
}
