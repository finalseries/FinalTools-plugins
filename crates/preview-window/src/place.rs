//! How large a window is and where. Lengths are in the dots of the screen, but for those that are said to be in units: one
//! is a dot at 100 %.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    pub w: i32,
    pub h: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// The least a window can be, in units.
pub const LEAST: Size = Size { w: 360, h: 240 };
/// That of content without a size of its own, in units.
pub const PLAIN: Size = Size { w: 960, h: 640 };
/// As much of a window stays where the mouse gets hold of it, in units.
const GRIP: i32 = 48;

pub fn units(n: i32, dpi: u32) -> i32 {
    ((i64::from(n) * i64::from(dpi) + 48) / 96) as i32
}

impl Rect {
    pub fn size(self) -> Size {
        Size {
            w: self.w,
            h: self.h,
        }
    }

    pub fn middle(self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }
}

/// The least and the most a window may be here.
fn bounds(work: Rect, dpi: u32) -> (Size, Size) {
    let least = Size {
        w: units(LEAST.w, dpi).min(work.w),
        h: units(LEAST.h, dpi).min(work.h),
    };
    let most = Size {
        w: (work.w * 3 / 4).max(least.w),
        h: (work.h * 3 / 4).max(least.h),
    };
    (least, most)
}

/// For content without a size of its own: `size` if that may be.
pub fn plain(size: Size, work: Rect, dpi: u32) -> Size {
    let (least, most) = bounds(work, dpi);
    Size {
        w: size.w.clamp(least.w, most.w),
        h: size.h.clamp(least.h, most.h),
    }
}

/// For content of this size, with `around` it what else is in the window. It is made smaller if need be, and never larger.
pub fn fit(content: Size, around: Size, work: Rect, dpi: u32) -> Size {
    let (_, most) = bounds(work, dpi);
    let content = within(
        content,
        Size {
            w: (most.w - around.w).max(1),
            h: (most.h - around.h).max(1),
        },
    );
    let size = Size {
        w: content.w + around.w,
        h: content.h + around.h,
    };
    plain(size, work, dpi)
}

/// `size` as it is seen in `room`: whole, not larger than it is, and as wide for its height as it is.
pub fn within(size: Size, room: Size) -> Size {
    let least = |size: Size| Size {
        w: size.w.max(1),
        h: size.h.max(1),
    };
    let (size, room) = (least(size), least(room));
    if size.w <= room.w && size.h <= room.h {
        size
    } else {
        filled(size, room)
    }
}

/// The largest of that shape in `room`.
pub fn filled(size: Size, room: Size) -> Size {
    let (w, h) = (i64::from(size.w.max(1)), i64::from(size.h.max(1)));
    let (rw, rh) = (i64::from(room.w.max(1)), i64::from(room.h.max(1)));
    let (w, h) = if w * rh >= h * rw {
        (rw, (h * rw + w / 2) / w)
    } else {
        ((w * rh + h / 2) / h, rh)
    };
    Size {
        w: w.max(1) as i32,
        h: h.max(1) as i32,
    }
}

/// With its middle there, but not over the edge.
pub fn around(middle: (i32, i32), size: Size, work: Rect) -> Rect {
    let at = Rect {
        x: middle.0 - size.w / 2,
        y: middle.1 - size.h / 2,
        w: size.w,
        h: size.h,
    };
    inside(at, work)
}

/// The whole of it on the screen, smaller if there is no room.
pub fn inside(at: Rect, work: Rect) -> Rect {
    let (w, h) = (at.w.min(work.w), at.h.min(work.h));
    Rect {
        x: at.x.clamp(work.x, work.x + work.w - w),
        y: at.y.clamp(work.y, work.y + work.h - h),
        w,
        h,
    }
}

