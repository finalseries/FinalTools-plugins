//! What the rates were: fetched for all currencies at once, as today's are, so that the source is not told which one is
//! looked at.

use std::collections::BTreeMap;

use lang::{tr, Lang};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::money::by_code;
use crate::typed::Money;

const DAY: i64 = 24 * 3600;

/// How far back, and how closely.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Span {
    /// Each day of the last 30.
    Month,
    /// Each day of the last 90.
    Quarter,
    /// The mean of each week of the last year, against the dollar. Each day's would be four megabytes.
    Year,
}

impl Span {
    pub const ALL: [Span; 3] = [Span::Month, Span::Quarter, Span::Year];

    pub fn id(self) -> &'static str {
        match self {
            Span::Month => "month",
            Span::Quarter => "quarter",
            Span::Year => "year",
        }
    }

    pub fn of_id(id: &str) -> Option<Span> {
        Span::ALL.into_iter().find(|s| s.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            Span::Month => tr!("30 天", "30D"),
            Span::Quarter => tr!("90 天", "90D"),
            Span::Year => tr!("1 年", "1Y"),
        }
    }

    fn days(self) -> i64 {
        match self {
            Span::Month => 30,
            Span::Quarter => 90,
            Span::Year => 365,
        }
    }

    /// The first day of the span that ends on `last`.
    pub fn first_day(self, last: &str) -> Option<String> {
        // A week has the day it begins on, which may be before the span does.
        let more = match self {
            Span::Year => 6,
            _ => 0,
        };
        Some(date((day_number(last)? - self.days() - more) * DAY))
    }

    pub fn url(self, now: i64) -> String {
        let group = match self {
            Span::Year => "&group=week",
            _ => "",
        };
        let from = date(now - self.days() * DAY);
        format!("https://api.frankfurter.dev/v2/rates?base=USD&from={from}{group}")
    }
}

/// How much of each currency, and of each coin the source has, one US dollar was, on each of some days.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct History {
    /// When it was fetched, in seconds since 1970.
    pub at: i64,
    /// As `2026-12-24`, the oldest first.
    days: Vec<String>,
    /// As many as there are days. A day without a rate has none.
    of: BTreeMap<&'static str, Vec<Option<f64>>>,
}

#[derive(Deserialize)]
struct One<'a> {
    date: &'a str,
    base: &'a str,
    quote: &'a str,
    rate: f64,
}

impl History {
    pub fn read(body: &[u8], at: i64) -> Option<History> {
        let all: Vec<One> = serde_json::from_slice(body).ok()?;
        let good =
            |r: &&One| r.base == "USD" && is_day(r.date) && r.rate.is_normal() && r.rate > 0.0;
        let mut days: Vec<&str> = all.iter().filter(good).map(|r| r.date).collect();
        days.sort_unstable();
        days.dedup();
        let mut of = BTreeMap::new();
        for one in all.iter().filter(good) {
            let Ok(day) = days.binary_search(&one.date) else {
                continue;
            };
            // The same codes come back each day. Only by_code supplies keys for the table.
            let rates = if let Some(rates) = of.get_mut(one.quote) {
                rates
            } else {
                let Some(money) = by_code(one.quote) else {
                    continue;
                };
                of.entry(money.code)
                    .or_insert_with(|| vec![None; days.len()])
            };
            rates[day] = Some(one.rate);
        }
        of.insert("USD", vec![Some(1.0); days.len()]);
        let days: Vec<String> = days.into_iter().map(Into::into).collect();
        (days.len() > 1).then_some(History { at, days, of })
    }

    /// How much of `to` one `from` was, by day. A day that one of them has no rate of is left out. Of means of weeks it is
    /// not the mean of the two currencies' own rates, but near it, and the panel says what it is.
    pub fn rates(&self, from: Money, to: Money) -> Vec<(&str, f64)> {
        let (Some(from), Some(to)) = (self.of.get(from.code), self.of.get(to.code)) else {
            return Vec::new();
        };
        let both = self.days.iter().zip(from.iter().zip(to));
        both.filter_map(|(day, (from, to))| Some((day.as_str(), (*to)? / (*from)?)))
            .collect()
    }

