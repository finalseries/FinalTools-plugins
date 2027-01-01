//! Current and historical rates for currencies and coins, including when to refresh them.

use lang::{count, tr, trf};
use serde::{Serialize, Serializer};
use serde_json::Value;

use crate::history::{date, day_says, History, Span};
use crate::market::{Market, Prices};
use crate::rates::{grouped, short, Rates, Source};
use crate::typed::Money;

/// Rates fetched longer ago than this, in seconds, are fetched again. They change once a day, some hours apart.
pub const OLD: i64 = 6 * 3600;
/// The same for the rates of the past, which only get one more a day.
pub const OLD_HISTORY: i64 = 12 * 3600;
/// And for the coins. The source makes its own anew about once a minute.
pub const OLD_PRICES: i64 = 60;

/// One thing to fetch. Always all currencies or all coins: which one is looked at is told to nobody.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    Rates(Source),
    Prices(Market),
    Past(Span),
}

impl Ask {
    pub fn url(self, now: i64) -> String {
        match self {
            Ask::Rates(source) => source.url().into(),
            Ask::Prices(market) => market.url(),
            Ask::Past(span) => span.url(now),
        }
    }
}

/// What came of an answer.
#[derive(Debug, Default, PartialEq)]
pub struct Answered {
    /// There is something new to keep.
    pub new: bool,
    /// Whom to ask instead.
    pub next: Option<Ask>,
}

/// A line of rates, the oldest first.
#[derive(Clone, Debug, PartialEq)]
pub struct Trend {
    /// Each with the day it is of, or how long ago it was.
    pub points: Vec<(String, f64)>,
    pub mean: f64,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Days,
    /// Worked out from the means of weeks.
    Weeks,
    /// Each hour of the last seven days, of a coin whose days there are none of.
    Hours,
    /// The same, since what was wanted did not come.
    HoursInstead,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoTrend {
    Coming,
    Failed,
    /// The source has none of these two.
    Unknown,
}

#[derive(Debug, Default, Serialize)]
pub struct Book {
    pub rates: Option<Rates>,
    pub prices: Option<Prices>,
    #[serde(serialize_with = "serialize_past")]
    past: [Option<History>; Span::ALL.len()],
    /// What is on its way.
    #[serde(skip)]
    out: Vec<Ask>,
    /// What no source had an answer to the last time. It is not asked for again by itself.
    #[serde(skip)]
    failed_rates: bool,
    #[serde(skip)]
    failed_prices: bool,
    #[serde(skip)]
    failed_past: [bool; Span::ALL.len()],
}

fn serialize_past<S: Serializer>(
    past: &[Option<History>],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let spans = Span::ALL.iter().zip(past);
    serializer.collect_map(spans.filter_map(|(span, history)| Some((span.id(), history.as_ref()?))))
}

/// A time to come is one of a clock that was wrong.
fn is_old(at: Option<i64>, now: i64, old: i64) -> bool {
    !at.is_some_and(|at| (0..old).contains(&(now - at)))
}

impl Book {
    /// What was kept, where it is good.
    pub fn from_json(kept: &Value) -> Book {
        let past = Span::ALL.map(|span| History::from_json(&kept["past"][span.id()]));
        Book {
            rates: Rates::from_json(&kept["rates"]),
            prices: Prices::from_json(&kept["prices"]),
            past,
            ..Book::default()
        }
    }

    /// Whether rates of the day are on their way.
    pub fn rates_coming(&self) -> bool {
        self.out.iter().any(|a| matches!(a, Ask::Rates(_)))
    }

    pub fn prices_coming(&self) -> bool {
        self.out.iter().any(|a| matches!(a, Ask::Prices(_)))
    }

    /// What is to be fetched by now. It counts as on its way from here on.
    pub fn due(&mut self, now: i64) -> Vec<Ask> {
        let rates = is_old(self.rates.as_ref().map(|r| r.at), now, OLD);
        let prices = is_old(self.prices.as_ref().map(|p| p.at), now, OLD_PRICES);
        self.begin(rates && !self.failed_rates, prices && !self.failed_prices)
    }

    /// The same however new what there is may be, because the person wants it.
    pub fn renew(&mut self) -> Vec<Ask> {
        self.forgive();
        self.begin(true, true)
    }