/// The same of a place as Windows keeps it for a window that is minimised: from the corner of the screen without the
/// taskbar, as if that were the corner of the screen.
/// <https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-windowplacement>
pub fn inside_as_kept(at: Rect, all: Rect, work: Rect) -> Rect {
    let (x, y) = (work.x - all.x, work.y - all.y);
    let to = inside(
        Rect {
            x: at.x + x,
            y: at.y + y,
            ..at
        },
        work,
    );
    Rect {
        x: to.x - x,
        y: to.y - y,
        ..to
    }
}

/// Where it was dropped, or as near to that as leaves some of its top for the mouse.
pub fn reachable(at: Rect, work: Rect, dpi: u32) -> Rect {
    let grip = units(GRIP, dpi).min(at.w);
    Rect {
        x: at.x.clamp(work.x + grip - at.w, work.x + work.w - grip),
        y: at.y.clamp(work.y, (work.y + work.h - grip).max(work.y)),
        ..at
    }
}

/// How the parts of a window share its inside, from the top: the name, the buttons, what there is to say, what the person
/// writes in as long as that is there, the content, what the content has of its own if it has any, and one line about where the
/// file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub name: Rect,
    pub tools: Rect,
    pub notes: Rect,
    pub field: Rect,
    pub content: Rect,
    /// What can be slid of the content's own, above the rest of that.
    pub slide: Rect,
    pub own: Rect,
    pub status: Rect,
    /// The list at the left of the content, if there is one.
    pub side: Rect,
    /// Where a secret is written, below the content, if one is.
    pub lock: Rect,
    /// Where it is asked whether something is to be opened, if it is.
    pub ask: Rect,
}

/// How what is asked shares its place: the question, the frame around the address, that, and what there is to say of it, one
/// below the other. The buttons are in the lowest row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ask {
    pub title: Rect,
    pub frame: Rect,
    pub to: Rect,
    pub says: Rect,
    pub buttons: Rect,
}

/// How what is needed to write a secret shares its place: the frame around the line, that line, the two buttons, and what
/// there is to say of it, one line below the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lock {
    pub frame: Rect,
    pub line: Rect,
    pub show: Rect,
    pub open: Rect,
    pub says: [Rect; 2],
}

/// In units.
pub const BUTTON: i32 = 36;
/// Of a button of the content's own: a line of text is beside them in the least window as well.
pub const OWN: i32 = 28;
const BAR: i32 = 34;
/// Of the row above that, and of a slider that is beside the buttons.
const SLIDE: i32 = 32;
pub const SHORT: i32 = 84;
const NAME: i32 = 36;
const TOOLS: i32 = 40;
const NOTE: i32 = 22;
const STATUS: i32 = 26;
const FIELD: i32 = 40;
/// Beside a list there is at least so much of the content.
const LEFT: i32 = 360;
/// Of what a secret is written in.
const LOCK: i32 = 440;
const LINE: i32 = 36;
const SAYS: i32 = 22;
/// Of what is asked: its edges, the question, the buttons, between these, and around the address in its frame.
const PAD: i32 = 12;
const TITLE: i32 = 26;
const PRESS: i32 = 30;
const GAP: i32 = 8;
const INSIDE: i32 = 6;
/// There is so much of the content above it, or none.
const ABOVE: i32 = 96;

/// The height of all but the content, in dots.
pub fn chrome(notes: i32, action: bool, own: bool, dpi: u32) -> i32 {
    let bar = if own { units(BAR, dpi) } else { 0 };
    units(NAME, dpi) + units(TOOLS, dpi) + noted(notes, action, dpi) + bar + units(STATUS, dpi)
}

/// What is added to that for a row with a slider.
pub fn slide(dpi: u32) -> i32 {
    units(SLIDE, dpi)
}

fn noted(notes: i32, action: bool, dpi: u32) -> i32 {
    let text = if notes > 0 { notes * NOTE + 8 } else { 0 };
    units(text.max(if action { TOOLS } else { 0 }), dpi)
}

