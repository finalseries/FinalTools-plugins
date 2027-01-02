//! What is new, as the store's large cards tell it: a plug-in that is new or a feature that is, with its picture and, for
//! a feature, what it changed and how to use it. A plug-in's own is `news` of its page, those of FinalTools itself are
//! `news` of `index.json`, and `collections` there are the plug-ins that go together. All of it is for reading alone,
//! so what is off its shape is left out by itself, and the rest is shown.
//!
//! Like `page`, beside which it stands alone: the plug-in repository's `ft-store` checks with a copy of both.

use std::borrow::Cow;

use serde::de::{Error, IgnoredAny};
use serde::{Deserialize, Deserializer, Serialize};

use crate::page::{Image, MAX_SHOT, Refusal, filled, given_part, is_day, part, parts, word};

/// How wide a text may be: an ASCII character counts half, any other one.
pub const MAX_CLAUSE: usize = 8;
pub const MAX_LEAD: usize = 36;
pub const POINTS: usize = 3;
pub const MAX_POINT: usize = 16;
pub const MAX_SECTIONS: usize = 4;
pub const MAX_SECTION_TITLE: usize = 14;
pub const MAX_SECTION_TEXT: usize = 80;
pub const MAX_STEP: usize = 30;
pub const MAX_BEFORE: usize = 40;
pub const MAX_REQUIRES: usize = 60;
pub const MAX_COLLECTION_TITLE: usize = 12;
pub const MAX_COLLECTION_LEAD: usize = 24;
/// The title in English is not in clauses.
pub const MAX_TITLE_EN: usize = 40;
/// Any other text in English may be this many times as wide.
const EN: usize = 2;
/// The least contrast of a card's words with its colour.
pub const MIN_CONTRAST: f64 = 4.5;
/// The most features of FinalTools itself, and the most collections, that an index has.
pub const MAX_OWN: usize = 5;
pub const MAX_COLLECTIONS: usize = 4;
pub const MIN_TOGETHER: usize = 2;
pub const MAX_TOGETHER: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The plug-in is new.
    New,
    /// It has a new feature.
    Feature,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ink {
    Light,
    Dark,
}

impl Ink {
    pub fn rgb(self) -> [u8; 3] {
        match self {
            Ink::Light => [0xff; 3],
            Ink::Dark => [0x1d, 0x1d, 0x1f],
        }
    }
}

/// One card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct News {
    #[serde(deserialize_with = "word")]
    pub kind: Kind,
    /// The first version with it, which need not be the one listed.
    pub since: String,
    /// The day that version came out, `YYYY-MM-DD`.
    pub date: String,
    /// One clause, or two with `，` between them.
    pub title: String,
    pub lead: String,
    #[serde(deserialize_with = "part")]
    pub cover: Cover,
    #[serde(default, deserialize_with = "filled", skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<String>,
    #[serde(default, deserialize_with = "parts", skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<Section>,
    #[serde(default, deserialize_with = "filled", skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
    #[serde(default, deserialize_with = "filled", skip_serializing_if = "String::is_empty")]
    pub before: String,
    #[serde(default, deserialize_with = "filled", skip_serializing_if = "String::is_empty")]
    pub now: String,
    /// What has to be there first.
    #[serde(default, deserialize_with = "filled", skip_serializing_if = "String::is_empty")]
    pub requires: String,
    #[serde(default, deserialize_with = "given_part", skip_serializing_if = "Option::is_none")]
    pub en: Option<English>,
}

/// The picture of a card and the two colours around it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cover {
    #[serde(flatten)]
    pub image: Image,
    /// `#RRGGBB`.
    pub background: String,
    #[serde(deserialize_with = "word")]
    pub ink: Ink,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    pub title: String,
    pub text: String,
    #[serde(default, deserialize_with = "given_part", skip_serializing_if = "Option::is_none")]
    pub image: Option<Image>,
}

/// The same texts in English, as many of each.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct English {
    pub title: String,
    pub lead: String,
    #[serde(default, skip_serializing)]
    cover: NotHere,
    #[serde(default, deserialize_with = "filled", skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<String>,
    #[serde(default, deserialize_with = "parts", skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<SectionText>,
    #[serde(default, deserialize_with = "filled", skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
    #[serde(default, deserialize_with = "filled", skip_serializing_if = "String::is_empty")]
    pub before: String,
    #[serde(default, deserialize_with = "filled", skip_serializing_if = "String::is_empty")]
    pub now: String,
    #[serde(default, deserialize_with = "filled", skip_serializing_if = "String::is_empty")]
    pub requires: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionText {
    pub title: String,
    pub text: String,
    #[serde(default, skip_serializing)]
    image: NotHere,
}

