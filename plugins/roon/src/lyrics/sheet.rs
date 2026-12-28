//! The words of a song with their times, whichever site has them, and what two sites have made into one.

use super::{line, LINES, LONG};
use crate::chinese::simplified;

use ft_plugin_guest::core::blocks::MAX_SUNG;
use ft_plugin_guest::core::strip::MAX_LENGTH;

/// Who has them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Site {
    Amll,
    #[default]
    Lrclib,
}

impl Site {
    pub fn name(self) -> &'static str {
        match self {
            Site::Amll => "AMLL",
            Site::Lrclib => "lrclib.net",
        }
    }
}

/// Who says what they mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Meant {
    Amll,
    Claude,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Verse {
    /// The milliseconds from the song's start.
    pub at: u32,
    pub text: String,
    /// So many milliseconds after that, so many of its characters are sung. Empty when nobody wrote that down.
    pub sung: Vec<(u32, u16)>,
    /// What it means in Chinese, or nothing.
    pub under: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sheet {
    pub verses: Vec<Verse>,
    pub from: Site,
    pub meant: Option<Meant>,
}

impl Verse {
    /// How many of its characters are sung so many milliseconds after its time, evenly from mark to mark. None when nobody
    /// wrote that down.
    pub fn letters(&self, gone: u32) -> Option<f32> {
        let last = self.sung.last()?;
        let next = self.sung.partition_point(|m| m.0 <= gone);
        let Some(to) = self.sung.get(next) else {
            return Some(last.1.into());
        };
        let Some(from) = next.checked_sub(1).map(|n| self.sung[n]) else {
            return Some(0.);
        };
        let part = (gone - from.0) as f32 / (to.0 - from.0) as f32;
        Some(f32::from(from.1) + f32::from(to.1 - from.1) * part)
    }
}

impl From<Vec<(u32, String)>> for Sheet {
    fn from(lines: Vec<(u32, String)>) -> Sheet {
        let verse = |(at, text)| Verse {
            at,
            text,
            ..Verse::default()
        };
        Sheet {
            verses: lines.into_iter().map(verse).collect(),
            ..Sheet::default()
        }
    }
}

/// By how much two sites may differ and still mean the same moment, and by how much their lines may differ among each other
/// for the one to be the other a little later.
const SAME: i64 = 700;
const APART: i64 = 400;
/// Where one has a line, the other has one no further from it, in milliseconds.
const NEARBY: i64 = 8_000;

impl Sheet {
    /// In the order of their times, and no more than the strip takes.
    pub fn new(mut verses: Vec<Verse>, from: Site) -> Sheet {
        verses.retain(|v| v.at <= MAX_LENGTH);
        verses.sort_by_key(|v| v.at);
        verses.truncate(LINES);
        let mut marks = 0;
        for verse in &mut verses {
            marks += verse.sung.len();
            if marks > MAX_SUNG {
                verse.sung.clear();
            }
        }
        let meant = verses.iter().any(|v| !v.under.is_empty());
        Sheet {
            verses,
            from,
            meant: meant.then_some(Meant::Amll),
        }
    }

    /// It is known when each word is sung, of most lines.
    pub fn is_by_word(&self) -> bool {
        let lines = self.verses.iter().filter(|v| !v.text.is_empty());
        let known = lines.clone().filter(|v| !v.sung.is_empty()).count();
        known > 0 && known * 2 >= lines.count()
    }

    /// Nobody who reads Chinese has to be told what it means.
    pub fn is_chinese(&self) -> bool {
        let (mut chinese, mut other) = (0, 0);
        for letter in self.verses.iter().flat_map(|v| v.text.chars()) {
            match letter {
                '\u{3040}'..='\u{30ff}' | '\u{ac00}'..='\u{d7af}' => other += 4,
                '\u{4e00}'..='\u{9fff}' | '\u{3400}'..='\u{4dbf}' => chinese += 4,
                c if c.is_alphabetic() => other += 1,
                _ => {}
            }
        }
        chinese > other || other == 0
    }

    /// The lines both have, as where each is in either.
    fn shared(&self, other: &Sheet) -> Vec<(usize, usize)> {
        let theirs: Vec<String> = other.verses.iter().map(|v| plain(&v.text)).collect();
        let mut next = 0;
        let mut shared = Vec::new();
        for (n, verse) in self.verses.iter().enumerate() {
            let own = plain(&verse.text);
            if own.is_empty() {
                continue;
            }
            // A line one has more is not to take all after it along.
            let near = theirs.iter().enumerate().skip(next).take(12);
            if let Some((m, _)) = near.into_iter().find(|(_, their)| **their == own) {
                shared.push((n, m));
                next = m + 1;
            }
        }
        shared
    }

    /// How much later the other has the same words, and whether that is so of all of them. None when they are not the same.
    fn later(&self, other: &Sheet, shared: &[(usize, usize)]) -> Option<(i64, bool)> {
        let lines = |s: &Sheet| s.verses.iter().filter(|v| !v.text.is_empty()).count();
        if shared.len() < 3 || shared.len() * 2 < lines(self).min(lines(other)) {
            return None;
        }
        let at = |s: &Sheet, n: usize| i64::from(s.verses[n].at);
        let mut by: Vec<i64> = shared
            .iter()
            .map(|(n, m)| at(other, *m) - at(self, *n))
            .collect();
        by.sort_unstable();
        let middle = by[by.len() / 2];
        let mut off: Vec<i64> = by.iter().map(|b| (b - middle).abs()).collect();
        off.sort_unstable();
        Some((middle, off[off.len() * 3 / 4] <= APART))
    }

    /// The other, which has the same words so much later, has something nearly wherever this has: it can stand in its place.
    /// It has at least half as many lines: one may have each in two languages.
    fn is_all_in(&self, other: &Sheet, later: i64) -> bool {
        let lines = |s: &Sheet| -> Vec<i64> {
            let lines = s.verses.iter().filter(|v| !v.text.is_empty());
            lines.map(|v| v.at.into()).collect()
        };
        let (own, their) = (lines(self), lines(other));
        let near = |at: &&i64| their.iter().any(|t| (t - later - **at).abs() <= NEARBY);
        their.len() * 2 >= own.len() && own.iter().filter(near).count() * 10 >= own.len() * 8
    }

    /// The other has the same words at the same time.
    pub fn agrees(&self, other: &Sheet) -> bool {
        let later = self.later(other, &self.shared(other));
        later.is_some_and(|(by, all)| all && by.abs() <= SAME && self.is_all_in(other, by))
    }

    fn moved(mut self, by: i64) -> Sheet {
        for verse in &mut self.verses {
            verse.at = (i64::from(verse.at) - by).clamp(0, MAX_LENGTH.into()) as u32;
        }
        self
    }

    /// With what the lines both have mean there.
    pub fn meaning(mut self, other: &Sheet) -> Sheet {
        for (n, m) in self.shared(other) {
            self.verses[n].under = other.verses[m].under.clone();
        }
        let meant = self.verses.iter().any(|v| !v.under.is_empty());
        self.meant = other.meant.filter(|_| meant);
        self
    }

    /// Of these, whose times are right, and of what AMLL has, the better.
    pub fn with(self, amll: Sheet) -> Sheet {
        let shared = self.shared(&amll);
        let as_exact = amll.is_by_word() || !self.is_by_word();
        let better = |by| as_exact && self.is_all_in(&amll, by);
        match self.later(&amll, &shared) {
            Some((by, true)) if better(by) => match by.abs() <= SAME {
                true => amll,
                false => amll.moved(by),
            },
            // Another recording or only some of it, but the same words.
            Some(_) => self.meaning(&amll),
            None => self,
        }
    }
}

/// Only its letters, in one script and one case: sites differ in the rest.
pub fn plain(text: &str) -> String {
    let small = text.to_lowercase();
    simplified(&small)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// A line made of its pieces, each with when it is sung.
#[derive(Default)]
pub struct Pieces(Vec<(String, Option<(u32, u32)>)>);

impl Pieces {
    pub fn add(&mut self, text: &str, sung: Option<(u32, u32)>) {
        self.0.push((text.into(), sung));
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|p| p.0.trim().is_empty())
    }

    /// The last piece without a time is sung then, or for longer.
    pub fn time_last(&mut self, from: u32, to: u32) {
        if let Some((text, sung)) = self.0.last_mut() {
            if !text.trim().is_empty() {
                *sung = Some((sung.map_or(from, |s| s.0), to));
            }
        }
    }

    /// All of it is sung then, if nothing is known of its pieces.
    pub fn time_all(&mut self, from: u32, to: u32) {
        if self.0.iter().all(|p| p.1.is_none()) {
            let text = self.0.drain(..).map(|p| p.0).collect();
            self.0.push((text, Some((from, to))));
        }
    }

    pub fn join(&mut self, other: Pieces) {
        if !other.is_empty() {
            if !self.is_empty() {
                self.add(" ", None);
            }
            self.0.extend(other.0);
        }
    }

    /// With the times from `at` on.
    pub fn verse(self, at: u32) -> Verse {
        let mut text = String::new();
        let mut count = 0u16;
        let mut sung: Vec<(u32, u16)> = Vec::new();
        for (piece, time) in self.0 {
            let before = count;
            for letter in piece.chars() {
                // One blank is enough, and none before the first letter.
                let blank = letter.is_whitespace();
                if letter.is_control() && !blank
                    || blank && (text.is_empty() || text.ends_with(' '))
                {
                    continue;
                }
                if usize::from(count) < LONG {
                    text.push(if blank { ' ' } else { letter });
                    count += 1;
                }
            }
            if let Some((from, to)) = time.filter(|_| count > before) {
                let last = sung.last().map_or(0, |m| m.0);
                let from = from.saturating_sub(at).clamp(last, MAX_LENGTH);
                let to = to.saturating_sub(at).clamp(from, MAX_LENGTH);
                for mark in [(from, before), (to, count)] {
                    if sung.last() != Some(&mark) {
                        sung.push(mark);
                    }
                }
            }
        }
        if text.ends_with(' ') {
            text.pop();
            count -= 1;
        }
        sung.iter_mut().for_each(|m| m.1 = m.1.min(count));
        // One mark for the whole line tells nothing that the line's own time does not.
        if sung.windows(2).filter(|w| w[0].1 < w[1].1).count() < 2 && count > 1 {
            sung.clear();
        }
        // What has no time of its own at the end is sung with the last that has one.
        if let Some(last) = sung.last_mut() {
            last.1 = count;
        }
        Verse {
            at,
            text,
            sung,
            under: String::new(),
        }
    }
}

/// A rest of so many milliseconds is told as one.
const REST: u32 = 6_000;

/// The verses with a blank one where nothing is sung for a while. Each comes with its end.
pub fn with_rests(verses: Vec<(Verse, u32)>) -> Vec<Verse> {
    let mut out: Vec<Verse> = Vec::with_capacity(verses.len());
    let mut over = None;
    for (verse, end) in verses {
        if let Some(over) = over.filter(|o| verse.at.saturating_sub(*o) >= REST) {
            out.push(Verse {
                at: over,
                ..Verse::default()
            });
        }
        over = Some(over.unwrap_or(0).max(end).max(verse.at));
        out.push(verse);
    }
    if let Some(at) = over.filter(|_| !out.is_empty()) {
        out.push(Verse {
            at,
            ..Verse::default()
        });
    }
    out
}

/// What a line means, cleaned as the line is; nothing where it says the same.
pub fn under(text: &str, of: &str) -> String {
    let under = line(text);
    if plain(&under) == plain(of) {
        return String::new();
    }
    under
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(lines: &[(u32, &str)]) -> Sheet {
        let lines: Vec<_> = lines.iter().map(|l| (l.0, l.1.to_string())).collect();
        lines.into()
    }

    fn meant(lines: &[(u32, &str)]) -> Sheet {
        let mut verses = sheet(lines).verses;
        for verse in &mut verses {
            verse.under = format!("译{}", verse.text);
        }
        Sheet::new(verses, Site::Amll)
    }

    const OWN: [(u32, &str); 4] = [
        (1_000, "One, two"),
        (3_000, "Three"),
        (5_000, ""),
        (9_000, "four"),
    ];

    #[test]
    fn a_line_is_made_of_its_words() {
        let mut words = Pieces::default();
        words.add(" we ", Some((1_100, 1_400)));
        words.add(" ", None);
        words.add("go", Some((1_500, 1_900)));
        let mut behind = Pieces::default();
        behind.add("(go)", Some((1_700, 2_400)));
        words.join(behind);
        let verse = words.verse(1_000);
        assert_eq!(verse.text, "we go (go)");
        assert_eq!(
            verse.sung,
            [
                (100, 0),
                (400, 3),
                (500, 3),
                (900, 5),
                (900, 6),
                (1_400, 10)
            ]
        );
        let letters = [0, 100, 250, 450, 700, 1_400, 9_000].map(|gone| verse.letters(gone));
        assert_eq!(letters, [0., 0., 1.5, 3., 4., 10., 10.].map(Some));
        assert_eq!(Verse::default().letters(5), None);
        let mut whole = Pieces::default();
        whole.add("all of it", Some((0, 900)));
        assert_eq!(
            whole.verse(0).sung,
            [],
            "that is no more than the line's time"
        );
        let mut long = Pieces::default();
        (0..LONG as u32 + 9).for_each(|n| long.add("长", Some((n * 10, n * 10 + 10))));
        let long = long.verse(0);
        assert_eq!(
            (long.text.chars().count(), long.sung.last().unwrap().1),
            (LONG, LONG as u16)
        );
    }

    #[test]
    fn a_rest_is_told() {
        let verse = |at, end| {
            (
                Verse {
                    at,
                    text: "一".into(),
                    ..Verse::default()
                },
                end,
            )
        };
        let all = with_rests(vec![
            verse(1_000, 2_000),
            verse(4_000, 5_000),
            verse(20_000, 21_000),
        ]);
        let all: Vec<_> = all.iter().map(|v| (v.at, v.text.as_str())).collect();
        assert_eq!(
            all,
            [
                (1_000, "一"),
                (4_000, "一"),
                (5_000, ""),
                (20_000, "一"),
                (21_000, "")
            ]
        );
        assert!(with_rests(vec![]).is_empty());
    }

    #[test]
    fn what_amll_has_is_taken_when_it_is_the_same_recording() {
        let there = meant(&[(1_300, "one two"), (3_200, "THREE"), (9_100, "Four")]);
        assert!(sheet(&OWN).agrees(&there));
        assert_eq!(sheet(&OWN).with(there.clone()), there);
        // The same with a longer beginning.
        let late = meant(&[(4_300, "one two"), (6_300, "three"), (12_300, "four")]);
        let moved = sheet(&OWN).with(late.clone());
        assert_eq!(
            moved.verses.iter().map(|v| v.at).collect::<Vec<_>>(),
            [1_000, 3_000, 9_000]
        );
        assert!(!sheet(&OWN).agrees(&late));
        // Another tempo: only what it means.
        let slow = meant(&[(1_000, "one two"), (8_000, "three"), (19_000, "four")]);
        let own = sheet(&OWN).with(slow);
        assert_eq!((own.from, own.meant), (Site::Lrclib, Some(Meant::Amll)));
        assert_eq!(
            own.verses
                .iter()
                .map(|v| (v.at, v.under.as_str()))
                .collect::<Vec<_>>(),
            [
                (1_000, "译one two"),
                (3_000, "译three"),
                (5_000, ""),
                (9_000, "译four")
            ]
        );
        // Only a part of it, and one that does not know when each word is sung.
        let mut long = OWN.to_vec();
        let more = [
            "and more of it",
            "that nobody wrote down there",
            "until the song is over",
        ];
        long.extend(
            more.into_iter()
                .zip([30_000, 40_000, 50_000])
                .map(|(l, at)| (at, l)),
        );
        let long = sheet(&long);
        assert!(!long.agrees(&there));
        let own = long.clone().with(there.clone());
        assert_eq!(
            (own.from, own.verses.len(), own.verses[0].under.as_str()),
            (Site::Lrclib, 7, "译one two")
        );
        // Three of sixty are not the song, nor are some that are spread over all of it.
        let all: Vec<_> = (0..60).map(|n| (n * 3_000, format!("line {n}"))).collect();
        let some = |step| -> Sheet { all.iter().step_by(step).cloned().collect::<Vec<_>>().into() };
        let song = Sheet::from(all.clone());
        let first = Sheet::from(all[..3].to_vec());
        for few in [first, some(3), some(5)] {
            assert!(!song.agrees(&few));
            assert_eq!(song.clone().with(few).verses.len(), 60);
        }
        assert!(song.agrees(&some(2)) && song.agrees(&song));
        // One that has each line in two languages.
        let two = OWN
            .iter()
            .filter(|l| !l.1.is_empty())
            .flat_map(|l| [*l, (l.0, "in another language")]);
        let two: Vec<_> = two.collect();
        assert_eq!(sheet(&two).with(there.clone()), there);
        let mut known = sheet(&OWN);
        known
            .verses
            .iter_mut()
            .for_each(|v| v.sung = vec![(0, 0), (500, 2)]);
        let own = known.with(there.clone());
        assert!(own.is_by_word() && own.from == Site::Lrclib && own.meant == Some(Meant::Amll));
        // Another text.
        let other = meant(&[(1_000, "a"), (2_000, "b"), (3_000, "c")]);
        assert_eq!(sheet(&OWN).with(other), sheet(&OWN));
    }

    #[test]
    fn chinese_words_need_no_other() {
        assert!(sheet(&[(0, "月光落在木头的栈桥 yeah")]).is_chinese());
        for other in ["灯りを数える", "불빛을 세다", "We count the lights 月"] {
            assert!(!sheet(&[(0, other)]).is_chinese(), "{other}");
        }
        assert_eq!(
            (under(" 我们 ", "我們"), under("我们", "we")),
            (String::new(), "我们".into())
        );
    }
}