pub fn layout(inside: Size, notes: i32, action: bool, own: bool, field: bool, dpi: u32) -> Layout {
    let around = [NAME, TOOLS, STATUS].map(|n| units(n, dpi));
    within_these(around, inside, notes, action, own, field, dpi)
}

/// The same without a name, buttons and a last line, as it is beside the results.
pub fn bare(inside: Size, notes: i32, action: bool, own: bool, dpi: u32) -> Layout {
    within_these([0; 3], inside, notes, action, own, false, dpi)
}

fn within_these(
    [name, tools, status]: [i32; 3],
    inside: Size,
    notes: i32,
    action: bool,
    own: bool,
    field: bool,
    dpi: u32,
) -> Layout {
    let bar = if own { units(BAR, dpi) } else { 0 };
    // The content has some room however much there is to say.
    let field = if field { units(FIELD, dpi) } else { 0 };
    let free = (inside.h - name - tools - field - bar - status).max(0);
    let most = (free * 2 / 3).min((free - units(40, dpi)).max(0));
    let noted = noted(notes, action, dpi).min(most);
    let row = |y, h| Rect {
        x: 0,
        y,
        w: inside.w,
        h,
    };
    Layout {
        name: row(0, name),
        tools: row(name, tools),
        notes: row(name + tools, noted),
        field: row(name + tools + noted, field),
        content: row(name + tools + noted + field, free - noted),
        slide: Rect::default(),
        own: row(name + tools + field + free, bar),
        status: row(name + tools + field + free + bar, status),
        side: Rect::default(),
        lock: Rect::default(),
        ask: Rect::default(),
    }
}

/// Whether there is room for a list of that width beside the content of a window that is so wide.
pub fn has_beside(width: i32, list: i32, dpi: u32) -> bool {
    width - units(list, dpi) >= units(LEFT, dpi)
}

/// How wide each of so many buttons of the content's own is: less where there is no room for all.
pub fn own(width: i32, buttons: i32, dpi: u32) -> i32 {
    units(OWN, dpi).min((width - 2 * units(4, dpi)).max(0) / buttons.max(1))
}

/// How wide the address may be that is asked about, in a window that is so wide.
pub fn asked_width(width: i32, dpi: u32) -> i32 {
    (width - 2 * units(PAD + INSIDE, dpi)).max(1)
}

impl Layout {
    /// Has a row for what can be slid between the content and its buttons.
    pub fn slide(&mut self, dpi: u32) {
        let h = slide(dpi).min(self.content.h);
        self.content.h -= h;
        self.slide = Rect {
            y: self.content.y + self.content.h,
            h,
            ..self.content
        };
    }

    /// Has a list of that width, in units, at the left of the content. False if there is no room for both.
    pub fn beside(&mut self, width: i32, dpi: u32) -> bool {
        if !has_beside(self.content.w, width, dpi) {
            return false;
        }
        let width = units(width, dpi);
        self.side = Rect {
            w: width,
            ..self.content
        };
        self.content.x += width;
        self.content.w -= width;
        true
    }

    /// Has such a list for a moment where there is no room for both. The content is moved out of its way, and what does not fit
    /// into the window any more is not seen.
    pub fn call(&mut self, width: i32, dpi: u32) {
        let width = units(width, dpi).min(self.content.w);
        self.side = Rect {
            w: width,
            ..self.content
        };
        self.content.x += width;
    }

    /// Has a place for a secret below the content, both in the middle of where that was.
    pub fn lock(&mut self, dpi: u32) {
        let all = self.content;
        let least = units(LINE, dpi) + units(6, dpi) + units(SAYS, dpi);
        let h = (all.h * 42 / 100).min(all.h - least).max(0);
        self.content.h = h;
        self.lock = Rect {
            y: all.y + h,
            h: all.h - h,
            ..all
        };
    }

