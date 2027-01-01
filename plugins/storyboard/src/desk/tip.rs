//! The end of the pen: how wide it is, how steady the hand is, and the circle that shows where it would draw.

use gpui::{outline, size, BorderStyle};

use super::*;
use crate::hand::REACH;

/// How wide a pen and an eraser are, and how large letters are, in units of a picture.
pub(super) const PENS: [f32; 8] = [1.5, 3., 4.5, 6., 9., 14., 24., 40.];
pub(super) const ERASERS: [f32; 8] = [6., 16., 26., 40., 64., 100., 160., 260.];
pub(super) const LETTERS: [f32; 8] = [20., 28., 35., 42., 52., 64., 84., 110.];
/// How much nearer one press of a key goes.
const NEARER: f32 = 1.25;

impl Desk {
    /// Which of the widths the tool has.
    pub(super) fn has_width(&self) -> Option<usize> {
        match (self.tool, self.layer) {
            (Tool::Pen, Layer::Draft) => Some(0),
            (Tool::Pen, Layer::Ink) => Some(1),
            (Tool::Eraser, _) => Some(2),
            (Tool::Words, _) => Some(3),
            _ => None,
        }
    }

    /// The next width, or the one before.
    pub(super) fn widen(&mut self, more: bool, cx: &mut Context<Self>) {
        let Some(which) = self.has_width() else {
            return self.say(
                tr!(
                    "先拿笔、橡皮或写字，再调大小",
                    "Pick a pen, the eraser, or text first, then change its size"
                ),
                cx,
            );
        };
        let now = &mut self.widths[which];
        *now = if more {
            (*now + 1).min(PENS.len() - 1)
        } else {
            now.saturating_sub(1)
        };
        let name = [
            tr!("草稿笔", "Sketch pen"),
            tr!("线稿笔", "Ink pen"),
            tr!("橡皮", "Eraser"),
            tr!("字", "Text"),
        ][which];
        let said = trf!(
            "{name}的大小：第 {} 级，共 {} 级",
            "{name} size: {} of {}",
            *now + 1,
            PENS.len()
        );
        self.say(said, cx);
    }

    /// How far the line stays behind the hand, in units of a picture.
    pub(super) fn reach(&self) -> f32 {
        REACH[self.store.steady].1 / self.view.k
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
            // The circle goes along, and the cursor says what is there.
            if self.wall || matches!(self.tool, Tool::Pen | Tool::Eraser | Tool::Lasso) {
                cx.notify();
            }
        }
    }

    /// The circle that a pen pressed half would fill: its middle, and how far it reaches.
    pub(super) fn tip(&self) -> Option<(Point<Pixels>, f32)> {
        let at = self.over?;
        if self.space.is_some() || self.pan.is_some() || self.player.holds() {
            return None;
        }
        let wide = match self.live.as_ref().map(|l| &l.mark) {
            Some(Mark::Stroke(stroke)) => stroke.width,
            Some(_) => return None,
            None if !self.free(at) || self.film_seen().is_some() => return None,
            None => match self.has_width()? {
                2 => ERASERS[self.widths[2]],
                3 => return None,
                pen => PENS[self.widths[pen]],
            },
        };
        let far = wide / 2. * self.view.k;
        // Smaller ones are hidden by the cross.
        (far >= 3.).then_some((at, far))
    }

    pub(super) fn paint_tip(&self, window: &mut Window) {
        let Some((at, far)) = self.tip() else {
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
