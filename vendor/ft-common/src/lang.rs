//! The interface language (04's REQ-442) and the program's own texts in both languages.
//!
//! A text is written once, in Simplified Chinese and in English side by side: [`Text`] for a constant, [`tr!`] where
//! it is used, [`trf!`] with values in it. Leaving one language out does not compile. The language is one for the
//! process; a text is picked each time it is read, so what is drawn after a change is in the new language. The thread of
//! the windows makes the change, between two messages.
//!
//! What a user finds things by, what is stored and what the log says do not depend on it.

use std::borrow::Cow;
use std::cell::Cell;
use std::fmt;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    Zh,
    En,
}

impl Lang {
    /// The one 跟随系统 gives where Windows shows itself in `language`, a language identifier: Simplified Chinese for any
    /// Chinese, English for every other.
    pub fn of_windows(language: u16) -> Lang {
        // Its low ten bits are the language, the rest say where it is spoken: LANG_CHINESE.
        if language & 0x3ff == 0x04 { Lang::Zh } else { Lang::En }
    }

    /// Its tag, as the settings have it: what a plug-in is told.
    pub fn tag(self) -> &'static str {
        match self {
            Lang::Zh => "zh-CN",
            Lang::En => "en",
        }
    }
}

/// The process's language is English. Simplified Chinese until [`set`].
static ENGLISH: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// The language of this thread, from its first text on.
    static HERE: Cell<Option<Lang>> = const { Cell::new(None) };
}

/// The language texts are in now. A thread keeps the one of its first text until it calls [`set`] or [`follow`] itself,
/// so what it puts together, however many texts are in it, is in one language whatever another thread sets meanwhile.
pub fn current() -> Lang {
    HERE.with(|here| {
        let lang = here.get().unwrap_or(if ENGLISH.load(Ordering::Relaxed) { Lang::En } else { Lang::Zh });
        here.set(Some(lang));
        lang
    })
}

/// Sets the language of the process: of this thread now, of every new one, and of the others when they [`follow`].
pub fn set(lang: Lang) {
    ENGLISH.store(lang == Lang::En, Ordering::Relaxed);
    HERE.with(|here| here.set(Some(lang)));
}

/// This thread goes over to the process's language. A thread that lives on calls it between two pieces of work, never
/// within one, and never inside [`with`].
pub fn follow() {
    HERE.with(|here| here.set(None));
}

/// Runs `f` with this thread in `lang`, whatever the process is in: for a text needed in a language that is not in use,
/// and for tests, which share one process.
pub fn with<R>(lang: Lang, f: impl FnOnce() -> R) -> R {
    struct Back(Option<Lang>);
    impl Drop for Back {
        fn drop(&mut self) {
            HERE.with(|h| h.set(self.0));
        }
    }
    let _back = Back(HERE.with(|h| h.replace(Some(lang))));
    f()
}

/// What stands between two sentences that are put together: nothing in Chinese, a space in English.
pub fn gap() -> &'static str {
    crate::tr!("", " ")
}

/// Sentences put together, the empty ones left out.
pub fn sentences<S: AsRef<str>>(parts: impl IntoIterator<Item = S>) -> String {
    let mut all = String::new();
    for part in parts {
        let part = part.as_ref();
        if !all.is_empty() && !part.is_empty() {
            all.push_str(gap());
        }
        all.push_str(part);
    }
    all
}

/// A text of the interface in both languages. It reads as the `str` of the language in use, and is equal to what reads
/// the same there, a text or a string.
#[derive(Clone, Copy, Debug)]
pub struct Text {
    zh: &'static str,
    en: &'static str,
}

impl Text {
    /// Both are written out, and a constant with one that is empty does not compile.
    ///
    /// ```compile_fail
    /// use ft_common::lang::Text as Label;
    /// const SAVE: Label = Label::new("", "Save");
    /// println!("{SAVE}");
    /// ```
    pub const fn new(zh: &'static str, en: &'static str) -> Text {
        check(zh, en);
        Text { zh, en }
    }

    /// The same in both languages.
    pub const fn same(s: &'static str) -> Text {
        Text { zh: s, en: s }
    }

    pub fn s(self) -> &'static str {
        self.of(current())
    }

    /// The Chinese and the English.
    pub const fn both(self) -> [&'static str; 2] {
        [self.zh, self.en]
    }

    fn of(self, lang: Lang) -> &'static str {
        match lang {
            Lang::Zh => self.zh,
            Lang::En => self.en,
        }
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

