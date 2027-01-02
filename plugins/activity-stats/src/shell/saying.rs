//! The word on what was last done, which stays until something else is. So it is kept as what it is about, and is said in
//! another language when that is chosen.

use std::ops::Deref;
use std::rc::Rc;

use gpui::SharedString;

use crate::words::Word;

#[derive(Clone, Default)]
pub struct Saying {
    text: SharedString,
    again: Option<Rc<dyn Fn() -> SharedString>>,
}

impl Saying {
    pub fn of(again: impl Fn() -> SharedString + 'static) -> Saying {
        Saying {
            text: again(),
            again: Some(Rc::new(again)),
        }
    }

    pub fn text(&self) -> SharedString {
        self.text.clone()
    }

    /// What was given as no more than its text, as the answer to a press that did nothing, goes.
    pub fn in_another_language(&mut self) {
        self.text = self.again.as_ref().map_or_else(Default::default, |f| f());
    }
}

impl Deref for Saying {
    type Target = SharedString;

    fn deref(&self) -> &SharedString {
        &self.text
    }
}

impl From<Word> for Saying {
    fn from(word: Word) -> Saying {
        Saying::of(move || word.text())
    }
}

impl From<SharedString> for Saying {
    fn from(text: SharedString) -> Saying {
        Saying { text, again: None }
    }
}
