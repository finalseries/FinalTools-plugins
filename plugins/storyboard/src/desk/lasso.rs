//! Lines that are caught: with a loop around them, with a tap on one, or all of a shot. They are moved, turned, scaled,
//! copied and taken away. Nothing in the drawing changes until something is done with them.

use gpui::{fill, outline, size, AnyElement, BorderStyle, CursorStyle, PathBuilder};
use lang::Text;

use super::bars::over;
use super::canvas::{plain, retile, Shown};
use super::cards::card_body;
use super::*;
use crate::catch::{self, Catch, Thing, Turn};
use crate::ink::{self, Moving};
use crate::{sheet, theme};

/// What says that the clipboard has what was caught here last.
const COPIED: Text = Text::new("分镜速写板：选中的画", "Storyboard: selected drawing");
/// Where a copy lies, beside what it is a copy of.
const ASIDE: (f32, f32) = (36., 28.);
/// How near to a handle a press means it, in pixels: a pen without a screen is not exact.
const NEAR: f32 = 22.;
/// How far the knob that turns things is above them.
const KNOB: f32 = 36.;
/// Keys that come sooner after each other are one step.
const ROW: Duration = Duration::from_millis(900);

pub(super) struct Caught {
    slot: Slot,
    /// The picture as it is with them in it. When it is another one they are not caught any more.
    picture: Arc<Picture>,
    things: Vec<Thing>,
    /// What else was in the loop, on other layers.
    rest: Vec<Thing>,
    /// How many of the things were caught at first, when the rest was added to them.
    own: Option<usize>,
    /// Only what is in it is caught, and not all of these lines.
    round: Option<Vec<Dot>>,
    /// All of the shot, so no line of it has to be shown.
    whole: bool,
    /// Where they were when they were caught, and what has become of that.
    area: Area,
    turn: Turn,
    /// The same as it is in the picture. While they are held `turn` goes on.
    base: Turn,
    raised: Option<Raised>,
    job: Option<Task<()>>,
    nudged: Option<Instant>,
}

/// They and the rest of their picture as pixels, to be seen while they are held.
struct Raised {
    moving: Moving,
    tiles: Vec<Shown>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Grip {
    Move,
    Turn,
    /// One of the corners, clockwise from the upper left one.
    Corner(usize),
}

pub(super) struct Hold {
    grip: Grip,
    from: Point<Pixels>,
    turn: Turn,
    goes: bool,
}

/// A loop that is being drawn.
pub(super) struct Round {
    dots: Vec<Dot>,
    /// Something was caught before, and is let go with this.
    was: bool,
}

/// What was copied, to be put into any shot.
pub(super) struct Clip {
    marks: Vec<Arc<Mark>>,
    area: Area,
    turn: Turn,
    /// Where it is still, and how often it was put there.
    from: Option<(Slot, usize)>,
}

type Spot = (f32, f32);

/// Where the knob is, above four corners or in between when there is no room.
fn knob(q: [Spot; 4], room: gpui::Size<Pixels>) -> Spot {
    let half = |a: Spot, b: Spot| ((a.0 + b.0) / 2., (a.1 + b.1) / 2.);
    let (top, low) = (half(q[0], q[1]), half(q[2], q[3]));
    let (x, y) = (top.0 - low.0, top.1 - low.1);
    let long = x.hypot(y).max(1.);
    let at = |far: f32| (top.0 + x / long * far, top.1 + y / long * far);
    let (w, h) = (f32::from(room.width), f32::from(room.height));
    match at(KNOB) {
        (x, y) if x < 12. || y < 12. || x > w - 12. || y > h - 12. => at(-KNOB),
        out => out,
    }
}

fn far(a: Spot, b: Spot) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

impl Desk {
    /// What is caught, if it still is.
    pub(super) fn caught(&self) -> Option<&Caught> {
        let seen = self.tool == Tool::Lasso && !self.wall && self.film_seen().is_none();
        self.caught.as_ref().filter(|c| {
            seen && c.slot == self.slot && Arc::ptr_eq(&c.picture, self.board.picture(c.slot))
        })
    }

    /// Forgets it when it is not caught any more.
    pub(super) fn check_caught(&mut self) {
        if self.caught.is_some() && self.caught().is_none() {
            self.uncatch();
        }
    }

