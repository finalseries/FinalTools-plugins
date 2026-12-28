//! How a value, the lack of one, and the text of others are drawn and said. What this program says of a value has an edge
//! round it, and so has a mark: neither can be taken for text of others, with or without colours (SM-REQ-322 to 324, 335
//! to 339).

use gpui::prelude::*;
use gpui::{div, AnyElement, Role, SharedString};

use super::view::words_of;
use super::Shell;
use crate::metrics::outside::{mark, Outside, Piece};
use crate::metrics::sys::file::Unread;
use crate::source::{Lack, Shown};
use crate::theme::color;
use crate::words::{self, Word};

pub fn why(lack: Lack) -> Word {
    match lack {
        Lack::Administrator => words::LACK_ADMINISTRATOR,
        Lack::Denied => words::LACK_DENIED,
        Lack::NoAnswer => words::NO_ANSWER,
        Lack::Asleep => words::LACK_ASLEEP,
        Lack::SleepUnknown => words::LACK_SLEEP_UNKNOWN,
        Lack::NotProvided => words::LACK_NOT_PROVIDED,
        Lack::Unreasonable => words::LACK_UNREASONABLE,
        Lack::Unknown => words::LACK_UNKNOWN,
    }
}

pub fn unavailable(lack: Lack) -> SharedString {
    words::UNAVAILABLE_WHY.with(&[&why(lack).text()])
}

pub fn not_read(left: Unread) -> SharedString {
    let why = match left {
        Unread::Network => words::LEFT_NETWORK,
        Unread::Asleep => words::LACK_ASLEEP,
        Unread::SleepUnknown => words::LACK_SLEEP_UNKNOWN,
        Unread::NotHere => words::LEFT_NOT_HERE,
    };
    words::NOT_READ_WHY.with(&[&why.text()])
}

impl Shell {
    /// Something this program says in the place of a value.
    pub(super) fn state(&self, id: SharedString, words: SharedString) -> AnyElement {
        let colors = self.colors();
        div()
            .px_1()
            .rounded_sm()
            .border_1()
            .border_dashed()
            .border_color(color(colors.edge))
            .text_color(color(colors.faint))
            .child(words_of(id, words))
            .into_any_element()
    }

    pub(super) fn shown<T>(
        &self,
        id: impl Into<SharedString>,
        shown: Shown<T>,
        value: impl FnOnce(&Self, SharedString, T) -> AnyElement,
    ) -> AnyElement {
        let id = id.into();
        match shown {
            Shown::Reading => self.state(id, words::READING.text()),
            Shown::Unavailable(lack) => self.state(id, unavailable(lack)),
            Shown::Value(of) => value(self, id, of),
        }
    }

    /// Each piece is an element of its own, so that letters written from the right move nothing beside them.
    pub(super) fn outside(&self, id: SharedString, of: &Outside) -> AnyElement {
        if of.is_empty() {
            return self.state(id, words::BLANK.text());
        }
        let colors = self.colors();
        let pieces = of.pieces().into_iter().map(|piece| match piece {
            Piece::Plain(text) => div().min_w_0().child(text),
            Piece::Mark(c) => div()
                .px_1()
                .rounded_sm()
                .border_1()
                .border_color(color(colors.edge))
                .bg(color(colors.hover))
                .text_xs()
                .child(mark(c)),
        });
        let cut = of.is_cut().then(|| {
            div()
                .px_1()
                .rounded_sm()
                .border_1()
                .border_dashed()
                .border_color(color(colors.edge))
                .text_color(color(colors.faint))
                .child(words::CUT.text())
        });
        div()
            .id(id)
            .role(Role::Label)
            // Of a label this is the name.
            .aria_value(of.spoken())
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .children(pieces)
            .children(cut)
            .into_any_element()
    }
}
