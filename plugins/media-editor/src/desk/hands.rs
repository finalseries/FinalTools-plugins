//! What the mouse does on the picture.

use gpui::{
    CursorStyle, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollDelta,
    ScrollEvent,
};

use super::*;
use crate::cut::Sides;

/// What is drawn with a shorter way than this was a slip, in pixels of the screen.
const SLIP: f32 = 5.;
/// How far beside something a press still takes it.
const NEAR: f32 = 7.;
/// The same for the frame that says what is left.
const SIDE: f32 = 14.;

pub(super) enum Hold {
    /// A mark that is being drawn.
    Draw(Mark),
    /// One that is being moved.
    Move {
        index: usize,
        from: Dot,
        was: Arc<Mark>,
        now: Mark,
        moved: bool,
    },
    /// The frame, by these sides, or a new one.
    Cut {
        sides: Option<Sides>,
        from: Dot,
        was: Rect,
    },
    /// The picture under the window.
    Pan { from: Dot, was: Dot },
    /// The width, and whether something was changed already.
    Slide(bool),
}

impl Desk {
    /// Where a place in the window is, in dots of what comes of the picture.
    fn out(&self, at: Point<Pixels>) -> Dot {
        let (x, y) = pair(at - self.stage.origin);
        (
            (x - self.view.left) / self.view.k,
            (y - self.view.top) / self.view.k,
        )
    }

    pub(super) fn press(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.card.take().is_some() {
            return cx.notify();
        }
        // What is done to a picture that is about to go would be lost.
        if self.hold.is_some() || self.opening.is_some() {
            return;
        }
        let typed = self.typing.is_some();
        self.settle(cx);
        window.focus(&self.focus, cx);
        window.prevent_default();
        let Some(look) = self.look().cloned() else {
            return;
        };
        cx.notify();
        if e.button != MouseButton::Left {
            self.hold = Some(Hold::Pan {
                from: pair(e.position),
                was: (self.view.left, self.view.top),
            });
            return;
        }
        let (out, per_dot) = (self.out(e.position), look.per_dot());
        let at = look.back(out);
        let slack = NEAR / self.view.k * per_dot;
        let draw = |shape| {
            Some(Hold::Draw(Mark {
                shape,
                color: COLORS[self.color],
                width: self.width,
                unit: look.unit(),
            }))
        };
        self.hold = match self.tool {
            Some(Tool::Pen) => draw(Shape::Pen(vec![at])),
            Some(Tool::Arrow) => draw(Shape::Arrow(at, at)),
            Some(Tool::Frame) => draw(Shape::Frame(at, at)),
            Some(Tool::Cover) if self.mosaic => draw(Shape::Mosaic(at, at)),
            Some(Tool::Cover) => draw(Shape::Cover(at, at)),
            Some(Tool::Words) => {
                let words = |n: &usize| matches!(look.marks[*n].shape, Shape::Words { .. });
                match look.at(at, slack).filter(words) {
                    Some(n) => self.type_at(at, Some(n), window, cx),
                    // A press beside words that were typed says that they are done, and no more.
                    None if typed => {}
                    None => {
                        // The line is at the mouse, not below it.
                        let size = (16. + 3. * self.width) * look.unit() / per_dot;
                        let at = look.back((out.0, out.1 - size * 0.66));
                        self.type_at(at, None, window, cx);
                    }
                }
                None
            }
            Some(Tool::Cut) => self.cut.map(|was| {
                let size = look.size();
                let sides = Sides::at(was, out, SIDE / self.view.k);
                // A frame around all of it cannot be moved: whoever presses there draws another one.
                let all = was == cut::largest(size, None);
                Hold::Cut {
                    sides: sides.filter(|s| s.any() || !all),
                    from: out,
                    was,
                }
            }),
            None | Some(Tool::Size) => {
                self.picked = look.at(at, slack);
                match self.picked {
                    Some(n) if e.click_count == 2 => {
                        if matches!(look.marks[n].shape, Shape::Words { .. }) {
                            self.picked = None;
                            self.type_at(at, Some(n), window, cx);
                        }
                        None
                    }
                    Some(index) => {
                        let was = look.marks[index].clone();
                        Some(Hold::Move {
                            index,
                            from: at,
                            now: Mark::clone(&was),
                            was,
                            moved: false,
                        })
                    }
                    None if !self.view.fits => Some(Hold::Pan {
                        from: pair(e.position),
                        was: (self.view.left, self.view.top),
                    }),
                    None => None,
                }
            }
        };
    }

