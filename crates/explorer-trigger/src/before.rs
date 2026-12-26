//! Where the focus was before a key. A key is heard here a moment after it was pressed, and the program it is for may have
//! done with it by then: the Esc that ended a renaming, the Enter that chose from a menu. Windows says when the focus moved,
//! in the same clock as when the key came, but the steps of that clock are long: what lies one step apart has no order.

use std::collections::VecDeque;

/// Milliseconds since Windows started, as it stamps keys and events. It starts over after 49 days.
pub type Tick = u32;

/// One step of that clock.
const STEP: i32 = 16;
/// How long a change is of interest, which is longer than a key is ever waited for.
const KEPT: i32 = 5_000;

/// A list of files: the window it is in, and its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct List {
    pub window: isize,
    pub view: isize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    List(List),
    /// In a field in a list, where a file is renamed.
    Field,
    Elsewhere,
}

/// What a key was for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Meant {
    List(List),
    /// For an input method that was at work in a list.
    Composing,
    /// For something else, or it cannot be told.
    Other,
}

#[derive(Debug, Default)]
pub struct Before {
    /// Where the focus went, and before that all there is to know.
    moves: VecDeque<(Tick, Focus)>,
    /// When a menu closed last.
    menu: Option<Tick>,
    /// Whether an input method shows what it has, and since when that is so.
    composing: Option<(Tick, bool)>,
}

impl Before {
    pub fn moved(&mut self, at: Tick, to: Focus) {
        // The one before the oldest that counts says where it was until then.
        while self.moves.get(1).is_some_and(|m| since(m.0, at) > KEPT) {
            self.moves.pop_front();
        }
        self.moves.push_back((at, to));
    }

    pub fn menu_closed(&mut self, at: Tick) {
        self.menu = Some(at);
    }

    pub fn composing(&mut self, at: Tick, now: bool) {
        if self.composing.map(|c| c.1).unwrap_or(false) != now {
            self.composing = Some((at, now));
        }
    }

    /// `found` is where the focus was when the key was heard. To be asked a little later, when what the key did is known.
    pub fn meant(&self, key: Tick, found: Focus) -> Meant {
        let close = |at| near_key(at, key);
        if self.menu.is_some_and(close) {
            return Meant::Other;
        }
        let first = self.moves.iter().position(|m| close(m.0));
        let before = match first {
            None => Some(found),
            Some(0) => None,
            Some(first) => {
                // A field that opened since: the key waits in it for the key before.
                let moves = self.moves.iter().skip(first);
                if moves.into_iter().any(|m| m.1 == Focus::Field) {
                    return Meant::Other;
                }
                Some(self.moves[first - 1].1)
            }
        };
        match before {
            Some(Focus::List(_)) if self.composing.is_some_and(|(at, now)| now || close(at)) => {
                Meant::Composing
            }
            Some(Focus::List(list)) => Meant::List(list),
            _ => Meant::Other,
        }
    }

    pub fn forget(&mut self) {
        *self = Before::default();
    }
}

/// Not before the key for certain. What is long ago seems to be yet to come once the clock is half way round.
pub fn near_key(at: Tick, key: Tick) -> bool {
    (-KEPT..=STEP).contains(&since(at, key))
}

/// How long `then` was before `now`; less than none if after.
pub fn since(then: Tick, now: Tick) -> i32 {
    now.wrapping_sub(then) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: List = List { window: 1, view: 2 };
    const HERE: Focus = Focus::List(LIST);
    /// Such that the clock starts over in between.
    const KEY: Tick = 5;

    fn after(moves: &[(i32, Focus)]) -> Before {
        let mut before = Before::default();
        for &(at, to) in moves {
            before.moved(KEY.wrapping_add_signed(at), to);
        }
        before
    }

    #[test]
    fn a_key_is_for_where_the_focus_was() {
        for (moves, found, meant) in [
            // Nothing moved.
            (&[(-900, HERE)][..], HERE, Meant::List(LIST)),
            (&[][..], HERE, Meant::List(LIST)),
            (&[][..], Focus::Elsewhere, Meant::Other),
            // It ended a renaming, heard before and after the list had the focus again.
            (
                &[(-900, HERE), (-300, Focus::Field), (3, HERE)],
                Focus::Field,
                Meant::Other,
            ),
            (
                &[(-900, HERE), (-300, Focus::Field), (0, HERE)],
                HERE,
                Meant::Other,
            ),
            (&[(-300, Focus::Field), (-15, HERE)], HERE, Meant::Other),
            (
                &[(-300, Focus::Field), (-40, HERE)],
                HERE,
                Meant::List(LIST),
            ),
            // It opened a folder, and the focus went on its way.
            (
                &[(-900, HERE), (2, Focus::Elsewhere), (90, HERE)],
                Focus::Elsewhere,
                Meant::List(LIST),
            ),
            // Pressed on the heels of F2, for a field that was not there yet.
            (
                &[(-900, HERE), (15, Focus::Field), (16, HERE)],
                HERE,
                Meant::Other,
            ),
            // The window came to the front with it, and nothing is known of before.
            (&[(-3, HERE)], HERE, Meant::Other),
        ] {
            assert_eq!(after(moves).meant(KEY, found), meant, "{moves:?}");
        }
    }

    #[test]
    fn a_key_that_closes_a_menu_is_the_menus() {
        let mut before = after(&[(-900, HERE)]);
        before.menu_closed(KEY.wrapping_sub(200));
        assert_eq!(before.meant(KEY, HERE), Meant::List(LIST));
        before.menu_closed(KEY + 1);
        assert_eq!(before.meant(KEY, HERE), Meant::Other);
    }

    #[test]
    fn changes_close_to_a_key_can_straddle_the_clock_wrapping() {
        let key = 0_u32;
        assert!(near_key(key.wrapping_sub(16), key));
        assert!(!near_key(key.wrapping_sub(17), key));
        assert!(near_key(5_000, key));
        assert!(!near_key(5_001, key));
    }

    #[test]
    fn what_was_weeks_ago_is_over() {
        for ago in [1 << 31, (1 << 31) + 1, 3 << 30] {
            let then = KEY.wrapping_sub(ago);
            assert!(!near_key(then, KEY));
            let mut before = Before::default();
            before.moved(then, HERE);
            before.menu_closed(then);
            before.composing(then, true);
            before.composing(then, false);
            assert_eq!(before.meant(KEY, HERE), Meant::List(LIST), "{ago}");
        }
    }

    #[test]
    fn a_key_that_ends_a_composition_is_the_input_methods() {
        let mut before = after(&[(-9_000, HERE)]);
        before.composing(KEY.wrapping_sub(4_000), true);
        assert_eq!(before.meant(KEY, HERE), Meant::Composing);
        before.composing(KEY + 2, false);
        assert_eq!(before.meant(KEY, HERE), Meant::Composing);
        assert_eq!(before.meant(KEY + 60, HERE), Meant::List(LIST));
    }

    #[test]
    fn only_as_much_is_kept_as_is_needed() {
        let mut before = Before::default();
        for n in 0..10_000 {
            before.moved(n * 100, HERE);
        }
        assert!(before.moves.len() < 60);
        assert_eq!(before.meant(10_000 * 100, HERE), Meant::List(LIST));
    }
}
