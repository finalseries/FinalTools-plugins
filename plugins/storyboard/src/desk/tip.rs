//! The end of the pen: how wide it is, how steady the hand is, and the circle that shows where it would draw.

use gpui::{outline, size, BorderStyle};

use super::*;
use crate::hand::REACH;

/// How wide a pen and an eraser are, and how large letters are, in units of a picture.
pub(super) const PENS: [f32; 8] = [1.5, 3., 4.5, 6., 9., 14., 24., 40.];
pub(super) const ERASERS: [f32; 8] = [6., 16., 26., 40., 64., 100., 160., 260.];
pub(super) const LETTERS: [f32; 8] = [20., 28., 35., 42., 52., 64., 84., 110.];
/// Those that have a button.
pub(super) const USUAL: [usize; 3] = [1, 3, 5];

/// How much nearer one press of a key goes.
const NEARER: f32 = 1.25;

impl Desk {
    /// Which of the widths the tool has.
    fn has_width(&self) -> Option<usize> {
        match self.tool {
            Tool::Pen => Some(0),
            Tool::Eraser => Some(1),
            Tool::Words => Some(2),
            _ => None,
        }
    }

    /// The next width, or the one before.
    pub(super) fn widen(&mut self, more: bool, cx: &mut Context<Self>) {
        let Some(which) = self.has_width() else {
            return self.say("先选笔、橡皮或文字，再调大小", cx);
        };
        let now = &mut self.widths[which];
        *now = if more {
            (*now + 1).min(PENS.len() - 1)
        } else {
            now.saturating_sub(1)
        };
        let (name, all) = [("笔", PENS), ("橡皮", ERASERS), ("文字", LETTERS)][which];
        let said = format!("{name}的大小：第 {} 级，共 {} 级", *now + 1, all.len());
        self.say(said, cx);
    }

    /// As steady as the next one says, and after the last one not at all.
    pub(super) fn steady(&mut self, cx: &mut Context<Self>) {
        self.store.steady = (self.store.steady + 1) % REACH.len();
        self.store.keep();
        cx.notify();
    }

    /// How far the line stays behind the hand, in units of a picture that is so wide on the page.
    pub(super) fn reach(&self, area: Area) -> f32 {
        REACH[self.store.steady].1 / self.view.k * WIDE / area.w
    }

    /// Nearer or farther, where the mouse or the pen is.
    pub(super) fn zoom_by_key(&mut self, nearer: bool, cx: &mut Context<Self>) {
        let by = if nearer { NEARER } else { 1. / NEARER };
        let at = self.over.unwrap_or(self.bounds.center());
        self.zoom(at, by, cx);
    }

    /// The mouse or the pen is here.
    pub(super) fn hover(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let over = self.bounds.contains(&at).then_some(at);
        if over != self.over {
            self.over = over;
            if matches!(self.tool, Tool::Pen | Tool::Eraser) {
                cx.notify();
            }
        }
    }

    /// The circle that a pen pressed half would fill: its middle, and how far it reaches.
    pub(super) fn tip(&self, sheet: &Sheet) -> Option<(Point<Pixels>, f32)> {
        let at = self.over?;
        if self.space || self.pan.is_some() || self.menu.is_some() {
            return None;
        }
        let wide = match self.live.as_ref().map(|l| &l.mark) {
            Some(Mark::Stroke(stroke)) => stroke.width,
            Some(_) => return None,
            None => {
                let (x, y) = self.on_page(at);
                if !sheet.cells.iter().any(|c| c.has(x, y)) {
                    return None;
                }
                match self.tool {
                    Tool::Pen => PENS[self.widths[0]],
                    Tool::Eraser => ERASERS[self.widths[1]],
                    _ => return None,
                }
            }
        };
        let far = wide / 2. * sheet.cells.first()?.w / WIDE * self.view.k;
        // Smaller ones are hidden by the cross.
        (far >= 3.).then_some((at, far))
    }

    pub(super) fn paint_tip(&self, sheet: &Sheet, window: &mut Window) {
        let Some((at, far)) = self.tip(sheet) else {
            return;
        };
        if self.live.is_none() && !window.is_window_hovered() {
            return;
        }
        // One of the two is seen on whatever is there.
        for (far, color) in [(far + 1., gpui::white()), (far, gpui::black())] {
            let around = Bounds {
                origin: at - point(px(far), px(far)),
                size: size(px(far * 2.), px(far * 2.)),
            };
            let line = outline(around, color.opacity(0.7), BorderStyle::Solid);
            window.paint_quad(line.corner_radii(px(far)));
        }
    }
}