    fn uncatch(&mut self) {
        self.hold = None;
        if let Some(raised) = self.caught.take().and_then(|c| c.raised) {
            self.old
                .extend(raised.tiles.into_iter().filter_map(|t| t.1));
        }
    }

    /// Lets go of it. The pen that was in the hand before is there again.
    pub(super) fn release(&mut self, cx: &mut Context<Self>) {
        self.uncatch();
        self.round = None;
        if let Some(tool) = self.came.take() {
            self.take(tool, cx);
        }
        cx.notify();
    }

    fn things(&self, cx: &App) -> Vec<Thing> {
        let picture = self.board.picture(self.slot);
        catch::things(picture, self.show, |note| Self::wide(note, cx))
    }

    fn catch(&mut self, things: Vec<Thing>, rest: Vec<Thing>, cx: &mut Context<Self>) {
        self.catch_in(None, things, rest, cx);
    }

    /// With a loop only what is in it is caught.
    fn catch_in(
        &mut self,
        round: Option<Vec<Dot>>,
        things: Vec<Thing>,
        rest: Vec<Thing>,
        cx: &mut Context<Self>,
    ) {
        self.uncatch();
        self.picked = None;
        self.caught = Some(Caught {
            slot: self.slot,
            picture: self.board.picture(self.slot).clone(),
            area: catch::area(&things),
            things,
            rest,
            own: None,
            round,
            whole: false,
            turn: Turn::NONE,
            base: Turn::NONE,
            raised: None,
            job: None,
            nudged: None,
        });
        self.raise(cx);
        cx.notify();
    }

    /// All that is seen of the shot.
    pub(super) fn catch_all(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        if self.wall || self.player.timed() {
            return;
        }
        let things = self.things(cx);
        if things.is_empty() {
            return self.say(
                tr!("这一格还没有画", "Nothing is drawn in this shot yet"),
                cx,
            );
        }
        let former = Some(self.tool).filter(|t| *t != Tool::Lasso);
        if former.is_some() {
            self.take(Tool::Lasso, cx);
            self.came = former;
        }
        self.catch(things, Vec::new(), cx);
        if let Some(caught) = &mut self.caught {
            caught.whole = true;
        }
    }

    /// What was drawn on other layers inside of the loop comes along, or not.
    pub(super) fn catch_rest(&mut self, cx: &mut Context<Self>) {
        let Some(caught) = &mut self.caught else {
            return;
        };
        match caught.own.take() {
            Some(own) => caught.rest = caught.things.split_off(own),
            None => {
                caught.own = Some(caught.things.len());
                caught.things.append(&mut caught.rest);
            }
        }
        caught.area = catch::area(&caught.things);
        self.raise(cx);
        cx.notify();
    }

    /// Makes the pixels that are seen while it is held, so that they are there when somebody takes it.
    fn raise(&mut self, cx: &mut Context<Self>) {
        let made = self.cells.get(&self.slot).and_then(|c| c.size());
        let pixels = made.unwrap_or_else(|| ink::size(1000, self.board.ratio()));
        let show = self.show;
        let Some(caught) = &mut self.caught else {
            return;
        };
        if let Some(raised) = caught.raised.take() {
            self.old
                .extend(raised.tiles.into_iter().filter_map(|t| t.1));
        }
        let (picture, things) = (caught.picture.clone(), caught.things.clone());
        let round = caught.round.clone();
        caught.job = Some(cx.spawn(async move |this, cx| {
            let made = cx.background_spawn(async move {
                let (rest, held) = catch::part(&picture, &things, round.as_deref());
                let moving = Moving::new(&rest, &held, pixels);
                let tiles = ink::tiles(pixels);
                let tiles = tiles.map(|at| (at, moving.seen.tile(at, show.draft, show.ink)));
                let tiles = tiles.collect();
                Raised { moving, tiles }
            });
            let made = made.await;
            let _ = this.update(cx, |desk, cx| {
                if let Some(caught) = &mut desk.caught {
                    caught.job = None;
                    caught.raised = Some(made);
                    desk.show_held();
                    cx.notify();
                }
            });
        }));
    }

    /// Where what is held is now, on top of where the picture has it.
    fn on_its_way(&self) -> Option<Turn> {
        let caught = self.caught()?;
        (caught.turn != caught.base).then(|| caught.turn.after(caught.base.back()))
    }

