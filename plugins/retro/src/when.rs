//! When something was, in the words of today.

use lang::{tr, trf, Text};

/// A moment on the person's clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    /// Days since some day in the past.
    pub day: i64,
    pub hour: u32,
    pub minute: u32,
    pub year: i32,
    pub month: u32,
    pub date: u32,
}

const WEEK: [Text; 7] = [
    Text::new("周一", "Monday"),
    Text::new("周二", "Tuesday"),
    Text::new("周三", "Wednesday"),
    Text::new("周四", "Thursday"),
    Text::new("周五", "Friday"),
    Text::new("周六", "Saturday"),
    Text::new("周日", "Sunday"),
];

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Between 1601-01-01, a Monday, where Windows counts from, and 1970-01-01.
const BEFORE_UNIX: i64 = 11_644_473_600;

pub fn say(then: Clock, now: Clock) -> String {
    told(then, now, false)
}

/// The same in the middle of a sentence.
pub fn inside(then: Clock, now: Clock) -> String {
    told(then, now, true)
}

fn told(then: Clock, now: Clock, inside: bool) -> String {
    let time = format!("{:02}:{:02}", then.hour, then.minute);
    let ago = now.day - then.day;
    let month = MONTHS[(then.month as usize).clamp(1, 12) - 1];
    // A day of the week has its capital also within a sentence.
    let at = if inside { " at" } else { "" };
    let (just, today, yesterday) = match inside {
        true => ("just now", "today", "yesterday"),
        false => ("Just now", "Today", "Yesterday"),
    };
    match ago {
        ..0 => trf!(zh: ("{} 月 {} 日", then.month, then.date), en: ("{month} {}", then.date)),
        // Not one that is still to come, as after the clock was put back.
        0 if (now.hour * 60 + now.minute)
            .checked_sub(then.hour * 60 + then.minute)
            .is_some_and(|ago| ago < 2) =>
        {
            trf!("刚才", "{just}")
        }
        0 => trf!("今天 {time}", "{today}{at} {time}"),
        1 if then.hour >= 18 => trf!("昨晚 {time}", "{yesterday}{at} {time}"),
        1 => trf!("昨天 {time}", "{yesterday}{at} {time}"),
        2..=6 => {
            let day = WEEK[then.day.rem_euclid(7) as usize];
            trf!("{day} {time}", "{day}{at} {time}")
        }
        _ if then.year == now.year => trf!(
            zh: ("{} 月 {} 日", then.month, then.date),
            en: ("{month} {}", then.date)
        ),
        _ => trf!(
            zh: ("{} 年 {} 月 {} 日", then.year, then.month, then.date),
            en: ("{month} {}, {}", then.date, then.year)
        ),
    }
}

/// How long something was played.
pub fn long(seconds: u64) -> String {
    let minutes = seconds / 60;
    match (minutes / 60, minutes % 60) {
        (0, 0) => tr!("玩了不到 1 分钟", "Less than 1 min played").into(),
        (0, m) => trf!("玩了 {m} 分钟", "{m} min played"),
        (h, 0) => trf!("玩了 {h} 小时", "{h} hr played"),
        (h, m) => trf!("玩了 {h} 小时 {m} 分", "{h} hr {m} min played"),
    }
}

/// Seconds since 1970, as they are kept.
pub fn now() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |s| s.as_secs())
}

/// Where the person's clock was at `unix`.
#[cfg(windows)]
pub fn clock(unix: u64) -> Clock {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let ticks = (unix.min(1 << 40) as i64 + BEFORE_UNIX) as u64 * 10_000_000;
    let file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut world, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: all of them outlive the calls.
    unsafe {
        let _ = FileTimeToSystemTime(&file, &mut world);
        let _ = SystemTimeToTzSpecificLocalTime(None, &world, &mut here);
    }
    let mut clock = Clock {
        day: 0,
        hour: here.wHour.into(),
        minute: here.wMinute.into(),
        year: here.wYear.into(),
        month: here.wMonth.into(),
        date: here.wDay.into(),
    };
    clock.day = day(clock.year.into(), clock.month.into(), clock.date.into());
    clock
}

/// How far the clock on the person's wall is ahead of the world's at `unix`, in seconds.
fn ahead(unix: u64) -> i64 {
    let here = clock(unix);
    let minutes = here.day * 24 * 60 + i64::from(here.hour * 60 + here.minute);
    minutes * 60 - BEFORE_UNIX - unix as i64 / 60 * 60
}

/// What the clock on the person's wall says at `unix`, as milliseconds since 1970 there.
pub fn on_the_wall(unix: u64) -> i64 {
    (unix as i64 + ahead(unix)) * 1000
}