    /// Has a place for what is asked below the content, or in place of all between the name and the last line where there is no
    /// room for both. `to` and `says` are how high the address and what there is to say of it are.
    pub fn ask(&mut self, to: i32, says: i32, dpi: u32) {
        let gaps = PAD * 2 + TITLE + PRESS + GAP * 2 + INSIDE * 2;
        let high = units(gaps, dpi) + to + if says > 0 { says + units(GAP, dpi) } else { 0 };
        let (from, end) = (self.tools.y, self.status.y);
        let all = Rect {
            x: 0,
            y: from,
            w: self.name.w,
            h: end - from,
        };
        if self.content.h >= high + units(ABOVE, dpi) {
            self.content.h -= high;
            let y = self.content.y + self.content.h;
            self.ask = Rect { y, h: high, ..all };
        } else {
            let above = [
                &mut self.tools,
                &mut self.notes,
                &mut self.field,
                &mut self.content,
            ];
            for part in above {
                (part.y, part.h) = (from, 0);
            }
            for part in [&mut self.slide, &mut self.own] {
                (part.y, part.h) = (end, 0);
            }
            self.ask = all;
        }
        (self.side.y, self.side.h) = (self.content.y, self.content.h);
    }

    /// The same two heights, of which each gets less if there is no room for both: they can be scrolled.
    pub fn asked(&self, to: i32, says: i32, dpi: u32) -> Ask {
        let (pad, gap, inside) = (units(PAD, dpi), units(GAP, dpi), units(INSIDE, dpi));
        let at = self.ask;
        let row = |y: i32, h: i32| Rect {
            x: pad,
            y,
            w: (at.w - 2 * pad).max(0),
            h: h.max(0),
        };
        let title = row(at.y + pad, units(TITLE, dpi));
        let press = units(PRESS, dpi);
        let buttons = row(at.y + at.h - pad - press, press);
        let top = title.y + title.h;
        let between = if says > 0 { gap } else { 0 };
        let room = (buttons.y - gap - top - 2 * inside - between).max(0);
        let says = says.min((room - to).max(room / 2));
        let frame = row(top, to.min(room - says) + 2 * inside);
        let to = Rect {
            x: frame.x + inside,
            y: frame.y + inside,
            w: (frame.w - 2 * inside).max(0),
            h: (frame.h - 2 * inside).max(0),
        };
        // Below each other they begin at the same place.
        let says = Rect {
            y: frame.y + frame.h + between,
            h: says,
            ..to
        };
        Ask {
            title,
            frame,
            to,
            says,
            buttons,
        }
    }

