//! The day and the time written in a line, as 明天下午 3 点 or fri 3pm.
//!
//! The rules are those of NextTodo's `apps/web/src/domain/when.ts` (commit `d9b84da`), Copyright (c) 2026 JunieXD, MIT License, put into
//! Rust; see `LICENSE-NextTodo`. What is ours: 周末 is the next Saturday, and what repeats, 每周五, is read for the first time it comes, and
//! said to repeat ([`Written::repeats`]), since nothing here does yet. Left out is what only NextTodo needs: the folders and tags of
//! its titles, a week that starts on Sunday, and how often something repeats.
//!
//! It errs on the side of reading nothing: 3号楼, 第3点 and 14.20元 are no times, and neither is what is of a day gone by.

mod rules;
#[cfg(test)]
mod tests;

use crate::day::{Day as Date, Moment, DAY};
use rules::*;

/// What is written from `from` to `to`, in bytes, and the day and the minute it means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Written {
    pub from: usize,
    pub to: usize,
    pub day: Date,
    pub minute: Option<u16>,
    /// When it begins, where a span is written: 14:00-15:00. `minute` is when it ends.
    pub starts: Option<u16>,
    /// It is written to come again and again, and this is the first time.
    pub repeats: bool,
}

/// Of a day; `Night` goes on past midnight, as does the `Dead` of it, later, and `Small` are the hours after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Period {
    Small,
    Am,
    Noon,
    Pm,
    Night,
    Dead,
}

impl Period {
    /// From which hour on those of a night are before midnight: up to it, after.
    fn night(self) -> Option<u16> {
        match self {
            Period::Night => Some(5),
            Period::Dead => Some(7),
            _ => None,
        }
    }

    fn of(word: &str) -> Option<Period> {
        Some(match word {
            "凌晨" => Period::Small,
            "一大早" | "大清早" | "大早上" | "清早" | "清晨" | "早上" | "上午" | "早" => {
                Period::Am
            }
            "正午" | "中午" => Period::Noon,
            "午后" | "下午" | "傍晚" => Period::Pm,
            "今夜" | "夜晚" | "晚上" | "晚" => Period::Night,
            "夜间" | "夜里" | "深夜" | "半夜" | "午夜" => Period::Dead,
            _ => return None,
        })
    }
}

/// 今天 and the like: how many days from today, and the part of that day.
fn near(word: &str) -> (i32, Option<Period>) {
    let days = match word.chars().next() {
        Some('今') => 0,
        Some('明') => 1,
        Some('后') => 2,
        _ => 3,
    };
    let part = if word.contains('早') {
        Some(Period::Am)
    } else if word.contains('晚') {
        Some(Period::Night)
    } else {
        None
    };
    (days, part)
}

/// The day of the week that a name in any letters means, Sunday 0.
fn en_week(name: &str) -> i32 {
    let first = name.get(..2).unwrap_or("").to_lowercase();
    let all = ["su", "mo", "tu", "we", "th", "fr", "sa"];
    all.iter().position(|d| *d == first).unwrap_or(0) as i32
}

fn zh_week(name: &str) -> i32 {
    let at = "日一二三四五六天".chars().position(|c| name.starts_with(c));
    at.unwrap_or(0) as i32 % 7
}

/// Whether `c`, beside an English word, sets it apart: none, a blank or a stop, but not the apostrophe of “today's”.
fn apart(c: Option<char>) -> bool {
    c.is_none_or(|c| c.is_whitespace() || (!"'’".contains(c) && is(&STOP, c)))
}

fn before(text: &str, i: usize) -> Option<char> {
    text[..i].chars().next_back()
}

fn after(text: &str, i: usize) -> Option<char> {
    text[i..].chars().next()
}

fn is_digit(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_ascii_digit())
}

fn is_zh_digit(c: Option<char>) -> bool {
    c.is_some_and(|c| ZH_DIGITS.contains(c))
}

/// The `n` characters before `i`, or as many as there are.
fn back(text: &str, i: usize, n: usize) -> &str {
    let from = text[..i].char_indices().rev().nth(n - 1);
    &text[from.map_or(0, |(at, _)| at)..i]
}

/// Where what is written before `i` ends, past the blanks.
fn written_to(text: &str, i: usize) -> usize {
    text[..i].trim_end().len()
}

/// What is written last before `i`, past the blanks.
fn last(text: &str, i: usize) -> Option<char> {
    before(text, written_to(text, i))
}

/// A number in digits or as 三, 十五 or 零五.
fn num(s: &str) -> u32 {
    if s.starts_with(|c: char| c.is_ascii_digit()) {
        return s.parse().unwrap_or(0);
    }
    let digit = |s: &str| {
        let last = s.chars().next_back();
        let at = last.and_then(|c| "零一二三四五六七八九".chars().position(|d| d == c));
        at.unwrap_or(0) as u32
    };
    match s.split_once('十') {
        _ if s == "两" => 2,
        Some(("", ones)) => 10 + digit(ones),
        Some((tens, ones)) => digit(tens) * 10 + digit(ones),
        None => digit(s),
    }
}

/// The day of the week `wd` still to come, today the first; the following week's if `next`. A week starts on Monday.
fn weekday(today: Date, wd: i32, next: bool) -> Date {
    if !next {
        return today.plus((wd - today.weekday()).rem_euclid(7));
    }
    let following = today.plus(7 - (today.weekday() - 1).rem_euclid(7));
    following.plus((wd - 1).rem_euclid(7))
}

/// Whether `date`, still to come, is of today's week: 本周一 on a Tuesday is over, and not the next one.
fn of_this_week(today: Date, date: Date) -> bool {
    date <= today.plus((7 - today.weekday()).rem_euclid(7))
}

