//! The texts of a plug-in, each in Simplified Chinese and in English side by side, as FinalTools has its own: [`Text`] for a
//! constant, [`tr!`] where it is used, [`trf!`] with values in it. Leaving one out does not compile. How they are written is
//! in `docs/languages.md`, and `tests/every_text.rs` looks for the ones that are in Chinese alone.
//!
//! The language is one for the process and is the one FinalTools is in: a plug-in hands [`told`] what
//! `ft_plugin_guest::Remote::language` says as it starts, and again at each `Plugin::language`, and then sends what is open
//! again. A text is picked each time it is read, so nothing that is kept for longer than it is shown is to hold one: keep
//! what it is about, and say it when it is drawn. A program that the plug-in starts of its own gets [`VARIABLE`].
//!
//! What a person finds things by, what is stored and what goes to another program do not depend on it.

mod spoken;

use std::borrow::Cow;
use std::cell::Cell;
use std::fmt;
use std::ops::Deref;
use std::sync::atomic::{AtomicU8, Ordering};

pub use spoken::Spoken;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Zh,
    En,
}

impl Lang {
    /// Of a tag as FinalTools has them: Simplified Chinese for any Chinese, English for every other language. None for an
    /// empty one, which is what a FinalTools from before it told says. Read as `ft_plugin_core::manifest::English::of` reads
    /// it, so a plug-in's name and its panel are in the same language.
    pub fn of(tag: &str) -> Option<Lang> {
        let first = tag.split(['-', '_']).next().filter(|f| !f.is_empty())?;
        Some(if first.eq_ignore_ascii_case("zh") {
            Lang::Zh
        } else {
            Lang::En
        })
    }

    pub fn tag(self) -> &'static str {
        match self {
            Lang::Zh => "zh-CN",
            Lang::En => "en",
        }
    }
}

/// The environment variable a program started by a plug-in finds the language in: `command.env(lang::VARIABLE, lang::tag())`.
pub const VARIABLE: &str = "FT_PLUGIN_LANGUAGE";

const UNSET: u8 = 0;
const ZH: u8 = 1;
const EN: u8 = 2;

static LANG: AtomicU8 = AtomicU8::new(UNSET);

thread_local! {
    /// What [`with`] has this thread in.
    static HERE: Cell<Option<Lang>> = const { Cell::new(None) };
}

/// The language texts are in now.
pub fn current() -> Lang {
    if let Some(lang) = HERE.get() {
        return lang;
    }
    match LANG.load(Ordering::Relaxed) {
        ZH => Lang::Zh,
        EN => Lang::En,
        // Before anything was told: what the plug-in that started this program is in. Chinese without one: tests are, and
        // the people of a FinalTools that does not say.
        _ => {
            let lang = std::env::var(VARIABLE).ok().and_then(|tag| Lang::of(&tag));
            let lang = lang.unwrap_or(Lang::Zh);
            // What was told meanwhile stays.
            match LANG.compare_exchange(UNSET, number(lang), Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) => lang,
                Err(EN) => Lang::En,
                Err(_) => Lang::Zh,
            }
        }
    }
}

pub fn set(lang: Lang) {
    LANG.store(number(lang), Ordering::Relaxed);
}

fn number(lang: Lang) -> u8 {
    match lang {
        Lang::Zh => ZH,
        Lang::En => EN,
    }
}

/// What FinalTools says it is in: its tag. One that says nothing leaves the language as it is.
pub fn told(tag: &str) {
    if let Some(lang) = Lang::of(tag) {
        set(lang);
    }
}

/// The tag of the language in use.
pub fn tag() -> &'static str {
    current().tag()
}

/// Runs `f` with this thread in `lang`, whatever the process is in: for tests, which share one process, and for [`Spoken`].
pub fn with<R>(lang: Lang, f: impl FnOnce() -> R) -> R {
    struct Back(Option<Lang>);
    impl Drop for Back {
        fn drop(&mut self) {
            HERE.set(self.0);
        }
    }
    let _back = Back(HERE.replace(Some(lang)));
    f()
}

/// What stands between two sentences that are put together: nothing in Chinese, a space in English.
pub fn gap() -> &'static str {
    match current() {
        Lang::Zh => "",
        Lang::En => " ",
    }
}

/// What stands between the items of a list.
pub fn comma() -> &'static str {
    match current() {
        Lang::Zh => "、",
        Lang::En => ", ",
    }
}

/// `n` and the English noun for that many: `1 item`, `2 items`, `1,200 items`.
pub fn count(n: impl TryInto<u64> + fmt::Display + Copy, one: &str, many: &str) -> String {
    let (n, shown) = (n.try_into().ok(), n.to_string());
    format!(
        "{} {}",
        grouped(&shown),
        if n == Some(1) { one } else { many }
    )
}

