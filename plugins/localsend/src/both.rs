//! A text that is kept: why something failed, for one. FinalTools may be in another language by the time it is read.

use std::fmt;
use std::ops::Deref;

use lang::{Lang, Text};
use serde::{Deserialize, Serialize};

/// It reads as the `str` of the language in use, and is equal to what reads the same in both.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Both {
    zh: String,
    en: String,
}

impl Both {
    /// For one with values in it: what `say` says in each language.
    pub fn of(say: impl Fn() -> String) -> Both {
        Both {
            zh: lang::with(Lang::Zh, &say),
            en: lang::with(Lang::En, &say),
        }
    }

    /// Whether it is this text. The language in use is not asked for: between two readings it may become another.
    pub fn is(&self, text: Text) -> bool {
        text.both() == [&self.zh, &self.en]
    }
}

impl Deref for Both {
    type Target = str;

    fn deref(&self) -> &str {
        match lang::current() {
            Lang::Zh => &self.zh,
            Lang::En => &self.en,
        }
    }
}

impl fmt::Display for Both {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self)
    }
}

impl fmt::Debug for Both {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}

impl From<Text> for Both {
    fn from(text: Text) -> Both {
        let [zh, en] = text.both().map(String::from);
        Both { zh, en }
    }
}

/// The same in both: a name.
impl From<&str> for Both {
    fn from(name: &str) -> Both {
        let (zh, en) = (name.into(), name.into());
        Both { zh, en }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn which_text_it_is_does_not_hang_on_the_language() {
        const WHY: Text = Text::new("甲", "a");
        for lang in [Lang::Zh, Lang::En] {
            lang::with(lang, || {
                assert!(Both::from(WHY).is(WHY));
                // One that reads the same in one of them only is another.
                assert!(!Both::from(Text::new("甲", "b")).is(WHY));
                assert!(!Both::from(Text::new("乙", "a")).is(WHY));
            });
        }
    }
}