/// The first of these days there is, and is not over by today.
fn soonest(today: Date, days: impl IntoIterator<Item = Option<Date>>) -> Option<Date> {
    days.into_iter().flatten().find(|d| *d >= today)
}

/// The `n`th of the month `more` months after today's.
fn nth_of(today: Date, more: i32, n: u32) -> Option<Date> {
    let (year, month, _) = today.month_start(more).date();
    Date::new(year, month, n)
}

/// A day written in a text and where it ends; `date` is none for one gone or that never is, or no one day, as 上周五, 2月30日, 下周 and
/// 周五到周日, the time with which is not today's either. With the part of the day it says, as 今晚 does, or the time, as 5分钟后 does;
/// and its number, where it is written by it.
#[derive(Clone, Copy, Debug, Default)]
struct Found {
    date: Option<Date>,
    to: usize,
    period: Option<Period>,
    minute: Option<u16>,
    n: Option<u32>,
    today: bool,
}

impl Found {
    fn on(date: Option<Date>, to: usize) -> Found {
        Found {
            date,
            to,
            ..Found::default()
        }
    }

    fn none(to: usize) -> Found {
        Found::on(None, to)
    }
}

/// How long something is: in months, days and minutes, and where it ends.
#[derive(Clone, Copy, Default)]
struct Long {
    months: i32,
    days: i32,
    minutes: i32,
    to: usize,
}

/// Minutes of each of its parts.
const MONTH: i32 = 43_200;
const WEEK: i32 = 10_080;
const HOUR: i32 = 60;

/// How long is written at `i`, as 3天后 or in 5 minutes: its parts added up, written from months down to minutes, as 1小时30分钟后. A
/// part written after one as long or shorter is a while of its own: the 2天后 of 复习1小时 2天后.
fn duration_at(text: &str, i: usize) -> Option<Long> {
    let prev = before(text, i);
    // Not the 十 of 九十分钟后, the 234 of 1234分钟后, the 5 of 1.5小时后, nor the 一天 of 第一天 or 第 1 天.
    let of_number = |c| ".．".contains(c) || is(&NUMBER, c);
    if prev.is_some_and(of_number) || is_zh_digit(prev) || last(text, i) == Some('第') {
        return None;
    }
    let mut long = Long::default();
    // How long each part is by the unit, which goes down part by part.
    let (mut j, mut unit) = (i, i32::MAX);
    while let Some(part) = at(&ZH_PART, text, j) {
        let [n, month, week, day, mins, half, half_month] =
            [1, 2, 3, 4, 5, 6, 7].map(|g| part.get(g));
        let each = if month.or(half_month).is_some() {
            MONTH
        } else if week.is_some() {
            WEEK
        } else if day.is_some() {
            i32::from(DAY)
        } else if mins.is_some() {
            1
        } else {
            HOUR
        };
        if each >= unit {
            break;
        }
        let count = n.map_or(0, |n| num(n) as i32);
        match each {
            _ if half_month.is_some() => long.days += 15,
            MONTH => long.months += count,
            WEEK => long.days += count * 7,
            1 => long.minutes += count,
            HOUR if n.is_none() => long.minutes += 30,
            HOUR => long.minutes += count * HOUR + if half.is_some() { 30 } else { 0 },
            _ => long.days += count,
        }
        (j, unit) = (part.to, each);
    }
    let any = |l: &Long| l.months > 0 || l.days > 0 || l.minutes > 0;
    if j > i {
        long.to = at(&ZH_LATER, text, j)?.to;
        return any(&long).then_some(long);
    }
    // Nor the in of check-in.
    if !apart(prev) || prev == Some('-') {
        return None;
    }
    let opening = at(&EN_IN, text, i)?.to;
    j = opening;
    let mut from = opening;
    while let Some(part) = at(&EN_PART, text, from) {
        let n = part.get(1);
        let of = |a: usize, b: usize| part.get(a).or(part.get(b)).is_some();
        let each = if of(2, 6) {
            MONTH
        } else if of(3, 7) {
            WEEK
        } else if of(4, 8) {
            i32::from(DAY)
        } else if part.get(5).is_some() {
            1
        } else {
            HOUR
        };
        if each >= unit {
            break;
        }
        let count = n.map_or(1, |n| num(n) as i32);
        match each {
            MONTH => long.months += count,
            WEEK => long.days += count * 7,
            1 => long.minutes += count,
            HOUR if part.get(9).is_some() => long.minutes += 30,
            HOUR => long.minutes += count * HOUR,
            _ => long.days += count,
        }
        (j, unit) = (part.to, each);
        from = past(&EN_AND, text, j);
    }
    // Nor what is part of a word, as the in a day of a day-long workshop.
    let next = after(text, j);
    let ends = apart(next) && next != Some('-') && at(&EN_ON, text, j).is_none();
    long.to = j;
    (j > opening && ends && any(&long)).then_some(long)
}

/// The day so long from now as is written at `i`, and the minute when it says minutes or hours. None for several, as 1天后、3天后, nor
/// with another day in it, as 两周后的周五.
fn later_at(text: &str, i: usize, now: Moment) -> Option<Found> {
    let d = duration_at(text, i)?;
    let mut to = d.to;
    while let Some(more) = at(&AND, text, to).and_then(|and| duration_at(text, and.to)) {
        to = more.to;
    }
    if to > d.to || found(&UP_TO, back(text, i, 12)) {
        return Some(Found::none(to));
    }
    let today = now.day;
    let end = today.month_end(d.months);
    let n = today.date().2.min(end.date().2);
    let day = end.month_start(0).plus(n as i32 - 1 + d.days);
    if d.minutes == 0 {
        if let Some(nth) = at(&NTH_IN_IT, text, to) {
            return Some(Found::none(nth.to));
        }
        return Some(match one_day_at(text, past(&IN_IT, text, to), today) {
            Some(other) => Found::on(other.date.filter(|o| *o == day), other.to),
            None => Found::on(Some(day), to),
        });
    }
    let minute = now.minute;
    let then = Moment { day, minute }.plus(d.minutes);
    Some(Found {
        minute: Some(then.minute),
        ..Found::on(Some(then.day), to)
    })
}