    pub fn from_json(kept: &Value) -> Option<History> {
        let days = kept["days"].as_array()?.iter();
        let days: Option<Vec<String>> = days
            .map(|d| d.as_str().filter(|d| is_day(d)).map(Into::into))
            .collect();
        let days = days?;
        let mut of = BTreeMap::new();
        for (code, kept) in kept["of"].as_object()? {
            let rate = |r: &Value| r.as_f64().filter(|r| r.is_normal() && *r > 0.0);
            let rates: Vec<Option<f64>> = kept.as_array()?.iter().map(rate).collect();
            if let Some(money) = by_code(code).filter(|_| rates.len() == days.len()) {
                of.insert(money.code, rates);
            }
        }
        let at = kept["at"].as_i64()?;
        (days.len() > 1).then_some(History { at, days, of })
    }
}

pub fn is_day(text: &str) -> bool {
    let shape = |(i, b): (usize, u8)| match i {
        4 | 7 => b == b'-',
        _ => b.is_ascii_digit(),
    };
    text.len() == 10 && text.bytes().enumerate().all(shape)
}

/// The day of a time in seconds since 1970, as `2026-12-24`.
pub fn date(at: i64) -> String {
    // Howard Hinnant's `civil_from_days`: years begin in March, so that the leap day is a year's last.
    let days = at.div_euclid(DAY) + 719_468;
    let (era, day) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// A day as it is read: `2026-12-24` in Chinese, `Dec 24, 2026` in English. What is no day, as `3 hours ago`, stays.
pub fn day_says(day: &str) -> String {
    if lang::current() == Lang::Zh || !is_day(day) {
        return day.into();
    }
    let number = |range: std::ops::Range<usize>| day[range].parse::<usize>().unwrap_or(1);
    format!("{} {}, {}", month(number(5..7)), number(8..10), &day[..4])
}

/// As dates in English have it. 1 is January.
pub fn month(month: usize) -> &'static str {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    MONTHS[month.clamp(1, 12) - 1]
}