/// What only the card itself says: its English has no pictures.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct NotHere;

impl<'de> Deserialize<'de> for NotHere {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        IgnoredAny::deserialize(from)?;
        Err(D::Error::custom("the English has a picture"))
    }
}

/// Plug-ins that go together, under one heading.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collection {
    pub title: String,
    pub lead: String,
    /// `#RRGGBB`.
    pub background: String,
    #[serde(deserialize_with = "word")]
    pub ink: Ink,
    /// Their ids.
    pub plugins: Vec<String>,
    #[serde(default, deserialize_with = "given_part", skip_serializing_if = "Option::is_none")]
    pub en: Option<CollectionEnglish>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectionEnglish {
    pub title: String,
    pub lead: String,
}

fn rule(holds: bool, part: &'static str) -> Result<(), Refusal> {
    if holds { Ok(()) } else { Err(Refusal(part)) }
}

impl News {
    /// The first rule it breaks, its English apart ([`News::check_english`]). `asset` is as in [`crate::page::Page::check`];
    /// `listed` is the version the index lists, which a feature of FinalTools itself has none of.
    pub fn check(&self, asset: &dyn Fn(&str) -> bool, listed: Option<&str>) -> Result<(), Refusal> {
        let image = |i: &Image| i.holds(asset, MAX_SHOT);
        let since = version(&self.since);
        rule(since.is_some() && listed.is_none_or(|l| since <= version(l)), "news.since")?;
        rule(is_day(&self.date), "news.date")?;
        let clauses: Vec<&str> = self.title.split('，').collect();
        rule(clauses.len() <= 2 && clauses.iter().all(|c| fits(c, MAX_CLAUSE)), "news.title")?;
        rule(fits(&self.lead, MAX_LEAD), "news.lead")?;
        rule(image(&self.cover.image) && reads(&self.cover.background, self.cover.ink), "news.cover")?;
        if self.kind == Kind::New {
            let more = self.points.is_empty() && self.sections.is_empty() && self.steps.is_empty();
            return rule(more && [&self.before, &self.now, &self.requires].iter().all(|t| t.is_empty()), "news.kind");
        }
        rule(self.points.len() == POINTS && self.points.iter().all(|p| fits(p, MAX_POINT)), "news.points")?;
        let section = |s: &Section| fits(&s.title, MAX_SECTION_TITLE) && fits(&s.text, MAX_SECTION_TEXT) && s.image.as_ref().is_none_or(image);
        rule((1..=MAX_SECTIONS).contains(&self.sections.len()) && self.sections.iter().all(section), "news.sections")?;
        rule((2..=3).contains(&self.steps.len()) && self.steps.iter().all(|s| fits(s, MAX_STEP)), "news.steps")?;
        rule(self.before.is_empty() == self.now.is_empty(), "news.before")?;
        for (text, max, part) in [(&self.before, MAX_BEFORE, "news.before"), (&self.now, MAX_BEFORE, "news.now"), (&self.requires, MAX_REQUIRES, "news.requires")] {
            rule(text.is_empty() || fits(text, max), part)?;
        }
        Ok(())
    }

    /// Whether its English, if it has any, says all of it and no more.
    pub fn check_english(&self) -> Result<(), Refusal> {
        let Some(en) = &self.en else { return Ok(()) };
        let all = |zh: &[String], en: &[String], max: usize| zh.len() == en.len() && en.iter().all(|t| fits(t, max * EN));
        let one = |zh: &str, en: &str, max: usize| zh.is_empty() == en.is_empty() && (en.is_empty() || fits(en, max * EN));
        rule(
            fits(&en.title, MAX_TITLE_EN)
                && fits(&en.lead, MAX_LEAD * EN)
                && all(&self.points, &en.points, MAX_POINT)
                && self.sections.len() == en.sections.len()
                && en.sections.iter().all(|s| fits(&s.title, MAX_SECTION_TITLE * EN) && fits(&s.text, MAX_SECTION_TEXT * EN))
                && all(&self.steps, &en.steps, MAX_STEP)
                && one(&self.before, &en.before, MAX_BEFORE)
                && one(&self.now, &en.now, MAX_BEFORE)
                && one(&self.requires, &en.requires, MAX_REQUIRES),
            "news.en",
        )
    }