/// Whether a number at `i` is part of a date of another kind, as in 2025年12月底, or of a number in Chinese, as the 二月 of 十二月; or 第五号.
fn in_another(text: &str, i: usize) -> bool {
    let last = last(text, i);
    is_digit(last) || last.is_some_and(|c| "/年月第".contains(c)) || is_zh_digit(last)
}

/// The day of the week noted beside a day written up to `to`, where that ends, and whether in brackets.
fn week_note(text: &str, to: usize) -> Option<(i32, usize, bool)> {
    let m = at(&WEEK_NOTE, text, to)?;
    let wd = match (m.get(1).or(m.get(3)), m.get(2).or(m.get(4))) {
        (Some(zh), _) => zh_week(zh),
        (None, en) => en_week(en?),
    };
    Some((wd, m.to, text[to..m.to].contains(['（', '('])))
}

/// The `n`th that is `date`, written up to `to`, or past the day of the week noted beside it: another than it is on, it is of a year
/// gone by.
fn numbered(text: &str, to: usize, n: u32, date: Option<Date>) -> Found {
    let note = week_note(text, to);
    let fits = |d: &Date| note.is_none_or(|(wd, ..)| wd == d.weekday());
    Found {
        n: Some(n),
        ..Found::on(date.filter(fits), note.map_or(to, |(_, to, _)| to))
    }
}

/// The next `n`th of `month` there is, or that of `year`.
fn month_day(today: Date, month: u32, n: u32, year: Option<i32>) -> Option<Date> {
    let this = today.date().0;
    // 2月29日 is there again after as many as eight years.
    let years = year.map_or(this..=this + 8, |y| y..=y);
    soonest(today, years.map(|y| Date::new(y, month, n)))
}

fn is_word(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_ascii_alphanumeric() || "_./-".contains(c))
}

/// The date written with its month at `i`, perhaps with its year; `noted` beside a day, which is no part of it, and in words, not as 3/4.
fn date_at(text: &str, i: usize, today: Date, noted: bool) -> Option<Found> {
    let this = today.date().0;
    let read = |to, month, n, year| numbered(text, to, n, month_day(today, month, n, year));
    let prev = before(text, i);
    if !is_word(prev) {
        if let Some(full) = at(&FULL_DATE, text, i) {
            if let Some(year) = full.get(4) {
                let [month, n] = [6, 7].map(|g| num(full.text(g)));
                return Some(read(full.to, month, n, Some(num(year) as i32)));
            }
            let year = match full.text(1) {
                "今" => this,
                "明" => this + 1,
                "去" => this - 1,
                "前" => this - 2,
                year => num(year) as i32,
            };
            let [month, n] = [2, 3].map(|g| num(full.text(g)));
            return Some(read(full.to, month, n, Some(year)));
        }
    }
    if !noted && in_another(text, i) {
        return None;
    }
    if let Some(md) = at(&MONTH_DAY, text, i) {
        if !noted || text[i..md.to].contains('月') {
            let of = |a, b| num(md.get(a).or(md.get(b)).unwrap_or(""));
            return Some(read(md.to, of(1, 3), of(2, 4), None));
        }
    }
    if !apart(prev) {
        return None;
    }
    let en = at(&EN_MONTH_DAY, text, i)?;
    if !apart(after(text, en.to)) {
        return None;
    }
    let month_after = en.get(4);
    // Nor the 19 of 3.19, nor the word of “5 may do”.
    let of_number = prev.is_some_and(|c| "./:-".contains(c));
    if en.get(3).is_some() && (of_number || month_after == Some("may")) {
        return None;
    }
    let name = en.get(1).or(month_after)?.get(..3)?.to_lowercase();
    let month = "janfebmaraprmayjunjulaugsepoctnovdec".find(&name)? / 3 + 1;
    let n = en.get(2).or(en.get(3))?;
    let n = num(n.trim_end_matches(|c: char| c.is_ascii_alphabetic()));
    let year = en.get(5).map(|y| num(y) as i32);
    Some(read(en.to, month as u32, n, year))
}

/// The date noted in short beside the day written up to `to`, as in 周五 12.25, where it is one that `fits`; none where it goes on to
/// another.
fn short_note(text: &str, to: usize, today: Date, fits: impl Fn(Date) -> bool) -> Option<Found> {
    let m = at(&SHORT_NOTE, text, to)?;
    let of = |a, b| num(m.get(a).or(m.get(b)).unwrap_or(""));
    let n = of(2, 4);
    let date = month_day(today, of(1, 3), n, None).filter(|d| fits(*d))?;
    Some(match m.get(5) {
        Some(_) => Found::none(m.to),
        None => numbered(text, m.to, n, Some(date)),
    })
}

/// The date noted beside the day written up to `to`, as in 周五（12月25日）, and Fri, Jan 19; or only `bracketed`.
fn date_note(text: &str, to: usize, today: Date, bracketed: bool) -> Option<Found> {
    let open = at(if bracketed { &OPEN } else { &DATE_NOTE }, text, to)?;
    let date = date_at(text, open.to, today, true)?;
    let to = at(&NOTE_END, text, date.to).map_or(date.to, |m| m.to);
    Some(Found { to, ..date })
}

