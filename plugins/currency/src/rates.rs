//! The rates of a day: where they come from, how they are read and kept, and how an amount and a rate are written.

use std::collections::BTreeMap;

use serde::{Serialize, Serializer};
use serde_json::{json, Value};

use crate::history::is_day;
use crate::money::{self, Currency};
use crate::typed::Money;

/// What a coin costs changes by the minute: it is not one of a day's rates, also where a source has it among them.
fn by_code(code: &str) -> Option<Money> {
    money::by_code(code).filter(|m| !m.is_coin())
}

/// Who gives the rates. The next one is asked when one does not answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The mean of what central banks publish. Free for any use, and it keeps no log of who asks.
    Frankfurter,
    /// CC0, on Cloudflare's servers.
    CurrencyApi,
}

impl Serialize for Source {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

impl Source {
    pub const ALL: [Source; 2] = [Source::Frankfurter, Source::CurrencyApi];

    pub fn name(self) -> &'static str {
        match self {
            Source::Frankfurter => "Frankfurter",
            Source::CurrencyApi => "currency-api",
        }
    }

    /// All rates at once: what is typed is told to nobody.
    pub fn url(self) -> &'static str {
        match self {
            Source::Frankfurter => "https://api.frankfurter.dev/v2/rates?base=USD",
            Source::CurrencyApi => {
                "https://latest.currency-api.pages.dev/v1/currencies/usd.min.json"
            }
        }
    }

    pub fn next(self) -> Option<Source> {
        let at = Source::ALL.iter().position(|s| *s == self)?;
        Source::ALL.get(at + 1).copied()
    }
}

/// How much of each currency one US dollar is, and the day that is from, as `2026-12-24`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Rates {
    pub source: Source,
    /// When they were fetched, in seconds since 1970.
    pub at: i64,
    #[serde(rename = "usd")]
    of: BTreeMap<&'static str, (f64, String)>,
}

/// An answer with fewer currencies than this is not the whole list.
const LEAST: usize = 50;

impl Rates {
    pub fn read(source: Source, body: &[u8], at: i64) -> Option<Rates> {
        let body: Value = serde_json::from_slice(body).ok()?;
        let mut of = BTreeMap::new();
        let mut add = |code: &str, rate: &Value, day: &str| {
            let rate = rate.as_f64().filter(|r| r.is_normal() && *r > 0.0);
            if let (Some(money), Some(rate), true) = (by_code(code), rate, is_day(day)) {
                of.insert(money.code, (rate, day.to_string()));
            }
        };
        match source {
            Source::Frankfurter => {
                for one in body.as_array()? {
                    if one["base"] == "USD" {
                        if let (Some(code), Some(day)) =
                            (one["quote"].as_str(), one["date"].as_str())
                        {
                            add(code, &one["rate"], day);
                        }
                    }
                }
            }
            Source::CurrencyApi => {
                let day = body["date"].as_str()?;
                for (code, rate) in body["usd"].as_object()? {
                    add(code, rate, day);
                }
            }
        }
        let newest = of.values().map(|(_, day)| day.clone()).max()?;
        of.insert("USD", (1.0, newest));
        (of.len() >= LEAST).then_some(Rates { source, at, of })
    }

    /// How much of `to` one `from` is.
    pub fn rate(&self, from: Money, to: Money) -> Option<f64> {
        Some(self.of.get(to.code)?.0 / self.of.get(from.code)?.0)
    }

    /// The day the rate of a currency is from.
    pub fn day(&self, of: Money) -> Option<&str> {
        self.of.get(of.code).map(|(_, day)| day.as_str())
    }

    /// The day of the rate between two: that of the older one.
    pub fn pair_day(&self, from: Money, to: Money) -> Option<&str> {
        self.day(from).min(self.day(to))
    }

    pub fn newest(&self) -> &str {
        self.of.get("USD").map_or("", |(_, day)| day)
    }

    pub fn to_json(&self) -> Value {
        json!(self)
    }

    pub fn from_json(kept: &Value) -> Option<Rates> {
        let source = kept["source"].as_str()?;
        let source = Source::ALL.into_iter().find(|s| s.name() == source)?;
        let mut of = BTreeMap::new();
        for (code, kept) in kept["usd"].as_object()? {
            let rate = kept[0].as_f64().filter(|r| r.is_normal() && *r > 0.0)?;
            let day = kept[1].as_str().filter(|d| is_day(d))?;
            if let Some(money) = by_code(code) {
                of.insert(money.code, (rate, day.to_string()));
            }
        }
        let at = kept["at"].as_i64()?;
        of.contains_key("USD").then_some(Rates { source, at, of })
    }
}

/// An amount as a price is written, to be read by a program: `1299.50`. One too small for that has its first digits.
pub fn price(amount: f64, of: &Currency) -> String {
    let decimals = match amount {
        // The fourth digit of a bitcoin's part is still some cents.
        a if a > 0.0 && a < 1.0 => return short(a, if of.is_coin() { 6 } else { 4 }),
        a if a < 100.0 => of.decimals.max(2),
        _ => of.decimals,
    };
    format!("{amount:.decimals$}")
}

/// A number with its first `digits` digits, but never without its whole part, and no zeros at the end.
pub fn short(number: f64, digits: i32) -> String {
    if number <= 0.0 {
        return "0".into();
    }
    let before = number.log10().floor() as i32 + 1;
    let decimals = (digits - before).clamp(0, 20) as usize;
    trimmed(format!("{number:.decimals$}"))
}

