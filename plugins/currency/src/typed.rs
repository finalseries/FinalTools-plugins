//! What is typed: an amount, the currency it is in and the ones it is wanted in, in any of the ways people write that:
//! `100 usd`, `$1,299`, `1.5万日元`, `usd jpy`, `(100+20)美元换欧元`. A word that is not finished stands for every currency it
//! may become, so that there is an answer while the person types.

use crate::exact::Exact;
use crate::money::{all, by_code, Currency, CURRENCIES};

pub type Money = &'static Currency;

#[derive(Clone, Debug, PartialEq)]
pub enum Typed {
    Nothing,
    Asked(Asked),
    /// With the part that says nothing here.
    Unclear(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asked {
    pub amount: Option<f64>,
    /// The amount ends in a comma's digits that are not three yet: `1,5` on the way to `1,500`.
    pub unfinished: bool,
    /// Several for an unfinished word, none when it was not said.
    pub from: Vec<Money>,
    pub to: Vec<Money>,
}

impl Asked {
    /// What is asked for, in full: from which currencies into which. Without one it is from all in common use into the
    /// person's own, the first of them.
    pub fn between(&self, common: &[Money]) -> (Vec<Money>, Vec<Money>) {
        let own = common[0];
        let not = |money: &[Money], but: Money| -> Vec<Money> {
            money.iter().copied().filter(|m| *m != but).collect()
        };
        match (self.from.as_slice(), self.to.first()) {
            ([], _) => (not(common, own), vec![own]),
            ([one], _) => {
                let to = not(&self.to, one);
                let to = if to.is_empty() { not(common, one) } else { to };
                (vec![*one], to)
            }
            // An unfinished word.
            (several, to) => {
                let to = *to.unwrap_or(&own);
                (not(several, to), vec![to])
            }
        }
    }
}

/// Longer than anything that is meant.
const MAX_TYPED: usize = 200;
/// Larger ones have digits that are not kept.
const MAX_AMOUNT: f64 = 1e15;
/// Smaller ones, but for 0, are too long to be read.
const MIN_AMOUNT: f64 = 1e-8;
/// How many currencies an unfinished word stands for at most.
const MAX_GUESSES: usize = 6;

/// Words between the currencies. The first ones point from one to the other.
const TOWARDS: [&str; 14] = [
    "to", "in", "into", "换成", "兑换", "换算", "等于", "转成", "换", "兑", "转", "成", "到", "是",
];
const FILLERS: [&str; 6] = ["多少", "几", "的", "钱", "约", "汇率"];

/// `home` is the person's own currency: 元 and ¥ are written for more than one.
pub fn read(text: &str, home: Money) -> Typed {
    let text = closed_up(plain(text).chars().collect());
    if text.len() > MAX_TYPED {
        return Typed::Unclear(String::new());
    }
    let unclear = |from: usize| {
        let rest: String = text[from..].iter().collect();
        Typed::Unclear(rest.trim().into())
    };
    let mut asked = Asked::default();
    // How many currencies there were, and whether the first is one to go to: `100 换日元`.
    let (mut words, mut towards) = (0, false);
    let mut at = 0;
    while at < text.len() {
        let c = text[at];
        let rest = &text[at..];
        if starts_number(rest) {
            if asked.amount.is_some() {
                return unclear(at);
            }
            let mut sum = Sum {
                text: &text,
                at,
                unfinished: false,
            };
            match sum.whole().map(Exact::value) {
                Some(n) if n == 0.0 || (MIN_AMOUNT..=MAX_AMOUNT).contains(&n) => {
                    asked.amount = Some(n);
                }
                _ => return unclear(at),
            }
            asked.unfinished = sum.unfinished;
            at = sum.at;
            continue;
        }
        if c == '-' && takes_away(rest, asked == Asked::default(), home) {
            return unclear(at);
        }
        if c.is_whitespace() || ",;:?!/+-*×÷、。".contains(c) {
            at += 1;
            continue;
        }
        if "=>→".contains(c) {
            towards |= words == 0;
            at += 1;
            continue;
        }
        let (found, length) = if c.is_ascii_alphabetic() {
            letters(rest, home)
        } else {
            signs(rest, home)
        };
        match found {
            Word::Towards => towards |= words == 0,
            Word::Filler => {}
            Word::Money(money) if money.is_empty() => return unclear(at),
            Word::Money(money) => {
                let is_to = words > 0 || towards;
                let list = if is_to {
                    &mut asked.to
                } else {
                    &mut asked.from
                };
                for m in money {
                    if !list.contains(&m) {
                        list.push(m);
                    }
                }
                words += 1;
            }
        }
        at += length;
    }
    if asked == Asked::default() {
        return Typed::Nothing;
    }
    if asked.from.is_empty() && !asked.to.is_empty() {
        asked.from = vec![home];
    }
    Typed::Asked(asked)
}

/// `1 000 000` is written with spaces in many countries: without them.
fn closed_up(text: Vec<char>) -> Vec<char> {
    let digits = |at: usize| text[at..].iter().take_while(|c| c.is_ascii_digit()).count();
    let mut out: Vec<char> = Vec::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let length = digits(at);
        let within = match out.as_slice() {
            [.., before, ','] => before.is_ascii_digit(),
            [.., last] => *last == '.',
            [] => false,
        };
        let end = at + length.max(1);
        out.extend(&text[at..end]);
        at = end;
        if within || !(1..=3).contains(&length) {
            continue;
        }
        while text.get(at).is_some_and(|c| c.is_whitespace()) && digits(at + 1) == 3 {
            out.extend(&text[at + 1..at + 4]);
            at += 4;
        }
    }
    out
}

enum Word {
    Towards,
    Filler,
    /// None for a word that is no currency and does not become one.
    Money(Vec<Money>),
}

/// A word of Latin letters, with the $ of `hk$` and the like.
fn letters(rest: &[char], home: Money) -> (Word, usize) {
    let mut length = rest.iter().take_while(|c| c.is_ascii_alphabetic()).count();
    if rest.get(length).is_some_and(|c| "$¥".contains(*c)) {
        length += 1;
    }
    let word: String = rest[..length].iter().collect();
    if TOWARDS.contains(&word.as_str()) {
        return (Word::Towards, length);
    }
    if let Some(money) = named(&word, home) {
        return (Word::Money(vec![money]), length);
    }
    // `usdjpy` and `btcusdt`, as pairs are written.
    for at in (3..=4).filter(|at| word.is_char_boundary(*at) && *at < length) {
        if let Some(money) = by_code(&word[..at]).filter(|_| by_code(&word[at..]).is_some()) {
            return (Word::Money(vec![money]), at);
        }
    }
    (Word::Money(becomes(&word)), length)
}

/// A sign, or words of a script that puts no spaces between them.
fn signs(rest: &[char], home: Money) -> (Word, usize) {
    let ends = |c: &char| c.is_ascii() || c.is_whitespace() || "→×÷、。".contains(*c);
    let length = rest.iter().position(ends).unwrap_or(rest.len()).max(1);
    for length in (1..=length).rev() {
        let word: String = rest[..length].iter().collect();
        if let Some(money) = named(&word, home) {
            return (Word::Money(vec![money]), length);
        }
        if TOWARDS.contains(&word.as_str()) {
            return (Word::Towards, length);
        }
        if FILLERS.contains(&word.as_str()) {
            return (Word::Filler, length);
        }
    }
    let word: String = rest[..length].iter().collect();
    // On the way to 等于 or 多少.
    let mut between = TOWARDS.iter().chain(&FILLERS);
    if length == rest.len() && between.any(|b| b.starts_with(&word)) {
        return (Word::Filler, length);
    }
    (Word::Money(becomes(&word)), length)
}

fn named(word: &str, home: Money) -> Option<Money> {
    let own = |also: &[&str], usual: &str| match also.contains(&home.code) {
        true => Some(home),
        false => by_code(usual),
    };
    match word {
        "元" | "块" | "块钱" => return own(&["CNY", "TWD", "HKD", "MOP"], "CNY"),
        "¥" => return own(&["CNY", "JPY"], "CNY"),
        _ => {}
    }
    let is = |c: &&Currency| plain(c.name) == word || c.also.split(' ').any(|a| a == word);
    by_code(word).or_else(|| all().find(is))
}

fn becomes(word: &str) -> Vec<Money> {
    let may = |c: &&Currency| {
        let code = c.code.to_lowercase();
        let name = plain(c.name);
        let mut names = c.also.split_whitespace().chain([&*name, &*code]);
        names.any(|n| n.starts_with(word))
    };
    // `us` is on its way to dollars, not to one of the coins that are named after them.
    let coins = !CURRENCIES.iter().any(|c| may(&c));
    let all = all().filter(|c| c.is_coin() == coins);
    all.filter(may).take(MAX_GUESSES).collect()
}

/// With any signs before it, so that a negative one is never taken for a positive one.
fn starts_number(mut rest: &[char]) -> bool {
    while let ['-', after @ ..] = rest {
        let spaces = after.iter().take_while(|c| c.is_whitespace()).count();
        rest = &after[spaces..];
    }
    match rest {
        ['.', next, ..] => next.is_ascii_digit(),
        [first, ..] => first.is_ascii_digit() || *first == '(',
        [] => false,
    }
}

/// Whether the `-` here makes the amount a negative one, though a currency stands between them: `-$100`. It is nothing but a
/// line between two currencies in `usd-jpy`.
fn takes_away(rest: &[char], first: bool, home: Money) -> bool {
    let line = |c: &&char| **c == '-' || c.is_whitespace();
    let after = &rest[rest.iter().take_while(line).count()..];
    if first {
        return !after.is_empty();
    }
    let sign = |c: &char| !c.is_alphanumeric() && named(&c.to_string(), home).is_some();
    let word = after.iter().take_while(|c| c.is_alphabetic()).count();
    let Some((symbol, amount)) = after[word..].split_first() else {
        return false;
    };
    let spaces = amount.iter().take_while(|c| c.is_whitespace()).count();
    sign(symbol) && starts_number(&amount[spaces..])
}

/// A number, or a sum of some.
struct Sum<'a> {
    text: &'a [char],
    at: usize,
    unfinished: bool,
}