/// A whole number with a comma after every thousand, as it is written in both languages: `1,234,567`.
pub fn grouped(number: &str) -> String {
    let digits = number.trim_start_matches('-');
    if digits.len() < 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return number.to_string();
    }
    let mut out = number[..number.len() - digits.len()].to_string();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Whether there is Chinese in it, or a mark that is only used in it. For tests: what is shown in English has none.
pub fn has_chinese(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(c, '\u{2e80}'..='\u{2fdf}' | '\u{3000}'..='\u{303f}' | '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}' | '\u{20000}'..='\u{3ffff}')
    })
}

/// A text in both languages. It reads as the `str` of the language in use, and is equal to what reads the same there.
#[derive(Clone, Copy, Debug)]
pub struct Text {
    zh: &'static str,
    en: &'static str,
}

impl Text {
    /// Both are written out; a constant with one that is empty does not compile.
    pub const fn new(zh: &'static str, en: &'static str) -> Text {
        check(zh, en);
        Text { zh, en }
    }

    /// The same in both: a name.
    pub const fn same(s: &'static str) -> Text {
        Text { zh: s, en: s }
    }

    pub fn s(self) -> &'static str {
        self.of(current())
    }

    fn of(self, lang: Lang) -> &'static str {
        match lang {
            Lang::Zh => self.zh,
            Lang::En => self.en,
        }
    }

    /// The Chinese and the English.
    pub const fn both(self) -> [&'static str; 2] {
        [self.zh, self.en]
    }
}

impl Deref for Text {
    type Target = str;

    fn deref(&self) -> &str {
        self.s()
    }
}

impl AsRef<str> for Text {
    fn as_ref(&self) -> &str {
        self.s()
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.s())
    }
}

impl From<Text> for &'static str {
    fn from(t: Text) -> &'static str {
        t.s()
    }
}

impl From<Text> for String {
    fn from(t: Text) -> String {
        t.s().to_string()
    }
}

impl From<Text> for Cow<'static, str> {
    fn from(t: Text) -> Cow<'static, str> {
        t.s().into()
    }
}

impl PartialEq for Text {
    /// Both in the one language that is in use now, also when that changes meanwhile.
    fn eq(&self, other: &Text) -> bool {
        let lang = current();
        self.of(lang) == other.of(lang)
    }
}

impl Eq for Text {}

impl PartialEq<str> for Text {
    fn eq(&self, other: &str) -> bool {
        self.s() == other
    }
}

impl PartialEq<&str> for Text {
    fn eq(&self, other: &&str) -> bool {
        self.s() == *other
    }
}

impl PartialEq<Text> for &str {
    fn eq(&self, other: &Text) -> bool {
        *self == other.s()
    }
}

impl PartialEq<Text> for String {
    fn eq(&self, other: &Text) -> bool {
        self == other.s()
    }
}

/// Whether neither language was left out. Only what stands between two texts, a space, a comma or a dot, may be nothing in
/// Chinese.
pub const fn is_pair(zh: &str, en: &str) -> bool {
    let (no_zh, no_en) = (is_blank(zh), is_blank(en));
    let between = no_en || matches!(en.as_bytes().trim_ascii(), b"," | b"\xc2\xb7");
    if no_zh {
        between
    } else {
        !no_en
    }
}

/// What every text is asked as it is compiled.
#[doc(hidden)]
pub const fn check(zh: &str, en: &str) {
    assert!(is_pair(zh, en), "a text without its Chinese or its English");
}

/// Whether nothing of it shows: Unicode's white space, and the letters that are as empty. `char::is_whitespace` of a whole
/// text, as it is compiled.
const fn is_blank(text: &str) -> bool {
    let (b, mut at) = (text.as_bytes(), 0);
    while at < b.len() {
        let first = b[at] as u32;
        let length = match first {
            0..0x80 => 1,
            0x80..0xe0 => 2,
            0xe0..0xf0 => 3,
            _ => 4,
        };
        let mut letter = if length == 1 {
            first
        } else {
            first & (0x7f >> length)
        };
        let mut next = 1;
        while next < length {
            letter = letter << 6 | (b[at + next] & 0x3f) as u32;
            next += 1;
        }
        let shows = !matches!(
            letter,
            9..=13 | 0x20 | 0x85 | 0xa0 | 0x1680 | 0x2000..=0x200d | 0x2028 | 0x2029 | 0x202f | 0x205f | 0x2060 | 0x3000 | 0xfeff | 0xffa0
        );
        if shows {
            return false;
        }
        at += length;
    }
    true
}

