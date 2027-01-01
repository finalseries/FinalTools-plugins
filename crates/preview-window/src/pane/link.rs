//! Where a link of the content leads, for who has the mouse or the keys there: on the last line of the window, and all of it in
//! rows beside that where there is no room for it. No content can put anything there.

use super::*;

/// In units.
const WIDEST: i32 = 600;

#[derive(Default)]
pub(super) struct Leads {
    /// Where the mouse is on the content.
    under: Cell<Option<(f32, f32)>>,
    /// Where that leads.
    to: RefCell<Option<String>>,
    /// Where it was last, also if it left since. Windows says that it moves whenever something else is under it.
    last: Cell<Option<(f32, f32)>>,
    /// The keys were used after the mouse.
    by_keys: Cell<bool>,
    /// All of it is written beside the last line.
    tip: RefCell<Option<Tip>>,
}

/// What is written there, from where on the screen, how wide it may be, and with letters of which scale.
#[derive(Clone, PartialEq)]
struct Tip {
    to: String,
    at: (i32, i32),
    room: i32,
    dpi: u32,
}

/// The text in rows that are no wider than that.
fn in_rows(text: &str, most: i32, width: &dyn Fn(&str) -> i32) -> String {
    let mut rows = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        let ends: Vec<usize> = rest
            .char_indices()
            .map(|(at, c)| at + c.len_utf8())
            .collect();
        // No letter has no width, so no row has more than so many.
        let ends = &ends[..ends.len().min(most.max(1) as usize)];
        let fits = ends.partition_point(|end| width(&rest[..*end]) <= most);
        let end = ends[fits.saturating_sub(1)];
        if !rows.is_empty() {
            rows.push_str("\r\n");
        }
        rows.push_str(&rest[..end]);
        rest = &rest[end..];
    }
    rows
}

impl Pane {
    /// The mouse is there on the content, or not on it any more.
    pub(super) fn point_at(&self, at: Option<(f32, f32)>) {
        self.leads.under.set(at);
        if at.is_some() && self.leads.last.replace(at) != at && self.leads.by_keys.replace(false) {
            self.redraw_status();
        }
        self.look_under();
    }

    /// The mouse is not on the content any more, but there. If that is somewhere else than before it is moved when it comes back,
    /// wherever that is.
    pub(super) fn left_by_mouse(&self, to: Option<(f32, f32)>) {
        if to != self.leads.last.get() {
            self.leads.last.set(None);
        }
        self.point_at(None);
    }

    /// The person goes on with the keys: it is said where these are, and not the mouse, until that moves. Whether it was not so
    /// before.
    pub fn with_keys(&self) -> bool {
        if !self.leads.by_keys.replace(true) {
            self.redraw_status();
        }
        !self.keyboard.replace(true)
    }

    /// Something else may be there by now.
    pub(super) fn look_under(&self) {
        let Ok(body) = self.body.try_borrow() else {
            return;
        };
        let at = self.leads.under.get();
        let to = at.and_then(|at| body.as_ref()?.leads(at));
        drop(body);
        if *self.leads.to.borrow() != to {
            *self.leads.to.borrow_mut() = to;
            self.redraw_status();
        }
        self.tell_link();
    }

    /// Where the link leads that is seen outside of the content now: the one under the mouse, or else the one the keys are at.
    /// Whoever goes on with the keys has only the latter.
    pub(super) fn link(&self) -> Option<String> {
        if self.is_asking() {
            return None;
        }
        let under = self.leads.to.borrow();
        if let Some(to) = under.as_ref().filter(|_| !self.leads.by_keys.get()) {
            return Some(to.clone());
        }
        // SAFETY: only asks.
        let is_there = self.keyboard.get() && unsafe { GetFocus() } == self.content.get();
        let body = self.body.try_borrow().ok().filter(|_| is_there)?;
        Some(body.as_ref()?.held()?.to)
    }

    /// Has all of it be written beside the last line if there is no room for it there, always at the same place.
    pub(super) fn tell_link(&self) {
        let (layout, dpi) = (self.layout(), self.dpi.get());
        let status = if self.bare { layout.own } else { layout.status };
        let room = if self.bare {
            self.line_of_own(&layout).w
        } else {
            status.w - 2 * units(12, dpi)
        };
        let is_long = |to: &String| {
            let fonts = self.fonts.borrow();
            let font = fonts.as_ref().map(|fonts| *fonts.text);
            font.is_some_and(|font| measured(font, |width| shorten(to, room, width)) != *to)
        };
        let is_free = self.message.borrow().is_none() && !self.moving.get();
        let to = self.link().filter(|_| is_free).filter(is_long);
        let mut at = POINT {
            x: status.x + units(12, dpi),
            y: status.y + status.h,
        };
        // SAFETY: the window is this thread's.
        let _ = unsafe { ClientToScreen(self.window.get(), &mut at) };
        let tip = to.map(|to| Tip {
            to,
            at: (at.x, at.y),
            room,
            dpi,
        });
        if *self.leads.tip.borrow() == tip {
            return;
        }
        self.leads.tip.borrow_mut().clone_from(&tip);
        let Some(Tip { to, .. }) = tip else {
            return self.follow_tip(None);
        };
        // SAFETY: only asks, of a window of this thread's.
        let font = unsafe { SendMessageW(self.tip.get(), WM_GETFONT, None, None) };
        let most = room.min(units(WIDEST, dpi)).max(units(100, dpi));
        let rows = measured(HFONT(font.0 as _), |width| in_rows(&to, most, width));
        self.follow_tip(Some((at, rows.clone())));
        // Below the window, or above its last line where the screen ends.
        let high = self.high_of_tip();
        let work = self.screen().work;
        if at.y + high > work.y + work.h {
            at.y -= status.h + high;
            self.follow_tip(Some((at, rows)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::in_rows;

    #[test]
    fn an_address_without_a_space_is_broken_where_there_is_no_more_room() {
        let width = |text: &str| text.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum();
        for (text, most, rows) in [
            ("", 4, ""),
            ("abcd", 4, "abcd"),
            ("abcdefghi", 4, "abcd\r\nefgh\r\ni"),
            ("a中文b", 4, "a中\r\n文b"),
            // Something is in each row, whatever there is room for.
            ("中文", 1, "中\r\n文"),
        ] {
            assert_eq!(in_rows(text, most, &width), rows, "{text}");
        }
    }
}
