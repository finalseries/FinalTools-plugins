//! What is said of the history: times, how much was recorded, and why there is nothing.

use gpui::SharedString;

use super::shelf::Stretch;
use super::track::{Summary, What};
use super::view::{Index, Point, Strips};
use super::{Charging, Gap, Key, Kind, Name, Program, Time};
use crate::metrics::computer::Charge;
use crate::performance::units::bits_a_second;
use crate::performance::Axis;
use crate::processes::copy::in_words;
use crate::processes::field::{Cell, Part};
use crate::system::local;
use crate::time;
use crate::words::{self, Word};

/// How the clocks are set back once a year: so far at most, and in places by half as much.
const BACK: [i64; 2] = [3_600_000, 1_800_000];

/// `1440` minutes are 24 hours, however many days those were on.
pub fn hours(minutes: u64) -> SharedString {
    let (hours, rest) = (minutes / 60, (minutes % 60).to_string());
    match (hours, minutes % 60) {
        (0, _) => words::MINUTES.with(&[&rest]),
        (_, 0) => words::HOURS.with(&[&grouped(hours)]),
        _ => words::HOURS_MINUTES.with(&[&grouped(hours), &rest]),
    }
}

/// `2,160`.
pub fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (n, digit) in digits.chars().enumerate() {
        if n > 0 && (digits.len() - n).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// How long something was that nobody recorded, in the two largest units there are.
pub fn long(seconds: u64) -> SharedString {
    let two = |of: u64, by: u64| (of / by, of % by);
    let (days, rest) = two(seconds, 86400);
    let (hours, rest) = two(rest, 3600);
    let (minutes, seconds) = two(rest, 60);
    let text = |n: u64| n.to_string();
    match (days, hours, minutes, seconds) {
        (0, 0, 0, 0) => words::LESS_THAN.with(&[&words::SECONDS.with(&["1"])]),
        (0, 0, 0, s) => words::SECONDS.with(&[&text(s)]),
        (0, 0, m, 0) => words::MINUTES.with(&[&text(m)]),
        (0, 0, m, s) => words::MINUTES_SECONDS.with(&[&text(m), &text(s)]),
        (0, h, 0, _) => words::HOURS.with(&[&text(h)]),
        (0, h, m, _) => words::HOURS_MINUTES.with(&[&text(h), &text(m)]),
        (d, 0, ..) => words::DAYS.with(&[&grouped(d)]),
        (d, h, ..) => words::DAYS_HOURS.with(&[&grouped(d), &text(h)]),
    }
}

/// The largest unit alone, for where there is little room.
pub fn about(seconds: Option<u64>) -> SharedString {
    match seconds {
        None => "?".into(),
        Some(s) if s < 60 => long(s),
        Some(s) if s < 3600 => long(s / 60 * 60),
        Some(s) if s < 48 * 3600 => words::HOURS.with(&[&((s + 1800) / 3600).to_string()]),
        Some(s) => words::DAYS.with(&[&grouped((s + 43_200) / 86400)]),
    }
}

/// In the zone of now, to the minute or the second. When the clock said the same twice, with how far it was from UTC then
/// (SM-EDGE-1003).
fn at(milliseconds: i64, letters: usize) -> SharedString {
    let here = local(milliseconds);
    let is_twice = BACK
        .iter()
        .any(|by| [*by, -by].iter().any(|by| local(milliseconds + by) == here));
    let mut text = time::text(here);
    text.truncate(text.len() - 19 + letters);
    if is_twice {
        let apart = (here - milliseconds).div_euclid(60_000);
        let sign = if apart < 0 { '-' } else { '+' };
        let (h, m) = (apart.abs() / 60, apart.abs() % 60);
        text.push_str(&format!(" (UTC{sign}{h}:{m:02})"));
    }
    text.into()
}

pub fn minute(milliseconds: i64) -> SharedString {
    at(milliseconds, 16)
}

/// Which day it is of those since 1970, by what the clock here says.
fn day_of(here: i64) -> i64 {
    here.div_euclid(86_400_000)
}

/// The same where the day matters more than its date: today, or yesterday, and the time.
pub fn day(milliseconds: i64, now: i64) -> SharedString {
    let text = minute(milliseconds);
    // By the calendar of here: a day on which the clocks are set is not 24 hours long.
    let days_ago = day_of(local(now)) - day_of(local(milliseconds));
    let word = match days_ago {
        0 => words::TODAY_AT,
        1 => words::YESTERDAY_AT,
        _ => return text,
    };
    word.with(&[text.get(11..).unwrap_or_default()])
}

pub fn second(milliseconds: i64) -> SharedString {
    at(milliseconds, 19)
}

/// All there is of it: two that began in the same second can be told apart (SM-REQ-1009).
pub fn created(ticks: u64) -> SharedString {
    let text = second(time::since_1970(ticks));
    let rest = format!("{}.{:07}", &text[..19.min(text.len())], ticks % 10_000_000);
    format!("{rest}{}", text.get(19..).unwrap_or_default()).into()
}

/// When a minute ended.
pub fn end(of: &Time) -> i64 {
    of.at + i64::from(of.seconds) * 1000
}

pub fn why(gap: Gap) -> Word {
    match gap {
        Gap::NotRunning => words::WHY_NOT_RUNNING,
        Gap::Off => words::WHY_HISTORY_OFF,
        Gap::Slept => words::WHY_SLEPT,
        Gap::DeviceAsleep => words::WHY_DEVICE_ASLEEP,
        Gap::Unavailable => words::WHY_NO_VALUE,
        Gap::NotSaved => words::WHY_NOT_SAVED,
        Gap::Settings => words::WHY_NO_SETTINGS,
        Gap::Locked => words::WHY_LOCKED,
        Gap::Unknown => words::WHY_UNKNOWN,
        Gap::Absent => words::WHY_ABSENT,
    }
}

/// A gap between two minutes: how long it was, and why.
pub fn gap(long_one: Option<u64>, of: Gap) -> SharedString {
    let long = long_one.map_or(words::LENGTH_UNSURE.text(), long);
    words::TIMELINE_GAP.with(&[&long, &why(of).text()])
}

pub fn kind(of: Kind) -> Word {
    match of {
        Kind::Processors => words::PROCESSOR,
        Kind::Memory => words::MEMORY,
        Kind::Disk => words::DISK,
        Kind::Total => words::NETWORK_TOTAL,
        Kind::Network => words::NETWORK,
        Kind::Card => words::CARD,
        Kind::Battery => words::BATTERY,
    }
}

/// The name of an item, with what it is.
pub fn title(key: Key, name: &Name) -> Cell {
    let kind_of = kind(key.kind).text();
    match (key.kind, name) {
        (Kind::Disk | Kind::Network | Kind::Card, Some(name)) => vec![
            Part::Own(words::IS.with(&[&kind_of, ""])),
            Part::Outside(in_words(name)),
        ],
        (Kind::Disk | Kind::Network | Kind::Card, None) => {
            vec![Part::Own(
                words::IS.with(&[&kind_of, &words::NO_NAME.text()]),
            )]
        }
        _ => vec![Part::Own(kind_of)],
    }
}

/// One line of an item: what it is called, and how its values are written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub name: Word,
    pub axis: Axis,
    /// The rate is one of a network.
    is_network: bool,
}