    /// What had no answer may be asked for again.
    pub fn forgive(&mut self) {
        (self.failed_rates, self.failed_prices) = (false, false);
        self.failed_past = Default::default();
    }

    pub(crate) fn retry_past(&mut self, span: Span) {
        self.failed_past[span as usize] = false;
    }

    pub(crate) fn stale_past(&self, span: Span) -> bool {
        self.failed_past[span as usize] && self.past[span as usize].is_some()
    }

    fn begin(&mut self, rates: bool, prices: bool) -> Vec<Ask> {
        let mut asks = Vec::new();
        if rates && !self.rates_coming() {
            asks.push(Ask::Rates(Source::ALL[0]));
        }
        if prices && !self.prices_coming() {
            asks.push(Ask::Prices(Market::ALL[0]));
        }
        self.out.extend(&asks);
        asks
    }

    /// The rates of the past are only fetched to be looked at, and one span after the other.
    pub fn past_due(&mut self, span: Span, now: i64) -> Option<Ask> {
        let at = self.past[span as usize].as_ref().map(|p| p.at);
        if self.coming_past() || self.failed_past[span as usize] || !is_old(at, now, OLD_HISTORY) {
            return None;
        }
        self.out.push(Ask::Past(span));
        Some(Ask::Past(span))
    }

    /// `body` is none when there was no good answer.
    pub fn answered(&mut self, ask: Ask, body: Option<&[u8]>, now: i64) -> Answered {
        self.out.retain(|a| *a != ask);
        let (new, next) = match ask {
            Ask::Rates(source) => {
                let rates = body.and_then(|b| Rates::read(source, b, now));
                let next = source.next().map(Ask::Rates);
                self.failed_rates = rates.is_none() && next.is_none();
                (rates.map(|r| self.take_rates(r)).is_some(), next)
            }
            Ask::Prices(market) => {
                let prices = body.and_then(|b| Prices::read(market, b, now));
                let next = market.next().map(Ask::Prices);
                self.failed_prices = prices.is_none() && next.is_none();
                (prices.map(|p| self.take_prices(p)).is_some(), next)
            }
            Ask::Past(span) => {
                let past = body.and_then(|b| History::read(b, now));
                self.failed_past[span as usize] = past.is_none();
                let new = past.is_some();
                if new {
                    self.past[span as usize] = past;
                }
                (new, None)
            }
        };
        let next = next.filter(|_| !new);
        self.out.extend(next);
        Answered { new, next }
    }

    fn take_rates(&mut self, rates: Rates) {
        match &mut self.rates {
            // The second source may be a day behind what the first one gave.
            Some(old) if rates.newest() < old.newest() => old.at = rates.at,
            _ => self.rates = Some(rates),
        }
    }

    fn take_prices(&mut self, mut prices: Prices) {
        if let Some(old) = &self.prices {
            prices.fill_from(old);
        }
        self.prices = Some(prices);
    }

    /// How much of `to` one `from` is.
    pub fn rate(&self, from: Money, to: Money) -> Option<f64> {
        if !from.is_coin() && !to.is_coin() {
            return self.rates.as_ref()?.rate(from, to);
        }
        Some(self.dollars(from)? / self.dollars(to)?)
    }

    /// What one of it is worth.
    fn dollars(&self, of: Money) -> Option<f64> {
        match of.code {
            _ if of.is_coin() => Some(self.prices.as_ref()?.coin(of)?.price),
            "USD" => Some(1.0),
            _ => {
                let usd = crate::money::by_code("USD")?;
                self.rates.as_ref()?.rate(of, usd)
            }
        }
    }

    /// The day the rate between two is from: that of the older one. None when no reference rate is in it.
    pub fn day(&self, from: Money, to: Money) -> Option<&str> {
        let rates = self.rates.as_ref()?;
        match (from.is_coin(), to.is_coin()) {
            (false, false) => rates.pair_day(from, to),
            (true, false) if to.code != "USD" => rates.day(to),
            (false, true) if from.code != "USD" => rates.day(from),
            _ => None,
        }
    }