    /// What is shown of it: nothing when it breaks a rule, and no English when only that does.
    pub fn held(mut self, asset: &dyn Fn(&str) -> bool, listed: Option<&str>) -> Option<News> {
        self.check(asset, listed).ok()?;
        if self.check_english().is_err() {
            self.en = None;
        }
        Some(self)
    }

    /// Everything it says, in either language.
    pub fn texts(&self) -> Vec<&str> {
        let own = [&self.title, &self.lead, &self.before, &self.now, &self.requires].into_iter().chain(&self.points).chain(&self.steps).chain(self.sections.iter().flat_map(|s| [&s.title, &s.text]));
        let en = self.en.iter().flat_map(|en| {
            [&en.title, &en.lead, &en.before, &en.now, &en.requires].into_iter().chain(&en.points).chain(&en.steps).chain(en.sections.iter().flat_map(|s| [&s.title, &s.text]))
        });
        own.chain(en).map(String::as_str).filter(|t| !t.is_empty()).collect()
    }

    /// With its English in place of the texts, where it has that; the pictures are the same.
    pub fn in_english(&self) -> Cow<'_, News> {
        let Some(en) = self.en.clone() else { return Cow::Borrowed(self) };
        let sections = self.sections.iter().zip(en.sections).map(|(s, en)| Section { title: en.title, text: en.text, image: s.image.clone() }).collect();
        Cow::Owned(News {
            kind: self.kind,
            since: self.since.clone(),
            date: self.date.clone(),
            title: en.title,
            lead: en.lead,
            cover: self.cover.clone(),
            points: en.points,
            sections,
            steps: en.steps,
            before: en.before,
            now: en.now,
            requires: en.requires,
            en: None,
        })
    }
}

impl Collection {
    /// The first rule it breaks, its English apart. Whether the ids are listed is the index's to say.
    pub fn check(&self) -> Result<(), Refusal> {
        rule(fits(&self.title, MAX_COLLECTION_TITLE), "collections.title")?;
        rule(fits(&self.lead, MAX_COLLECTION_LEAD), "collections.lead")?;
        rule(reads(&self.background, self.ink), "collections.background")?;
        // How many there are first: each id is looked for among those before it.
        rule((MIN_TOGETHER..=MAX_TOGETHER).contains(&self.plugins.len()), "collections.plugins")?;
        rule(self.plugins.iter().enumerate().all(|(at, id)| !self.plugins[..at].contains(id)), "collections.plugins")
    }

    pub fn check_english(&self) -> Result<(), Refusal> {
        let fit = |en: &CollectionEnglish| fits(&en.title, MAX_COLLECTION_TITLE * EN) && fits(&en.lead, MAX_COLLECTION_LEAD * EN);
        rule(self.en.as_ref().is_none_or(fit), "collections.en")
    }

    /// What is shown of it, with only the plug-ins that are `listed`: nothing when too few of them are left.
    pub fn held(mut self, listed: &dyn Fn(&str) -> bool) -> Option<Collection> {
        self.check().ok()?;
        if self.check_english().is_err() {
            self.en = None;
        }
        self.plugins.retain(|id| listed(id));
        (self.plugins.len() >= MIN_TOGETHER).then_some(self)
    }
}

/// One line that is not empty and at most `max` wide.
fn fits(text: &str, max: usize) -> bool {
    // The separators of lines and of paragraphs are not control characters.
    let breaks = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    let halves: usize = text.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum();
    (1..=max * 2).contains(&halves) && !text.chars().any(breaks) && text.trim() == text
}

/// `MAJOR.MINOR.PATCH`, as a plug-in's version is written.
fn version(text: &str) -> Option<[u32; 3]> {
    let number = |s: &str| (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && (s.len() == 1 || !s.starts_with('0'))).then(|| s.parse().ok())?;
    let mut parts = text.split('.');
    let read = [number(parts.next()?)?, number(parts.next()?)?, number(parts.next()?)?];
    parts.next().is_none().then_some(read)
}