    fn show_held(&mut self) {
        let show = self.show;
        let Some(caught) = &mut self.caught else {
            return;
        };
        let turn = caught.turn.after(caught.base.back());
        if let Some(raised) = &mut caught.raised {
            if let Some(part) = raised.moving.turn(turn) {
                let layers = &raised.moving.seen;
                retile(&mut raised.tiles, layers, show, part, &mut self.old);
            }
        }
    }

    /// The strokes of a picture while some of them are held: how wide it is in pixels, and its parts.
    pub(super) fn held_tiles(&self, slot: Slot) -> Option<(u32, &[Shown])> {
        self.on_its_way()?;
        let caught = self.caught.as_ref().filter(|c| c.slot == slot)?;
        let raised = caught.raised.as_ref()?;
        Some((raised.moving.seen.size().0, &raised.tiles))
    }

    /// A mark that is held is somewhere else than the picture has it.
    pub(super) fn held_mark(&self, slot: Slot, n: usize, mark: &Mark) -> Option<Mark> {
        let turn = self.on_its_way()?;
        let caught = self.caught.as_ref().filter(|c| c.slot == slot)?;
        let held = caught.things.iter().any(|t| t.n == n);
        held.then(|| catch::bent(mark, turn))
    }

    // The hand.

    fn in_window(&self, (x, y): Spot) -> Spot {
        let (v, half) = (self.view, self.sheet().h / 2.);
        (v.x + x * v.k, v.y + (y + half) * v.k)
    }

    /// The four corners around what is caught, in the window.
    fn corners(&self, caught: &Caught) -> [Spot; 4] {
        let Area { x, y, w, h } = caught.area;
        let corners = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
        corners.map(|c| self.in_window(caught.turn.at(c)))
    }

    /// What a press there would hold.
    pub(super) fn grip(&self, at: Point<Pixels>) -> Option<Grip> {
        let caught = self.caught()?;
        // A bit of a line is thin: anywhere in its loop is on it.
        let there = self.dot(at, 0.);
        let looped = caught.round.as_ref();
        let looped = looped.is_some_and(|r| catch::within(r, (there.x, there.y)));
        let at = (f32::from(at.x), f32::from(at.y));
        let q = self.corners(caught);
        let dot = |(x, y): Spot| Dot { x, y, p: 0. };
        let inside = looped || catch::within(&q.map(dot), at);
        // A small thing can still be taken in its middle.
        let low = far(q[0], q[1]).min(far(q[0], q[3]));
        let near = if inside { NEAR.min(low * 0.25) } else { NEAR };
        if far(knob(q, self.bounds.size), at) < near {
            return Some(Grip::Turn);
        }
        let corners = q.iter().map(|c| far(*c, at)).enumerate();
        let (n, off) = corners.min_by(|a, b| a.1.total_cmp(&b.1))?;
        match () {
            () if off < near => Some(Grip::Corner(n)),
            () if inside => Some(Grip::Move),
            () => (off < NEAR * 2.).then_some(Grip::Turn),
        }
    }

    pub(super) fn grip_look(&self, at: Point<Pixels>) -> CursorStyle {
        match self.grip(at) {
            None => CursorStyle::Crosshair,
            Some(Grip::Move) => CursorStyle::PointingHand,
            Some(Grip::Turn) => CursorStyle::OpenHand,
            Some(Grip::Corner(n)) if n % 2 == 0 => CursorStyle::ResizeUpLeftDownRight,
            Some(Grip::Corner(_)) => CursorStyle::ResizeUpRightDownLeft,
        }
    }

    /// Holds what is caught, if the press is on it.
    pub(super) fn hold_caught(&mut self, at: Point<Pixels>) -> bool {
        let (Some(grip), Some(caught)) = (self.grip(at), self.caught()) else {
            return false;
        };
        self.hold = Some(Hold {
            grip,
            from: at,
            turn: caught.turn,
            goes: false,
        });
        true
    }

    /// A press beside it lets go of it, and may begin a loop.
    pub(super) fn begin_round(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let was = self.caught().is_some();
        if was && self.came.is_some() {
            return self.release(cx);
        }
        self.uncatch();
        let dots = vec![self.dot(at, 0.5)];
        self.round = Some(Round { dots, was });
    }

    pub(super) fn holds_caught(&self) -> bool {
        self.hold.is_some() || self.round.is_some()
    }