    /// A press on the line for the width.
    pub(super) fn press_rail(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.hold.is_some() {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
        self.hold = Some(Hold::Slide(false));
        self.slide(e.position, cx);
    }

    fn slide(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(Hold::Slide(again)) = self.hold else {
            return;
        };
        let rail = self.rail.get();
        let part = f32::from(at.x - rail.left()) / f32::from(rail.size.width).max(1.);
        let width = (WIDTHS.0 + part.clamp(0., 1.) * (WIDTHS.1 - WIDTHS.0)).round();
        if self.chosen().map_or(self.width, |m| m.width) != width {
            self.width = width;
            self.change(again, |mark| mark.width = width);
            self.hold = Some(Hold::Slide(true));
        }
        cx.notify();
    }

    /// The mouse is somewhere else, wherever that is.
    pub(super) fn moved(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(mut hold) = self.hold.take() else {
            let over = self.cut.filter(|_| self.stage.contains(&e.position));
            let over = over.and_then(|c| Sides::at(c, self.out(e.position), SIDE / self.view.k));
            if over != self.over {
                self.over = over;
                cx.notify();
            }
            return;
        };
        if e.pressed_button.is_none() {
            // It was let go where nobody told of it.
            self.let_go(hold);
            return cx.notify();
        }
        let out = self.out(e.position);
        let Some(look) = self.look() else {
            return;
        };
        let (at, size, ratio) = (look.back(out), look.size(), RATIOS[self.ratio].1);
        let slip = SLIP / self.view.k * look.per_dot();
        match &mut hold {
            Hold::Draw(mark) => match &mut mark.shape {
                Shape::Pen(dots) => {
                    let last = dots.last().copied().unwrap_or(at);
                    if (at.0 - last.0).hypot(at.1 - last.1) > slip / 8. {
                        dots.push(at);
                    }
                }
                Shape::Arrow(from, to) => {
                    *to = if e.modifiers.shift {
                        straight(*from, at)
                    } else {
                        at
                    }
                }
                Shape::Frame(from, to) | Shape::Cover(from, to) | Shape::Mosaic(from, to) => {
                    *to = if e.modifiers.shift {
                        square(*from, at)
                    } else {
                        at
                    }
                }
                Shape::Words { .. } => {}
            },
            Hold::Move {
                from,
                was,
                now,
                moved,
                ..
            } => {
                let by = (at.0 - from.0, at.1 - from.1);
                *moved |= by.0.hypot(by.1) > slip / 2.;
                if *moved {
                    *now = was.moved(by.0, by.1);
                }
            }
            Hold::Cut { sides, from, was } => {
                self.cut = Some(match sides {
                    Some(sides) => {
                        cut::pulled(*was, *sides, (out.0 - from.0, out.1 - from.1), ratio, size)
                    }
                    None if (out.0 - from.0).hypot(out.1 - from.1) * self.view.k < SLIP => *was,
                    None => cut::drawn(*from, out, ratio, size),
                });
            }
            Hold::Pan { from, was } => {
                let to = pair(e.position);
                self.view.fits = false;
                (self.view.left, self.view.top) = (was.0 + to.0 - from.0, was.1 + to.1 - from.1);
            }
            Hold::Slide(_) => {
                self.hold = Some(hold);
                return self.slide(e.position, cx);
            }
        }
        self.hold = Some(hold);
        cx.notify();
    }

    pub(super) fn lifted(&mut self, _: &MouseUpEvent, cx: &mut Context<Self>) {
        let Some(hold) = self.hold.take() else {
            return;
        };
        cx.notify();
        match hold {
            Hold::Draw(mark) => {
                let per_dot = self.look().map_or(1., Look::per_dot);
                let far =
                    |a: &Dot, b: &Dot| (a.0 - b.0).hypot(a.1 - b.1) / per_dot * self.view.k > SLIP;
                let is_meant = match &mark.shape {
                    Shape::Arrow(a, b)
                    | Shape::Frame(a, b)
                    | Shape::Cover(a, b)
                    | Shape::Mosaic(a, b) => far(a, b),
                    _ => true,
                };
                if is_meant {
                    self.step(|look| look.marks.push(Arc::new(mark)));
                }
            }
            Hold::Move {
                index, now, moved, ..
            } if moved => self.step(|look| {
                if let Some(mark) = look.marks.get_mut(index) {
                    *mark = Arc::new(now);
                }
            }),
            _ => {}
        }
    }

    /// Nothing comes of what the hand did, and what was moved is where it was.
    pub(super) fn let_go(&mut self, hold: Hold) {
        if let Hold::Cut { was, .. } = hold {
            self.cut = Some(was);
        }
    }

    pub(super) fn scrolled(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.work.is_none() || self.hold.is_some() {
            return;
        }
        let by = pair(e.delta.pixel_delta(px(40.)));
        match e.delta {
            // Two fingers on a touchpad move it, as everywhere.
            ScrollDelta::Pixels(_) if !e.modifiers.control => {
                if !self.view.fits {
                    self.view.left += by.0;
                    self.view.top += by.1;
                }
            }
            _ => {
                let at = pair(e.position - self.stage.origin);
                self.view.zoom(at, (by.1 * 0.0025).exp());
            }
        }
        cx.notify();
    }

    pub(super) fn cursor(&self) -> CursorStyle {
        match (&self.hold, self.tool) {
            (Some(Hold::Pan { .. }), _) => CursorStyle::ClosedHand,
            (_, Some(Tool::Cut)) => {
                let sides = match &self.hold {
                    Some(Hold::Cut { sides, .. }) => *sides,
                    _ => self.over,
                };
                let whole = self.cut.zip(self.look());
                let all = whole.is_some_and(|(c, l)| c == cut::largest(l.size(), None));
                match sides {
                    Some(s) if (s.left && s.top) || (s.right && s.bottom) => {
                        CursorStyle::ResizeUpLeftDownRight
                    }
                    Some(s) if (s.right && s.top) || (s.left && s.bottom) => {
                        CursorStyle::ResizeUpRightDownLeft
                    }
                    Some(s) if s.left || s.right => CursorStyle::ResizeLeftRight,
                    Some(s) if s.top || s.bottom => CursorStyle::ResizeUpDown,
                    Some(_) if !all => CursorStyle::OpenHand,
                    _ => CursorStyle::Crosshair,
                }
            }
            (_, Some(Tool::Words)) => CursorStyle::IBeam,
            (_, None | Some(Tool::Size)) => CursorStyle::Arrow,
            _ => CursorStyle::Crosshair,
        }
    }
}

/// The nearest place that is straight or half way between from there.
fn straight(from: Dot, to: Dot) -> Dot {
    let (x, y) = (to.0 - from.0, to.1 - from.1);
    let step = std::f32::consts::FRAC_PI_4;
    let (sin, cos) = ((y.atan2(x) / step).round() * step).sin_cos();
    let far = x * cos + y * sin;
    (from.0 + cos * far, from.1 + sin * far)
}

fn square(from: Dot, to: Dot) -> Dot {
    let (x, y) = (to.0 - from.0, to.1 - from.1);
    let side = x.abs().max(y.abs());
    (from.0 + side.copysign(x), from.1 + side.copysign(y))
}