/// What was typed, or came of it, as it is.
pub fn exact(amount: f64) -> String {
    if amount < 1.0 {
        return short(amount, 12);
    }
    trimmed(format!("{amount:.8}"))
}

fn trimmed(number: String) -> String {
    if !number.contains('.') {
        return number;
    }
    number.trim_end_matches('0').trim_end_matches('.').into()
}

/// With commas, to be read by a person.
pub fn grouped(number: &str) -> String {
    let whole = number.find('.').unwrap_or(number.len());
    let mut out = String::new();
    for (i, c) in number.char_indices() {
        if i > 0 && i < whole && (whole - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::money::{by_code, CURRENCIES};

    /// Rates of all currencies: these, and 10 for the others.
    pub fn body(rates: &[(&str, f64)], day: &str) -> Vec<u8> {
        let rate = |code: &str| {
            let known = rates.iter().find(|(c, _)| *c == code);
            known.map_or(10.0, |(_, rate)| *rate)
        };
        let all = CURRENCIES.iter().filter(|c| c.code != "USD");
        let all = all
            .map(|c| json!({ "date": day, "base": "USD", "quote": c.code, "rate": rate(c.code) }));
        Value::from(all.collect::<Vec<_>>())
            .to_string()
            .into_bytes()
    }

    fn money(code: &str) -> Money {
        by_code(code).unwrap()
    }

    #[test]
    fn both_sources_are_read_and_cross_rates_come_of_them() {
        let body = body(&[("CNY", 6.6973), ("JPY", 161.82)], "2026-12-24");
        let rates = Rates::read(Source::Frankfurter, &body, 5).unwrap();
        assert_eq!(rates.rate(money("USD"), money("CNY")), Some(6.6973));
        assert_eq!(
            rates.rate(money("JPY"), money("CNY")),
            Some(6.6973 / 161.82)
        );
        assert_eq!(rates.day(money("CNY")), Some("2026-12-24"));
        assert_eq!(rates.newest(), "2026-12-24");

        let usd: BTreeMap<String, f64> = CURRENCIES
            .iter()
            .map(|c| (c.code.to_lowercase(), 2.0))
            .chain([("doge".into(), 9.0)])
            .collect();
        let body = json!({ "date": "2026-12-23", "usd": usd }).to_string();
        let rates = Rates::read(Source::CurrencyApi, body.as_bytes(), 5).unwrap();
        assert_eq!(rates.rate(money("USD"), money("EUR")), Some(2.0));
        assert_eq!(rates.rate(money("USD"), money("USD")), Some(1.0));
        assert_eq!(Rates::from_json(&rates.to_json()), Some(rates));
    }

    #[test]
    fn an_answer_that_is_not_the_rates_is_none() {
        let few = json!([{ "date": "2026-12-24", "base": "USD", "quote": "CNY", "rate": 6.7 }]);
        let wrong = String::from_utf8(body(&[], "2026-12-24")).unwrap();
        for body in [
            String::new(),
            "<html>".into(),
            "{}".into(),
            "[]".into(),
            few.to_string(),
            wrong.replace("\"USD\"", "\"EUR\""),
            wrong.replace("10.0", "-1"),
            wrong.replace("10.0", "null"),
            wrong.replace("2026-12-24", "yesterday"),
        ] {
            for source in Source::ALL {
                assert_eq!(Rates::read(source, body.as_bytes(), 0), None, "{body:.40}");
            }
        }
        assert_eq!(Rates::from_json(&json!({})), None);
    }

    #[test]
    #[ignore = "asks both sources, over the network"]
    fn both_sources_answer_and_agree() {
        let [one, other] = Source::ALL.map(|source| {
            let mut curl = std::process::Command::new("curl");
            let answer = curl.args(["-sSf", "-m", "15", source.url()]).output();
            Rates::read(source, &answer.unwrap().stdout, 0).expect("the rates")
        });
        for c in &CURRENCIES {
            let usd = money("USD");
            let (one, other) = (one.rate(usd, c), other.rate(usd, c));
            println!("{} {one:?} {other:?}", c.code);
            if crate::money::COMMON.contains(&c.code) {
                assert!((one.unwrap() / other.unwrap() - 1.0).abs() < 0.03);
            }
        }
    }

    #[test]
    fn amounts_are_written_as_prices_are() {
        for (amount, code, written) in [
            (669.73, "CNY", "669.73"),
            (1500.0, "USD", "1500.00"),
            (16182.4, "JPY", "16182"),
            (48.905, "JPY", "48.91"),
            (0.0413871, "CNY", "0.04139"),
            (0.5, "CNY", "0.5"),
            (0.0, "CNY", "0.00"),
            (12.3456, "KWD", "12.346"),
        ] {
            assert_eq!(price(amount, money(code)), written);
        }
        for (rate, written) in [
            (6.69734, "6.6973"),
            (26066.4, "26066"),
            (0.0000383641, "0.000038364"),
            (1.0, "1"),
            (0.0, "0"),
        ] {
            assert_eq!(short(rate, 5), written);
        }
        assert_eq!(exact(0.1 + 0.2), "0.3");
        assert_eq!(exact(1200.0), "1200");
        assert_eq!(exact(0.000000015), "0.000000015");
        assert_eq!(exact(0.0), "0");
        for (number, written) in [
            ("1", "1"),
            ("999.50", "999.50"),
            ("1000", "1,000"),
            ("1234567.891", "1,234,567.891"),
            ("0.00001", "0.00001"),
        ] {
            assert_eq!(grouped(number), written);
        }
    }
}
