//! Days and times as the clock on the wall has them, without a time zone: 明天 15:00 is that wherever the person is by then.

use serde::{Deserialize, Serialize};

/// Days since 1 January 1970.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Day(pub i32);

/// Minutes of one day.
pub const DAY: u16 = 24 * 60;

const WEEK: [&str; 7] = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];

impl Day {
    /// Month 1 to 12; none for one that never is, such as 30 February.
    pub fn new(year: i32, month: u32, day: u32) -> Option<Day> {
        // Four digits are what is kept and read.
        if !(1..=9999).contains(&year) || !(1..=12).contains(&month) {
            return None;
        }
        let made = Day::of(year, month, day);
        (day > 0 && made.date() == (year, month, day)).then_some(made)
    }

    /// Howard Hinnant's `days_from_civil`.
    fn of(year: i32, month: u32, day: u32) -> Day {
        let y = year - i32::from(month <= 2);
        let era = y.div_euclid(400);
        let (m, d) = (month as i32, day as i32);
        let of_year = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
        let y = y.rem_euclid(400);
        Day(era * 146_097 + y * 365 + y / 4 - y / 100 + of_year - 719_468)
    }

    /// The year, the month from 1 and the day.
    pub fn date(self) -> (i32, u32, u32) {
        let z = self.0 + 719_468;
        let (era, e) = (z.div_euclid(146_097), z.rem_euclid(146_097));
        let y = (e - e / 1460 + e / 36_524 - e / 146_096) / 365;
        let d = e - (365 * y + y / 4 - y / 100);
        let m = (5 * d + 2) / 153;
        let day = d - (153 * m + 2) / 5 + 1;
        let month = if m < 10 { m + 3 } else { m - 9 };
        let year = y + era * 400 + i32::from(month <= 2);
        (year, month as u32, day as u32)
    }

    pub fn plus(self, days: i32) -> Day {
        Day(self.0 + days)
    }

    /// Sunday is 0.
    pub fn weekday(self) -> i32 {
        (self.0 + 4).rem_euclid(7)
    }

    /// The last day of the month that is `more` months after this one's.
    pub fn month_end(self, more: i32) -> Day {
        self.month_start(more + 1).plus(-1)
    }

    pub fn month_start(self, more: i32) -> Day {
        let (year, month, _) = self.date();
        let months = year * 12 + month as i32 - 1 + more;
        Day::of(months.div_euclid(12), months.rem_euclid(12) as u32 + 1, 1)
    }

    /// 今天, 周五, 1月19日 or 2028年3月1日, as near as it is.
    pub fn said(self, today: Day) -> String {
        let (year, month, day) = self.date();
        match self.0 - today.0 {
            -1 => "昨天".into(),
            0 => "今天".into(),
            1 => "明天".into(),
            2 => "后天".into(),
            3..=6 => WEEK[self.weekday() as usize].into(),
            // The day of the week says whether that is the right one.
            7..=13 => format!("{month}月{day}日 {}", WEEK[self.weekday() as usize]),
            _ if year == today.date().0 => format!("{month}月{day}日"),
            _ => format!("{year}年{month}月{day}日"),
        }
    }
}

impl From<Day> for String {
    fn from(day: Day) -> String {
        let (year, month, day) = day.date();
        format!("{year:04}-{month:02}-{day:02}")
    }
}

impl TryFrom<String> for Day {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Day, &'static str> {
        let mut parts = text.splitn(3, '-').map(|p| p.parse::<u32>().ok());
        let mut next = || parts.next().flatten().ok_or("not a day");
        let (year, month, day) = (next()?, next()?, next()?);
        let year = i32::try_from(year).map_err(|_| "not a day")?;
        Day::new(year, month, day).ok_or("not a day")
    }
}

/// A minute of a day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Moment {
    pub day: Day,
    pub minute: u16,
}

impl Moment {
    pub fn plus(self, minutes: i32) -> Moment {
        let all = i32::from(self.minute) + minutes;
        let day = i32::from(DAY);
        Moment {
            day: self.day.plus(all.div_euclid(day)),
            minute: all.rem_euclid(day) as u16,
        }
    }

    /// Minutes from `self` to `to`.
    pub fn until(self, to: Moment) -> i64 {
        i64::from(to.day.0 - self.day.0) * i64::from(DAY) + i64::from(to.minute)
            - i64::from(self.minute)
    }
}

/// 15:00.
pub fn clock(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> Day {
        Day::try_from(text.to_owned()).unwrap()
    }

    #[test]
    fn days_are_counted_as_the_calendar_has_them() {
        assert_eq!(day("1970-01-01"), Day(0));
        assert_eq!(day("2026-12-08").weekday(), 2);
        for n in -800_000..800_000 {
            let (y, m, d) = Day(n).date();
            assert_eq!(Day::of(y, m, d), Day(n));
        }
        for (y, m, d) in [
            (2026, 2, 29),
            (2026, 13, 1),
            (2026, 0, 1),
            (2026, 4, 31),
            (2026, 1, 0),
        ] {
            assert_eq!(Day::new(y, m, d), None);
        }
        assert!(Day::new(2028, 2, 29).is_some());
        assert_eq!(day("2026-12-08").month_end(0), day("2026-12-31"));
        assert_eq!(day("2026-12-08").month_end(2), day("2027-02-28"));
        assert_eq!(day("2026-12-08").month_start(1), day("2027-01-01"));
        assert!(["", "2026-12", "x-1-1", "2026-02-30", "2026-1-1-1"]
            .iter()
            .all(|t| Day::try_from(t.to_string()).is_err()));
    }

    #[test]
    fn a_day_is_said_as_near_as_it_is() {
        let today = day("2026-12-08");
        let said = |t: &str| day(t).said(today);
        assert_eq!(said("2026-12-07"), "昨天");
        assert_eq!(said("2026-12-09"), "明天");
        assert_eq!(said("2026-12-11"), "周五");
        assert_eq!(said("2026-12-18"), "12月18日 周五");
        assert_eq!(said("2026-12-31"), "12月31日");
        assert_eq!(said("2027-01-19"), "2027年1月19日");
    }

    #[test]
    fn minutes_go_past_midnight_both_ways() {
        let at = |t: &str, minute| Moment {
            day: day(t),
            minute,
        };
        let late = at("2026-12-31", 23 * 60 + 55);
        assert_eq!(late.plus(10), at("2027-01-01", 5));
        assert_eq!(at("2027-01-01", 5).plus(-10), late);
        assert_eq!(late.until(at("2027-01-01", 5)), 10);
    }
}
