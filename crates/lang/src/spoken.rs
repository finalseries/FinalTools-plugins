//! What happened, said in both languages. It is put into words where it happens, often on another thread, and is shown for as
//! long as it holds, in whatever language is in use by then. What a service, a program or Windows said is in both as it was
//! said.

use super::{current, with, Lang, Text};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spoken {
    pub zh: String,
    pub en: String,
}

impl Spoken {
    /// `words` is asked for them once in each language.
    pub fn of(words: impl Fn() -> String) -> Spoken {
        Spoken {
            zh: with(Lang::Zh, &words),
            en: with(Lang::En, &words),
        }
    }
}

impl std::ops::Deref for Spoken {
    type Target = str;

    fn deref(&self) -> &str {
        match current() {
            Lang::Zh => &self.zh,
            Lang::En => &self.en,
        }
    }
}

impl std::fmt::Display for Spoken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.pad(self)
    }
}

impl From<Text> for Spoken {
    fn from(text: Text) -> Spoken {
        let [zh, en] = text.both().map(String::from);
        Spoken { zh, en }
    }
}

/// So that it is the reason of an error too.
impl std::error::Error for Spoken {}

impl PartialEq<&str> for Spoken {
    fn eq(&self, other: &&str) -> bool {
        **self == **other
    }
}

#[test]
fn it_is_read_in_the_language_of_then() {
    let said = Spoken::of(|| crate::trf!("停了 {} 张", "Stopped {}", 2));
    with(Lang::Zh, || assert_eq!(&*said, "停了 2 张"));
    with(Lang::En, || assert_eq!(&*said, "Stopped 2"));
}