/// The other way round: days since 1970.
fn day_number(day: &str) -> Option<i64> {
    if !is_day(day) {
        return None;
    }
    let part = |range: std::ops::Range<usize>| day[range].parse::<i64>().ok();
    let (year, month, day) = (part(0..4)?, part(5..7)?, part(8..10)?);
    let year = year - i64::from(month <= 2);
    let (era, year) = (year.div_euclid(400), year.rem_euclid(400));
    let day = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    Some(era * 146_097 + year * 365 + year / 4 - year / 100 + day - 719_468)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn money(code: &str) -> Money {
        by_code(code).unwrap()
    }

    #[test]
    fn a_day_is_read_in_the_language_in_use() {
        assert_eq!(day_says("2026-12-04"), "2026-12-04");
        lang::with(Lang::En, || {
            assert_eq!(day_says("2026-12-04"), "Dec 4, 2026");
            assert_eq!(day_says("3 hours ago"), "3 hours ago");
        });
    }

    #[test]
    fn a_day_is_written_as_the_source_has_it() {
        for (at, day) in [
            (0, "1970-01-01"),
            (951_782_400, "2000-02-29"),
            (1_798_156_799, "2026-12-24"),
            (1_798_156_800, "2026-12-25"),
            (4_107_542_400, "2100-03-01"),
        ] {
            assert_eq!(date(at), day);
            assert_eq!(day_number(day), Some(at.div_euclid(DAY)));
        }
        assert_eq!(day_number("today"), None);
        let first = Span::Month.first_day("2026-12-24");
        assert_eq!(first.as_deref(), Some("2026-11-24"));
        let url = Span::Quarter.url(1_798_156_800);
        assert!(url.ends_with("?base=USD&from=2026-09-26"), "{url}");
        assert!(Span::Year
            .url(1_798_156_800)
            .ends_with("from=2025-12-25&group=week"));
    }

    #[test]
    fn it_is_read_by_day_and_kept() {
        let body = br#"[
            {"date":"2026-12-24","base":"USD","quote":"JPY","rate":160.0},
            {"date":"2026-12-23","base":"USD","quote":"CNY","rate":6.4},
            {"date":"2026-12-23","base":"USD","quote":"JPY","rate":150.0},
            {"date":"2026-12-24","base":"USD","quote":"CNY","rate":8.0},
            {"date":"2026-12-24","base":"USD","quote":"EUR","rate":0.5},
            {"date":"2026-12-24","base":"USD","quote":"GBP","rate":0.0},
            {"date":"2026-12-24","base":"USD","quote":"MANA","rate":0.1},
            {"date":"2026-12-23","base":"USD","quote":"BTC","rate":0.5},
            {"date":"2026-12-24","base":"USD","quote":"BTC","rate":0.25}
        ]"#;
        let all = History::read(body, 7).unwrap();
        let of = |all: &History, from, to| -> Vec<(String, f64)> {
            let rates = all.rates(money(from), money(to)).into_iter();
            rates.map(|(day, rate)| (day.into(), rate)).collect()
        };
        let days = |a, b| vec![("2026-12-23".into(), a), ("2026-12-24".into(), b)];
        assert_eq!(of(&all, "USD", "JPY"), days(150.0, 160.0));
        assert_eq!(of(&all, "CNY", "JPY"), days(150.0 / 6.4, 20.0));
        assert_eq!(of(&all, "EUR", "CNY"), [("2026-12-24".into(), 16.0)]);
        assert_eq!(of(&all, "BTC", "USD"), days(2.0, 4.0));
        assert!(of(&all, "GBP", "CNY").is_empty() && of(&all, "USD", "THB").is_empty());
        assert_eq!(History::from_json(&json!(all)), Some(all));
        assert_eq!(History::read(b"[]", 7), None);
        assert_eq!(History::read(b"{\"message\":\"no\"}", 7), None);
        assert_eq!(History::from_json(&json!({ "days": ["x", "y"] })), None);
    }

    #[test]
    fn repeated_quotes_share_a_column_and_the_last_good_rate_wins() {
        let body = br#"[
            {"date":"2026-12-24","base":"USD","quote":"cNy","rate":6.0},
            {"date":"2026-12-23","base":"USD","quote":"CNY","rate":7.0},
            {"date":"2026-12-24","base":"USD","quote":"CNY","rate":8.0},
            {"date":"2026-12-23","base":"USD","quote":"cny","rate":9.0},
            {"date":"2026-12-24","base":"USD","quote":"CNY","rate":-1.0},
            {"date":"2026-12-24","base":"USD","quote":"USD","rate":2.0},
            {"date":"2026-12-22","base":"USD","quote":"XYZ","rate":3.0}
        ]"#;
        let past = History::read(body, 7).unwrap();
        assert_eq!(past.days, ["2026-12-22", "2026-12-23", "2026-12-24"]);
        assert_eq!(past.of.len(), 2);
        assert_eq!(past.of["CNY"], [None, Some(9.0), Some(8.0)]);
        assert_eq!(past.of["USD"], [Some(1.0); 3]);
    }

    #[test]
    #[ignore = "asks the source, over the network"]
    fn the_source_answers_for_every_span() {
        let now = std::time::SystemTime::UNIX_EPOCH.elapsed().unwrap();
        let now = now.as_secs() as i64;
        for (span, least) in Span::ALL.into_iter().zip([28, 85, 50]) {
            let mut curl = std::process::Command::new("curl");
            let answer = curl.args(["-sSf", "-m", "20", &span.url(now)]).output();
            let past = History::read(&answer.unwrap().stdout, now).expect("the rates");
            let rates = past.rates(money("USD"), money("CNY"));
            println!("{span:?} {} {:?}", rates.len(), rates.last());
            assert!(rates.len() >= least);
            if let Some(folder) = std::env::var_os("FT_CHARTS") {
                let rates: Vec<f64> = rates.into_iter().map(|(_, rate)| rate).collect();
                let mean = rates.iter().sum::<f64>() / rates.len() as f64;
                let file = std::path::Path::new(&folder).join(format!("{}.png", span.id()));
                let picture = crate::chart::draw(&rates, mean, None, crate::chart::LARGE);
                std::fs::write(file, picture.unwrap()).unwrap();
            }
        }
    }
}