pub fn lines(of: Kind) -> Vec<Line> {
    let line = |name, axis| Line {
        name,
        axis,
        is_network: matches!(of, Kind::Total | Kind::Network),
    };
    match of {
        Kind::Processors => vec![line(words::USAGE, Axis::Share)],
        Kind::Memory => vec![line(words::HISTORY_IN_USE, Axis::Size)],
        Kind::Disk => vec![
            line(words::ACTIVE, Axis::Share),
            line(words::HISTORY_READ, Axis::Rate),
            line(words::HISTORY_WRITTEN, Axis::Rate),
        ],
        Kind::Total | Kind::Network => vec![
            line(words::RECEIVED, Axis::Rate),
            line(words::SENT, Axis::Rate),
        ],
        Kind::Card => vec![
            line(words::USAGE, Axis::Share),
            line(words::HISTORY_CARD_MEMORY, Axis::Size),
        ],
        Kind::Battery => vec![line(words::HISTORY_CHARGE, Axis::Share)],
    }
}

impl Line {
    pub fn text(self, value: f64) -> SharedString {
        let text = self.axis.text(value);
        match self.is_network {
            true => words::BOTH_RATES.with(&[&text, &bits_a_second(value)]),
            false => text,
        }
    }
}

/// What there is of a line in one minute.
pub fn point(line: Line, of: Point) -> SharedString {
    match of {
        Point::Value {
            average,
            most,
            seconds,
        } => {
            let [average, most] = [average, most].map(|v| line.text(v.into()));
            let text = words::HISTORY_VALUE.with(&[&average, &most]);
            match seconds {
                60.. => {
                    words::SAID_WITH_MARK.with(&[&text, &words::HISTORY_ALL_SECONDS.with(&["60"])])
                }
                few => words::SAID_WITH_MARK
                    .with(&[&text, &words::HISTORY_SECONDS.with(&[&few.to_string()])]),
            }
        }
        Point::Gap(gap) => words::HISTORY_GAP.with(&[&why(gap).text()]),
        Point::Lost => words::HISTORY_GAP.with(&[&words::WHY_UNREADABLE.text()]),
    }
}

