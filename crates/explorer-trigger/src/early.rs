//! A Space that comes while no window is in front. Windows is on its way from one to another then, and has the key for the one
//! that comes. When that takes a while, as on a busy computer, the Space waits here until it is there to be asked where the
//! focus is. It never waits longer than any other, and whatever else happens meanwhile ends it.

use std::time::Instant;

use crate::before::{Focus, List, Tick};
use crate::machine::GIVE_UP;

/// What is true when it is looked at.
#[derive(Clone, Copy, Debug)]
pub struct Seen {
    /// In front, or 0.
    pub window: isize,
    /// It is one of File Explorer's, or the desktop.
    pub explorer: bool,
    pub focus: Focus,
    /// Something in it has the focus.
    pub focused: bool,
    /// A menu is open, a window is moved, or a button of the mouse is down.
    pub busy: bool,
    /// It is not done with a click, which may be the one that brought it to the front.
    pub clicked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// It cannot be told yet.
    Wait,
    /// It was for something else, or that will never be told.
    Nothing,
    /// The list has had the focus for as long as any key waits for that.
    List(List),
}

#[derive(Debug)]
pub struct Early {
    pub press: u64,
    at: Instant,
    pub tick: Tick,
    /// When to look next.
    pub look: Instant,
    /// The one that was said to come to the front.
    said: isize,
    /// The one that came.
    window: isize,
    list: Option<(List, Instant)>,
}

impl Early {
    pub fn new(press: u64, at: Instant, tick: Tick, look: Instant) -> Early {
        Early {
            press,
            at,
            tick,
            look,
            said: 0,
            window: 0,
            list: None,
        }
    }

    /// Windows says that this one comes to the front. Whether it is the first: with two, the key may be either's.
    pub fn comes(&mut self, window: isize) -> bool {
        if self.said == 0 {
            self.said = window;
        }
        self.said == window
    }