impl Sum<'_> {
    fn whole(&mut self) -> Option<Exact> {
        let mut sum = self.product()?;
        while let Some(sign) = self.sign("+-") {
            let next = self.product()?;
            sum = sum.plus(if sign == '+' { next } else { next.negative()? })?;
        }
        Some(sum)
    }

    fn product(&mut self) -> Option<Exact> {
        let mut product = self.part()?;
        while let Some(sign) = self.sign("*×/÷") {
            let next = self.part()?;
            product = if "*×".contains(sign) {
                product.times(next)?
            } else {
                product.over(next)?
            };
        }
        Some(product)
    }

    /// One of these signs with a number after it. Without one, the person has not gone on yet, or it stands between two
    /// currencies.
    fn sign(&mut self, signs: &str) -> Option<char> {
        let at = self.past_space(self.at);
        let sign = *self.text.get(at).filter(|c| signs.contains(**c))?;
        let next = self.past_space(at + 1);
        if !starts_number(&self.text[next..]) {
            return None;
        }
        self.at = next;
        Some(sign)
    }

    fn past_space(&self, from: usize) -> usize {
        let spaces = self.text[from..].iter().take_while(|c| c.is_whitespace());
        from + spaces.count()
    }

    fn part(&mut self) -> Option<Exact> {
        match self.text.get(self.at)? {
            '-' => {
                self.at = self.past_space(self.at + 1);
                self.part()?.negative()
            }
            '(' => {
                self.at = self.past_space(self.at + 1);
                let sum = self.whole()?;
                self.at = self.past_space(self.at);
                // What closes it may be still to come, and a number after a sign, but only at the end.
                let rest = &self.text[self.at..];
                if rest.first() == Some(&')') {
                    self.at += 1;
                } else if rest.iter().all(|c| "+-*×/÷ ".contains(*c)) {
                    self.at = self.text.len();
                } else {
                    return None;
                }
                Some(sum)
            }
            _ => self.number(),
        }
    }

    /// `1,234.5`, `1.5万`, `3百万`, `20k`, `1万5千`, and `3万5`, which is 35,000.
    fn number(&mut self) -> Option<Exact> {
        let mut sum = Exact::from(0);
        let mut last = i64::MAX;
        loop {
            let from = self.at;
            let digits = self.digits()?;
            let one = self.at == from + 1;
            let times = match self.times() {
                None if one && last < i64::MAX => last / 10,
                times => times.unwrap_or(1),
            };
            if times >= last {
                return None;
            }
            sum = sum.plus(digits.times(times.into())?)?;
            if !self.text.get(self.at).is_some_and(char::is_ascii_digit) {
                return Some(sum);
            }
            last = times;
        }
    }

    fn digits(&mut self) -> Option<Exact> {
        let rest = &self.text[self.at..];
        let part = |&(i, c): &(usize, &char)| {
            let within = *c == ',' && rest.get(i + 1).is_some_and(char::is_ascii_digit);
            c.is_ascii_digit() || *c == '.' || within
        };
        let length = rest.iter().enumerate().take_while(part).count();
        let ended = self.at + length < self.text.len();
        self.at += length;
        let written: String = rest[..length].iter().collect();
        let whole = written.split('.').next().unwrap_or_default();
        // A comma stands before three digits, though the last of them may be still to come. `1,5` is not 15.
        let ended = ended || written.contains('.');
        let mut groups = whole.split(',').skip(1).peekable();
        while let Some(group) = groups.next() {
            let to_come = groups.peek().is_none() && !ended && group.len() < 3;
            if group.len() != 3 && !to_come {
                return None;
            }
            self.unfinished |= to_come;
        }
        if written
            .rsplit_once('.')
            .is_some_and(|(_, d)| d.contains(','))
        {
            return None;
        }
        Exact::read(&written.replace(',', ""))
    }

    /// What a number is multiplied by, when that is written after it.
    fn times(&mut self) -> Option<i64> {
        let mut times = None;
        loop {
            let at = self.past_space(self.at);
            let time = match self.text.get(at) {
                Some('百') => 100,
                Some('千') => 1_000,
                Some('万') => 10_000,
                Some('亿') => 100_000_000,
                _ => break,
            };
            times = Some(times.unwrap_or(1i64).saturating_mul(time));
            self.at = at + 1;
        }
        if times.is_some() {
            return times;
        }
        let time = match self.text.get(self.at)? {
            'k' => 1_000,
            'w' => 10_000,
            'm' => 1_000_000,
            _ => return None,
        };
        // Otherwise a currency begins there.
        if self
            .text
            .get(self.at + 1)
            .is_some_and(char::is_ascii_alphabetic)
        {
            return None;
        }
        self.at += 1;
        Some(time)
    }
}