/// A line in what is shown, in words (SM-REQ-1021).
pub fn summary(line: Line, of: &Summary, index: &Index) -> SharedString {
    let mut all = Vec::new();
    match of.range {
        Some((low, high, place)) => {
            let when = index.time(place).map(|t| minute(t.at)).unwrap_or_default();
            let [low, high] = [low, high].map(|v| line.text(v.into()));
            all.push(words::HISTORY_SUMMARY.with(&[&low, &high, &when]));
        }
        None => all.push(words::HISTORY_NO_VALUES.text()),
    }
    match (of.gaps, of.unsure) {
        (0, 0) => all.push(words::HISTORY_NO_GAPS.text()),
        (0, _) => {}
        (gaps, _) => all.push(words::HISTORY_GAPS.with(&[&long(gaps)])),
    }
    if of.unsure > 0 {
        all.push(words::HISTORY_UNSURE.with(&[&of.unsure.to_string()]));
    }
    join(&all, words::AND)
}

pub fn join(all: &[SharedString], with: Word) -> SharedString {
    let all: Vec<&str> = all.iter().map(SharedString::as_str).collect();
    all.join(&with.text()).into()
}

fn charge(of: Option<Charge>) -> Word {
    match of {
        Some(Charge::Charging) => words::CHARGING,
        Some(Charge::OnBattery) => words::ON_BATTERY,
        Some(Charge::PluggedIn) => words::PLUGGED_IN,
        _ => words::CHARGE_UNKNOWN,
    }
}

pub fn charging(of: Charging) -> SharedString {
    let text = charge(of.charge).text();
    match of.changed {
        true => words::SAID_WITH_MARK.with(&[&text, &words::CHARGE_CHANGED.text()]),
        false => text,
    }
}