    /// Where the rate between two was in the last days, up to the one there is now.
    pub fn trend(&self, span: Span, from: Money, to: Money) -> Result<Trend, NoTrend> {
        let now = self.rate(from, to).ok_or(NoTrend::Unknown)?;
        let past = self.past[span as usize].as_ref();
        let mut points: Vec<(String, f64)> = past.map_or(Vec::new(), |past| {
            let days = past.rates(from, to).into_iter();
            days.map(|(day, rate)| (day.into(), rate)).collect()
        });
        // The line ends in the rate the answer has, and what was kept for long may begin before the span does.
        let today = match (&self.prices, from.is_coin() || to.is_coin()) {
            (Some(prices), true) => Some(date(prices.at)),
            _ => self.day(from, to).map(Into::into),
        };
        if let Some(today) = today.filter(|_| !points.is_empty()) {
            let first = span.first_day(&today).unwrap_or_default();
            points.retain(|(day, _)| (first.as_str()..today.as_str()).contains(&day.as_str()));
            points.push((today, now));
        }
        let kind = match span {
            Span::Year => Kind::Weeks,
            _ => Kind::Days,
        };
        if points.len() > 1 {
            return Ok(Trend::new(points, kind));
        }
        if self.out.contains(&Ask::Past(span)) || (past.is_none() && self.coming_past()) {
            return Err(NoTrend::Coming);
        }
        if let Some(week) = self.week(from, to) {
            // There may be days of it, only not here.
            let kind = match past.is_none() && self.failed_past[span as usize] {
                true => Kind::HoursInstead,
                false => Kind::Hours,
            };
            return Ok(Trend::new(week, kind));
        }
        Err(match self.failed_past[span as usize] {
            true => NoTrend::Failed,
            false => NoTrend::Unknown,
        })
    }

    /// The past is on its way. It may be of another span, and the one that is wanted is next.
    fn coming_past(&self) -> bool {
        self.out.iter().any(|a| matches!(a, Ask::Past(_)))
    }

    /// The last seven days by the hour. A currency is taken for as much as it is now all the while.
    fn week(&self, from: Money, to: Money) -> Option<Vec<(String, f64)>> {
        const HOURS: usize = 7 * 24;
        let prices = self.prices.as_ref()?;
        // How many hours ago the last of a coin's was, and how many of them there are.
        let line = |of: Money| {
            let coin = prices.coin(of).filter(|c| !c.week.is_empty())?;
            let behind = usize::try_from((prices.at - coin.week_at) / 3600).ok()?;
            Some((behind, &coin.week))
        };
        let coins = [from, to].into_iter().filter(|m| m.is_coin());
        let hours = coins.map(|m| line(m).map(|(behind, week)| behind + week.len()));
        let hours = hours.collect::<Option<Vec<_>>>()?.into_iter().min()?;
        let worth = |of: Money, ago: usize| match of.is_coin() {
            true => {
                let (behind, week) = line(of)?;
                *week.get(week.len().checked_sub(1 + ago.checked_sub(behind)?)?)?
            }
            false => self.dollars(of),
        };
        // Both at the same hour, or not at all.
        let rate = |ago: usize| Some((before(ago), worth(from, ago)? / worth(to, ago)?));
        let mut points: Vec<_> = (1..hours.min(HOURS)).rev().filter_map(rate).collect();
        points.push((tr!("现在", "Now").into(), self.rate(from, to)?));
        (points.len() > 1).then_some(points)
    }

    /// Of when what is shown is, and whether there is something newer on its way. `pairs` are all that are shown, the
    /// answer first. `coins` says that there are coins among what was asked, with a price or without. `warn` says what
    /// the rates are not, where there is room.
    pub fn state(
        &self,
        pairs: &[(Money, Money)],
        coins: bool,
        warn: bool,
        clock: &dyn Fn(i64) -> String,
    ) -> String {
        let of = |(from, to): &(Money, Money)| self.day(from, to);
        let dated = pairs.is_empty() || pairs.iter().any(|p| of(p).is_some());
        let mut says = Vec::new();
        if dated {
            says.push(self.state_of_rates(pairs, warn));
        }
        if coins {
            says.push(self.state_of_prices(clock));
        }
        // The answer's own first.
        if pairs
            .first()
            .is_some_and(|(f, t)| f.is_coin() || t.is_coin())
        {
            says.reverse();
        }
        says.join(" · ")
    }

