//! What is typed: an amount, the currency it is in and the ones it is wanted in, in any of the ways people write that:
//! `100 usd`, `$1,299`, `1.5万日元`, `usd jpy`, `(100+20)美元换欧元`, `1.5k yen to US dollars`. Both languages are read whatever
//! the one the texts are in. A word that is not finished stands for every currency it
//! may become, so that there is an answer while the person types.

use std::sync::LazyLock;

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
// One language: what may be typed.
const TOWARDS: [&str; 16] = [
    "to", "in", "into", "as", "equals", "换成", "兑换", "换算", "等于", "转成", "换", "兑", "转",
    "成", "到", "是",
];
const FILLERS: [&str; 6] = ["多少", "几", "的", "钱", "约", "汇率"];

// One language: what may be typed.
const HOW_MANY: [&str; 4] = ["much", "many", "多少", "几"];

/// What else is said around them in English.
const ASIDES: [&str; 19] = [
    "how", "is", "much", "many", "what", "convert", "exchange", "change", "the", "of", "and",
    "about", "worth", "value", "equal", "rate", "price", "currency", "for",
];

/// What an amount is multiplied by, when it is written as a word of its own or right after the digits.
const TIMES: [(&str, i64); 7] = [
    ("hundred", 100),
    ("thousand", 1_000),
    ("million", 1_000_000),
    ("billion", 1_000_000_000),
    ("trillion", 1_000_000_000_000),
    ("mn", 1_000_000),
    ("bn", 1_000_000_000),
];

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
    // `How many euros is 100 dollars?` begins with the one to go to. Whether it does, what was before, and where an amount ended.
    let (mut asks, mut before, mut counted) = (false, String::new(), false);
    // Whether what was before is a currency.
    let mut after_money = false;
    // Whether something points from the first one to the second, as `换成` and `to` do and `in a dollar` does not.
    let mut turned = false;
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
                after_money,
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
            counted = true;
            continue;
        }
        if c == '-' && takes_away(rest, asked == Asked::default(), home) {
            return unclear(at);
        }
        // One language: what may be typed.
        if c.is_whitespace() || ",;:?!/+-*×÷、。".contains(c) {
            at += 1;
            continue;
        }
        if "=>→".contains(c) {
            towards |= words == 0;
            turned |= c != '=';
            at += 1;
            continue;
        }
        let (found, length) = if c.is_ascii_alphabetic() {
            letters(rest, home)
        } else {
            signs(rest, home)
        };
        after_money = matches!(found, Word::Money(_));
        match found {
            Word::Towards => {
                towards |= words == 0;
                let word: String = rest[..length].iter().collect();
                turned |= !c.is_ascii() || ["to", "into"].contains(&word.as_str());
            }
            Word::Filler => {}
            Word::Money(money) if money.is_empty() => return unclear(at),
            Word::Money(money) => {
                if asked.amount.is_none() && ["a", "an", "one"].contains(&before.as_str()) {
                    (asked.amount, counted) = (Some(1.0), true);
                }
                // `is 100 dollars`, `is $100`, `in a dollar` and `to the dollar`.
                let after = text[at + length..].iter().skip_while(|c| c.is_whitespace());
                let after: Vec<char> = after.take(1).copied().collect();
                let counts = asked.amount.is_none() && starts_number(&after);
                // `How much 100 usd in eur` and `how much $100 in eur` have the amount of the first one.
                let is_first = words == 0 && asked.amount.is_none() && !counts;
                asks |= is_first && HOW_MANY.contains(&before.as_str());
                let is_source = asks && words == 1 && asked.to.is_empty();
                let is_source = is_source && (counted || counts || !turned || before == "the");
                if is_source {
                    asked.to = std::mem::take(&mut asked.from);
                }
                let is_to = (words > 0 || towards) && !is_source;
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
        before = text[at..at + length].iter().collect();
        counted = false;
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

/// A word of Latin letters, with the $ of `hk$` and the like, or several that are one name: `New Zealand dollars`.
fn letters(rest: &[char], home: Money) -> (Word, usize) {
    let mut length = rest.iter().take_while(|c| c.is_ascii_alphabetic()).count();
    if rest.get(length).is_some_and(|c| "$¥".contains(*c)) {
        length += 1;
    }
    let word: String = rest[..length].iter().collect();
    if TOWARDS.contains(&word.as_str()) {
        return (Word::Towards, length);
    }
    // `is pound` is not on its way to the Isle of Man.
    if ASIDES.contains(&word.as_str()) {
        return (Word::Filler, length);
    }
    // `PEN SOL` are two codes, though the sol is what the first of them is of.
    let next = rest[length..].iter().skip_while(|c| c.is_whitespace());
    let next: String = next.take_while(|c| c.is_ascii_alphabetic()).collect();
    let code = by_code(&word);
    let codes = code.is_some() && by_code(&next).is_some();
    // `sol dollars` are two as well, and not the dollars of the Solomon Islands; `usd dollars` are one.
    let other =
        |money: &[Money]| code.is_some_and(|m| !money.contains(&m)) && is_called(&next, home);
    let several = phrase(rest, home).filter(|(money, _)| !codes && !other(money));
    if let Some((money, length)) = several {
        return (Word::Money(money), length);
    }
    if let Some(money) = named(&word, home) {
        return (Word::Money(vec![money]), length);
    }
    let more = rest[length..].iter().any(|c| c.is_alphabetic());
    if more && ["a", "an", "one"].contains(&word.as_str()) {
        return (Word::Filler, length);
    }
    // `usdjpy` and `btcusdt`, as pairs are written.
    if let Some((money, at)) = pair(&word) {
        return (Word::Money(vec![money]), at);
    }
    let units = called(&word, home);
    if !units.is_empty() {
        return (Word::Money(units), length);
    }
    let money = becomes(&word);
    // On the way to one of them, `million` after an amount among them.
    // A whole one here is of no amount, and would be passed over.
    let times = TIMES.iter().map(|(time, _)| time);
    let times = times.filter(|time| **time != word);
    let mut between = TOWARDS.iter().chain(&ASIDES).chain(times);
    if money.is_empty() && length == rest.len() && between.any(|b| b.starts_with(&word)) {
        return (Word::Filler, length);
    }
    (Word::Money(money), length)
}

/// The first of two codes that are written as one word, and where the second begins.
fn pair(word: &str) -> Option<(Money, usize)> {
    let mut ends = (3..=4).filter(|at| word.is_char_boundary(*at) && *at < word.len());
    ends.find_map(|at| {
        by_code(&word[at..])?;
        Some((by_code(&word[..at])?, at))
    })
}

/// What a currency is called in English, as it is compared.
struct Called {
    money: Money,
    /// Its whole name, `new zealand dollar`.
    name: String,
    /// The name without its unit, and the unit: `new zealand`, `dollar`. A coin has none.
    whose: String,
    unit: String,
}

static CALLED: LazyLock<Vec<Called>> = LazyLock::new(|| {
    let called = |money: Money| {
        let name = plain(money.name.both()[1])
            .replace('-', " ")
            .replace('&', "and");
        let (whose, unit) = match name.rsplit_once(' ') {
            _ if money.is_coin() => ("", ""),
            Some(parts) => parts,
            None => ("", &*name),
        };
        let (whose, unit) = (whose.to_string(), one(unit));
        Called {
            money,
            name,
            whose,
            unit,
        }
    };
    all().map(called).collect()
});

/// A unit, of one or of several.
fn one(unit: &str) -> String {
    match unit {
        "kroner" => "krone",
        "kronor" | "kronur" => "krona",
        "reais" => "real",
        "lei" => "leu",
        "soles" => "sol",
        "denari" => "denar",
        "emalangeni" => "lilangeni",
        "colones" => "colon",
        "rouble" | "roubles" => "ruble",
        "zloties" => "zloty",
        // A letter alone is the beginning of something.
        "s" => unit,
        _ => unit.strip_suffix('s').unwrap_or(unit),
    }
    .into()
}

/// The most words there are in a name: `trinidad and tobago dollar`, `central african cfa franc`.
const MAX_WORDS: usize = 5;

/// The currencies several words together are a name of, or the beginning of one, with how long these are.
fn phrase(rest: &[char], home: Money) -> Option<(Vec<Money>, usize)> {
    let mut words: Vec<(String, usize)> = Vec::new();
    let mut at = 0;
    while words.len() < MAX_WORDS {
        let length = match rest.get(at) {
            Some('&') if !words.is_empty() => 1,
            _ => rest[at..]
                .iter()
                .take_while(|c| c.is_ascii_alphabetic())
                .count(),
        };
        if length == 0 {
            break;
        }
        let word: String = rest[at..at + length].iter().collect();
        at += length;
        words.push((word.replace('&', "and"), at));
        let spaces = rest[at..].iter().take_while(|c| c.is_whitespace()).count();
        if spaces == 0 {
            break;
        }
        at += spaces;
    }
    // Its unit comes first, unlike that of any other.
    if let [(pound, _), (sterling, end), ..] = &words[..] {
        if one(pound) == "pound" && sterling == "sterling" {
            return Some((vec![by_code("GBP")?], *end));
        }
    }
    let several = || (2..=words.len()).rev().map(|n| &words[..n]);
    let joined = |words: &[(String, usize)]| {
        let words: Vec<&str> = words.iter().map(|(word, _)| &**word).collect();
        words.join(" ")
    };
    for words in several() {
        let (last, before) = words.split_last().unwrap();
        let money = with_unit(&joined(before), &one(&last.0), &joined(words), home);
        if !money.is_empty() {
            return Some((money, last.1));
        }
    }
    for words in several() {
        let text = joined(words);
        let may = |c: &&Called| c.name.starts_with(&text) || places(c.money).any(|p| p == text);
        let money: Vec<Money> = CALLED.iter().filter(may).map(|c| c.money).collect();
        if !money.is_empty() {
            return Some((money, words.last().unwrap().1));
        }
    }
    None
}

/// The ones a unit belongs to, with what is written before it: `new zealand` or `nz`, `american`, `canadian`.
fn with_unit(whose: &str, unit: &str, whole: &str, home: Money) -> Vec<Money> {
    let whole: Vec<Money> = CALLED
        .iter()
        .filter(|c| c.name == whole)
        .map(|c| c.money)
        .collect();
    if !whole.is_empty() || whose.len() < 2 {
        return whole;
    }
    let of_unit = || CALLED.iter().filter(|c| c.unit == unit);
    let first = of_unit().filter(|c| {
        let code = c.money.code.to_lowercase();
        let also = c.money.also.split(' ').any(|a| a == whose);
        c.whose.starts_with(whose)
            || whose == code
            || whose == &code[..2]
            || also
            || places(c.money).any(|p| p.starts_with(whose))
    });
    let first: Vec<Money> = first.map(|c| c.money).collect();
    if !first.is_empty() {
        return home_first(first, home);
    }
    // `cfa francs`, `african rand`.
    let within = format!(" {whose}");
    let within = of_unit().filter(|c| c.whose.contains(&within));
    home_first(within.map(|c| c.money).collect(), home)
}

/// The ones whose unit is called so: `francs`, `krona`, `dinars`.
fn called(unit: &str, home: Money) -> Vec<Money> {
    // Two are called krona, but not when there are more than one.
    let only = match unit {
        "kronor" => by_code("SEK"),
        "kronur" => by_code("ISK"),
        _ => None,
    };
    if let Some(only) = only {
        return vec![only];
    }
    let unit = one(unit);
    // No one has the gold of Zimbabwe in mind.
    let of_unit = CALLED.iter().filter(|c| c.unit == unit && unit != "gold");
    home_first(of_unit.map(|c| c.money).collect(), home)
}

/// Whether the word alone is all of what one is called.
fn is_called(word: &str, home: Money) -> bool {
    named(word, home).is_some() || !called(word, home).is_empty()
}

/// Whether the next word is all of what a currency is called, its sign among that, or the first of several that are one's name, or may be one in
/// a script without spaces.
fn begins_money(rest: &[char]) -> bool {
    let spaces = rest.iter().take_while(|c| c.is_whitespace()).count();
    let rest = &rest[spaces..];
    let Some(home) = by_code("USD") else {
        // Whose comes first would be the same here.
        return false;
    };
    let length = rest.iter().take_while(|c| c.is_alphabetic()).count();
    // `$`, and `hk$`.
    if let Some(c) = rest.get(length).filter(|c| !c.is_whitespace()) {
        let sign: String = rest[..=length].iter().collect();
        if !c.is_ascii_digit() && named(&sign, home).is_some() {
            return true;
        }
    }
    let word: String = rest[..length].iter().collect();
    if !word.is_ascii() {
        let mut others = TOWARDS.iter().chain(&FILLERS);
        return !others.any(|o| word.starts_with(o));
    }
    // `in rupees` are two words, and not the rupees of India.
    let is_between = TOWARDS.iter().chain(&ASIDES).any(|b| *b == word);
    // `canadian` is enough for one.
    let is_whose = || word.len() > 2 && becomes(&word).len() == 1;
    let is_money = || is_called(&word, home) || pair(&word).is_some() || is_whose();
    !word.is_empty() && !is_between && (is_money() || phrase(rest, home).is_some())
}

fn home_first(mut money: Vec<Money>, home: Money) -> Vec<Money> {
    money.sort_by_key(|m| *m != home);
    money.truncate(MAX_GUESSES);
    money
}

fn places(money: &Currency) -> impl Iterator<Item = &'static str> {
    money.places.split(", ").filter(|p| !p.is_empty())
}

/// A sign, or words of a script that puts no spaces between them.
fn signs(rest: &[char], home: Money) -> (Word, usize) {
    // One language: what may be typed.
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
        // One language: what may be typed.
        "元" | "块" | "块钱" => return own(&["CNY", "TWD", "HKD", "MOP"], "CNY"),
        "peso" | "pesos" => {
            let pesos = ["MXN", "PHP", "ARS", "CLP", "COP", "CUP", "DOP", "UYU"];
            return own(&pesos, "MXN");
        }
        "¥" => return own(&["CNY", "JPY"], "CNY"),
        // Many have nothing else they are called.
        "" => return None,
        _ => {}
    }
    let is = |c: &&Currency| {
        c.also.split(' ').any(|a| a == word)
            || places(c).any(|p| p == word)
            || c.name.both().iter().any(|name| plain(name) == word)
    };
    by_code(word).or_else(|| all().find(is))
}