    pub(super) fn move_caught(&mut self, at: Point<Pixels>, how: Modifiers) {
        let dot = self.dot(at, 0.5);
        if let Some(round) = &mut self.round {
            if round.dots.last().is_none_or(|d| d.far(dot) > 3.) {
                round.dots.push(dot);
            }
            return;
        }
        let Some(hold) = &mut self.hold else {
            return;
        };
        let by = at - hold.from;
        hold.goes |= f32::from(by.x).hypot(f32::from(by.y)) >= 5.;
        if !hold.goes {
            return;
        }
        let (grip, start, from) = (hold.grip, hold.turn, hold.from);
        let (from, to) = (self.dot(from, 0.), (dot.x, dot.y));
        let Some(caught) = &mut self.caught else {
            return;
        };
        let Area { x, y, w, h } = caught.area;
        let middle = (x + w / 2., y + h / 2.);
        caught.turn = match grip {
            Grip::Move => Turn::by(to.0 - from.x, to.1 - from.y).after(start),
            Grip::Turn => {
                let around = start.at(middle);
                let angle = |(x, y): Spot| (y - around.1).atan2(x - around.0);
                let mut by = angle(to) - angle((from.x, from.y));
                if how.shift {
                    let has = start.0[1].atan2(start.0[0]);
                    let step = std::f32::consts::PI / 12.;
                    by = ((has + by) / step).round() * step - has;
                }
                Turn::turned(by).about(around).after(start)
            }
            Grip::Corner(n) => {
                let corners = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
                // The corner across stays where it is, or the middle.
                let stays = if how.alt {
                    middle
                } else {
                    corners[(n + 2) % 4]
                };
                let (was, is) = (corners[n], start.back().at(to));
                let (was, is) = (
                    (was.0 - stays.0, was.1 - stays.1),
                    (is.0 - stays.0, is.1 - stays.1),
                );
                let (x, y) = if how.shift {
                    (is.0 / was.0, is.1 / was.1)
                } else {
                    let along = is.0 * was.0 + is.1 * was.1;
                    let k = along / (was.0 * was.0 + was.1 * was.1);
                    (k, k)
                };
                let scaled = Turn::scaled(x.max(0.05), y.max(0.05));
                start.after(scaled.about(stays))
            }
        };
        self.show_held();
    }

    /// The hand is lifted.
    pub(super) fn drop_caught(&mut self, cx: &mut Context<Self>) {
        if let Some(round) = self.round.take() {
            cx.notify();
            return self.close_round(round, cx);
        }
        let Some(hold) = self.hold.take() else {
            return;
        };
        cx.notify();
        if hold.goes {
            self.put_caught(true, cx);
        }
    }

    /// As if nothing had been held.
    pub(super) fn undo_hold(&mut self) {
        self.round = None;
        if self.hold.take().is_some() {
            if let Some(caught) = &mut self.caught {
                caught.turn = caught.base;
            }
            self.show_held();
        }
    }

    fn close_round(&mut self, Round { dots, was }: Round, cx: &mut Context<Self>) {
        let side = |of: fn(&Dot) -> f32| {
            let all = || dots.iter().map(of);
            all().fold(f32::MIN, f32::max) - all().fold(f32::MAX, f32::min)
        };
        let large = side(|d| d.x).max(side(|d| d.y)) * self.view.k;
        let things = self.things(cx);
        // The hand hardly moved: a tap on a line, or beside all of them.
        if large < if was { 24. } else { 12. } {
            let off = 14. / self.view.k;
            let picture = self.board.picture(self.slot);
            let wide = |note: &crate::board::Note| Self::wide(note, cx);
            let tapped = catch::tapped(&things, picture, dots[0], off, self.layer, wide);
            if let Some(thing) = tapped {
                self.catch(vec![thing], Vec::new(), cx);
            }
            return;
        }
        match catch::gather(things, &dots, self.layer) {
            Catch::Things(things, rest) => self.catch(things, rest, cx),
            Catch::Bits(things) => self.catch_in(Some(dots), things, Vec::new(), cx),
            // It was only to let go of what was caught.
            Catch::Nothing if was => {}
            Catch::Nothing => self.say(tr!("圈里没有画", "Nothing is drawn inside the loop"), cx),
        }
    }

    // What is done with it.