/// The states of the battery in these minutes: the last one, and which others there were.
pub fn charges(all: impl Iterator<Item = Charging>) -> Option<SharedString> {
    let mut seen: Vec<Option<Charge>> = Vec::new();
    let mut has_changed = false;
    for of in all {
        has_changed |= of.changed;
        seen.retain(|s| *s != of.charge);
        seen.push(of.charge);
    }
    let last = seen.pop()?;
    let last = words::HISTORY_BATTERY.with(&[&charge(last).text()]);
    if seen.is_empty() {
        // Within a minute there was another, and which one is not kept.
        return Some(match has_changed {
            true => words::SAID_WITH_MARK.with(&[&last, &words::CHARGE_CHANGED.text()]),
            false => last,
        });
    }
    let others: Vec<_> = seen.into_iter().map(|c| charge(c).text()).collect();
    let others = words::HISTORY_BATTERY_ALSO.with(&[&join(&others, words::LIST)]);
    Some(join(&[last, others], words::AND))
}

/// The most memory there was in what is shown, which is the top of its curve (SM-REQ-1019).
pub fn most_memory(strips: &Strips, index: &Index, (first, end): (u64, u64)) -> f64 {
    let hours = index.hours.iter().enumerate();
    let within = hours.filter(|(_, h)| h.end() > first && h.first < end);
    let all = within.flat_map(|(n, h)| {
        let places = h.first.max(first)..h.end().min(end);
        places.filter_map(move |place| strips.more(n, place))
    });
    all.max().unwrap_or(0) as f64
}

/// What one of the busiest is called, and which one it is.
/// The last is the same without when it was made, which only rarely tells two apart.
pub fn program(of: &Program, index: &Index) -> (Part, SharedString, SharedString) {
    let boot = index.boots.iter().position(|b| *b == of.boot);
    let boot = boot.map_or(words::WHY_UNKNOWN.text(), |n| {
        words::BUSY_BOOT.with(&[&(n + 1).to_string()])
    });
    let name = match &of.name {
        Some(name) => Part::Outside(in_words(name)),
        None => Part::Own(words::NO_NAME.text()),
    };
    let rest = [of.pid.to_string().into(), created(of.created), boot];
    let rest: Vec<&str> = rest.iter().map(SharedString::as_str).collect();
    let short = words::BUSY_SHORT.with(&[rest[0], rest[2]]);
    let whole = words::BUSY_ONE.with(&[rest[0], rest[1], rest[2]]);
    (name, whole, short)
}

/// From when to when, how much, and how large.
pub fn stretch(of: &Stretch) -> [SharedString; 4] {
    [
        minute(of.from),
        minute(of.to),
        hours(of.count()),
        size(of.bytes),
    ]
}