/// Today, tomorrow or the like, `date`, written up to `to`, and past the day of the week or the date noted beside it, 今天周三 or
/// 明天（12月24日）: none where that is another, as it was written on another day.
fn near_day(text: &str, to: usize, today: Date, date: Date, period: Option<Period>) -> Found {
    if let Some(short) = short_note(text, to, today, |d| d == date) {
        return Found { period, ..short };
    }
    let (date, to) = if let Some(noted) = date_note(text, to, today, true) {
        (noted.date.filter(|d| *d == date), noted.to)
    } else if let Some((wd, to, _)) = week_note(text, to) {
        ((wd == date.weekday()).then_some(date), to)
    } else {
        (Some(date), to)
    };
    Found {
        period,
        ..Found::on(date, to)
    }
}

/// What is no day to come, written up to `to`, and past what is noted beside it in brackets: 上周五（12月4日）.
fn no_day(text: &str, to: usize, today: Date) -> Found {
    let week = week_note(text, to).filter(|(.., bracketed)| *bracketed);
    let noted = date_note(text, to, today, true).map(|d| d.to);
    Found::none(noted.or(week.map(|(_, to, _)| to)).unwrap_or(to))
}

/// The day of the week `date`, written up to `to`, or the date noted beside it: in short, one of its next four, for 周五 9.30 is a time
/// in most of the year.
fn weekday_or(text: &str, to: usize, today: Date, date: Date) -> Found {
    let same = |d: Date| d.weekday() == date.weekday();
    if let Some(short) = short_note(text, to, today, |d| same(d) && d < today.plus(28)) {
        return short;
    }
    match date_note(text, to, today, false) {
        Some(noted) => Found {
            date: noted.date.filter(|d| same(*d)),
            ..noted
        },
        None => Found::on(Some(date), to),
    }
}

/// The day written at `i`, or several written together, as 周五到周日, 周一三五 and Jan 19 to 21.
fn day_at(text: &str, i: usize, today: Date) -> Option<Found> {
    let first = one_day_at(text, i, today)?;
    let Some(mut last) = next_day(text, first, today) else {
        return Some(first);
    };
    while let Some(next) = next_day(text, last, today) {
        last = next;
    }
    Some(Found::none(last.to))
}

/// The day joined to `first`, perhaps after its time.
fn next_day(text: &str, first: Found, today: Date) -> Option<Found> {
    let time = time_at(text, past(&JOIN, text, first.to), true, first.period, false);
    for to in [Some(first.to), time.map(|t| t.to)].into_iter().flatten() {
        let until = at(&UNTIL, text, to);
        let is_until = until.is_some();
        let next = until.or_else(|| at(&AND, text, to)).or_else(|| {
            let after_name = to == first.to && found(&EN_WEEK_END, back(text, to, 10));
            after_name.then(|| at(&EN_NEXT, text, to)).flatten()
        });
        let Some(next) = next else { continue };
        let says = &text[to..next.to];
        let in_words = says.contains(|c: char| c.is_ascii_alphabetic());
        // Jan 19 and 21 3pm, but Jan 19 and 30 people.
        let bare = is_until
            || says.contains(['/', '&'])
            || (in_words && at(&ENDS_LIST, text, next.to).is_some());
        let day =
            one_day_at(text, next.to, today).or_else(|| short_day(text, next.to, first.n, bare));
        if day.is_some() {
            return day;
        }
    }
    None
}

/// The day written at `i` by its number alone, after the `first` of several: the 27日 of 12月25日到27日, the Sun of Fri-Sun, or, `bare`, the
/// 21 of Jan 19 to 21, not the 3 of Friday - 3 people.
fn short_day(text: &str, i: usize, first: Option<u32>, bare: bool) -> Option<Found> {
    if time_at(text, i, true, None, false).is_some() {
        return None;
    }
    let m = at(&LAST_DAY, text, i)?;
    let n = m.get(1).map(num);
    if let (Some(n), None) = (n, m.get(2)) {
        if !(bare && first.is_some_and(|first| n > first) && apart(after(text, m.to))) {
            return None;
        }
    }
    let to = week_note(text, m.to).map_or(m.to, |(_, to, _)| to);
    Some(Found {
        n,
        ..Found::none(to)
    })
}