    pub fn see(&mut self, seen: Seen, now: Instant) -> Verdict {
        if now >= self.at + GIVE_UP {
            return Verdict::Nothing;
        }
        if seen.window == 0 && self.window == 0 {
            return Verdict::Wait;
        }
        let is_another = |w: isize| w != 0 && w != seen.window;
        // None is in front yet, or none is any more.
        let another = is_another(self.window) || is_another(self.said);
        if another || !seen.explorer || seen.busy {
            return Verdict::Nothing;
        }
        self.window = seen.window;
        match seen.focus {
            Focus::List(_) if seen.clicked => self.list = None,
            Focus::List(list) => match self.list {
                Some((before, since)) if before == list => {
                    if now >= since + crate::core::SETTLE {
                        return Verdict::List(list);
                    }
                }
                _ => self.list = Some((list, now)),
            },
            // It has not given it to anything yet.
            Focus::Elsewhere if !seen.focused && self.list.is_none() => {}
            Focus::Field | Focus::Elsewhere => return Verdict::Nothing,
        }
        Verdict::Wait
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const LIST: List = List { window: 1, view: 2 };
    const NOBODY: Seen = Seen {
        window: 0,
        explorer: false,
        focus: Focus::Elsewhere,
        focused: false,
        busy: false,
        clicked: false,
    };
    /// In front, and nothing in it has the focus yet.
    const CAME: Seen = Seen {
        window: 1,
        explorer: true,
        ..NOBODY
    };
    const THERE: Seen = Seen {
        focus: Focus::List(LIST),
        focused: true,
        ..CAME
    };

    /// What is said of each look, at so many milliseconds after the key.
    fn say(looks: &[(u64, Seen)]) -> Vec<Verdict> {
        let at = Instant::now();
        let mut early = Early::new(1, at, 0, at);
        let mut say = |&(ms, seen)| early.see(seen, at + Duration::from_millis(ms));
        looks.iter().map(&mut say).collect()
    }

    fn last(looks: &[(u64, Seen)]) -> Verdict {
        let all = say(looks);
        let (last, before) = all.split_last().unwrap();
        assert!(before.iter().all(|v| *v == Verdict::Wait), "{all:?}");
        *last
    }

    #[test]
    fn it_is_the_lists_once_that_has_the_focus_for_a_while() {
        let looks = [(5, NOBODY), (300, CAME), (310, THERE), (339, THERE)];
        assert_eq!(last(&looks), Verdict::Wait);
        let looks = [(5, NOBODY), (300, CAME), (310, THERE), (340, THERE)];
        assert_eq!(last(&looks), Verdict::List(LIST));
    }

    #[test]
    fn it_waits_no_longer_than_any_other_key() {
        assert_eq!(last(&[(799, NOBODY)]), Verdict::Wait);
        assert_eq!(last(&[(799, NOBODY), (800, NOBODY)]), Verdict::Nothing);
        assert_eq!(last(&[(769, THERE), (799, THERE)]), Verdict::List(LIST));
        assert_eq!(last(&[(770, THERE), (800, THERE)]), Verdict::Nothing);
    }

    #[test]
    fn it_is_for_nothing_when_another_window_comes() {
        let other = Seen {
            window: 7,
            explorer: false,
            ..THERE
        };
        let second = Seen { window: 7, ..THERE };
        for looks in [
            &[(5, NOBODY), (50, other)][..],
            &[(5, NOBODY), (50, THERE), (60, other)],
            // Another one of File Explorer's, or none again.
            &[(50, THERE), (60, second)],
            &[(50, CAME), (60, NOBODY)],
        ] {
            assert_eq!(last(looks), Verdict::Nothing, "{looks:?}");
        }
    }

    #[test]
    fn it_is_for_nothing_when_two_windows_are_said_to_come() {
        let at = Instant::now();
        let after = |ms| at + Duration::from_millis(ms);
        let mut early = Early::new(1, at, 0, at);
        assert!(early.comes(1) && early.comes(1));
        assert_eq!(early.see(NOBODY, after(5)), Verdict::Wait);
        assert_eq!(early.see(THERE, after(10)), Verdict::Wait);
        assert!(!early.comes(7));

        // The second is there before anybody looked.
        let mut early = Early::new(1, at, 0, at);
        assert!(early.comes(7));
        assert_eq!(early.see(THERE, after(10)), Verdict::Nothing);
    }

    #[test]
    fn it_is_for_nothing_when_the_focus_is_not_in_the_list() {
        let field = Seen {
            focus: Focus::Field,
            ..THERE
        };
        let elsewhere = Seen {
            focus: Focus::Elsewhere,
            ..THERE
        };
        for seen in [
            field,
            elsewhere,
            Seen {
                busy: true,
                ..THERE
            },
        ] {
            assert_eq!(last(&[(50, CAME), (60, seen)]), Verdict::Nothing);
            assert_eq!(last(&[(50, THERE), (60, seen)]), Verdict::Nothing);
        }
        assert_eq!(last(&[(50, THERE), (60, CAME)]), Verdict::Nothing);
    }

    #[test]
    fn the_click_before_it_is_waited_for() {
        let clicked = Seen {
            clicked: true,
            ..THERE
        };
        let looks = [(50, THERE), (60, clicked), (100, THERE), (129, THERE)];
        assert_eq!(last(&looks), Verdict::Wait);
        let looks = [(50, THERE), (60, clicked), (100, THERE), (130, THERE)];
        assert_eq!(last(&looks), Verdict::List(LIST));
        assert_eq!(last(&[(50, clicked), (800, clicked)]), Verdict::Nothing);
    }

    #[test]
    fn another_list_has_a_while_of_its_own() {
        let other = List { view: 3, ..LIST };
        let other = Seen {
            focus: Focus::List(other),
            ..THERE
        };
        let looks = [(50, THERE), (75, other), (90, other)];
        assert_eq!(last(&looks), Verdict::Wait);
    }
}