    /// It is in the picture where it is now. `step` makes it one that can be taken back.
    fn put_caught(&mut self, step: bool, cx: &mut Context<Self>) {
        if self.caught().is_none() {
            return;
        }
        if step {
            self.keep(cx);
        }
        let Some(mut caught) = self.caught.take() else {
            return;
        };
        let turn = caught.turn.after(caught.base.back());
        let (rest, held) = catch::part(&caught.picture, &caught.things, caught.round.as_deref());
        let held = held.iter().map(|m| Arc::new(catch::bent(m, turn)));
        let picture = self.board.picture_mut(caught.slot);
        picture.marks = rest;
        picture.marks.extend(held);
        let count = picture.marks.len();
        caught.things = catch::settled(&caught.things, turn, count);
        (caught.rest, caught.own, caught.round) = (Vec::new(), None, None);
        caught.base = caught.turn;
        if step {
            // Keys that move it a little begin another row.
            caught.nudged = None;
        }
        caught.picture = self.board.picture(caught.slot).clone();
        // What was seen while it was held does until the strokes are made anew.
        if let Some(Raised { moving, tiles }) = caught.raised.take() {
            let picture = caught.picture.clone();
            if turn != Turn::NONE {
                self.nearly(caught.slot, picture, moving.seen, tiles);
            } else {
                self.old.extend(tiles.into_iter().filter_map(|t| t.1));
            }
        }
        self.caught = Some(caught);
        self.changed(cx);
        self.raise(cx);
    }

    fn turn_caught(
        &mut self,
        turn: impl FnOnce(&Caught) -> Turn,
        step: bool,
        cx: &mut Context<Self>,
    ) {
        self.settle(cx);
        if self.caught().is_none() {
            return;
        }
        if let Some(caught) = &mut self.caught {
            caught.turn = turn(caught);
        }
        self.show_held();
        self.put_caught(step, cx);
    }

    pub(super) fn flip_caught(&mut self, cx: &mut Context<Self>) {
        let flipped = |caught: &Caught| {
            let a = caught.area;
            let flip = Turn::scaled(-1., 1.).about((a.x + a.w / 2., 0.));
            caught.turn.after(flip)
        };
        self.turn_caught(flipped, true, cx);
    }

    /// A little to one side. A row of keys is one step.
    pub(super) fn nudge(&mut self, x: f32, y: f32, cx: &mut Context<Self>) {
        let last = self.caught().and_then(|c| c.nudged);
        let first = last.is_none_or(|at| at.elapsed() > ROW);
        self.turn_caught(|c| Turn::by(x, y).after(c.turn), first, cx);
        if let Some(caught) = &mut self.caught {
            caught.nudged = Some(Instant::now());
        }
    }

    pub(super) fn remove_caught(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        if self.caught().is_none() {
            return;
        }
        self.keep(cx);
        if let Some(caught) = &self.caught {
            let round = caught.round.as_deref();
            let (rest, _) = catch::part(&caught.picture, &caught.things, round);
            self.board.picture_mut(caught.slot).marks = rest;
        }
        self.release(cx);
        self.changed(cx);
    }

    /// These marks are the last ones of the picture, and caught.
    fn add_caught(
        &mut self,
        marks: Vec<Arc<Mark>>,
        area: Area,
        turn: Turn,
        cx: &mut Context<Self>,
    ) {
        self.keep(cx);
        let more = marks.len();
        let picture = self.board.picture_mut(self.slot);
        picture.marks.extend(marks);
        picture.one_light();
        let first = picture.marks.len() - more;
        self.changed(cx);
        let mut things = self.things(cx);
        things.retain(|t| t.n >= first);
        self.catch(things, Vec::new(), cx);
        if let Some(caught) = &mut self.caught {
            (caught.area, caught.turn, caught.base) = (area, turn, turn);
        }
    }

    pub(super) fn double_caught(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        let Some(caught) = self.caught() else {
            return;
        };
        let round = caught.round.as_deref();
        let marks = catch::loose(&caught.picture, &caught.things, round);
        let aside = Turn::by(ASIDE.0, ASIDE.1);
        let marks = marks.iter().map(|m| Arc::new(catch::bent(m, aside)));
        let (area, turn) = (caught.area, aside.after(caught.turn));
        self.add_caught(marks.collect(), area, turn, cx);
    }