fn one_day_at(text: &str, i: usize, today: Date) -> Option<Found> {
    if let Some(zh) = at(&ZH_DAY, text, i) {
        let (n, period) = near(&text[i..zh.to]);
        let day = near_day(text, zh.to, today, today.plus(n), period);
        return Some(Found {
            today: n == 0,
            ..day
        });
    }
    if let Some(week) = at(&ZH_WEEK, text, i) {
        if let Some(more) = at(&MORE_WEEK, text, week.to) {
            return Some(Found::none(more.to));
        }
        let (which, wd) = (week.get(1), zh_week(week.text(2)));
        let date = weekday(today, wd, which == Some("下"));
        if matches!(which, Some("这" | "本")) && !of_this_week(today, date) {
            return Some(no_day(text, week.to, today));
        }
        return Some(weekday_or(text, week.to, today, date));
    }
    // Ours: NextTodo leaves it, as it may be either day.
    if let Some(end) = at(&ZH_WEEKEND, text, i) {
        let next = end.get(1).is_some_and(|w| w.starts_with('下'));
        let date = match today.weekday() {
            0 if !next => today,
            _ => weekday(today, 6, next),
        };
        return Some(Found::on(Some(date), end.to));
    }
    if let Some(date) = date_at(text, i, today, false) {
        return Some(date);
    }
    let last = last(text, i);
    let in_date = in_another(text, i);
    let of_another = in_date || last.is_some_and(|c| is(&OF_ANOTHER, c));
    if let Some(end) = end_at(text, i, today, in_date, of_another) {
        return Some(end);
    }
    if !last.is_some_and(|c| "上下每".contains(c)) {
        if let Some(m) = at(&OF_MONTH, text, i) {
            let n = num(m.text(2));
            let more = i32::from(m.text(1).starts_with('下'));
            let date = soonest(today, [nth_of(today, more, n)]);
            return Some(numbered(text, m.to, n, date));
        }
    }
    let other = at(&ZH_OTHER, text, i).or_else(|| {
        let whole = !is_word(before(text, i));
        whole.then(|| at(&ZH_DAYS_OF, text, i)).flatten()
    });
    if let Some(other) = other {
        return Some(no_day(text, other.to, today));
    }
    if let Some(named) = at(&ZH_NAMED, text, i).filter(|m| leads(text, m.to)) {
        return Some(no_day(text, named.to, today));
    }
    // Nor a size, 大一号; and 3日 is as well how long, but with a time and not as in 连续3日.
    if !in_date && !matches!(last, Some('大' | '小')) {
        if let Some(of) = at(&DAY_OF, text, i) {
            let n = num(of.text(1));
            let date = soonest(today, (0..12).map(|more| nth_of(today, more, n)));
            let day = numbered(text, of.to, n, date);
            let long = last.is_some_and(|c| "续近每前后".contains(c));
            let timed = || time_at(text, past(&JOIN, text, day.to), true, None, false).is_some();
            if of.get(2).is_none() || (!long && timed()) {
                return Some(day);
            }
        }
    }
    if !apart(before(text, i)) {
        return None;
    }
    let whole = |m: &Match| apart(after(text, m.to));
    if let Some(en) = at(&EN_DAY, text, i).filter(whole) {
        let word = en.get(1).map(str::to_lowercase);
        return Some(match word.as_deref() {
            Some("tomorrow") => near_day(text, en.to, today, today.plus(1), None),
            Some(word) => {
                let period = (word == "tonight").then_some(Period::Night);
                near_day(text, en.to, today, today, period)
            }
            None => {
                let next = en.get(2).is_some_and(|w| w.eq_ignore_ascii_case("next"));
                let date = weekday(today, en_week(en.text(3)), next);
                if en.get(2).is_some() && !next && !of_this_week(today, date) {
                    return Some(no_day(text, en.to, today));
                }
                weekday_or(text, en.to, today, date)
            }
        });
    }
    if let Some(other) = at(&EN_OTHER, text, i).filter(whole) {
        return Some(no_day(text, other.to, today));
    }
    let named = at(&EN_NAMED, text, i).filter(whole)?;
    let on = found(&EN_ON_IT, back(text, i, 4));
    (on || leads(text, named.to)).then(|| no_day(text, named.to, today))
}

/// Whether a time follows a day written up to `to`, or how often.
fn leads(text: &str, to: usize) -> bool {
    times_at(text, past(&JOIN, text, to), true, None) != Times::None
        || at(&EVERY, text, past(&ZH_SINCE, text, to)).is_some()
}

/// The end of a month or a year written at `i`, or the first day of the next, and where it ends; not where it is part of a date written
/// before, `in_date`, nor a bare 月底 or 年底 that is `another`'s.
fn end_at(text: &str, i: usize, today: Date, in_date: bool, another: bool) -> Option<Found> {
    let year = today.date().0;
    let last_of = |year: i32| Date::new(year, 12, 31);
    if let Some(m) = at(&ZH_MONTH_END, text, i) {
        let [n, which, start] = [1, 2, 3].map(|g| m.get(g));
        let next = which.is_some_and(|w| w.starts_with('下'));
        let of_another = match n {
            None => which.is_none() && another,
            Some(_) => in_date,
        };
        if of_another || (start.is_some() && !next) {
            return None;
        }
        let date = match n {
            _ if start.is_some() => today.month_start(1),
            None => today.month_end(i32::from(next)),
            Some(n) => {
                let end = |year| Some(Date::new(year, num(n), 1)?.month_end(0));
                // This year's, or next year's when it is gone.
                soonest(today, [end(year), end(year + 1)])?
            }
        };
        return Some(Found::on(Some(date), m.to));
    }
    if let Some(m) = at(&ZH_YEAR_END, text, i) {
        let (which, start) = (m.get(1), m.get(2).is_some());
        let next = which == Some("明");
        if (which.is_none() && another) || (start && !next) {
            return None;
        }
        let date = match start {
            true => Date::new(year + 1, 1, 1),
            false => last_of(year + i32::from(next)),
        };
        return Some(Found::on(date, m.to));
    }
    if !apart(before(text, i)) {
        return None;
    }
    let en = at(&EN_END, text, i).filter(|m| apart(after(text, m.to)))?;
    let next = i32::from(en.get(1).is_some());
    let date = match en.text(2).eq_ignore_ascii_case("month") {
        true => Some(today.month_end(next)),
        false => last_of(year + next),
    };
    Some(Found::on(date, en.to))
}

/// How sure a time is of its half of the day, where no part of the day is said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Either {
    /// 5点 may be of either, on any day.
    Any,
    /// Written as on a clock of 24 hours, or noon, as 9:30: only where it is said to be of today.
    Today,
}

/// A time of a day written up to `to`, in the part of the day `period`; of a span, the time it ends at, and that it `starts` at. `late`,
/// after the midnight its night goes past: of the day after the one it is said of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Timed {
    minute: u16,
    late: bool,
    to: usize,
    period: Option<Period>,
    starts: Option<u16>,
    either: Option<Either>,
}

impl Timed {
    fn new((minute, late): (u16, bool), to: usize) -> Timed {
        Timed {
            minute,
            late,
            to,
            period: None,
            starts: None,
            either: None,
        }
    }