    /// `letters` is how high a line of them is, in dots.
    pub fn locked(&self, letters: i32, dpi: u32) -> Lock {
        let at = self.lock;
        let (h, gap) = (units(LINE, dpi).min(at.h), units(8, dpi));
        let w = units(LOCK, dpi).min(at.w - units(32, dpi)).max(3 * h);
        let x = at.x + (at.w - w) / 2;
        let frame = Rect {
            x,
            y: at.y,
            w: w - h - gap,
            h,
        };
        let (sign, inside) = (units(34, dpi), units(2, dpi));
        let button = h - 2 * inside;
        let show = Rect {
            x: x + frame.w - inside - button,
            y: at.y + inside,
            w: button,
            h: button,
        };
        let letters = letters.min(h);
        let line = Rect {
            x: x + sign,
            y: at.y + (h - letters) / 2,
            w: (show.x - x - sign - units(4, dpi)).max(0),
            h: letters,
        };
        let open = Rect {
            x: x + w - h,
            w: h,
            ..frame
        };
        let row = units(SAYS, dpi);
        let says = [0, 1].map(|n| Rect {
            x,
            y: at.y + h + units(6, dpi) + n * row,
            w,
            h: row,
        });
        Lock {
            frame,
            line,
            show,
            open,
            says,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD: Rect = Rect {
        x: 0,
        y: 0,
        w: 1707,
        h: 912,
    };
    const FRAME: Size = Size { w: 16, h: 110 };

    fn at(w: i32, h: i32) -> Size {
        Size { w, h }
    }

    #[test]
    fn content_with_a_size_gets_a_window_of_it() {
        assert_eq!(fit(at(800, 500), FRAME, HD, 96), at(816, 610), "as it is");
        let wide = fit(at(8_000, 1_000), FRAME, HD, 96);
        assert_eq!(wide.w, 1_280);
        assert_eq!(wide.h, 268);
        let tall = fit(at(4_000, 6_000), FRAME, HD, 96);
        assert_eq!(tall.h, 684);
        assert_eq!(tall.w, 16 + (4_000 * 574 + 3_000) / 6_000);
        assert_eq!(fit(at(3, 3), FRAME, HD, 96), LEAST);
        // Nothing of it is out of shape, or missing.
        assert_eq!(fit(at(10, 8_000), FRAME, HD, 96), at(360, 684));
        assert_eq!(within(at(10, 8_000), at(344, 574)), at(1, 574));
        assert_eq!(within(at(300, 200), at(344, 574)), at(300, 200));
        assert_eq!(within(at(688, 100), at(344, 574)), at(344, 50));
        // A film is made larger too.
        assert_eq!(filled(at(300, 200), at(1_200, 700)), at(1_050, 700));
        assert_eq!(filled(at(4_000, 1_000), at(1_200, 700)), at(1_200, 300));
    }

    #[test]
    fn a_minimised_one_at_the_edge_stays_there() {
        // The taskbar is above, and 48 high.
        let work = Rect {
            y: 48,
            h: 864,
            ..HD
        };
        let edge = Rect {
            x: 0,
            y: 0,
            w: 400,
            h: 300,
        };
        assert_eq!(inside_as_kept(edge, HD, work), edge);
        let low = Rect {
            y: 864 - 300,
            ..edge
        };
        assert_eq!(inside_as_kept(low, HD, work), low);
        let out = Rect { y: 700, ..edge };
        assert_eq!(inside_as_kept(out, HD, work), low);
    }

    #[test]
    fn no_window_is_over_three_quarters_but_the_least_there_is() {
        let screens = [(1_707, 912), (3_840, 2_112), (400, 280), (300, 200)];
        for (w, h) in screens {
            for dpi in [96, 144, 192] {
                let work = Rect {
                    x: -50,
                    y: 30,
                    w,
                    h,
                };
                let least = at(units(360, dpi).min(w), units(240, dpi).min(h));
                for content in [at(1, 1), at(500, 9_000), at(9_000, 500), at(700, 500)] {
                    let size = fit(content, FRAME, work, dpi);
                    assert!(size.w >= least.w && size.h >= least.h);
                    assert!(size.w <= (w * 3 / 4).max(least.w));
                    assert!(size.h <= (h * 3 / 4).max(least.h));
                    let first = around(work.middle(), size, work);
                    assert_eq!(inside(first, work), first);
                }
            }
        }
        assert_eq!(plain(PLAIN, HD, 96), at(960, 640));
        let small = Rect {
            w: 400,
            h: 280,
            ..HD
        };
        assert_eq!(plain(PLAIN, small, 96), LEAST);
    }

    #[test]
    fn the_middle_stays_unless_that_is_over_the_edge() {
        let one = around((800, 400), at(400, 300), HD);
        assert_eq!(one.middle(), (800, 400));
        assert_eq!(around(one.middle(), at(700, 500), HD).middle(), (800, 400));
        let edge = around((1_600, 850), at(700, 500), HD);
        assert_eq!((edge.x, edge.y), (1_007, 412));
        let large = Rect {
            x: 9_000,
            y: -900,
            w: 5_000,
            h: 5_000,
        };
        assert_eq!(inside(large, HD), HD);
    }

    #[test]
    fn some_of_it_can_be_taken_hold_of() {
        let far = |x, y| Rect {
            x,
            y,
            w: 600,
            h: 400,
        };
        assert_eq!(reachable(far(-500, 800), HD, 96), far(-500, 800));
        assert_eq!(reachable(far(-900, 950), HD, 96), far(-552, 864));
        assert_eq!(reachable(far(3_000, -80), HD, 96), far(1_659, 0));
    }

    #[test]
    fn a_list_is_beside_the_content_only_if_enough_of_that_is_left() {
        for dpi in [96, 120, 144, 192] {
            let width = |w| {
                layout(
                    at(units(w, dpi), units(600, dpi)),
                    0,
                    false,
                    true,
                    false,
                    dpi,
                )
            };
            let mut all = width(540);
            assert!(all.beside(180, dpi));
            assert_eq!(
                (all.side.w, all.content.w),
                (units(180, dpi), units(360, dpi))
            );
            assert_eq!((all.content.x, all.side.x), (all.side.w, 0));
            assert_eq!((all.side.y, all.side.h), (all.content.y, all.content.h));
            let mut all = width(539);
            let was = all;
            assert!(!all.beside(180, dpi) && all == was);
            // For a moment it is there all the same, and the content as wide as it was.
            all.call(180, dpi);
            assert_eq!((all.side.x, all.side.w), (0, units(180, dpi)));
            assert_eq!((all.content.x, all.content.w), (all.side.w, was.content.w));
            all = was;
            all.call(10_000, dpi);
            assert_eq!(all.side, was.content);
        }
    }

    #[test]
    fn a_secret_can_be_written_in_the_least_window() {
        for dpi in [96, 120, 144, 192] {
            for (w, h) in [(344, 232), (960, 600), (3_840, 2_100)] {
                let inside = at(units(w, dpi), units(h, dpi));
                let mut all = layout(inside, 0, false, true, false, dpi);
                let was = all.content;
                all.lock(dpi);
                assert_eq!(all.content.h + all.lock.h, was.h);
                assert!(all.content.h >= units(28, dpi), "why is said above it");
                let parts = all.locked(units(19, dpi), dpi);
                let has = |r: Rect| {
                    let (x, y) = (r.x + r.w, r.y + r.h);
                    r.w > 0
                        && r.h > 0
                        && r.x >= all.lock.x
                        && x <= all.lock.x + all.lock.w
                        && r.y >= all.lock.y
                        && y <= all.lock.y + all.lock.h
                };
                for part in [
                    parts.frame,
                    parts.line,
                    parts.show,
                    parts.open,
                    parts.says[0],
                ] {
                    assert!(has(part), "{part:?} of {all:?}");
                }
                assert!(parts.line.x + parts.line.w <= parts.show.x);
                assert!(parts.frame.x + parts.frame.w < parts.open.x);
                // Each can be hit.
                assert!(parts.show.w >= units(32, dpi) - 1 && parts.open.w >= units(32, dpi));
            }
        }
    }

    #[test]
    fn what_is_asked_is_below_the_content_or_in_place_of_it() {
        for dpi in [96, 120, 144, 192] {
            let row = units(19, dpi);
            for (w, h) in [(344, 232), (620, 400), (960, 600), (3_840, 2_100)] {
                for (to, says) in [(row, 0), (row, row), (6 * row, 5 * row)] {
                    for (notes, field) in [(0, false), (4, true)] {
                        let inside = at(units(w, dpi), units(h, dpi));
                        let mut all = layout(inside, notes, false, true, field, dpi);
                        all.slide(dpi);
                        let was = all;
                        all.ask(to, says, dpi);
                        let what = format!("{w} {h} {to} {says} {notes} {dpi}: {all:?}");
                        assert_eq!((all.name, all.status), (was.name, was.status));
                        let ask = all.ask;
                        if all.content.h > 0 {
                            assert!(all.content.h >= units(96, dpi), "{what}");
                            assert_eq!(all.content.y + all.content.h, ask.y);
                            assert_eq!(ask.y + ask.h, was.slide.y);
                        } else {
                            assert_eq!(ask.y, all.name.y + all.name.h);
                            assert_eq!(ask.y + ask.h, all.status.y);
                        }
                        let parts = all.asked(to, says, dpi);
                        assert!(parts.to.h >= row && parts.to.h <= to, "{what} {parts:?}");
                        assert!(parts.says.h >= says.min(row) && parts.says.h <= says);
                        let rows = [parts.title, parts.frame, parts.says, parts.buttons];
                        let mut y = ask.y;
                        for part in rows {
                            assert!(part.y >= y && part.w > 0, "{what} {parts:?}");
                            y = part.y + part.h;
                        }
                        assert!(y < ask.y + ask.h);
                        assert!(parts.buttons.h >= units(30, dpi) - 1);
                        assert_eq!(parts.to.w, asked_width(inside.w, dpi));
                    }
                }
            }
        }
    }

    #[test]
    fn beside_the_results_all_of_it_is_the_content_and_what_belongs_to_that() {
        for dpi in [96, 120, 144, 192] {
            for (w, h) in [(460, 500), (300, 200), (120, 60), (40, 20), (0, 0)] {
                let inside = at(units(w, dpi), units(h, dpi));
                for n in 0..12 {
                    let (notes, action, bar) = (n / 4, n % 2 == 0, n / 2 % 2 == 0);
                    let mut all = bare(inside, notes, action, bar, dpi);
                    if bar {
                        all.slide(dpi);
                    }
                    let rows = [all.name, all.tools, all.notes, all.field, all.content];
                    let mut y = 0;
                    for row in rows.into_iter().chain([all.slide, all.own, all.status]) {
                        assert!(row.h >= 0 && row.w <= inside.w, "{all:?}");
                        if row.h > 0 {
                            assert_eq!(row.y, y, "{all:?}");
                            y += row.h;
                        }
                    }
                    assert_eq!((all.name.h, all.tools.h, all.status.h), (0, 0, 0));
                    if h >= 200 {
                        assert_eq!(y, inside.h);
                        assert!(all.content.h >= units(8, dpi), "{all:?}");
                    }
                }
                // All the buttons there may be are in it.
                for buttons in 1..=10 {
                    let each = own(inside.w, buttons, dpi);
                    assert!((0..=units(OWN, dpi)).contains(&each));
                    assert!(each * buttons <= inside.w);
                }
            }
            assert_eq!(own(units(460, dpi), 8, dpi), units(OWN, dpi));
        }
    }

    #[test]
    fn the_least_window_has_its_name_and_some_content() {
        for dpi in [96, 120, 144, 192] {
            let inside = at(units(LEAST.w - 16, dpi), units(LEAST.h - 8, dpi));
            for n in 0..24 {
                let (notes, action, own) = (n / 4, n % 2 == 0, n / 2 % 2 == 0);
                for field in [false, true] {
                    let all = layout(inside, notes, action, own, field, dpi);
                    assert_eq!(all.name.h, units(36, dpi));
                    // With a line to write in there is a little less.
                    let least = if field { 24 } else { 40 };
                    assert!(all.content.h >= units(least, dpi), "{notes}");
                    assert_eq!(all.status.y + all.status.h, inside.h);
                    assert_eq!(all.notes.y + all.notes.h, all.field.y);
                    assert_eq!(all.field.y + all.field.h, all.content.y);
                    assert_eq!(all.field.h > 0, field);
                    assert_eq!(all.content.y + all.content.h, all.own.y);
                    assert_eq!(all.own.y + all.own.h, all.status.y);
                    let mut slid = all;
                    slid.slide(dpi);
                    assert_eq!(slid.content.y + slid.content.h, slid.slide.y);
                    assert_eq!(slid.slide.y + slid.slide.h, slid.own.y);
                    assert!(slid.slide.h > 0);
                }
            }
            // Seven buttons and the two that are always there.
            assert!(inside.w >= units(7 * BUTTON, dpi));
        }
    }
}