fn becomes(word: &str) -> Vec<Money> {
    // By what is short or in Chinese, before the rest of its names.
    let short = |c: &Currency| {
        let code = c.code.to_lowercase();
        let name = plain(c.name.both()[0]);
        let mut names = c.also.split_whitespace().chain([&*name, &*code]);
        names.any(|n| n.starts_with(word))
    };
    let long = |c: &Currency| {
        plain(c.name.both()[1]).starts_with(word) || places(c).any(|p| p.starts_with(word))
    };
    let may = |c: &&Currency| short(c) || long(c);
    // `us` is on its way to dollars, not to one of the coins that are named after them.
    let coins = !CURRENCIES.iter().any(|c| may(&c));
    let mut found: Vec<Money> = all().filter(|c| c.is_coin() == coins).filter(may).collect();
    found.sort_by_key(|c| !short(c));
    if found.is_empty() && word.len() > 2 {
        // Any other word of a name, or the beginning of one: `african`, `ring`.
        let within = format!(" {word}");
        let within = CALLED
            .iter()
            .filter(|c| c.name.contains(&within) && !"gold".starts_with(word));
        found = within.map(|c| c.money).collect();
    }
    found.truncate(MAX_GUESSES);
    found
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
    /// A currency stands before it: `$5 bn`.
    after_money: bool,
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

    /// `1,234.5`, `1.5万`, `3百万`, `20k`, `2 million`, `1万5千`, and `3万5`, which is 35,000.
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
            let (time, length) = match self.text.get(at) {
                // One language: what may be typed.
                Some('百') => (100, 1),
                Some('千') => (1_000, 1),
                Some('万') => (10_000, 1),
                Some('亿') => (100_000_000, 1),
                _ => {
                    let rest = self.text[at..].iter();
                    let word: String = rest.take_while(|c| c.is_ascii_alphabetic()).collect();
                    // The short ones belong to the digits: `2 bn` is on its way to a currency, unless there is one after it.
                    let word = word.as_str();
                    let apart = || {
                        at == self.at
                            || self.after_money
                            || begins_money(&self.text[at + word.len()..])
                    };
                    match TIMES.iter().find(|(w, _)| *w == word) {
                        Some((_, time)) if word.len() > 2 || apart() => (*time, word.len()),
                        _ => break,
                    }
                }
            };
            times = Some(times.unwrap_or(1i64).saturating_mul(time));
            self.at = at + length;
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

/// A text as it is compared: small letters without accents, narrow signs, and the simplified form of what currencies are
/// called.
// One language: what may be typed.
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
        'á' | 'à' | 'â' | 'ã' | 'Á' | 'Ã' => 'a',
        'é' | 'è' | 'ê' | 'É' => 'e',
        'í' | 'î' | 'ï' | 'Í' => 'i',
        'ó' | 'ô' | 'õ' | 'ö' | 'Ó' => 'o',
        'ú' | 'û' | 'ü' | 'Ú' => 'u',
        'ł' | 'Ł' => 'l',
        'ñ' | 'Ñ' => 'n',
        c => c,
    };
    let text = text.chars().filter(|c| *c != 'ʻ');
    text.map(one).collect::<String>().to_lowercase()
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
    fn a_letter_alone_is_the_beginning_of_a_currency() {
        for letter in ('a'..='z').map(String::from) {
            let found: Vec<Money> = match read(&format!("100 {letter}"), by_code("CNY").unwrap()) {
                Typed::Asked(asked) => asked.from,
                _ => continue,
            };
            assert!(found.iter().all(|m| !m.is_coin()), "{letter}: {found:?}");
        }
        let (_, from, _) = at_home("100 s", "CNY");
        assert!(from.contains("SGD") && from.contains("SEK"), "{from}");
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
            ("100 dollars", 100.0, "USD", ""),
            ("100 US Dollars to Chinese Yuan", 100.0, "USD", "CNY"),
            ("1.5k yen", 1500.0, "JPY", ""),
            ("1.5k yen in dollars", 1500.0, "JPY", "USD"),
            ("how much is 100 euros in pounds", 100.0, "EUR", "GBP"),
            (
                "convert 20 swiss francs to british pounds",
                20.0,
                "CHF",
                "GBP",
            ),
            ("2 million won", 2e6, "KRW", ""),
            ("2 million south korean won", 2e6, "KRW", ""),
            ("3 hundred thousand yen", 3e5, "JPY", ""),
            ("5bn yen", 5e9, "JPY", ""),
            ("$2bn", 2e9, "USD", ""),
            (
                "100 new zealand dollars = australian dollars",
                100.0,
                "NZD",
                "AUD",
            ),
            ("100 hk dollars", 100.0, "HKD", ""),
            ("100 hong kong to usd", 100.0, "HKD", "USD"),
            ("100 canadian", 100.0, "CAD", ""),
            ("100 pounds sterling", 100.0, "GBP", ""),
            ("how many pounds sterling is 100 usd", 100.0, "USD", "GBP"),
            ("5 bn canadian", 5e9, "CAD", ""),
            ("5 bn swiss to eur", 5e9, "CHF", "EUR"),
            ("100 quid", 100.0, "GBP", ""),
            ("100 swedish kronor", 100.0, "SEK", ""),
            ("how many euros is 100 usd?", 100.0, "USD", "EUR"),
            ("how many euros is $100?", 100.0, "USD", "EUR"),
            ("how many euros is usd 100?", 100.0, "USD", "EUR"),
            ("how many yen in a dollar?", 1.0, "USD", "JPY"),
            ("how many yen to a dollar?", 1.0, "USD", "JPY"),
            ("how many yen to 100 dollars?", 100.0, "USD", "JPY"),
            ("how many yen is one dollar?", 1.0, "USD", "JPY"),
            ("how many dollars is a euro", 1.0, "EUR", "USD"),
            ("a euro in yen", 1.0, "EUR", "JPY"),
            ("how much is a pound in dollars", 1.0, "GBP", "USD"),
            ("how much cny in 100 dollars", 100.0, "USD", "CNY"),
            ("多少日元是 100 美元", 100.0, "USD", "JPY"),
            ("how much is 100 usd in euros", 100.0, "USD", "EUR"),
            ("how much 100 usd in eur", 100.0, "USD", "EUR"),
            ("how much $100 in euros", 100.0, "USD", "EUR"),
            ("how much usd 100 in eur", 100.0, "USD", "EUR"),
            ("5 bn usdjpy", 5e9, "USD", "JPY"),
            ("100 usd is how many euros", 100.0, "USD", "EUR"),
            ("how much is usd 100", 100.0, "USD", ""),
            ("5 bn usd to eur", 5e9, "USD", "EUR"),
            ("5 mn dollars", 5e6, "USD", ""),
            ("5 bn 美元换日元", 5e9, "USD", "JPY"),
            ("5 bn to usd", 5.0, "BND", "USD"),
            ("5 bn in rupees", 5.0, "BND", "INR"),
            ("5 bn us dollars to eur", 5e9, "USD", "EUR"),
            ("us dollars 5 bn to eur", 5e9, "USD", "EUR"),
            ("5 mn british pounds to eur", 5e6, "GBP", "EUR"),
            ("5 mn rmb to eur", 5e6, "CNY", "EUR"),
            ("5 bn bitcoin to eur", 5e9, "BTC", "EUR"),
            ("5 bn $ to eur", 5e9, "USD", "EUR"),
            ("5 mn hk$ to eur", 5e6, "HKD", "EUR"),
            ("$5 bn to eur", 5e9, "USD", "EUR"),
            ("usd 5 mn in euros", 5e6, "USD", "EUR"),
            ("100 sol dollars", 100.0, "SOL", "USD"),
            ("100 usd dollars", 100.0, "USD", ""),
            ("100 pen soles", 100.0, "PEN", ""),
            ("100 kronor", 100.0, "SEK", ""),
            ("100 krónur to usd", 100.0, "ISK", "USD"),
            ("100 icelandic kronur", 100.0, "ISK", ""),
            ("100 pen sol", 100.0, "PEN", "SOL"),
            ("100 peruvian soles", 100.0, "PEN", ""),
            ("100 kroner", 100.0, "NOK DKK", ""),
            ("100 norwegian kroner", 100.0, "NOK", ""),
            ("100 reais", 100.0, "BRL", ""),
            ("100 pesos", 100.0, "MXN", ""),
            ("100 costa rican colón", 100.0, "CRC", ""),
            ("100 trinidad & tobago dollars", 100.0, "TTD", ""),
            ("100 cfa francs", 100.0, "XAF XOF", ""),
            ("100 korean won", 100.0, "KRW", ""),
            ("100 saudi arabia", 100.0, "SAR", ""),
            ("0.5 bitcoin to us dollars", 0.5, "BTC", "USD"),
            ("2 bitcoin cash", 2.0, "BCH", ""),
            ("3 ether in euros", 3.0, "ETH", "EUR"),
            ("1.5万 yen", 15_000.0, "JPY", ""),
        ] {
            let (amount, from, to) = (Some(amount), from.into(), to.into());
            assert_eq!(at_home(text, "CNY"), (amount, from, to), "{text:?}");
        }
        for (text, from, to) in [
            ("usd jpy", "USD", "JPY"),
            ("usdjpy", "USD", "JPY"),
            ("USD/JPY", "USD", "JPY"),
            ("usd-jpy", "USD", "JPY"),
            ("美元 日元", "USD", "JPY"),
            ("how much usd to eur", "USD", "EUR"),
            ("how many yen to the dollar", "USD", "JPY"),
            ("what is pound sterling worth in usd", "GBP", "USD"),
        ] {
            assert_eq!(
                at_home(text, "CNY"),
                (None, from.into(), to.into()),
                "{text:?}"
            );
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
            "100 US dollars to Chinese yuan",
            "1.5k yen",
            "2 million won in dollars",
            "3 hundred thousand japanese yen",
            "100 new zealand dollars equals euros",
            "how much is 20 british pounds in swiss francs",
            "0.5 bitcoin cash",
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
        assert_eq!(first("100 new"), "TWD NZD");
        assert_eq!(first("100 new z"), "NZD");
        assert_eq!(first("100 us dol"), "USD");
        assert_eq!(first("100 south k"), "KRW");
        assert_eq!(first("100 swiss fr"), "CHF");
        assert_eq!(first("100 bitc"), "BTC BCH");
        assert!(first("100 franc").starts_with("CHF "));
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
    fn an_english_unit_of_many_countries_is_the_persons_own_first() {
        assert_eq!(at_home("100 pesos", "PHP").1, "PHP");
        assert_eq!(at_home("100 kroner", "DKK").1, "DKK NOK");
        assert!(at_home("100 dinars", "KWD").1.starts_with("KWD "));
    }

    /// Every currency is found by both of its names, in either language.
    #[test]
    fn a_name_is_read_in_both_languages() {
        for lang in [lang::Lang::Zh, lang::Lang::En] {
            lang::with(lang, || {
                for c in all() {
                    for name in c.name.both() {
                        let (amount, from, _) = at_home(&format!("{name} 100"), "CNY");
                        assert_eq!((amount, &*from), (Some(100.0), c.code), "{name}");
                    }
                    let many = lang::with(lang::Lang::En, || c.of("100"));
                    assert_eq!(at_home(&format!("100 {many}"), "CNY").1, c.code, "{many}");
                }
            });
        }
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