/// When the clock on the person's wall says so, in milliseconds since 1970, and how many seconds the wall is ahead of that. The two
/// together are always what the wall says, also in an hour that is left out here in spring: whoever reads the clock with both
/// reads the same everywhere, as a game for two does ([`mgba_core::Clock`]).
pub fn from_the_wall(wall: i64) -> (i64, i64) {
    let seconds = wall.div_euclid(1000);
    let near = seconds - ahead(seconds.max(0) as u64);
    let ahead = ahead(near.max(0) as u64);
    (wall - ahead * 1000, ahead)
}

/// How many days after 1601-01-01 it is.
fn day(year: i64, month: i64, date: i64) -> i64 {
    // The year begins in March here, so that its one day more or less is its last.
    let year = if month <= 2 { year - 1 } else { year };
    let month = (month + 9) % 12;
    let in_year = (153 * month + 2) / 5 + date - 1;
    let all = 365 * year + year / 4 - year / 100 + year / 400 + in_year;
    // As many until 1601-01-01.
    all - 584_694
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(year: i32, month: u32, date: u32, hour: u32, minute: u32) -> Clock {
        Clock {
            day: day(year.into(), month.into(), date.into()),
            hour,
            minute,
            year,
            month,
            date,
        }
    }

    #[test]
    fn the_wall_is_read_back() {
        for unix in [1_800_000_000, 1_790_000_030, 1_780_000_059] {
            let wall = on_the_wall(unix);
            let (back, ahead) = from_the_wall(wall);
            assert_eq!(back, unix as i64 * 1000);
            assert_eq!(back + ahead * 1000, wall);
            assert_eq!(from_the_wall(wall + 123), (back + 123, ahead));
            // No place is further from the others.
            assert!((wall / 1000 - unix as i64).abs() <= 14 * 3600);
            let there = clock(unix);
            assert_eq!(wall / 60_000 % 60, i64::from(there.minute));
            assert_eq!(wall / 3_600_000 % 24, i64::from(there.hour));
        }
    }

    #[test]
    fn a_time_is_said_as_people_do() {
        // A Thursday.
        let now = at(2026, 12, 31, 10, 30);
        for (then, words) in [
            (at(2026, 12, 31, 10, 29), "刚才"),
            (at(2026, 12, 31, 8, 5), "今天 08:05"),
            (at(2026, 12, 31, 18, 0), "今天 18:00"),
            (at(2026, 12, 30, 23, 41), "昨晚 23:41"),
            (at(2026, 12, 30, 9, 0), "昨天 09:00"),
            (at(2026, 12, 29, 20, 15), "周二 20:15"),
            (at(2026, 12, 25, 20, 15), "周五 20:15"),
            (at(2026, 12, 24, 20, 15), "12 月 24 日"),
            (at(2025, 12, 31, 20, 15), "2025 年 12 月 31 日"),
            (at(2027, 1, 2, 0, 0), "1 月 2 日"),
        ] {
            assert_eq!(say(then, now), words);
        }
    }

    #[test]
    fn days_are_counted() {
        assert_eq!(day(1601, 1, 1), 0);
        assert_eq!(day(1970, 1, 1), BEFORE_UNIX / 86_400);
        assert_eq!(day(2028, 3, 1) - day(2028, 2, 28), 2);
        let noon = clock(1_798_718_400);
        assert!((day(2026, 12, 30)..=day(2027, 1, 1)).contains(&noon.day));
    }

    #[test]
    fn a_span_is_said() {
        assert_eq!(long(30), "玩了不到 1 分钟");
        assert_eq!(long(48 * 60), "玩了 48 分钟");
        assert_eq!(long(7200), "玩了 2 小时");
        assert_eq!(long(3 * 3600 + 12 * 60 + 5), "玩了 3 小时 12 分");
    }

    #[test]
    fn in_english_it_is_said_as_people_do_there() {
        let now = at(2026, 12, 31, 10, 30);
        lang::with(lang::Lang::En, || {
            for (then, words, within) in [
                (at(2026, 12, 31, 10, 29), "Just now", "just now"),
                (at(2026, 12, 31, 8, 5), "Today 08:05", "today at 08:05"),
                (
                    at(2026, 12, 30, 23, 41),
                    "Yesterday 23:41",
                    "yesterday at 23:41",
                ),
                (
                    at(2026, 12, 29, 20, 15),
                    "Tuesday 20:15",
                    "Tuesday at 20:15",
                ),
                (at(2026, 12, 24, 20, 15), "Dec 24", "Dec 24"),
                (at(2025, 12, 31, 20, 15), "Dec 31, 2025", "Dec 31, 2025"),
                (at(2027, 1, 2, 0, 0), "Jan 2", "Jan 2"),
            ] {
                assert_eq!(say(then, now), words);
                assert_eq!(inside(then, now), within);
            }
            assert_eq!(long(30), "Less than 1 min played");
            assert_eq!(long(7200), "2 hr played");
            assert_eq!(long(3 * 3600 + 12 * 60 + 5), "3 hr 12 min played");
        });
        assert_eq!(inside(at(2026, 12, 31, 8, 5), now), "今天 08:05");
    }
}
