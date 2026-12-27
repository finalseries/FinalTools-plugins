//! What the coins cost: where the prices come from, and how they are read and kept. They change by the minute, so each says
//! when it is from, and they are never mixed up with the reference rates of a day.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;

use crate::money::{by_code, COINS};
use crate::typed::Money;

/// Who gives the prices. The next one is asked when one does not answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Market {
    /// The price, how it changed in a day, and each hour of the last week.
    CoinGecko,
    /// The price alone.
    Coinbase,
}

impl Serialize for Market {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

impl Market {
    pub const ALL: [Market; 2] = [Market::CoinGecko, Market::Coinbase];

    pub fn name(self) -> &'static str {
        match self {
            Market::CoinGecko => "CoinGecko",
            Market::Coinbase => "Coinbase",
        }
    }

    /// All coins at once, whichever is looked at.
    pub fn url(self) -> String {
        match self {
            Market::CoinGecko => {
                let ids: Vec<&str> = COINS.iter().map(|c| c.coin).collect();
                format!(
                    "https://api.coingecko.com/api/v3/coins/markets?vs_currency=usd&sparkline=true&ids={}",
                    ids.join(",")
                )
            }
            Market::Coinbase => "https://api.coinbase.com/v2/exchange-rates?currency=USD".into(),
        }
    }

