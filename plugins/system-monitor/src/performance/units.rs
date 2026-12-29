//! Values as they are shown (SM-REQ-615). What is more than nothing and less than one is never shown as 0, which is only
//! for a real one.

use std::time::Duration;

use gpui::SharedString;

use crate::words;

const BYTES: [&str; 4] = ["KB", "MB", "GB", "TB"];
const EACH_SECOND: [&str; 4] = ["KB/s", "MB/s", "GB/s", "TB/s"];
const BITS: [&str; 3] = ["Kbps", "Mbps", "Gbps"];

/// `share` is from 0 to 1.
pub fn percent(share: f64) -> SharedString {
    let percent = share * 100.;
    match percent {
        p if p > 0. && p < 1. => words::LESS_THAN.with(&["1%"]),
        p => format!("{p:.0}%").into(),
    }
}

pub fn bytes(bytes: f64) -> SharedString {
    of(bytes, 1024., &BYTES)
}

pub fn bytes_a_second(bytes: f64) -> SharedString {
    of(bytes, 1024., &EACH_SECOND)
}

/// Of as many bytes a second.
pub fn bits_a_second(bytes: f64) -> SharedString {
    of(bytes * 8., 1000., &BITS)
}

/// In the largest unit of which there is at least one.
fn of(value: f64, step: f64, units: &[&str]) -> SharedString {
    if value <= 0. {
        return format!("0 {}", units[0]).into();
    }
    let mut value = value / step;
    if value < 1. {
        return words::LESS_THAN.with(&[&format!("1 {}", units[0])]);
    }
    let mut unit = 0;
    while value >= step && unit + 1 < units.len() {
        value /= step;
        unit += 1;
    }
    match value < 100. {
        true => format!("{value:.1} {}", units[unit]),
        false => format!("{value:.0} {}", units[unit]),
    }
    .into()
}

/// The top of an axis for values up to `most`: the next of 1, 2 or 5 of a unit, tens or hundreds of it, and never less than
/// `least` (SM-REQ-624).
pub fn top(most: f64, least: f64) -> f64 {
    let mut unit = 1024.;
    loop {
        for step in [1., 2., 5., 10., 20., 50., 100., 200., 500.] {
            let top = step * unit;
            if top >= most && top >= least {
                return top;
            }
        }
        unit *= 1024.;
    }
}

/// To the second. Little is not nothing here, either.
pub fn long(of: Duration) -> SharedString {
    let seconds = of.as_secs_f64().round() as u64;
    if seconds == 0 && !of.is_zero() {
        return words::LESS_THAN.with(&[&words::SECONDS.with(&["1"])]);
    }
    let (minutes, rest) = (seconds / 60, seconds % 60);
    match (minutes, rest) {
        (0, rest) => words::SECONDS.with(&[&rest.to_string()]),
        (minutes, 0) => words::MINUTES.with(&[&minutes.to_string()]),
        (minutes, rest) => words::MINUTES_SECONDS.with(&[&minutes.to_string(), &rest.to_string()]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: f64 = 1024.;

    #[test]
    fn little_is_not_nothing() {
        let all = [0., 0.004, 0.006, 0.0099, 0.01, 0.124, 0.996, 1.].map(percent);
        let less = "小于 1%";
        assert_eq!(all, ["0%", less, less, less, "1%", "12%", "100%", "100%"]);
        assert_eq!(bytes_a_second(0.), "0 KB/s");
        assert_eq!(bytes_a_second(512.), "小于 1 KB/s");
        assert_eq!(bytes_a_second(1536.), "1.5 KB/s");
        assert_eq!(bytes(1.), "小于 1 KB");
        assert_eq!(
            (bits_a_second(0.), bits_a_second(50.)),
            ("0 Kbps".into(), "小于 1 Kbps".into())
        );
        assert_eq!(bits_a_second(125.), "1.0 Kbps");
    }

    #[test]
    fn the_unit_is_the_largest_there_is_one_of() {
        assert_eq!(bytes(K * K - 1.), "1024 KB");
        assert_eq!(bytes(K * K), "1.0 MB");
        assert_eq!(bytes(99.94 * K * K), "99.9 MB");
        assert_eq!(bytes(100. * K * K), "100 MB");
        assert_eq!(bytes(1.5 * K * K * K), "1.5 GB");
        assert_eq!(bytes(4000. * K * K * K * K), "4000 TB");
        assert_eq!(bits_a_second(125e6), "1.0 Gbps");
        assert_eq!(bits_a_second(125e9), "1000 Gbps");
    }

    #[test]
    fn an_axis_holds_all_and_is_never_too_short() {
        let least = 100. * K;
        assert_eq!(top(0., least), least);
        assert_eq!(top(least, least), least);
        assert_eq!(top(least + 1., least), 200. * K);
        assert_eq!(top(501. * K, least), K * K);
        assert_eq!(top(10. * K * K * K, least), 10. * K * K * K);
        assert_eq!(top(0., least * K), least * K);
        for n in 0..50 {
            let most = 1.7_f64.powi(n);
            assert!(top(most, least) >= most);
        }
    }

    #[test]
    fn times_are_in_minutes_and_seconds() {
        let long = |s| long(Duration::from_secs_f64(s));
        let all = [long(0.), long(0.2), long(12.4), long(60.), long(199.6)];
        assert_eq!(all, ["0 秒", "小于 1 秒", "12 秒", "1 分钟", "3 分 20 秒"]);
    }
}