    fn state_of_rates(&self, pairs: &[(Money, Money)], warn: bool) -> String {
        let coming = self.rates_coming();
        let Some(rates) = &self.rates else {
            let state = match self.failed_rates && !coming {
                true => tr!(
                    "没能取得汇率，请检查网络后再试",
                    "Couldn’t get rates. Check your network connection and try again"
                ),
                false => tr!("正在取得汇率…", "Getting rates…"),
            };
            return state.into();
        };
        // A rate is as old as the older of the two it comes of. The answer's is said first, and then where a row's is not it.
        let days = || pairs.iter().filter_map(|(f, t)| self.day(f, t));
        let first = days().next().unwrap_or(rates.newest());
        let (oldest, newest) = (days().min(), days().max());
        let other = |day: Option<&str>| day.filter(|day| *day != first).map(day_says);
        let first = day_says(first);
        let day = match (other(oldest), other(newest)) {
            (Some(from), Some(to)) => trf!(
                "{first}（下面的从 {from} 到 {to}）",
                "{first} (others from {from} to {to})"
            ),
            (Some(other), _) => trf!(
                "{first}（下面最早 {other}）",
                "{first} (oldest below: {other})"
            ),
            (_, Some(other)) => trf!(
                "{first}（下面最新 {other}）",
                "{first} (newest below: {other})"
            ),
            _ if warn && !coming && !self.failed_rates => {
                return trf!(
                    "{first} 参考汇率，银行和刷卡的价格会不同",
                    "Reference rate for {first}. Bank and card rates will differ"
                );
            }
            _ => first,
        };
        if coming {
            trf!(
                "正在更新，先用 {day} 的参考汇率",
                "Updating. Showing the reference rate for {day}"
            )
        } else if self.failed_rates {
            trf!(
                "没能更新，用的是 {day} 的参考汇率",
                "Couldn’t update. Showing the reference rate for {day}"
            )
        } else {
            trf!("{day} 参考汇率", "Reference rate for {day}")
        }
    }

    fn state_of_prices(&self, clock: &dyn Fn(i64) -> String) -> String {
        let failed = self.failed_prices && !self.prices_coming();
        match &self.prices {
            None if failed => tr!("没能取得加密货币的价格", "Couldn’t get crypto prices").into(),
            None => tr!("正在取得加密货币的价格…", "Getting crypto prices…").into(),
            Some(p) if failed => trf!(
                "加密货币没能更新，是 {} 的价格",
                "Couldn’t update crypto. Showing prices as of {}",
                clock(p.at)
            ),
            Some(p) => trf!(
                "加密货币 {}（{}）",
                "Crypto prices as of {} ({})",
                clock(p.at),
                p.source.name()
            ),
        }
    }
}

impl Trend {
    fn new(points: Vec<(String, f64)>, kind: Kind) -> Trend {
        let mean = points.iter().map(|(_, rate)| rate).sum::<f64>() / points.len() as f64;
        Trend { points, mean, kind }
    }

    pub fn rates(&self) -> Vec<f64> {
        self.points.iter().map(|(_, rate)| *rate).collect()
    }

    /// Where the last of the rates is among all of them. It says no more than that: what comes next nobody knows.
    pub fn standing(&self) -> String {
        let rates = self.rates();
        let now = rates[rates.len() - 1];
        let low = rates.iter().copied().fold(f64::INFINITY, f64::min);
        let high = rates.iter().copied().fold(0.0, f64::max);
        let number = |n: f64| grouped(&short(n, 5));
        let ends = trf!(
            "最低 {}，最高 {}",
            "Low {}, high {}",
            number(low),
            number(high)
        );
        if (high - low) / self.mean < 0.003 {
            return trf!("几乎没变 · {ends}", "Almost unchanged · {ends}");
        }
        let away = (now / self.mean - 1.0) * 100.0;
        let part = format!("{:.1}", away.abs());
        let away = match part.as_str() {
            "0.0" => tr!("和平均差不多", "about average").into(),
            part if away > 0.0 => trf!("比平均高 {part}%", "{part}% above average"),
            part => trf!("比平均低 {part}%", "{part}% below average"),
        };
        match (now - low) / (high - low) {
            p if p >= 0.8 => trf!(
                "接近最高，{away} · {ends}",
                "Near the high, {away} · {ends}"
            ),
            p if p <= 0.2 => trf!("接近最低，{away} · {ends}", "Near the low, {away} · {ends}"),
            _ if part == "0.0" => trf!("{away} · {ends}", "About average · {ends}"),
            _ => format!("{away} · {ends}"),
        }
    }

