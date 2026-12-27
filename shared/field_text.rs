use std::ops::Range;

use super::{utf16::bytes, Field};

impl Field {
    pub(super) fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    /// What is to be seen, and which part of it is composed.
    pub(super) fn shown(&self) -> (String, Range<usize>) {
        if self.composing.is_empty() {
            let at = self.selection().start;
            return (self.text.clone(), at..at);
        }
        let mut shown = self.text.clone();
        shown.replace_range(self.replaced.clone(), &self.composing);
        let start = self.replaced.start;
        (shown, start..start + self.composing.len())
    }

    pub(super) fn left_of(&self, at: usize) -> usize {
        self.text[..at]
            .char_indices()
            .next_back()
            .map_or(0, |c| c.0)
    }

    pub(super) fn right_of(&self, at: usize) -> usize {
        self.text[at..]
            .chars()
            .next()
            .map_or(at, |c| at + c.len_utf8())
    }

    /// Replace a UTF-16 range of the displayed text without committing it. Return the byte offset
    /// of the inserted text within the new composition so the IME can select part of it.
    pub(super) fn update_composition(&mut self, range: Option<Range<usize>>, text: &str) -> usize {
        let (shown, composed) = self.shown();
        let composing = !self.composing.is_empty();
        let named = range.map(|r| bytes(&shown, r.start)..bytes(&shown, r.end.max(r.start)));
        match named {
            // Away from the word, which nothing came of then: the place is the one in the text without it.
            Some(r) if composing && r.end < composed.start => self.replaced = r,
            Some(r) if composing && r.start > composed.end => {
                let own = |at: usize| at - composed.end + self.replaced.end;
                self.replaced = own(r.start)..own(r.end);
            }
            // From here on the word is all from the first to the last of the two, with what is left of it around `text`.
            Some(r) if composing => {
                let all = r.start.min(composed.start)..r.end.max(composed.end);
                // The same in the text, where the word is not.
                let start = self.replaced.start - (composed.start - all.start);
                let end = self.replaced.end + (all.end - composed.end);
                self.replaced = start..end;
                let (before, after) = (&shown[all.start..r.start], &shown[r.end..all.end]);
                self.composing = [before, text, after].concat();
                return before.len();
            }
            Some(r) => self.replaced = r,
            None if composing => {}
            None => self.replaced = self.selection(),
        }
        self.composing = text.into();
        0
    }
}