    /// Of either half of the day, in the later one: 5点 as 17:00. None past the end of the day.
    fn after_noon(self) -> Option<Timed> {
        let later = |minute: u16| Some(clock(u32::from(minute / 60 + 12), minute % 60, None)?.0);
        let minute = later(self.minute)?;
        let starts = match self.starts {
            None => None,
            Some(starts) => Some(later(starts).filter(|s| *s < minute)?),
        };
        Some(Timed {
            minute,
            starts,
            ..self
        })
    }
}

/// The last minute of a day: 今晚12点 and 24:00, for what is due then to be that day's.
const LAST: u16 = DAY - 1;

/// `h:m`, in the part of the day `period`, and whether that is after midnight; none if it is no time of it.
fn clock(h: u32, m: u16, period: Option<Period>) -> Option<(u16, bool)> {
    let night = period.and_then(Period::night);
    let mut h = u16::try_from(h).ok().filter(|h| *h <= 24)?;
    if m == 0 && (h == 24 || (night.is_some() && h % 12 == 0)) {
        return Some((LAST, false));
    }
    let small = period == Some(Period::Small);
    if (night.is_some() || small) && h == 12 {
        h = 0;
    } else if (period == Some(Period::Pm) && (1..=11).contains(&h))
        || night.is_some_and(|n| (n..=11).contains(&h))
    {
        h += 12;
    } else if period == Some(Period::Noon) && h == 1 {
        h = 13;
    } else if (period == Some(Period::Noon) && h != 11 && h != 12)
        || (period == Some(Period::Am) && h > 12)
        || (small && h > 6)
    {
        return None;
    }
    (h <= 23 && m <= 59).then(|| (h * 60 + m, night.is_some_and(|n| h < n)))
}

/// `h:m` in the morning or, `pm`, after noon, 1 to 12: 12am and 1am tonight, `implied`, are after midnight.
fn english(h: u32, m: u16, pm: bool, implied: Option<Period>) -> Option<(u16, bool)> {
    let night = implied == Some(Period::Night) && !pm && h % 12 < 5;
    clock(
        h % 12 + if pm { 12 } else { 0 },
        m,
        night.then_some(Period::Night),
    )
}

/// Whether 14.20, written from `i` to `to` with no day nor part of it before, is a time: past noon, or past 31 minutes as 9.45 is, for
/// 9.30 and 12.25 may be dates, and beside Chinese, for 23.12 may be one in English.
fn alone(text: &str, i: usize, to: usize) -> bool {
    let before = back(text, i, 20).trim_end();
    let Some((h, m)) = text[i..to].split_once('.') else {
        return false;
    };
    let (h, m) = (num(h), num(m));
    let han = |s: &str| s.chars().any(|c| is(&HAN, c));
    let after: String = text[to..].chars().take(20).collect();
    (h > 12 || (h > 0 && m > 31)) && (han(before) || han(&after)) && !found(&NO_TIME, before)
}

