//! When something was, in the words of today.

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

const WEEK: [&str; 7] = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"];

/// Between 1601-01-01, a Monday, where Windows counts from, and 1970-01-01.
const BEFORE_UNIX: i64 = 11_644_473_600;

pub fn say(then: Clock, now: Clock) -> String {
    let time = format!("{:02}:{:02}", then.hour, then.minute);
    let ago = now.day - then.day;
    match ago {
        ..0 => format!("{} 月 {} 日", then.month, then.date),
        // Not one that is still to come, as after the clock was put back.
        0 if (now.hour * 60 + now.minute)
            .checked_sub(then.hour * 60 + then.minute)
            .is_some_and(|ago| ago < 2) =>
        {
            "刚才".into()
        }
        0 => format!("今天 {time}"),
        1 if then.hour >= 18 => format!("昨晚 {time}"),
        1 => format!("昨天 {time}"),
        2..=6 => format!("{} {time}", WEEK[then.day.rem_euclid(7) as usize]),
        _ if then.year == now.year => format!("{} 月 {} 日", then.month, then.date),
        _ => format!("{} 年 {} 月 {} 日", then.year, then.month, then.date),
    }
}

/// How long something was played.
pub fn long(seconds: u64) -> String {
    let minutes = seconds / 60;
    match (minutes / 60, minutes % 60) {
        (0, 0) => "玩了不到 1 分钟".into(),
        (0, m) => format!("玩了 {m} 分钟"),
        (h, 0) => format!("玩了 {h} 小时"),
        (h, m) => format!("玩了 {h} 小时 {m} 分"),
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
}