impl PartialEq for Text {
    fn eq(&self, other: &Text) -> bool {
        self.s() == other.s()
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

impl PartialEq<Text> for Cow<'_, str> {
    fn eq(&self, other: &Text) -> bool {
        self == other.s()
    }
}

impl PartialEq<Text> for &String {
    fn eq(&self, other: &Text) -> bool {
        *self == other.s()
    }
}

impl PartialEq<Text> for String {
    fn eq(&self, other: &Text) -> bool {
        self == other.s()
    }
}

/// `n` and the English noun for that many: `1 item`, `2 items`.
pub fn count(n: impl TryInto<u64> + fmt::Display + Copy, one: &str, many: &str) -> String {
    format!("{n} {}", if n.try_into().is_ok_and(|n| n == 1) { one } else { many })
}

/// Whether there is nothing but white space.
const fn blank(s: &str) -> bool {
    let (s, mut i) = (s.as_bytes(), 0);
    while i < s.len() {
        // White space takes three bytes at most.
        let (c, length) = match s[i] {
            b @ ..0x80 => (b as u32, 1),
            b @ ..0xe0 => ((b as u32 & 0x1f) << 6 | s[i + 1] as u32 & 0x3f, 2),
            b @ ..0xf0 => ((b as u32 & 0xf) << 12 | (s[i + 1] as u32 & 0x3f) << 6 | s[i + 2] as u32 & 0x3f, 3),
            _ => return false,
        };
        match char::from_u32(c) {
            Some(c) if c.is_whitespace() => i += length,
            _ => return false,
        }
    }
    true
}

/// Whether neither language of a text is left out. Only what stands between two texts, a space or a comma, may be nothing
/// in Chinese.
pub const fn in_both(zh: &str, en: &str) -> bool {
    if blank(en) {
        return blank(zh);
    }
    !blank(zh) || matches!(en.as_bytes().trim_ascii(), b",")
}

/// What every text is asked, as it is compiled where it is a constant or one of the macros below.
#[doc(hidden)]
pub const fn check(zh: &str, en: &str) {
    assert!(in_both(zh, en), "a text without its Chinese or its English");
}

/// `tr!("中文", "English")`: the text of the language in use. Both are written out, and one that is empty does not compile.
///
/// ```compile_fail
/// ft_common::tr!("保存", "");
/// ```
#[macro_export]
macro_rules! tr {
    ($zh:literal, $en:literal $(,)?) => {{
        const { $crate::lang::check($zh, $en) };
        match $crate::lang::current() {
            $crate::lang::Lang::Zh => $zh,
            $crate::lang::Lang::En => $en,
        }
    }};
}

/// `tr!` for a wide text of a Windows call, a `PCWSTR`. The crate that uses it depends on `windows`.
#[macro_export]
macro_rules! wtr {
    ($zh:literal, $en:literal) => {{
        const { $crate::lang::check($zh, $en) };
        match $crate::lang::current() {
            $crate::lang::Lang::Zh => windows::core::w!($zh),
            $crate::lang::Lang::En => windows::core::w!($en),
        }
    }};
}

/// `tr!` for a text with values in it: `trf!("第 {n} 项", "Item {n}")`. Values after the two texts go to both; where
/// the languages need different ones, `trf!(zh: ("{n} 项"), en: ("{}", count(n, "item", "items")))`.
#[macro_export]
macro_rules! trf {
    (zh: ($zh:literal $(, $($of_zh:tt)*)?), en: ($en:literal $(, $($of_en:tt)*)?) $(,)?) => {{
        const { $crate::lang::check($zh, $en) };
        match $crate::lang::current() {
            $crate::lang::Lang::Zh => format!($zh $(, $($of_zh)*)?),
            $crate::lang::Lang::En => format!($en $(, $($of_en)*)?),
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
        assert_eq!(current(), Lang::Zh, "Simplified Chinese until something sets another");
        let name = "x";
        let all = || (HELLO.s(), HELLO.to_string(), tr!("一", "one"), trf!("「{name}」{}", "“{name}” {}", 2));
        assert_eq!(all(), ("你好", "你好".into(), "一", "「x」2".into()));
        assert_eq!(with(Lang::En, all), ("Hello", "Hello".into(), "one", "“x” 2".into()));
        assert_eq!(current(), Lang::Zh, "`with` ends with its closure");
        assert_eq!((gap(), with(Lang::En, gap)), ("", " "));
        let put = || sentences(["", "A.", "", "B."]);
        assert_eq!((put(), with(Lang::En, put)), ("A.B.".into(), "A. B.".into()));
    }

    /// 04's K-442.
    #[test]
    fn any_chinese_windows_gives_simplified_chinese_and_every_other_english() {
        // English, Simplified Chinese, Singapore's, Taiwan's, Hong Kong's and Macao's, Japanese; one without a number of its own.
        for (id, lang) in [(0x0409, Lang::En), (0x0804, Lang::Zh), (0x1004, Lang::Zh), (0x0404, Lang::Zh), (0x0c04, Lang::Zh), (0x1404, Lang::Zh), (0x0411, Lang::En), (0x0c00, Lang::En)] {
            assert_eq!(Lang::of_windows(id), lang, "{id:04x}");
        }
    }

    #[test]
    fn a_text_with_a_language_left_out_is_none() {
        for (zh, en) in [("保存", ""), ("保存", " \n"), ("", "Save"), (" ", "{}"), ("保存", "\u{a0}"), ("\u{3000}\t", "Save"), ("保存", "\u{2003}"), ("", "é"), ("", "+"), ("", "?"), ("", ",,"), ("", "\u{1d40e}\u{1d40a}")] {
            assert!(!in_both(zh, en), "{zh:?} {en:?}");
        }
        for (zh, en) in [("保存", "Save"), ("", " "), ("", ", "), ("", ""), ("{}", "{}"), ("é", "…"), ("\u{20000}", "\u{1f600}")] {
            assert!(in_both(zh, en), "{zh:?} {en:?}");
        }
    }

    #[test]
    fn with_ends_when_its_closure_panics() {
        assert!(std::panic::catch_unwind(|| with(Lang::En, || panic!("on purpose"))).is_err());
        assert_eq!(current(), Lang::Zh);
    }

    #[test]
    fn equal_is_what_reads_the_same() {
        let (a, b) = (Text::new("打开", "Open"), Text::new("打开", "Launch"));
        assert!(a == "打开" && b == "打开" && a == b);
        with(Lang::En, || assert!(a == "Open" && b != "Open" && a != b));
    }

    #[test]
    fn each_language_can_have_its_own_values() {
        let n = 1usize;
        let text = || trf!(zh: ("{n} 项"), en: ("{}", count(n, "item", "items")));
        assert_eq!((text(), with(Lang::En, text)), ("1 项".to_string(), "1 item".to_string()));
        assert_eq!(count(0u64, "item", "items"), "0 items");
        assert_eq!(count(2i32, "item", "items"), "2 items");
    }
}
