//! What a screen reader has of the row the keyboard is at, while the rows are read again and again. Narrator reads all of it
//! out once more when its number, or its place together with its words, become others: so these stay what they were as long
//! as the keyboard stays, and what they are now is among the words (SM-REQ-440).

use std::cell::RefCell;

use gpui::{Context, Pixels, SharedString, Window};

use super::Shell;
use crate::words;

#[derive(Default)]
pub struct Steady(RefCell<Option<Last>>);

/// Which row it was, what was said of it, how far down and how high it was, and which one of how many when the keyboard
/// came to it.
struct Last {
    id: SharedString,
    name: String,
    place: (Pixels, Pixels),
    seat: (usize, usize),
    was_focused: bool,
}

/// The row as it is to be told of.
pub struct Row {
    pub id: SharedString,
    pub name: String,
    /// How far down in the list it is, and how high.
    pub place: (Pixels, Pixels),
    /// Which one of how many.
    pub seat: (usize, usize),
}

impl Steady {
    /// `now` as long as the keyboard has not stayed at the row of that name.
    pub fn seat(&self, id: Option<&SharedString>, now: (usize, usize)) -> (usize, usize) {
        let last = self.0.borrow();
        // Also as the keyboard leaves, when a screen reader is still at it, but not when it comes back.
        let last = last
            .as_ref()
            .filter(|last| Some(&last.id) == id && last.was_focused);
        last.map_or(now, |last| last.seat)
    }

    pub fn told(
        &self,
        mut row: Row,
        is_focused: bool,
        window: &Window,
        cx: &mut Context<Shell>,
    ) -> Row {
        let seat = self.seat(Some(&row.id), row.seat);
        if seat != row.seat {
            let now = [row.seat.0 + 1, row.seat.1].map(|n| n.to_string());
            row.name.push_str(&words::AND.text());
            row.name.push_str(&words::NOW_AT.with(&[&now[0], &now[1]]));
            row.seat = seat;
        }
        let mut last = self.0.borrow_mut();
        // Of something that changes in any other way at the same time, another name is told, and the whole row read out
        // again. So it goes to its new place one frame after its words have changed.
        if let Some(last) = last.as_ref().filter(|last| last.id == row.id) {
            if last.name != row.name && last.place != row.place {
                row.place = last.place;
                let shell = cx.entity_id();
                window.on_next_frame(move |_, cx| cx.notify(shell));
            }
        }
        *last = Some(Last {
            id: row.id.clone(),
            name: row.name.clone(),
            place: row.place,
            seat,
            was_focused: is_focused,
        });
        row
    }

    #[cfg(test)]
    pub fn last_seat(&self) -> (usize, usize) {
        self.0.borrow().as_ref().unwrap().seat
    }
}