/// The time written at `i`, after a day if `dated`, in the part of the day `implied` if it does not say, and where it ends, and the part of
/// the day it is in; a whole hour in Chinese, as 三点, only after a day or a part of it, or `spanning`, in a span.
fn time_at(
    text: &str,
    i: usize,
    dated: bool,
    implied: Option<Period>,
    spanning: bool,
) -> Option<Timed> {
    let p = at(&PERIOD, text, i);
    let says = p.as_ref().map_or(implied, |p| Period::of(p.text(1)));
    // 今晚凌晨2点 is of the night too.
    let period = match (says, implied) {
        (Some(Period::Small), Some(Period::Night)) => Some(Period::Dead),
        _ => says,
    };
    let (j, said) = (p.as_ref().map_or(i, |p| p.to), p.is_some());
    // Not the 3 of 13 点 or 十三点, nor of 中午3点, which is no time, nor a point made. The 五 of 周五 before it is the day's, as the 晚上 of
    // 今晚上 is.
    let prev = before(text, j);
    let k = written_to(text, j);
    let part_before = Period::of(back(text, k, 2)).is_some() && k >= 6;
    if prev.is_some_and(|c| c.is_ascii_alphabetic() || is(&NUMBER, c))
        || (!dated && is_zh_digit(prev))
        || (period.is_none() && part_before)
        || found(&POINTS, back(text, k, 12))
    {
        return None;
    }
    if let Some(en) = at(&EN_TIME, text, j).filter(|m| {
        let next = after(text, m.to);
        apart(next) || next.is_some_and(|c| is(&HAN, c))
    }) {
        let h = num(en.text(1));
        if !(1..=12).contains(&h) {
            return None;
        }
        let m = en.get(2).map_or(0, num) as u16;
        let time = english(h, m, en.text(3).eq_ignore_ascii_case("p"), implied)?;
        return Some(Timed::new(time, en.to));
    }
    if let Some(short) = spanning.then(|| at(&EN_SHORT, text, j)).flatten() {
        let h = num(short.text(1));
        let of = |g: usize| short.get(g).map_or(0, num);
        let minutes = |h, m| of(h) % 12 * 60 + of(m);
        // Of the same half of the day as its end, or, that being no later, of the other: 11-1pm.
        let is_pm = short.text(5).eq_ignore_ascii_case("p");
        let pm = is_pm == (minutes(1, 2) < minutes(3, 4));
        if !(1..=12).contains(&h) {
            return None;
        }
        return Some(Timed::new(english(h, of(2) as u16, pm, implied)?, short.to));
    }
    let zh =
        at(&ZH_TIME, text, j).or_else(|| spanning.then(|| at(&ZH_SHORT, text, j)).flatten())?;
    let next = after(text, zh.to);
    // 8点一起出发 and 八点三个人 go on with another word, and 8点三 with a part of the hour that is none.
    let counts = zh.get(4).is_none() && at(&NO_MINUTES, text, zh.to).is_some();
    if matches!(next, Some(':' | '：')) || ((is_digit(next) || is_zh_digit(next)) && !counts) {
        return None;
    }
    let h = zh.text(1);
    let [colon, dot, oclock, quarter, mins, mm] = [2, 3, 4, 5, 6, 7].map(|g| zh.get(g));
    let bare = !said && !dated;
    if dot.is_some() && (at(&AMOUNT, text, zh.to).is_some() || (bare && !alone(text, j, zh.to))) {
        return None;
    }
    // 三点 alone is more often 三点建议, 一点 有一点: a whole hour in Chinese is a time after a day or a part of it, and not 一点点 or
    // 一点儿 even then.
    let given = colon.or(dot).or(oclock).or(quarter).or(mins).or(mm);
    let whole = !h.starts_with(|c: char| c.is_ascii_digit())
        && colon.or(oclock).or(quarter).or(mins).or(mm).is_none();
    if whole && ((bare && !spanning) || matches!(next, Some('点' | '儿'))) {
        return None;
    }
    let hour = num(h);
    let m = match quarter {
        Some("半") => 30,
        Some("一刻") => 15,
        Some(_) => 45,
        None => given.filter(|_| oclock.is_none()).map_or(0, num) as u16,
    };
    let time = clock(hour, m, period)?;
    let pointed = colon.or(dot).is_some();
    let either = match hour {
        _ if period.is_some() || h.starts_with(['0', '零']) => None,
        12 => Some(Either::Today),
        7..=11 if pointed => Some(Either::Today),
        1..=11 => Some(Either::Any),
        _ => None,
    };
    Some(Timed {
        period,
        either,
        ..Timed::new(time, zh.to)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Times {
    None,
    /// A span that is none, up to there: nothing of it is a time.
    Odd(usize),
    At(Timed),
}

/// The time written at `i`, as [`time_at`] reads it, or the span, the second of its times in the part of the day the first says, as
/// 下午3点到4点 is: the time it ends at, and that it starts at. None of either in one that ends no later than it starts, crossing midnight
/// perhaps, which is read as nothing at all.
fn times_at(text: &str, i: usize, dated: bool, implied: Option<Period>) -> Times {
    let pair = time_at(text, i, dated, implied, true).and_then(|a| {
        let until = at(&UNTIL, text, a.to)?;
        // After midnight, the morning comes next.
        let part = match a.late {
            true => Some(Period::Am),
            false => a.period.or(implied),
        };
        Some((a, time_at(text, until.to, true, part, true)?))
    });
    let Some((mut a, b)) = pair else {
        return time_at(text, i, dated, implied, false).map_or(Times::None, Times::At);
    };
    // One from midnight on is of the day after too, as 今晚12点到2点.
    if b.late && a.minute == LAST {
        (a.minute, a.late) = (0, true);
    }
    if b.minute <= a.minute || (b.late && !a.late) {
        return Times::Odd(b.to);
    }
    let either = match (a.either, b.either) {
        (Some(Either::Any), b) => b,
        (Some(Either::Today), Some(_)) => a.either,
        _ => None,
    };
    Times::At(Timed {
        starts: Some(a.minute),
        late: a.late,
        period: a.period,
        either,
        ..b
    })
}

/// Sat and Sun after every: by themselves they are words of their own.
fn repeated_day(text: &str, i: usize, today: Date) -> Option<Found> {
    let m = at(&EN_SHORT_DAY, text, i)?;
    let date = weekday(today, en_week(m.text(1)), false);
    Some(weekday_or(text, m.to, today, date))
}

/// A time written at `i` that goes on to another day's, as 22:00到次日6:00 does: of no one day.
fn overnight(text: &str, i: usize, today: Date) -> Option<Found> {
    let time = time_at(text, i, false, None, false)?;
    let until = at(&UNTIL, text, time.to)?;
    let day = one_day_at(text, until.to, today)?;
    Some(Found { date: None, ..day })
}

/// The first day or time written in `text`, as it is said at `now`.
pub fn find(text: &str, now: Moment) -> Option<Written> {
    let today = now.day;
    let mut i = 0;
    while let Some(c) = after(text, i) {
        // Nothing written starts with a space; looked past at once, as runs of them would each be looked back over.
        if c.is_whitespace() {
            i += c.len_utf8();
            continue;
        }
        match read_at(text, i, now, today) {
            Read::Nothing => i += c.len_utf8(),
            Read::Past(to) => i = to.max(i + c.len_utf8()),
            Read::Due(written) => return Some(written),
        }
    }
    None
}

enum Read {
    Nothing,
    /// What is no time to go by, up to there.
    Past(usize),
    Due(Written),
}

fn read_at(text: &str, i: usize, now: Moment, today: Date) -> Read {
    // What comes again and again is read for the first time it does: 每周五 as 周五, 每天 9:00 as 9:00.
    let every = at(&EVERY, text, i);
    let start = every.as_ref().map_or(i, |m| m.to);
    let d = later_at(text, start, now)
        .or_else(|| day_at(text, start, today))
        .or_else(|| {
            every
                .as_ref()
                .and_then(|_| repeated_day(text, start, today))
        })
        .or_else(|| overnight(text, start, today));
    let j = match (d, &every) {
        (Some(d), _) => past(&JOIN, text, d.to),
        // As in every day at 9am.
        (None, Some(_)) => past(&JOIN, text, start),
        (None, None) => start,
    };
    // None follows one to the minute.
    let read = match d {
        Some(d) if d.minute.is_some() => Times::None,
        // 每天八点 is as well of a day as 今天八点 is, but 每天一点进步 is no time.
        d => {
            let whole = every.is_some() && is_zh_digit(after(text, j));
            let dated = d.is_some() || (whole && !text[j..].starts_with("一点"));
            times_at(text, j, dated, d.and_then(|d| d.period))
        }
    };
    let on = match (d, read) {
        (None, Times::At(read)) => at(&ON, text, read.to)
            .filter(|m| after(text, m.to).is_some_and(|c| c.is_ascii_alphanumeric()))
            .and_then(|m| day_at(text, m.to, today)),
        _ => None,
    };
    let said = d.or(on);
    // In the part of the day said after it, as in 1am tonight.
    let read = match on.and_then(|on| on.period) {
        Some(period) => times_at(text, j, true, Some(period)),
        None => read,
    };
    let written = match read {
        Times::None => None,
        Times::Odd(to) => return Read::Past(to),
        Times::At(t) => Some(t),
    };
    if said.is_none() && written.is_none() {
        // 每天从明年开始晚上9点: that time is none of today either.
        if let Some(m) = every.and_then(|_| at(&FROM_OTHER, text, start)) {
            if day_at(text, start + m.text(1).len(), today).is_none() {
                return Read::Past(match times_at(text, m.to, true, None) {
                    Times::At(t) => t.to,
                    _ => m.to,
                });
            }
        }
        return Read::Nothing;
    }
    // A span once it is over: 3点到5点 at four is the one going on.
    let gone = |t: &Timed| t.minute <= now.minute;
    // Of today and of no part of it, the later one, once the first has gone by: 今天5点 at three in the afternoon is 17:00. So is 5点 alone,
    // unless that is gone too: tomorrow's then.
    let of_today = |t: &Timed| match said {
        Some(said) => said.date == Some(today) && t.either.is_some(),
        None => t.either == Some(Either::Any),
    };
    let evening = written
        .filter(|t| every.is_none() && of_today(t) && gone(t))
        .and_then(Timed::after_noon)
        .filter(|t| said.is_some() || !gone(t));
    let t = evening.or(written);
    let date = match said {
        // With no day to come, all of it is passed over: its time is none of today.
        Some(Found { date: None, to, .. }) => {
            let to = to.max(t.map_or(0, |t| t.to));
            // Nor is how often within those days or from then on, as in 12月30日到31日每天9点 and 从下个月开始每天.
            let since = at(&ZH_SINCE, text, to);
            let begins = since.as_ref().is_some_and(|m| m.get(1).is_some());
            let j = since.map_or(to, |m| m.to);
            let each = at(&EVERY, text, j);
            let then = each.as_ref().map_or(j, |e| past(&JOIN, text, e.to));
            let time = match each.is_some() || begins {
                true => times_at(text, then, true, None),
                false => Times::None,
            };
            return Read::Past(match (time, each) {
                (Times::At(t), _) => t.to,
                (Times::Odd(to), _) => to,
                (Times::None, Some(each)) => each.to,
                (Times::None, None) => to,
            });
        }
        Some(Found {
            date: Some(date), ..
        }) => date,
        None if t.is_some_and(|t| gone(&t)) => today.plus(1),
        None => today,
    };
    let passed = t.is_some_and(|t| gone(&t));
    // The small hours of the night of `said` are of the day after, unless they are still to come today, as are those of 今天凌晨 once gone.
    let late = t.zip(said).is_some_and(|(t, said)| match passed {
        true => t.late || (said.today && t.period == Some(Period::Small)),
        false => t.late && date > today,
    });
    let mut day = date.plus(i32::from(late));
    // The first time gone by today, the next: that of a day of the week.
    if every.is_some() && passed && day == today {
        // 周末 on a Sunday is that day, and the next one begins on Saturday.
        let sunday = today.weekday() == 0 && at(&ZH_WEEKEND, text, start).is_some();
        day = day.plus(if sunday { 6 } else { 7 });
    }
    // In English with the word that leads to it.
    let mut from = i;
    if c_ascii(text, i) {
        let lead = first(&LEAD, back(text, i, 12));
        from -= lead.map_or(0, |m| m.len());
    }
    let ends = [on.map(|o| o.to), t.map(|t| t.to), d.map(|d| d.to)];
    let mut to = ends.into_iter().flatten().next().unwrap_or(start);
    // And what goes with it: 周五前, 明天的, 从明天开始.
    for more in [&ZH_BEFORE, &ZH_OF] {
        to = at(more, text, to).map_or(to, |m| m.to);
    }
    if let Some(starts) = first(&SINCE_LEAD, back(text, i, 14)) {
        if let Some(since) = at(&ZH_SINCE, text, to).filter(|m| m.get(1).is_some()) {
            (from, to) = (i - starts.len(), since.to);
        }
    }
    Read::Due(Written {
        from,
        to,
        day,
        minute: t.map(|t| t.minute).or(d.and_then(|d| d.minute)),
        starts: t.and_then(|t| t.starts),
        repeats: every.is_some(),
    })
}

fn c_ascii(text: &str, i: usize) -> bool {
    after(text, i).is_some_and(|c| c.is_ascii_alphanumeric())
}

/// What sets apart what is written in a line, as 早上 in 早上，买菜.
const SEPARATORS: [char; 8] = [',', '，', '、', ';', '；', ':', '：', '。'];

/// The text without what is written there, nor the blanks before it, or at the start those after it; and at the start or the end the
/// marks setting it apart, one of two between. The rest of the text is where it was.
pub fn without(text: &str, written: &Written) -> String {
    let apart = |c: char| c.is_whitespace() || SEPARATORS.contains(&c);
    let before = text[..written.from].trim_end();
    let mut after = &text[written.to..];
    if before.is_empty() {
        return after.trim_start_matches(apart).into();
    }
    if before.ends_with(SEPARATORS) {
        let rest = after.trim_start();
        if rest.starts_with(SEPARATORS) {
            after = rest.trim_start_matches(SEPARATORS);
        }
    }
    if after.trim().is_empty() {
        return before.trim_end_matches(apart).into();
    }
    format!("{before}{after}")
}