    /// Copies it, and takes it away then if it is to be `cut`.
    pub(super) fn copy_caught(&mut self, cut: bool, cx: &mut Context<Self>) {
        self.settle(cx);
        let Some(caught) = self.caught() else {
            return;
        };
        let round = caught.round.as_deref();
        self.clip = Some(Clip {
            marks: catch::loose(&caught.picture, &caught.things, round),
            area: caught.area,
            turn: caught.turn,
            from: (!cut).then_some((caught.slot, 0)),
        });
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(COPIED.into()));
        if cut {
            self.remove_caught(cx);
        }
        self.say(
            tr!(
                "选中的画已复制，到别的格按 Ctrl+V",
                "The selection was copied. Press Ctrl+V in another shot."
            ),
            cx,
        );
    }

    /// Whether the clipboard says that something was copied here.
    pub(super) fn is_copied(&self, text: &str) -> bool {
        self.clip.is_some() && COPIED.both().contains(&text)
    }

    /// Puts it into this shot, at the same place.
    pub(super) fn paste_caught(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        if self.wall || self.player.timed() {
            return self.say(
                tr!("先打开一格，再粘贴", "Open a shot first, then paste"),
                cx,
            );
        }
        let slot = self.slot;
        let Some(clip) = &mut self.clip else {
            return;
        };
        let times = match &mut clip.from {
            Some((from, times)) if *from == slot => {
                *times += 1;
                *times as f32
            }
            _ => 0.,
        };
        let aside = Turn::by(ASIDE.0 * times, ASIDE.1 * times);
        let marks = clip.marks.iter().map(|m| Arc::new(catch::bent(m, aside)));
        let marks: Vec<_> = marks.collect();
        let (area, turn) = (clip.area, aside.after(clip.turn));
        for mark in &marks {
            match mark.layer() {
                Some(layer) => *self.shows(layer) = true,
                None => self.show.marks = true,
            }
        }
        let former = self.came.or(Some(self.tool).filter(|t| *t != Tool::Lasso));
        self.take(Tool::Lasso, cx);
        self.came = former;
        self.add_caught(marks, area, turn, cx);
    }

    // What it looks like.

    pub(super) fn paint_caught(&self, window: &mut Window) {
        let at = |s: Spot| point(px(s.0), px(s.1));
        let units = |d: &Dot| at(self.in_window((d.x, d.y)));
        let line =
            |points: &[Point<Pixels>], closed, dashes: &[Pixels], color, window: &mut Window| {
                let mut path = PathBuilder::stroke(px(1.5)).dash_array(dashes);
                path.add_polygon(points, closed);
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            };
        let accent = theme::accent();
        if let Some(round) = &self.round {
            let dots: Vec<_> = round.dots.iter().map(units).collect();
            if dots.len() > 1 {
                line(&dots, false, &[], plain(0xffffff), window);
                line(&dots, false, &[px(5.), px(5.)], accent, window);
            }
        }
        let Some(caught) = self.caught() else {
            return;
        };
        // A thin line along every stroke that will come along.
        let still = !self.hold.as_ref().is_some_and(|h| h.goes);
        if still && !caught.whole && caught.round.is_none() && caught.things.len() < 80 {
            for thing in &caught.things {
                if let Some(Mark::Stroke(s)) = caught.picture.marks.get(thing.n).map(|m| &**m) {
                    let dots: Vec<_> = s.dots.iter().map(units).collect();
                    if s.rubs.is_empty() && dots.len() > 1 {
                        line(&dots, false, &[], accent, window);
                    }
                }
            }
        }
        if let Some(round) = caught.round.as_ref().filter(|_| still) {
            let dots: Vec<_> = round.iter().map(units).collect();
            line(&dots, true, &[px(4.), px(4.)], accent, window);
        }
        let q = self.corners(caught);
        let k = knob(q, self.bounds.size);
        line(&q.map(at), true, &[], accent, window);
        let top = ((q[0].0 + q[1].0) / 2., (q[0].1 + q[1].1) / 2.);
        line(&[at(top), at(k)], false, &[], accent, window);
        let handles = q.iter().map(|c| (*c, 14., 4.)).chain([(k, 16., 8.)]);
        for ((x, y), wide, round) in handles {
            let place = Bounds {
                origin: at((x - wide / 2., y - wide / 2.)),
                size: size(px(wide), px(wide)),
            };
            window.paint_quad(fill(place, gpui::white()).corner_radii(px(round)));
            let mut edge = outline(place, accent, BorderStyle::Solid);
            edge.border_widths = px(1.5).into();
            window.paint_quad(edge.corner_radii(px(round)));
        }
    }

