//! Markdown in a preview.
//!
//! [`read`] takes a document apart into what is seen of it and how that is put together ([`Document`]). It never does so for
//! a part of one: whatever is too much for it is shown as it is written, and [`Plain`] says why.
//!
//! Nothing in a document does anything. What is written as HTML is text like the rest and marked as such. Where links and
//! pictures lead is told by what is written alone ([`link`], [`picture`]): no name is looked up, no file is looked for, and
//! nobody is connected to.
//!
//! The process that reads does that ([`Markdown`]), after it handed over the text as it is. The window ([`body`]) makes one
//! thing under another of it and lays out what is seen, and has the text for whenever there is nothing better: until it is
//! there, if the person wants it, and if that process fails, takes too long or too much.
//!
//! Its pictures come after that, each when it is seen or nearly so. The process that reads looks at where one is once more,
//! opens it only if it is beside the document, and hands it over as large as it is shown. The window keeps no more than a
//! fixed amount of them, and where there is none it says why.
//!
//! All that is seen is one text as well, with a place for each letter: that is what is looked through, picked and copied, and
//! what a screen reader has, with the headings, lists and tables it is made of.

#![cfg(windows)]
#![forbid(unsafe_code)]

pub mod body;
mod decoder;
mod document;
mod flow;
mod front;
pub mod link;
mod outline;
mod pack;
mod page;
mod parse;
pub mod picture;
mod plain;
mod punctuation;
mod room;
mod set;
mod shot;
mod shots;
mod view;

pub use decoder::Markdown;
pub use document::{Align, Block, Document, Kind, Leaf, Link, Open, Picture, Span, Style};
pub use parse::{read, LONGEST};
pub use plain::Plain;

/// What the percent-encoding in `text` stands for, taken away once.
fn decoded(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let digit = |at: usize| char::from(*bytes.get(at)?).to_digit(16);
    let mut all = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let stands_for = (byte == b'%').then(|| Some(digit(at + 1)? * 16 + digit(at + 2)?));
        match stands_for.flatten() {
            Some(byte) => {
                all.push(byte as u8);
                at += 3;
            }
            None => {
                all.push(byte);
                at += 1;
            }
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_encoding_is_taken_away_once() {
        for (text, is) in [
            ("a%20b", "a b"),
            ("%2e%2E", ".."),
            ("%252e", "%2e"),
            ("%E4%B8%AD", "中"),
            ("100%", "100%"),
            ("%4", "%4"),
            ("%zz%+1", "%zz%+1"),
            ("%中%41", "%中A"),
        ] {
            assert_eq!(decoded(text), is.as_bytes(), "{text}");
        }
    }
}