    /// What the line is made of, where that is not the days that were chosen.
    pub fn note(&self) -> &'static str {
        match self.kind {
            Kind::Days => "",
            Kind::Weeks => tr!("按每周平均折算", "Based on weekly averages"),
            Kind::Hours => tr!("这种币只有近 7 天", "Only 7 days available for this coin"),
            Kind::HoursInstead => tr!(
                "没能取得这段走势，先看近 7 天",
                "Couldn’t get this period, showing 7 days"
            ),
        }
    }
}

impl NoTrend {
    pub fn says(self) -> &'static str {
        match self {
            NoTrend::Coming => tr!("正在取得走势…", "Getting the trend…"),
            NoTrend::Failed => tr!(
                "没能取得走势，按 Ctrl+R 再试",
                "Couldn’t get the trend. Press Ctrl+R to try again"
            ),
            NoTrend::Unknown => tr!(
                "这两种货币没有过去的汇率",
                "No past rates for these two currencies"
            ),
        }
    }
}

/// `3 天前`, `5 小时前`.
fn before(hours: usize) -> String {
    match (hours / 24, hours % 24) {
        (0, hours) => trf!(
            zh: ("{hours} 小时前"),
            en: ("{} ago", count(hours, "hour", "hours"))
        ),
        (days, 0) => trf!(
            zh: ("{days} 天前"),
            en: ("{} ago", count(days, "day", "days"))
        ),
        (days, hours) => trf!(
            zh: ("{days} 天 {hours} 小时前"),
            en: ("{} {} ago", count(days, "day", "days"), count(hours, "hour", "hours"))
        ),
    }
}