    /// What can be done with it. It keeps to the lower edge of the picture, unless it would lie on what is caught or on one
    /// of the handles.
    pub(super) fn caught_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let caught = self.caught().filter(|_| self.card.is_none())?;
        if self.holds_caught() || self.pan.is_some() || self.fly.is_some() {
            return None;
        }
        type Act = fn(&mut Desk, &mut Context<Desk>);
        let mut acts: Vec<(SharedString, bool, Act)> = Vec::new();
        let more = match caught.own {
            Some(own) => &caught.things[own..],
            None => &caught.rest,
        };
        if !more.is_empty() {
            let names = [
                (Some(Layer::Draft), tr!("草稿", "Sketch")),
                (Some(Layer::Ink), tr!("线稿", "Ink")),
                (None, tr!("标记", "Marks")),
            ];
            let there = names
                .into_iter()
                .filter(|n| more.iter().any(|t| t.layer == n.0));
            let there: Vec<_> = there.map(|n| n.1).collect();
            let says = trf!("连{}一起", "Include {}", there.join(lang::comma()));
            acts.push((says.into(), caught.own.is_some(), |desk, cx| {
                desk.catch_rest(cx)
            }));
        }
        acts.push((
            tr!("复制一份", "Duplicate").into(),
            false,
            |desk, cx| desk.double_caught(cx),
        ));
        acts.push((tr!("左右翻转", "Flip").into(), false, |desk, cx| {
            desk.flip_caught(cx)
        }));
        acts.push((tr!("删掉", "Delete").into(), false, |desk, cx| {
            desk.remove_caught(cx)
        }));
        let wide = |says: &str| sheet::about(says) * 14. + 26.;
        let (w, h) = (acts.iter().map(|a| wide(&a.0)).sum::<f32>() + 8., 44.);
        let q = self.corners(caught);
        let mut handles = q.to_vec();
        handles.push(knob(q, self.bounds.size));
        let side = |of: fn(&Spot) -> f32| {
            let all = || q.iter().map(of);
            (
                all().fold(f32::MAX, f32::min),
                all().fold(f32::MIN, f32::max),
            )
        };
        let ((l, r), (t, b)) = (side(|c| c.0), side(|c| c.1));
        let sheet = self.place(self.sheet());
        let edge = |v: Pixels| f32::from(v);
        let left = edge(sheet.left()).max(80.) + 12.;
        let right = (edge(sheet.right()).min(self.frame().w - self.frame().panel())) - 12. - w;
        let strip = match self.skin() {
            Skin::List => self.frame().h,
            _ => self.frame().strip().y,
        };
        let low = edge(sheet.bottom()).min(strip) - h - 12.;
        let high = edge(sheet.top()).max(48.) + 12.;
        let middle = (left + right) / 2.;
        let places = [(middle, low), (middle, high), (left, low), (right, low)];
        let bad = |(x, y): &Spot| {
            let on = b + 10. > *y && t - 10. < y + h && r + 10. > *x && l - 10. < x + w;
            let covers = handles.iter().filter(|(a, b)| {
                *a > x - 26. && *a < x + w + 26. && *b > y - 26. && *b < y + h + 26.
            });
            usize::from(on) + covers.count() * 4
        };
        let (x, y) = places.into_iter().min_by_key(bad)?;
        let bar = card_body()
            .absolute()
            .left(px(x.min(self.frame().w - w - 12.).max(12.)))
            .top(px(y))
            .w(px(w))
            .h(px(h))
            .p(px(4.))
            .rounded(px(14.))
            .flex()
            .child(over(&self.solid))
            .children(acts.into_iter().map(|(says, on, act)| {
                let wide = wide(&says);
                self.offer(says, on, cx, move |desk, _, cx| act(desk, cx))
                    .w(px(wide))
                    .px(px(0.))
            }));
        Some(bar.into_any_element())
    }
}

#[cfg(test)]
impl Desk {
    pub(super) fn corners_now(&self) -> Option<([Spot; 4], Spot)> {
        let q = self.corners(self.caught()?);
        Some((q, knob(q, self.bounds.size)))
    }

    /// How many lines are caught, and how many more were in the loop.
    pub(super) fn has_caught(&self) -> Option<(usize, usize)> {
        self.caught().map(|c| (c.things.len(), c.rest.len()))
    }
}