    pub fn next(self) -> Option<Market> {
        let at = Market::ALL.iter().position(|s| *s == self)?;
        Market::ALL.get(at + 1).copied()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Coin {
    /// In US dollars.
    pub price: f64,
    /// In percent, against a day before.
    pub change: Option<f64>,
    /// By the hour, the oldest first, with none where the source has none. Empty without two of them.
    pub week: Vec<Option<f64>>,
    /// When that was fetched.
    pub week_at: i64,
}

impl Serialize for Coin {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        (self.price, self.change, &self.week, self.week_at).serialize(serializer)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Prices {
    pub source: Market,
    /// When they were fetched, in seconds since 1970.
    pub at: i64,
    #[serde(rename = "usd")]
    of: BTreeMap<&'static str, Coin>,
}

/// An answer with fewer coins than this is not the whole list.
const LEAST: usize = 10;

#[derive(Deserialize)]
struct Gecko {
    id: String,
    current_price: Option<f64>,
    price_change_percentage_24h: Option<f64>,
    sparkline_in_7d: Option<Week>,
}

#[derive(Deserialize)]
struct Week {
    price: Vec<Option<f64>>,
}

fn good(price: &f64) -> bool {
    price.is_normal() && *price > 0.0
}

/// Each hour stays in its place.
fn hours(all: impl Iterator<Item = Option<f64>>) -> Vec<Option<f64>> {
    let all: Vec<Option<f64>> = all.map(|p| p.filter(good)).collect();
    match all.iter().flatten().count() {
        0 | 1 => Vec::new(),
        _ => all,
    }
}

impl Prices {
    pub fn read(source: Market, body: &[u8], at: i64) -> Option<Prices> {
        let mut of = BTreeMap::new();
        match source {
            Market::CoinGecko => {
                for one in serde_json::from_slice::<Vec<Gecko>>(body).ok()? {
                    let money = COINS.iter().find(|c| c.coin == one.id);
                    let price = one.current_price.filter(good);
                    if let (Some(money), Some(price)) = (money, price) {
                        let week = one.sparkline_in_7d.map_or(Vec::new(), |w| w.price);
                        let coin = Coin {
                            price,
                            change: one.price_change_percentage_24h.filter(|c| c.is_finite()),
                            week: hours(week.into_iter()),
                            week_at: at,
                        };
                        of.insert(money.code, coin);
                    }
                }
            }
            Market::Coinbase => {
                let body: Value = serde_json::from_slice(body).ok()?;
                for money in &COINS {
                    // How much of the coin a dollar is.
                    let rate = body["data"]["rates"][money.code].as_str();
                    let price = rate.and_then(|r| r.parse::<f64>().ok()).map(f64::recip);
                    if let Some(price) = price.filter(good) {
                        let (change, week) = (None, Vec::new());
                        of.insert(
                            money.code,
                            Coin {
                                price,
                                change,
                                week,
                                week_at: at,
                            },
                        );
                    }
                }
            }
        }
        (of.len() >= LEAST).then_some(Prices { source, at, of })
    }

    pub fn coin(&self, of: Money) -> Option<&Coin> {
        self.of.get(of.code)
    }

    /// The last week of a source that has it, for one that has not, as long as it is about the same one.
    pub fn fill_from(&mut self, old: &Prices) {
        const DAY: i64 = 24 * 3600;
        for (code, coin) in &mut self.of {
            // Prices may have come without it many times since.
            let fresh = |c: &&Coin| (0..DAY).contains(&(self.at - c.week_at));
            if let Some(old) = old.of.get(code).filter(fresh) {
                if coin.week.is_empty() {
                    coin.week.clone_from(&old.week);
                    coin.week_at = old.week_at;
                }
            }
        }
    }

    pub fn from_json(kept: &Value) -> Option<Prices> {
        let source = kept["source"].as_str()?;
        let source = Market::ALL.into_iter().find(|s| s.name() == source)?;
        let at = kept["at"].as_i64()?;
        let mut of = BTreeMap::new();
        for (code, kept) in kept["usd"].as_object()? {
            // Without the time it is from, a week is of no use. The price is.
            let week_at = kept[3].as_i64();
            let week = kept[2].as_array().filter(|_| week_at.is_some());
            let week = week.into_iter().flatten().map(Value::as_f64);
            let coin = Coin {
                price: kept[0].as_f64().filter(good)?,
                change: kept[1].as_f64(),
                week: hours(week),
                week_at: week_at.unwrap_or(at),
            };
            if let Some(money) = by_code(code).filter(|m| m.is_coin()) {
                of.insert(money.code, coin);
            }
        }
        (!of.is_empty()).then_some(Prices { source, at, of })
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    /// Prices of all coins: these, and 10 for the others, each 2 % up on the day and rising through the week.
    pub fn body(prices: &[(&str, f64)]) -> Vec<u8> {
        let one = |c: &crate::money::Currency| {
            let known = prices.iter().find(|(code, _)| *code == c.code);
            let price = known.map_or(10.0, |(_, price)| *price);
            let wave = |i: u32| (f64::from(i) * 0.11).sin() * 0.03 + f64::from(i) * 0.0004;
            let week: Vec<f64> = (0..168)
                .map(|i| price * (0.93 + wave(i) - wave(167)))
                .collect();
            json!({
                "id": c.coin,
                "current_price": price,
                "price_change_percentage_24h": 2.04,
                "sparkline_in_7d": { "price": week },
            })
        };
        let all: Vec<Value> = COINS.iter().map(one).collect();
        Value::from(all).to_string().into_bytes()
    }

    fn money(code: &str) -> Money {
        by_code(code).unwrap()
    }

    #[test]
    fn both_sources_are_read_and_kept() {
        let prices = Prices::read(Market::CoinGecko, &body(&[("BTC", 49326.0)]), 7).unwrap();
        let coin = prices.coin(money("BTC")).unwrap();
        assert_eq!((coin.price, coin.change), (49326.0, Some(2.04)));
        assert_eq!(coin.week.len(), 168);
        assert_eq!(prices.coin(money("USD")), None);
        assert_eq!(Prices::from_json(&json!(prices)), Some(prices));

        let rates: BTreeMap<&str, &str> = COINS.iter().map(|c| (c.code, "0.00002")).collect();
        let body = json!({ "data": { "currency": "USD", "rates": rates } }).to_string();
        let prices = Prices::read(Market::Coinbase, body.as_bytes(), 7).unwrap();
        let coin = prices.coin(money("ETH")).unwrap();
        assert!((coin.price - 50000.0).abs() < 1e-6 && coin.week.is_empty());
        assert_eq!(Prices::from_json(&json!(prices)), Some(prices));
    }

    #[test]
    fn an_answer_that_is_not_the_prices_is_none() {
        let all = String::from_utf8(body(&[])).unwrap();
        for body in [
            String::new(),
            "{\"status\":{\"error_code\":429}}".into(),
            "[]".into(),
            all.replace("10.0", "0"),
            all.replace("10.0", "null"),
            all.replace("\"id\":\"", "\"id\":\"un"),
        ] {
            for source in Market::ALL {
                assert_eq!(Prices::read(source, body.as_bytes(), 0), None, "{body:.40}");
            }
        }
        assert_eq!(Prices::from_json(&json!({})), None);
    }

    #[test]
    fn a_price_that_was_kept_without_the_time_of_its_week_is_still_one() {
        let kept =
            json!({ "source": "CoinGecko", "at": 7, "usd": { "BTC": [5.0, 1.5, [4.0, 5.0]] } });
        let prices = Prices::from_json(&kept).unwrap();
        let coin = prices.coin(money("BTC")).unwrap();
        assert_eq!((coin.price, coin.change, coin.week_at), (5.0, Some(1.5), 7));
        assert!(coin.week.is_empty());
    }

    #[test]
    #[ignore = "asks both sources, over the network"]
    fn both_sources_answer_and_agree() {
        let [one, other] = Market::ALL.map(|source| {
            let mut curl = std::process::Command::new("curl");
            let answer = curl.args(["-sSf", "-m", "15", &source.url()]).output();
            Prices::read(source, &answer.unwrap().stdout, 0).expect("the prices")
        });
        for c in &COINS {
            let (one, other) = (one.coin(c), other.coin(c));
            println!("{} {:?} {:?}", c.code, one.map(|c| c.price), other);
            let one = one.expect("the first has them all");
            assert!(one.change.is_some() && one.week.len() > 100);
            if let Some(other) = other {
                assert!((one.price / other.price - 1.0).abs() < 0.03);
            }
        }
    }
}
