//! Whether somebody types into a list to find a file by its name. Then a space is a letter.

use std::time::{Duration, Instant};

/// So long after the last letter a space is one more.
pub const PAUSE: Duration = Duration::from_millis(1_200);

/// When the last letter was typed, and nothing else about it.
#[derive(Debug, Default)]
pub struct Typing {
    last: Option<Instant>,
    /// The letters so far: an answer about the input method is about these.
    letters: u64,
    /// An input method had the last letters and nothing has ended what it makes of them.
    composing: bool,
}

impl Typing {
    /// A letter. Gives the number to ask with whether an input method has it.
    pub fn letter(&mut self, at: Instant) -> u64 {
        self.last = Some(at);
        self.letters += 1;
        self.letters
    }

    /// An input method had the letter of this number. That counts as long as no key came that ends it.
    pub fn has_input_method(&mut self, letter: u64) {
        self.composing |= self.last.is_some() && letter == self.letters;
    }

    /// An arrow key, a click, another window: the next space is not part of a name.
    pub fn moved(&mut self) {
        *self = Typing {
            letters: self.letters + 1,
            ..Typing::default()
        };
    }

    /// Whether this space belongs to what is typed, and then it is typed too.
    pub fn space(&mut self, at: Instant) -> bool {
        let soon = |last: Instant| at.saturating_duration_since(last) < PAUSE;
        let typed = self.ends() || self.last.is_some_and(soon);
        self.last = typed.then_some(at);
        typed
    }

    /// Whether this Enter or Esc is the input method's. The pause goes on from what was typed.
    pub fn ends(&mut self) -> bool {
        // An answer that is still to come is about letters that are done with.
        self.letters += 1;
        std::mem::take(&mut self.composing)
    }

    /// An input method was at work when this key came.
    pub fn composed(&mut self, at: Instant) {
        self.ends();
        self.last = Some(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_space_soon_after_a_letter_is_one_and_starts_the_pause_again() {
        let (mut typing, at) = (Typing::default(), Instant::now());
        assert!(!typing.space(at));
        typing.letter(at);
        assert!(typing.space(at + ms(1_190)));
        assert!(typing.space(at + ms(2_389)));
        assert!(!typing.space(at + ms(2_389 + 1_200)));
        // And that one was none, so it starts nothing.
        assert!(!typing.space(at + ms(2_389 + 1_201)));
    }

    #[test]
    fn moving_on_ends_it_at_once() {
        let (mut typing, at) = (Typing::default(), Instant::now());
        let letter = typing.letter(at);
        typing.moved();
        typing.has_input_method(letter);
        assert!(!typing.space(at + ms(1)));
    }

    #[test]
    fn what_an_input_method_has_is_not_done_however_long_it_takes() {
        let (mut typing, at) = (Typing::default(), Instant::now());
        let letter = typing.letter(at);
        typing.has_input_method(letter);
        let later = at + ms(60_000);
        assert!(typing.space(later), "it chooses a word");
        assert!(typing.space(later + ms(1_199)));
        assert!(!typing.space(later + ms(1_199 + 1_200)));

        let letter = typing.letter(at);
        typing.has_input_method(letter);
        assert!(typing.ends() && !typing.ends(), "one Esc is its own");
        // An answer that comes after the key that ended it.
        let letter = typing.letter(at);
        typing.ends();
        typing.has_input_method(letter);
        assert!(!typing.space(later));
    }
}