/// As the limit is told: 200 MB are 200 million bytes (SM-REQ-1025).
pub fn size(bytes: u64) -> SharedString {
    match bytes {
        0..1000 => format!("{bytes} B"),
        1000..1_000_000 => format!("{:.1} KB", bytes as f64 / 1e3),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
    .into()
}

/// A part of the timeline, by the places of its first minute and of its last.
pub fn part(what: What, first: u64, count: u64, index: &Index) -> SharedString {
    match what {
        What::Gap(long, why) => gap(long, why),
        // Of the newest nothing says how much it was.
        What::Lost if count <= 1 => words::TIMELINE_LOST_ALL.text(),
        What::Lost => words::TIMELINE_LOST.with(&[&grouped(count)]),
        What::Minutes { restarted, set } => {
            let from = index.time(first).map(|t| minute(t.at));
            let to = index.time(first + count - 1).map(|t| minute(end(t)));
            let [from, to] = [from, to].map(Option::unwrap_or_default);
            let text = words::TIMELINE_PART.with(&[&from, &to, &hours(count)]);
            let marks = [
                (restarted, words::RESTARTED_HERE),
                (set, words::CLOCK_SET_HERE),
            ];
            let marks = marks.iter().filter(|(is, _)| *is).map(|(_, w)| w.text());
            let mut all: Vec<_> = marks.collect();
            all.push(text);
            join(&all, words::AND)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::track::Track;

    #[test]
    fn the_day_before_is_that_of_the_calendar() {
        let now = time::now();
        let clock = |of: i64| minute(of).get(11..).unwrap_or_default().to_owned();
        assert_eq!(day(now, now), words::TODAY_AT.with(&[&clock(now)]));
        // About noon of the day before, so that it is that day also where the clocks were set since.
        let before = now - local(now).rem_euclid(86_400_000) - 43_200_000;
        assert_eq!(
            day(before, now),
            words::YESTERDAY_AT.with(&[&clock(before)])
        );
        let long_ago = now - 10 * 86_400_000;
        assert_eq!(day(long_ago, now), minute(long_ago));
    }

    #[test]
    fn amounts_are_in_hours_and_gaps_in_the_two_largest_units() {
        let all = [0, 25, 60, 90, 1440 * 60, 2160 * 60 - 1].map(hours);
        let expected = [
            "0 分钟",
            "25 分钟",
            "1 小时",
            "1 小时 30 分钟",
            "1,440 小时",
            "2,159 小时 59 分钟",
        ];
        assert_eq!(all, expected);
        let all = [0, 59, 60, 340, 7200, 7300, 90_000, 172_800, 315_360_000].map(long);
        let expected = [
            "小于 1 秒",
            "59 秒",
            "1 分钟",
            "5 分 40 秒",
            "2 小时",
            "2 小时 1 分钟",
            "1 天 1 小时",
            "2 天",
            "3,650 天",
        ];
        assert_eq!(all, expected);
        let all = [
            None,
            Some(30),
            Some(119),
            Some(3601),
            Some(90_000),
            Some(180_000),
        ];
        let expected = ["?", "30 秒", "1 分钟", "1 小时", "25 小时", "2 天"];
        assert_eq!(all.map(about), expected);
    }

    #[test]
    fn a_time_is_to_the_minute_and_a_beginning_to_the_last_digit() {
        let now = 1_798_450_200_000;
        let whole = time::text(local(now));
        assert_eq!(second(now).as_str(), whole);
        assert_eq!(minute(now).as_str(), &whole[..16]);
        let ticks = (now as u64 + 11_644_473_600_000) * 10_000 + 1_234_567;
        assert_eq!(created(ticks), format!("{whole}.1234567"));
        assert_ne!(created(ticks), created(ticks + 1));
    }

    #[test]
    fn a_battery_says_the_last_state_and_the_others() {
        let of = |charge| Charging {
            charge,
            changed: false,
        };
        let [charging, on] = [Charge::Charging, Charge::OnBattery].map(|c| of(Some(c)));
        assert_eq!(charges(std::iter::empty()), None);
        let one = charges([on, on].into_iter()).unwrap();
        assert_eq!(
            one,
            words::HISTORY_BATTERY.with(&[&words::ON_BATTERY.text()])
        );
        let both = charges([charging, on, charging, on].into_iter()).unwrap();
        assert!(both.contains(&*words::CHARGING.text()) && both.starts_with(one.as_str()));
        // It was another only within a minute.
        let changed = Charging {
            changed: true,
            ..on
        };
        for all in [[changed, on], [on, changed]] {
            let one = charges(all.into_iter()).unwrap();
            assert!(one.contains(&*words::CHARGE_CHANGED.text()), "{one}");
        }
        let both = charges([charging, changed].into_iter()).unwrap();
        assert!(both.contains(&*words::CHARGING.text()));
    }

    #[test]
    fn nothing_is_said_as_nought() {
        let line = lines(Kind::Processors)[0];
        let gap = point(line, Point::Gap(Gap::Slept));
        assert_eq!(gap, "缺口：电脑在睡眠");
        let little = Point::Value {
            average: 0.001,
            most: 0.5,
            seconds: 30,
        };
        assert_eq!(
            point(line, little),
            "平均 小于 1%，最大 50%，只有 30 秒有数值"
        );
        let none = summary(line, &Summary::default(), &Index::default());
        assert_eq!(none, "这段范围没有数值，没有缺口");
        assert_eq!(Track::default().last_spot(), None);
    }
}