/// A text as it is compared: small letters, narrow signs, and the simplified form of what currencies are called.
pub fn plain(text: &str) -> String {
    let one = |c: char| match c {
        '！'..='～' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
        '￥' => '¥',
        '￡' => '£',
        '￦' => '₩',
        '−' | '–' | '—' => '-',
        '圓' | '圆' => '元',
        '幣' => '币',
        '臺' => '台',
        '灣' => '湾',
        '歐' => '欧',
        '鎊' => '镑',
        '韓' => '韩',
        '銖' => '铢',
        '紐' => '纽',
        '盧' => '卢',
        '蘭' => '兰',
        '羅' => '罗',
        '亞' => '亚',
        '國' => '国',
        '門' => '门',
        '馬' => '马',
        '來' => '来',
        '紙' => '纸',
        '塊' => '块',
        '錢' => '钱',
        '萬' => '万',
        '億' => '亿',
        '換' => '换',
        '兌' => '兑',
        '轉' => '转',
        '幾' => '几',
        '於' => '于',
        '匯' => '汇',
        '萊' => '莱',
        '恆' => '恒',
        '經' => '经',
        '現' => '现',
        '場' => '场',
        '達' => '达',
        c => c,
    };
    text.chars().map(one).collect::<String>().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_home(text: &str, home: &str) -> (Option<f64>, String, String) {
        match read(text, by_code(home).unwrap()) {
            Typed::Asked(a) => {
                let codes = |m: &[Money]| m.iter().map(|m| m.code).collect::<Vec<_>>().join(" ");
                (a.amount, codes(&a.from), codes(&a.to))
            }
            other => panic!("{text:?}: {other:?}"),
        }
    }

    #[test]
    fn an_amount_and_currencies_are_read_however_they_are_written() {
        for (text, amount, from, to) in [
            ("100 usd", 100.0, "USD", ""),
            ("100USD", 100.0, "USD", ""),
            ("usd 100", 100.0, "USD", ""),
            ("$1,299.50", 1299.5, "USD", ""),
            ("１００　美金", 100.0, "USD", ""),
            ("HK$ 88", 88.0, "HKD", ""),
            ("nt$1200", 1200.0, "TWD", ""),
            ("￥100", 100.0, "CNY", ""),
            ("30块", 30.0, "CNY", ""),
            ("1.5万日元", 15_000.0, "JPY", ""),
            ("1.5 萬 日圓", 15_000.0, "JPY", ""),
            ("3百万韩元", 3e6, "KRW", ""),
            ("1万5千台幣", 15_000.0, "TWD", ""),
            ("3万5美元", 35_000.0, "USD", ""),
            ("1万500日元", 10_500.0, "JPY", ""),
            ("20k usd", 20_000.0, "USD", ""),
            ("5w 日元", 50_000.0, "JPY", ""),
            ("2m krw", 2e6, "KRW", ""),
            ("100krw", 100.0, "KRW", ""),
            ("100 usd jpy", 100.0, "USD", "JPY"),
            ("100 usd to cny", 100.0, "USD", "CNY"),
            ("100 usd = ?eur", 100.0, "USD", "EUR"),
            ("100美元换日元", 100.0, "USD", "JPY"),
            ("100美元等于多少人民币", 100.0, "USD", "CNY"),
            ("100美元日元", 100.0, "USD", "JPY"),
            ("100 换日元", 100.0, "CNY", "JPY"),
            ("100 usd eur gbp eur", 100.0, "USD", "EUR GBP"),
            ("100 泰国", 100.0, "THB", ""),
            ("100+20 usd", 120.0, "USD", ""),
            ("(100 + 20) * 2 / 3 美元", 80.0, "USD", ""),
            ("100-20.5usd", 79.5, "USD", ""),
            ("1 000 usd", 1000.0, "USD", ""),
            ("usd 1 000 000.5", 1_000_000.5, "USD", ""),
            ("2 000+1 500 usd", 3500.0, "USD", ""),
            ("0 usd", 0.0, "USD", ""),
            ("0.1+0.2-0.3 usd", 0.0, "USD", ""),
            ("0.3-0.1-0.2 usd", 0.0, "USD", ""),
            ("1.00000001-1 usd", 1e-8, "USD", ""),
            ("100000.1-100000 usd", 0.1, "USD", ""),
            ("999999999999999.5+0.5 usd", 1e15, "USD", ""),
            ("100000000000000-100000000000000+0.25 usd", 0.25, "USD", ""),
            ("100000000000000.1-100000000000000 usd", 0.1, "USD", ""),
            ("1/3*3 usd", 1.0, "USD", ""),
            ("0.0000000000000001*10000000000000000 usd", 1.0, "USD", ""),
            ("usd-jpy 100", 100.0, "USD", "JPY"),
            ("usd-jpy:100", 100.0, "USD", "JPY"),
            ("usd-jpy,100", 100.0, "USD", "JPY"),
            ("usd-jpy,1 000", 1000.0, "USD", "JPY"),
            ("usd-jpy=100", 100.0, "USD", "JPY"),
            ("100 jpy -> $", 100.0, "JPY", "USD"),
            ("0.1*3-0.3 usd", 0.0, "USD", ""),
            (".5 usd", 0.5, "USD", ""),
        ] {
            let (amount, from, to) = (Some(amount), from.into(), to.into());
            assert_eq!(at_home(text, "CNY"), (amount, from, to), "{text:?}");
        }
        for text in ["usd jpy", "usdjpy", "USD/JPY", "usd-jpy", "美元 日元"] {
            assert_eq!(at_home(text, "CNY"), (None, "USD".into(), "JPY".into()));
        }
    }

    #[test]
    fn there_is_an_answer_at_every_letter_on_the_way() {
        for whole in [
            "$1,299.50",
            "(100+20)*3 usd to jpy",
            "1.5万日元换人民币",
            "100美元等于多少欧元",
            "1万5千台币",
        ] {
            let mut typed = String::new();
            for c in whole.chars() {
                typed.push(c);
                let read = read(&typed, by_code("CNY").unwrap());
                assert!(
                    !matches!(read, Typed::Unclear(_)) || typed == "(",
                    "{typed:?}: {read:?}"
                );
            }
        }
        let first = |text| at_home(text, "CNY").1;
        assert!(first("100 u").starts_with("USD "));
        assert_eq!(first("100 us"), "USD");
        assert_eq!(first("100 日"), "JPY");
        assert_eq!(first("100 澳"), "AUD MOP");
        assert_eq!(at_home("100 usd j", "CNY").2, "JPY JEP JMD JOD");
    }

    /// The units in `plugin.json`, a number of which FinalTools gives the plug-in without its keyword.
    #[test]
    fn an_amount_that_opens_the_panel_is_read() {
        let manifest = include_str!("../plugin.json");
        let manifest: serde_json::Value = serde_json::from_str(manifest).unwrap();
        for unit in manifest["amounts"].as_array().unwrap() {
            let unit = unit.as_str().unwrap();
            for text in [format!("100 {unit}"), format!("{unit}100")] {
                let (amount, from, _) = at_home(&text, "USD");
                assert_eq!(amount, Some(100.0), "{text}");
                assert!(by_code(&from).is_some(), "{text}: {from}");
            }
        }
    }

    #[test]
    fn a_comma_with_digits_to_come_leaves_the_amount_unfinished() {
        for (text, unfinished) in [
            ("$1", false),
            ("$1,", false),
            ("$1,2", true),
            ("$1,29", true),
            ("$1,299", false),
            ("$1,299,5", true),
            ("$1,299.5", false),
            ("$100+1,5", true),
        ] {
            match read(text, by_code("CNY").unwrap()) {
                Typed::Asked(a) => assert_eq!(a.unfinished, unfinished, "{text:?}"),
                other => panic!("{text:?}: {other:?}"),
            }
        }
    }

    #[test]
    fn yuan_and_its_sign_are_the_persons_own() {
        assert_eq!(at_home("100元", "TWD").1, "TWD");
        assert_eq!(at_home("100元", "USD").1, "CNY");
        assert_eq!(at_home("¥100", "JPY").1, "JPY");
        assert_eq!(at_home("¥100", "TWD").1, "CNY");
        assert_eq!(at_home("$100", "TWD").1, "USD");
    }

    #[test]
    fn what_says_nothing_is_said_to_be_unclear() {
        let read = |text: &str| read(text, by_code("CNY").unwrap());
        for nothing in ["", "  ", "?", "="] {
            assert_eq!(read(nothing), Typed::Nothing, "{nothing:?}");
        }
        for (text, part) in [
            ("100 qqq", "qqq"),
            ("100 usd 20", "20"),
            ("1,5 usd", "1,5 usd"),
            ("$1,23.45", "1,23.45"),
            ("-.5 usd", "-.5 usd"),
            ("- 5 usd", "- 5 usd"),
            ("usd -.5", "-.5"),
            ("-$100", "-$100"),
            ("- ¥ 100", "- ¥ 100"),
            ("-usd 100", "-usd 100"),
            ("--hk$100", "--hk$100"),
            ("jpy -$100", "-$100"),
            ("jpy -hk$100", "-hk$100"),
            ("jpy -$ 100", "-$ 100"),
            ("jpy -¥ 100", "-¥ 100"),
            ("jpy -hk$ 100", "-hk$ 100"),
            ("jpy -$.5", "-$.5"),
            ("jpy -$ (100)", "-$ (100)"),
            ("usd -¥100", "-¥100"),
            ("usd -€100", "-€100"),
            ("0.000000001 usd", "0.000000001 usd"),
            ("0.000000002-0.000000001", "0.000000002-0.000000001"),
            ("1.2.3 usd", "1.2.3 usd"),
            ("10 00 usd", "00 usd"),
            ("1000 000 usd", "000 usd"),
            ("1.5 000 usd", "000 usd"),
            ("1.5,000 usd", "1.5,000 usd"),
            ("5千3万 usd", "5千3万 usd"),
            ("1/0 usd", "1/0 usd"),
            ("-5 usd", "-5 usd"),
            ("9999999999999999 usd", "9999999999999999 usd"),
            ("(1 2) usd", "(1 2) usd"),
            ("100 香蕉", "香蕉"),
            ("🍌", "🍌"),
        ] {
            assert_eq!(read(text), Typed::Unclear(part.into()), "{text:?}");
        }
        for many in ["(", "-", "(-"] {
            let deep = |n: usize| many.repeat(n / many.len()) + "1";
            assert_eq!(read(&deep(MAX_TYPED)), Typed::Unclear(String::new()));
            read(&deep(MAX_TYPED - 2));
        }
    }
}