/// How a price changed in a day. The panel has no colours for it, so a sign says which way.
pub fn change(percent: f64) -> String {
    match format!("{:.1}", percent.abs()).as_str() {
        "0.0" => "0.0%".into(),
        part if percent > 0.0 => format!("▲{part}%"),
        part => format!("▼{part}%"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::market::tests::body as coins;
    use crate::money::by_code;
    use crate::rates::tests::body;
    use serde_json::json;

    const NOW: i64 = 1_798_160_400;

    #[test]
    fn fetched_json_keeps_the_old_format_and_leaves_out_requests() {
        let mut empty = Book::default();
        empty.due(NOW);
        assert_eq!(
            serde_json::to_string(&empty).unwrap(),
            r#"{"rates":null,"prices":null,"past":{}}"#
        );

        let old = json!({
            "rates": {"at": 1, "source": "currency-api", "usd": {
                "USD": [1, "2026-12-24"], "CNY": [6.6973, "2026-12-23"]
            }},
            "prices": {"source": "Coinbase", "at": 2, "usd": {
                "ETH": [5], "BTC": [10, null, [1.5, null, 2], 1]
            }},
            "past": {"year": {"at": 3, "days": ["2026-12-23", "2026-12-24"],
                "of": {"CNY": [null, 6.75]}}}
        });
        let expected = concat!(
            r#"{"rates":{"source":"currency-api","at":1,"usd":{"#,
            r#""CNY":[6.6973,"2026-12-23"],"USD":[1.0,"2026-12-24"]}},"#,
            r#""prices":{"source":"Coinbase","at":2,"usd":{"#,
            r#""BTC":[10.0,null,[1.5,null,2.0],1],"ETH":[5.0,null,[],2]}},"#,
            r#""past":{"year":{"at":3,"days":["2026-12-23","2026-12-24"],"of":{"CNY":[null,6.75]}}}}"#
        );
        assert_eq!(
            serde_json::to_string(&Book::from_json(&old)).unwrap(),
            expected
        );
    }

    fn money(code: &str) -> Money {
        by_code(code).unwrap()
    }

    fn book() -> Book {
        let mut book = Book::default();
        let asks = book.due(NOW);
        assert_eq!(asks.len(), 2);
        let rates = body(&[("CNY", 6.6973), ("JPY", 161.82)], "2026-12-24");
        assert!(book.answered(asks[0], Some(&rates), NOW).new);
        let prices = coins(&[("BTC", 50_000.0), ("ETH", 2_000.0)]);
        assert!(book.answered(asks[1], Some(&prices), NOW).new);
        book
    }

    #[test]
    fn coins_and_currencies_are_in_one_another() {
        let book = book();
        let rate = |a, b| book.rate(money(a), money(b)).unwrap();
        assert!((rate("BTC", "CNY") - 334_865.0).abs() < 1e-6);
        assert!((rate("CNY", "BTC") - 1.0 / 334_865.0).abs() < 1e-12);
        assert_eq!(rate("BTC", "ETH"), 25.0);
        assert_eq!(rate("USD", "CNY"), 6.6973);
        let day = |a, b| book.day(money(a), money(b));
        assert_eq!(day("BTC", "CNY"), Some("2026-12-24"));
        assert_eq!((day("BTC", "USD"), day("ETH", "BTC")), (None, None));

        // Each does without the other.
        let mut coins_only = Book::from_json(&json!(book));
        assert_eq!(
            coins_only.rate(money("ETH"), money("CNY")),
            book.rate(money("ETH"), money("CNY"))
        );
        coins_only.rates = None;
        assert_eq!(coins_only.rate(money("BTC"), money("USD")), Some(50_000.0));
        assert_eq!(coins_only.rate(money("BTC"), money("CNY")), None);
    }

    #[test]
    fn each_is_fetched_when_it_is_old_and_from_the_next_when_one_fails() {
        let mut book = book();
        assert!(book.due(NOW + OLD_PRICES - 1).is_empty());
        let asks = book.due(NOW + OLD_PRICES);
        assert_eq!(asks, [Ask::Prices(Market::CoinGecko)]);
        assert!(book.due(NOW + OLD_PRICES).is_empty(), "it is on its way");
        let next = book.answered(asks[0], None, NOW).next.unwrap();
        assert_eq!(next, Ask::Prices(Market::Coinbase));
        assert_eq!(book.answered(next, Some(b"{}"), NOW), Answered::default());
        assert!(book.due(NOW + OLD_PRICES).is_empty(), "not by itself");
        assert_eq!(book.due(NOW + OLD), [Ask::Rates(Source::Frankfurter)]);
        assert_eq!(book.renew(), [Ask::Prices(Market::CoinGecko)]);
        assert_eq!(book.due(-5), [], "both are on their way");

        assert_eq!(
            book.past_due(Span::Month, NOW),
            Some(Ask::Past(Span::Month))
        );
        assert_eq!(book.past_due(Span::Year, NOW), None, "one at a time");
        book.answered(Ask::Past(Span::Month), None, NOW);
        assert_eq!(book.past_due(Span::Month, NOW), None);
        assert_eq!(book.past_due(Span::Year, NOW), Some(Ask::Past(Span::Year)));
    }

    #[test]
    fn a_price_from_the_second_source_keeps_the_line_of_the_first() {
        let mut book = book();
        let rates: std::collections::BTreeMap<&str, &str> = crate::money::COINS
            .iter()
            .map(|c| (c.code, "0.0005"))
            .collect();
        let second = json!({ "data": { "rates": rates } }).to_string();
        let ask = Ask::Prices(Market::Coinbase);
        assert!(book.answered(ask, Some(second.as_bytes()), NOW + 60).new);
        let prices = book.prices.as_ref().unwrap();
        let coin = prices.coin(money("BTC")).unwrap();
        assert_eq!((coin.price, coin.change), (2_000.0, None));
        assert_eq!(coin.week.len(), 168);
        assert!(
            book.answered(ask, Some(second.as_bytes()), NOW + 2 * 24 * 3600)
                .new
        );
        let prices = book.prices.as_ref().unwrap();
        let coin = prices.coin(money("BTC")).unwrap();
        assert!(coin.week.is_empty(), "that is too long ago");

        // However often there were prices without it since.
        let mut book = self::book();
        for hour in 1..=30 {
            book.answered(ask, Some(second.as_bytes()), NOW + hour * 3600);
            let prices = book.prices.as_ref().unwrap();
            let week = &prices.coin(money("BTC")).unwrap().week;
            assert_eq!(week.is_empty(), hour >= 24, "{hour}");
            if hour == 3 {
                let line = book.week(money("BTC"), money("USD")).unwrap();
                assert_eq!(line[line.len() - 2].0, "3 小时前", "it did not go on");
            }
        }
    }

    #[test]
    fn an_hour_without_a_price_is_left_out_and_moves_no_other() {
        let with = |btc: Value, eth: Value| {
            let mut all: Value = serde_json::from_slice(&coins(&[])).unwrap();
            for coin in all.as_array_mut().unwrap() {
                let week = match coin["id"].as_str().unwrap() {
                    "bitcoin" => &btc,
                    "ethereum" => &eth,
                    _ => continue,
                };
                coin["sparkline_in_7d"]["price"] = week.clone();
            }
            let mut book = Book::default();
            let ask = Ask::Prices(Market::CoinGecko);
            assert!(
                book.answered(ask, Some(all.to_string().as_bytes()), NOW)
                    .new
            );
            Book::from_json(&json!(book))
        };
        let line = |book: &Book, a, b| book.week(money(a), money(b));
        let at = |when: &str, rate: f64| (when.to_string(), rate);
        let book = with(json!([100, null, 120, 130]), json!([10, 20, null, 26]));
        assert_eq!(
            line(&book, "BTC", "USD").unwrap(),
            [
                at("3 小时前", 100.0),
                at("1 小时前", 120.0),
                at("现在", 10.0)
            ]
        );
        assert_eq!(
            line(&book, "BTC", "ETH").unwrap(),
            [at("3 小时前", 10.0), at("现在", 1.0)]
        );
        let none = with(json!([null, 5, null]), json!([]));
        assert_eq!(line(&none, "BTC", "USD"), None);
    }

    #[test]
    fn days_that_did_not_come_are_not_said_to_be_none() {
        let mut book = book();
        let ask = book.past_due(Span::Month, NOW).unwrap();
        book.answered(ask, None, NOW);
        let trend = book.trend(Span::Month, money("BTC"), money("USD")).unwrap();
        assert_eq!(trend.kind, Kind::HoursInstead);
        assert!(trend.note().starts_with("没能取得"));
    }

    #[test]
    fn a_coin_without_days_has_its_week() {
        let mut book = book();
        let (btc, cny) = (money("BTC"), money("CNY"));
        let ask = book.past_due(Span::Month, NOW).unwrap();
        assert_eq!(book.trend(Span::Month, btc, cny), Err(NoTrend::Coming));
        let day = |day: &str, rate: f64| json!({ "date": day, "base": "USD", "quote": "BTC", "rate": rate });
        let days = json!([day("2026-12-23", 0.000025), day("2026-12-24", 0.00004)]);
        book.answered(ask, Some(days.to_string().as_bytes()), NOW);
        let trend = book.trend(Span::Month, btc, money("USD")).unwrap();
        assert_eq!(trend.kind, Kind::Days);
        assert_eq!(trend.points[0], ("2026-12-23".into(), 40_000.0));
        let last = trend.points.last().unwrap();
        assert_eq!(*last, ("2026-12-25".into(), 50_000.0), "what it is now");

        let trend = book.trend(Span::Month, money("BNB"), cny).unwrap();
        assert_eq!((trend.kind, trend.points.len()), (Kind::Hours, 168));
        assert_eq!(trend.points[0].0, "6 天 23 小时前");
        let (when, rate) = trend.points.last().unwrap();
        assert!(when == "现在" && (rate - 66.973).abs() < 1e-9);
        let two = book.trend(Span::Month, money("ETH"), money("BNB")).unwrap();
        assert_eq!(two.kind, Kind::Hours);
        assert_eq!(
            book.trend(Span::Month, money("USD"), cny),
            Err(NoTrend::Unknown)
        );
    }

    #[test]
    fn it_says_of_when_everything_is() {
        let mut book = book();
        let clock = |at: i64| format!("[{at}]");
        let pair = |a, b| (money(a), money(b));
        let state =
            |book: &Book, pairs: &[(Money, Money)], coins| book.state(pairs, coins, true, &clock);
        let usd = [pair("USD", "CNY"), pair("USD", "BTC")];
        let daily = "2026-12-24 参考汇率，银行和刷卡的价格会不同";
        let live = format!("加密货币 [{NOW}]（CoinGecko）");
        assert_eq!(state(&book, &usd[..1], false), daily);
        assert_eq!(state(&book, &usd, true), format!("{daily} · {live}"));
        assert_eq!(
            state(&book, &[pair("BTC", "CNY")], true),
            format!("{live} · {daily}")
        );
        assert_eq!(state(&book, &[pair("BTC", "USD")], true), live);
        let ask = Ask::Prices(Market::Coinbase);
        book.answered(ask, None, NOW);
        assert_eq!(
            state(&book, &[pair("BTC", "USD")], true),
            format!("加密货币没能更新，是 [{NOW}] 的价格")
        );
        let mut none = Book::default();
        assert_eq!(
            state(&none, &[], true),
            "正在取得汇率… · 正在取得加密货币的价格…"
        );
        none.answered(Ask::Rates(Source::CurrencyApi), None, NOW);
        none.answered(ask, None, NOW);
        assert_eq!(
            state(&none, &[], true),
            "没能取得汇率，请检查网络后再试 · 没能取得加密货币的价格"
        );
    }

    #[test]
    fn where_a_rate_stands_is_said_and_no_more() {
        let says = |rates: &[f64]| {
            let points = rates.iter().map(|r| (String::new(), *r)).collect();
            Trend::new(points, Kind::Days).standing()
        };
        assert_eq!(
            says(&[1.0, 1.0, 1.3]),
            "接近最高，比平均高 18.2% · 最低 1，最高 1.3"
        );
        assert_eq!(
            says(&[2.0, 2.0, 1.0]),
            "接近最低，比平均低 40.0% · 最低 1，最高 2"
        );
        assert_eq!(says(&[1.0, 3.0, 2.0]), "和平均差不多 · 最低 1，最高 3");
        assert_eq!(says(&[7.8, 7.801, 7.8]), "几乎没变 · 最低 7.8，最高 7.801");
        assert_eq!(says(&[5.0, 5.0]), "几乎没变 · 最低 5，最高 5");
        assert_eq!([5.21, -0.31, 0.04].map(change), ["▲5.2%", "▼0.3%", "0.0%"]);
        lang::with(lang::Lang::En, || {
            assert_eq!(
                says(&[1.0, 1.0, 1.3]),
                "Near the high, 18.2% above average · Low 1, high 1.3"
            );
            assert_eq!(says(&[1.0, 3.0, 2.0]), "About average · Low 1, high 3");
            assert_eq!(says(&[1.0, 3.0, 2.1]), "3.3% above average · Low 1, high 3");
            assert_eq!(says(&[5.0, 5.0]), "Almost unchanged · Low 5, high 5");
        });
    }

    #[test]
    fn what_there_is_to_know_is_said_in_english_too() {
        let book = book();
        let clock = |_| "09:01".into();
        let pair = |a, b| (money(a), money(b));
        lang::with(lang::Lang::En, || {
            assert_eq!(
                book.state(&[pair("BTC", "CNY")], true, true, &clock),
                "Crypto prices as of 09:01 (CoinGecko) · Reference rate for Dec 24, 2026. \
                 Bank and card rates will differ"
            );
            let said = [1, 2, 24, 25, 167].map(before);
            assert_eq!(
                said,
                [
                    "1 hour ago",
                    "2 hours ago",
                    "1 day ago",
                    "1 day 1 hour ago",
                    "6 days 23 hours ago"
                ]
            );
            let mut none = Book::default();
            none.due(NOW);
            let says = none.state(&[], true, true, &clock);
            assert_eq!(says, "Getting rates… · Getting crypto prices…");
            none.answered(Ask::Rates(Source::Frankfurter), None, NOW);
            none.answered(Ask::Rates(Source::CurrencyApi), None, NOW);
            none.answered(Ask::Prices(Market::CoinGecko), None, NOW);
            none.answered(Ask::Prices(Market::Coinbase), None, NOW);
            let says = none.state(&[], true, true, &clock);
            assert_eq!(
                says,
                "Couldn’t get rates. Check your network connection and try again · \
                 Couldn’t get crypto prices"
            );
        });
    }
}