/// The three parts of `#RRGGBB`.
pub fn colour(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#').filter(|d| d.len() == 6 && d.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let of = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
    Some([of(0)?, of(2)?, of(4)?])
}

/// Whether words in `ink` can be read on `background`.
fn reads(background: &str, ink: Ink) -> bool {
    colour(background).is_some_and(|b| contrast(b, ink.rgb()) >= MIN_CONTRAST)
}

/// The contrast of two colours as WCAG 2 has it, 1 to 21.
fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let light = |rgb: [u8; 3]| {
        let [r, g, b] = rgb.map(|c| {
            let c = f64::from(c) / 255.0;
            if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
    };
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn image() -> Value {
        json!({ "url": "https://a.example/cover.png", "size": 1000, "sha256": "0a".repeat(32) })
    }

    fn cover() -> Value {
        let mut c = image();
        c["background"] = json!("#15142B");
        c["ink"] = json!("light");
        c
    }

    pub(crate) fn new() -> Value {
        json!({ "kind": "new", "since": "0.1.0", "date": "2026-12-20", "title": "经典游戏", "lead": "在电脑上玩以前的游戏", "cover": cover(), "en": { "title": "Classic games", "lead": "Play the games of old on your PC" } })
    }

    pub(crate) fn feature() -> Value {
        json!({
            "kind": "feature", "since": "0.4.0", "date": "2026-12-28", "title": "拖进来，就认得是哪台主机", "lead": "不用再自己选主机",
            "cover": cover(),
            "points": ["拖进文件就能玩", "自动认出主机", "可以从头开始"],
            "sections": [{ "title": "拖进来就认得", "text": "把文件拖进窗口。", "image": image() }, { "title": "从头开始", "text": "按一下就行。" }],
            "steps": ["打开扩展", "把文件拖进去"],
            "before": "要自己选主机", "now": "自动认出来", "requires": "自己的游戏文件",
            "en": {
                "title": "Drop a game in, and it finds the console", "lead": "No more picking the console yourself",
                "points": ["Drop a file to play", "Finds the console", "Start over"],
                "sections": [{ "title": "Drop it in", "text": "Drop the file on the window." }, { "title": "Start over", "text": "One press." }],
                "steps": ["Open it", "Drop the file in"],
                "before": "You picked the console", "now": "It finds the console", "requires": "Your own game files",
            },
        })
    }

    /// One with every text there can be.
    pub(crate) fn told() -> News {
        read(feature())
    }

    fn read(v: Value) -> News {
        serde_json::from_value(v).unwrap()
    }

    fn asset(url: &str) -> bool {
        url.starts_with("https://a.example/")
    }

    #[test]
    fn a_card_reads_back_as_it_was_written() {
        for (written, listed) in [(new(), "0.1.0"), (feature(), "0.10.0")] {
            let news = read(written.clone());
            assert_eq!(news.check(&asset, Some(listed)), Ok(()));
            assert_eq!(news.check_english(), Ok(()));
            assert_eq!(serde_json::to_value(&news).unwrap(), written);
            assert_eq!(news.clone().held(&asset, None), Some(news));
        }
    }

    #[test]
    fn each_part_of_a_card_is_held_to_its_rule() {
        let of = |mut v: Value, at: &str, to: Value| {
            *v.pointer_mut(at).unwrap_or_else(|| panic!("{at}")) = to;
            read(v).check(&asset, Some("0.4.0")).map_err(|r| r.0)
        };
        let wide = |n: usize| json!("长".repeat(n));
        for (at, good, bad, part) in [
            ("/since", json!("0.4.0"), json!("0.4.1"), "news.since"),
            ("/since", json!("0.0.10"), json!("0.04.0"), "news.since"),
            ("/since", json!("0.3.99"), json!("0.4"), "news.since"),
            ("/date", json!("2028-02-29"), json!("2027-02-29"), "news.date"),
            ("/title", json!("一二三四五六七八，一二三四五六七八"), json!("一二三四五六七八九"), "news.title"),
            ("/title", json!("FinalTools 二三"), json!("一，二，三"), "news.title"),
            ("/title", json!("一"), json!("一，"), "news.title"),
            ("/lead", wide(36), wide(37), "news.lead"),
            ("/lead", json!("x".repeat(72)), json!("x".repeat(73)), "news.lead"),
            ("/lead", json!("一 二"), json!("一\n二"), "news.lead"),
            ("/lead", json!("一"), json!(" 一"), "news.lead"),
            ("/lead", json!("一"), json!("一\u{2028}二"), "news.lead"),
            ("/lead", json!("一"), json!("一\u{2029}二"), "news.lead"),
            ("/cover/url", json!("https://a.example/b.png"), json!("https://b.example/b.png"), "news.cover"),
            ("/cover/size", json!(MAX_SHOT), json!(MAX_SHOT + 1), "news.cover"),
            ("/cover/background", json!("#767676"), json!("#777777"), "news.cover"),
            ("/cover/background", json!("#00000a"), json!("#00000"), "news.cover"),
            ("/cover/background", json!("#cf4319"), json!("cf43190"), "news.cover"),
            ("/points/0", wide(16), wide(17), "news.points"),
            ("/points", json!(["一", "二", "三"]), json!(["一", "二"]), "news.points"),
            ("/sections/0/title", wide(14), wide(15), "news.sections"),
            ("/sections/0/text", wide(80), wide(81), "news.sections"),
            ("/sections/0/image/sha256", json!("ab".repeat(32)), json!("AB".repeat(32)), "news.sections"),
            ("/sections", json!([{ "title": "一", "text": "二" }]), json!(vec![json!({ "title": "一", "text": "二" }); 5]), "news.sections"),
            ("/steps/0", wide(30), wide(31), "news.steps"),
            ("/steps", json!(["一", "二", "三"]), json!(["一"]), "news.steps"),
            ("/before", wide(40), wide(41), "news.before"),
            ("/now", wide(40), wide(41), "news.now"),
            ("/requires", wide(60), wide(61), "news.requires"),
        ] {
            assert_eq!(of(feature(), at, good), Ok(()), "{at}");
            assert_eq!(of(feature(), at, bad.clone()), Err(part), "{at} {bad}");
        }
        for at in ["before", "now", "sections", "requires"] {
            let mut v = feature();
            v.as_object_mut().unwrap().remove(at);
            let held = read(v).check(&asset, None).map_err(|r| r.0);
            assert_eq!(held, match at { "requires" => Ok(()), "sections" => Err("news.sections"), _ => Err("news.before") }, "without {at}");
        }
        assert_eq!(of(feature(), "/cover/ink", json!("dark")), Err("news.cover"), "dark words on a dark colour");
        assert_eq!(of(feature(), "/kind", json!("new")), Err("news.kind"), "what is new has nothing it changed");
        assert_eq!(of(new(), "/kind", json!("feature")), Err("news.points"));
    }

    #[test]
    fn english_that_is_off_is_left_out_by_itself() {
        let of = |at: &str, to: Value| {
            let mut v = feature();
            *v.pointer_mut(at).unwrap() = to;
            read(v).held(&asset, None).expect("the card stays").en.is_some()
        };
        assert!(of("/en/title", json!("x".repeat(80))), "40 wide");
        assert!(of("/en/lead", json!("x".repeat(144))));
        assert!(!of("/en/title", json!("x".repeat(81))));
        assert!(!of("/en/lead", json!("")));
        assert!(!of("/en/points", json!(["a", "b"])));
        assert!(!of("/en/sections/0/text", json!("x".repeat(321))));
        for (at, why) in [("/en/sections", "the Chinese says it"), ("/en/before", "the same"), ("/requires", "the Chinese does not say it")] {
            let mut v = feature();
            let (holder, field) = at.rsplit_once('/').unwrap();
            v.pointer_mut(holder).unwrap().as_object_mut().unwrap().remove(field);
            assert_eq!(read(v).held(&asset, None).expect("the card stays").en, None, "{at}: {why}");
        }
    }

    #[test]
    fn another_shape_in_place_of_a_part_is_no_card() {
        let listed = json!(["https://a.example/cover.png", 1000, "0a".repeat(32)]);
        for (at, to) in [("/cover", listed.clone()), ("/sections/0", json!(["一", "二"])), ("/sections/0/image", listed), ("/kind", json!({ "feature": null })), ("/cover/ink", json!({ "light": null })), ("/en", json!(["a", "b"])), ("/en", json!({ "title": "a" })), ("/en/sections/0", json!({ "title": "a", "text": "b", "image": image() }))] {
            let mut v = feature();
            *v.pointer_mut(at).unwrap() = to;
            assert!(serde_json::from_value::<News>(v).is_err(), "{at}");
        }
        for at in ["/points", "/sections", "/steps", "/before", "/now", "/requires", "/en", "/sections/0/image"] {
            for holder in ["", "/en"] {
                for empty in [json!(null), json!(""), json!([])] {
                    let mut v = feature();
                    let Some(part) = v.pointer_mut(&format!("{holder}{at}")) else { continue };
                    *part = empty.clone();
                    assert!(serde_json::from_value::<News>(v).is_err(), "{holder}{at} {empty}");
                }
            }
        }
        let mut covered = feature();
        covered["en"]["cover"] = cover();
        assert!(serde_json::from_value::<News>(covered).is_err());
        let text = feature().to_string();
        assert!(serde_json::from_str::<News>(&text).is_ok());
        for twice in [r#""kind":"feature""#, r#""title":"Drop it in""#, r#""ink":"light""#, r#""size":1000"#] {
            let twice = text.replacen(twice, &format!("{twice},{twice}"), 1);
            assert!(twice != text && serde_json::from_str::<News>(&twice).is_err(), "{twice}");
        }
    }

    #[test]
    fn the_english_takes_the_place_of_the_texts() {
        let news = read(feature());
        let shown = news.in_english();
        assert_eq!((shown.title.as_str(), shown.points[2].as_str(), shown.now.as_str()), ("Drop a game in, and it finds the console", "Start over", "It finds the console"));
        assert_eq!((shown.sections[0].title.as_str(), &shown.sections[0].image), ("Drop it in", &news.sections[0].image));
        assert_eq!((shown.kind, &shown.since, &shown.date, &shown.cover), (news.kind, &news.since, &news.date, &news.cover));
        let only = News { en: None, ..news };
        assert_eq!(*only.in_english(), only, "one without English is as it is");
    }

    #[test]
    fn a_collection_keeps_the_plugins_that_are_listed() {
        let of = |f: &dyn Fn(&mut Collection)| {
            let mut c = Collection { title: "玩一会儿".into(), lead: "休息时用的".into(), background: "#FFD60A".into(), ink: Ink::Dark, plugins: vec!["a".into(), "gone".into(), "b".into()], en: Some(CollectionEnglish { title: "Take a break".into(), lead: "For a pause".into() }) };
            f(&mut c);
            c.held(&|id| id.len() == 1)
        };
        let held = of(&|_| {}).unwrap();
        assert_eq!((held.plugins, held.en.is_some()), (vec!["a".to_string(), "b".to_string()], true));
        assert_eq!(of(&|c| c.plugins = vec!["a".into(), "gone".into()]), None, "one is left");
        assert_eq!(of(&|c| c.plugins = vec!["a".into(), "a".into()]), None, "the same twice");
        assert_eq!(of(&|c| c.plugins = ('a'..='i').map(String::from).collect()), None, "nine");
        assert_eq!(of(&|c| c.ink = Ink::Light), None, "white on yellow");
        assert_eq!(of(&|c| c.title = "长".repeat(13)), None);
        assert_eq!(of(&|c| c.lead = "长".repeat(25)), None);
        assert_eq!(of(&|c| c.en.as_mut().unwrap().title = "x".repeat(49)).unwrap().en, None);
    }

    #[test]
    fn a_collections_parts_have_their_shape() {
        let of = |ink: Value| serde_json::from_value::<Collection>(json!({ "title": "一", "lead": "二", "background": "#000000", "ink": ink, "plugins": ["a", "b"] }));
        assert_eq!(of(json!("light")).unwrap().check(), Ok(()));
        assert!(of(json!({ "light": null })).is_err());
        let with = |en: Value| serde_json::from_value::<Collection>(json!({ "title": "一", "lead": "二", "background": "#000000", "ink": "light", "plugins": ["a", "b"], "en": en }));
        assert!(with(json!({ "title": "a", "lead": "b" })).is_ok());
        assert!(with(json!(null)).is_err());
    }

    #[test]
    fn contrast_is_measured_as_wcag_does() {
        assert!((contrast([0; 3], [255; 3]) - 21.0).abs() < 1e-9);
        assert!((contrast([0x77; 3], [255; 3]) - 4.478).abs() < 1e-3);
        assert_eq!(contrast([9, 8, 7], [9, 8, 7]), 1.0);
    }
}
