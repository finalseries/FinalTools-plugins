//! What there is to say of something that happened, until it is shown. The language may be another by then, so it is in both.

use std::fmt;
use std::ops::Deref;

use lang::{Lang, Text};

/// It reads as the `str` of the language in use.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Phrase {
    zh: String,
    en: String,
}

impl Phrase {
    /// What `says` says in each language, for what has names in it.
    pub fn new(says: impl Fn() -> String) -> Phrase {
        Phrase {
            zh: lang::with(Lang::Zh, &says),
            en: lang::with(Lang::En, &says),
        }
    }
}

impl From<Text> for Phrase {
    fn from(text: Text) -> Phrase {
        let [zh, en] = text.both().map(String::from);
        Phrase { zh, en }
    }
}

/// What somebody else said stays in their language.
impl From<String> for Phrase {
    fn from(said: String) -> Phrase {
        Phrase {
            zh: said.clone(),
            en: said,
        }
    }
}

impl Deref for Phrase {
    type Target = str;

    fn deref(&self) -> &str {
        match lang::current() {
            Lang::Zh => &self.zh,
            Lang::En => &self.en,
        }
    }
}

impl fmt::Display for Phrase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_reads_in_the_language_in_use_whenever_it_was_made() {
        let name = "x";
        let all = || -> [Phrase; 3] {
            [
                Text::new("好", "Good").into(),
                Phrase::new(|| lang::trf!("有「{name}」", "Has “{name}”")),
                String::from("Nein").into(),
            ]
        };
        let read = |all: &[Phrase; 3]| all.clone().map(|p| p.to_string());
        let (zh, en) = (all(), lang::with(Lang::En, all));
        assert_eq!(zh, en);
        assert_eq!(read(&en), ["好", "有「x」", "Nein"]);
        assert_eq!(
            lang::with(Lang::En, || read(&zh)),
            ["Good", "Has “x”", "Nein"]
        );
    }
}