/// `tr!("中文", "English")`: the text of the language in use.
#[macro_export]
macro_rules! tr {
    ($zh:literal, $en:literal $(,)?) => {{
        const { $crate::check($zh, $en) };
        match $crate::current() {
            $crate::Lang::Zh => $zh,
            $crate::Lang::En => $en,
        }
    }};
}

/// `tr!` for a text with values in it: `trf!("第 {n} 项", "Item {n}")`. Values after the two texts go to both; where the
/// languages need different ones, `trf!(zh: ("{n} 项"), en: ("{}", count(n, "item", "items")))`.
#[macro_export]
macro_rules! trf {
    (zh: ($zh:literal $(, $($of_zh:tt)*)?), en: ($en:literal $(, $($of_en:tt)*)?) $(,)?) => {{
        const { $crate::check($zh, $en) };
        match $crate::current() {
            $crate::Lang::Zh => format!($zh $(, $($of_zh)*)?),
            $crate::Lang::En => format!($en $(, $($of_en)*)?),
        }
    }};
    ($zh:literal, $en:literal $(, $($arg:tt)*)?) => {
        $crate::trf!(zh: ($zh $(, $($arg)*)?), en: ($en $(, $($arg)*)?))
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO: Text = Text::new("你好", "Hello");

    #[test]
    fn a_text_is_read_in_the_language_in_use() {
        let name = "x";
        let all = || {
            let (tr, trf) = (tr!("一", "one"), trf!("「{name}」{}", "“{name}” {}", 2));
            (HELLO.s(), HELLO.to_string(), tr, trf)
        };
        // These run in English too.
        with(Lang::Zh, || {
            assert_eq!(all(), ("你好", "你好".into(), "一", "「x」2".into()));
            let english = with(Lang::En, all);
            assert_eq!(english, ("Hello", "Hello".into(), "one", "“x” 2".into()));
            assert_eq!(current(), Lang::Zh, "`with` ends with its closure");
            assert!(HELLO == "你好" && with(Lang::En, || HELLO == "Hello"));
        });
        let hi = Text::new("你好", "Hi");
        assert!(with(Lang::Zh, || HELLO == hi) && with(Lang::En, || HELLO != hi));
    }

    #[test]
    fn any_chinese_is_simplified_chinese_and_every_other_language_english() {
        for (tag, lang) in [
            ("zh-CN", Some(Lang::Zh)),
            ("ZH", Some(Lang::Zh)),
            ("zh_TW", Some(Lang::Zh)),
            ("en", Some(Lang::En)),
            ("ja-JP", Some(Lang::En)),
            ("zha", Some(Lang::En)),
            ("", None),
        ] {
            assert_eq!(Lang::of(tag), lang, "{tag}");
        }
        for lang in [Lang::Zh, Lang::En] {
            assert_eq!(Lang::of(lang.tag()), Some(lang));
        }
    }

    #[test]
    fn numbers_in_english() {
        let of = |n: u64| count(n, "file", "files");
        assert_eq!(
            [of(0), of(1), of(12_345)],
            ["0 files", "1 file", "12,345 files"]
        );
        for (from, to) in [
            ("999", "999"),
            ("1000", "1,000"),
            ("-123456", "-123,456"),
            ("1.5", "1.5"),
        ] {
            assert_eq!(grouped(from), to);
        }
    }

    #[test]
    fn with_ends_when_its_closure_panics() {
        let before = current();
        for lang in [Lang::Zh, Lang::En] {
            let panics = || with(lang, || panic!("on purpose"));
            assert!(std::panic::catch_unwind(panics).is_err());
            assert_eq!(current(), before);
        }
    }

    #[test]
    fn a_text_with_a_language_left_out_is_none() {
        for (zh, en) in [
            ("保存", ""),
            ("保存", " \n"),
            ("保存", "\u{3000}"),
            ("保存", "\u{200b}\u{a0}"),
            ("", "Save"),
            (" ", "{}"),
            ("\u{3000}", "Save"),
        ] {
            assert!(
                std::panic::catch_unwind(|| check(zh, en)).is_err(),
                "{zh:?} {en:?}"
            );
        }
        for (zh, en) in [
            ("保存", "Save"),
            ("", " "),
            ("", ", "),
            ("\u{3000}", " · "),
            ("", ""),
            ("{}", "{}"),
        ] {
            check(zh, en);
        }
        for c in (0..=0x10ffff).filter_map(char::from_u32) {
            let empty = matches!(
                c,
                '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}' | '\u{ffa0}'
            );
            assert_eq!(
                is_blank(c.encode_utf8(&mut [0; 4])),
                c.is_whitespace() || empty,
                "{c:?}"
            );
        }
    }
}
