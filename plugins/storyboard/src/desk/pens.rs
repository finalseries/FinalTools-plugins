//! The pens at the left edge. The one in the hand sticks out.

use gpui::{canvas, fill, outline, size, AnyElement, BorderStyle, Hsla, PathBuilder};
use lang::Text;

use super::bars::{icon, over, tip};
use super::*;
use crate::{icons, theme};

/// Each of them, and from one to the next.
const PEN: (f32, f32) = (84., 44.);
const NEXT: f32 = 50.;
/// How much of one is out of the window, and how much less of the one in the hand.
const HIDDEN: f32 = 34.;
const OUT: f32 = 26.;

const RED: u32 = 0xd9372c;
const BLUE: u32 = 0x1f6fd6;
const SUN: u32 = 0xe0a100;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Ink,
    Draft,
    Eraser,
    Marker,
    Lasso,
}

const ALL: [(Kind, Text); 5] = [
    (Kind::Ink, Text::new("线稿笔（2）", "Ink Pen (2)")),
    (Kind::Draft, Text::new("草稿笔（1）", "Sketch Pen (1)")),
    (Kind::Eraser, Text::new("橡皮（E）", "Eraser (E)")),
    (Kind::Marker, Text::new("标记", "Marks")),
    (Kind::Lasso, Text::new("套索（L）", "Lasso (L)")),
];

impl Desk {
    fn has(&self, kind: Kind) -> bool {
        match kind {
            Kind::Ink => self.tool == Tool::Pen && self.layer == Layer::Ink,
            Kind::Draft => self.tool == Tool::Pen && self.layer == Layer::Draft,
            Kind::Eraser => self.tool == Tool::Eraser,
            Kind::Marker => self.tool.marks(),
            Kind::Lasso => self.tool == Tool::Lasso,
        }
    }

    /// The pen that is tapped is in the hand, and tapped again it shows what it can be.
    fn tap_pen(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let had = self.has(kind);
        if kind == Kind::Lasso {
            return match had {
                true => self.catch_all(cx),
                false => self.take(Tool::Lasso, cx),
            };
        }
        let shut = self.shut == Some(Card::Pen);
        match kind {
            Kind::Ink => self.draw_on(Layer::Ink, cx),
            Kind::Draft => self.draw_on(Layer::Draft, cx),
            Kind::Eraser => self.take(Tool::Eraser, cx),
            Kind::Marker => self.take(self.marker, cx),
            Kind::Lasso => {}
        }
        if (had || kind == Kind::Marker) && !(had && shut) {
            self.card = Some(Card::Pen);
        }
    }

    /// Where the card of the pen in the hand belongs.
    pub(super) fn pen_top(&self) -> f32 {
        let n = ALL.iter().position(|(kind, _)| self.has(*kind));
        self.frame().pens() + n.unwrap_or(0) as f32 * NEXT
    }

    pub(super) fn pens(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let top = self.frame().pens();
        // While the sounds are put where they belong nobody draws.
        let mixes = self.sounds.mixes;
        let there = if mixes { &[][..] } else { &ALL[..] };
        let pens = there.iter().enumerate().map(|(n, &(kind, says))| {
            let on = self.has(kind);
            let left = if on { OUT - HIDDEN } else { -HIDDEN };
            let says = match (on, kind) {
                (true, Kind::Lasso) => trf!(
                    "{says}，再点一下选中整格",
                    "{says}: click again to select everything"
                ),
                (true, _) => trf!(
                    "{says}，再点一下选粗细和颜色",
                    "{says}: click again for more"
                ),
                (false, _) => says.into(),
            };
            let look = self.look(kind);
            let paint = canvas(
                |_, _, _| (),
                move |at, (), window, _| look.paint(at.origin, window),
            );
            self.button(("pen", n), cx, move |desk, _, _, cx| desk.tap_pen(kind, cx))
                .absolute()
                .left(px(left))
                .top(px(top + n as f32 * NEXT))
                .w(px(PEN.0))
                .h(px(PEN.1))
                .when(!on, |d| d.hover(|d| d.left(px(left + 7.))))
                .tooltip(tip(says))
                .child(over(&self.solid))
                .child(paint.size_full())
                .when(kind == Kind::Marker, |d| {
                    let sign = icon(self.marker.sign(), gpui::white());
                    d.child(sign.absolute().left(px(35.)).top(px(13.)))
                })
                .into_any_element()
        });
        let mut all: Vec<_> = pens.collect();
        let under = if mixes {
            80.
        } else {
            top + ALL.len() as f32 * NEXT + 14.
        };
        let (undo, redo) = self.history.can();
        let steps = [
            (
                icons::UNDO,
                tr!("撤销（Ctrl+Z）", "Undo (Ctrl+Z)"),
                undo,
                true,
            ),
            (
                icons::REDO,
                tr!("重做（Ctrl+Y）", "Redo (Ctrl+Y)"),
                redo,
                false,
            ),
        ];
        for (n, (data, says, can, back)) in steps.into_iter().enumerate() {
            let color = if can { theme::text() } else { theme::pale() };
            let button = self
                .button(says, cx, move |desk, _, _, cx| desk.step(back, cx))
                .absolute()
                .left(px(12.))
                .top(px(under + n as f32 * 44.))
                .size(px(40.))
                .rounded(px(12.))
                .hover(|d| d.bg(theme::hover()))
                .tooltip(tip(says))
                .child(over(&self.solid))
                .child(icon(data, color).size(px(20.)));
            all.push(button.into_any_element());
        }
        all
    }

    fn look(&self, kind: Kind) -> Look {
        let tip = match kind {
            Kind::Ink => INKS[self.color],
            Kind::Draft => DRAFT,
            Kind::Eraser => 0xf1a7a0,
            Kind::Lasso if theme::dark() => 0xf0f0f3,
            Kind::Lasso => 0x1c1c1e,
            Kind::Marker => match self.marker {
                Tool::Camera | Tool::Frame => RED,
                Tool::Subject => BLUE,
                Tool::Light => SUN,
                Tool::Words => 0x1c1c1e,
                _ => 0x6c6c73,
            },
        };
        let rubs = match self.rubs.unwrap_or(self.layer) {
            Layer::Draft => DRAFT,
            Layer::Ink => 0x1c1c1e,
        };
        Look {
            kind,
            tip: gpui::rgb(tip).into(),
            rubs: gpui::rgb(rubs).into(),
            wide: PENS[self.widths[1]].min(30.),
        }
    }
}

/// What a pen looks like.
struct Look {
    kind: Kind,
    tip: Hsla,
    /// What the eraser rubs out.
    rubs: Hsla,
    wide: f32,
}

impl Look {
    fn paint(&self, from: Point<Pixels>, window: &mut Window) {
        let shape = |points: &[(f32, f32)], color: Hsla, window: &mut Window| {
            let mut path = PathBuilder::fill();
            let points: Vec<_> = points
                .iter()
                .map(|(x, y)| from + point(px(*x), px(*y)))
                .collect();
            path.add_polygon(&points, true);
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        };
        let edge = gpui::black().opacity(0.14);
        let gray = |v: u32| Hsla::from(gpui::rgb(v));
        let body = gray(if theme::dark() { 0xd9d9de } else { 0xffffff });
        match self.kind {
            Kind::Ink => {
                let dark = gray(if theme::dark() { 0xe6e6ea } else { 0x2c2c30 });
                let barrel = [
                    (0., 11.),
                    (48., 11.),
                    (54., 14.),
                    (54., 30.),
                    (48., 33.),
                    (0., 33.),
                ];
                shape(&barrel, dark, window);
                let neck = [(54., 14.), (68., 19.5), (68., 24.5), (54., 30.)];
                shape(&neck, gray(0xa9a9b1), window);
                let w = 1.5 + self.wide * 0.18;
                shape(
                    &[(68., 22. - w), (76., 22.), (68., 22. + w)],
                    self.tip,
                    window,
                );
                let dot = Bounds {
                    origin: from + point(px(25.), px(17.)),
                    size: size(px(10.), px(10.)),
                };
                window.paint_quad(fill(dot, self.tip).corner_radii(px(5.)));
                let ring = outline(dot, gpui::white().opacity(0.5), BorderStyle::Solid);
                window.paint_quad(ring.corner_radii(px(5.)));
            }
            Kind::Draft => {
                shape(
                    &[(0., 11.), (50., 11.), (50., 33.), (0., 33.)],
                    self.tip,
                    window,
                );
                let light = gpui::white().opacity(0.22);
                shape(
                    &[(0., 18.3), (50., 18.3), (50., 25.7), (0., 25.7)],
                    light,
                    window,
                );
                let wood = [(50., 11.), (74., 20.5), (74., 23.5), (50., 33.)];
                shape(&wood, gray(0xf0d9b8), window);
                let lead = [(66., 17.3), (75., 20.9), (75., 23.1), (66., 26.7)];
                shape(&lead, self.tip, window);
            }
            Kind::Eraser => {
                let part = |x: f32, w: f32| Bounds {
                    origin: from + point(px(x), px(9.)),
                    size: size(px(w), px(26.)),
                };
                window.paint_quad(fill(part(46., 28.), self.tip).corner_radii(px(8.)));
                window.paint_quad(fill(part(0., 50.), body));
                window.paint_quad(outline(part(-2., 52.), edge, BorderStyle::Solid));
                window.paint_quad(fill(part(44., 8.), self.rubs));
            }
            Kind::Marker => {
                let barrel = [
                    (0., 8.),
                    (50., 8.),
                    (58., 14.),
                    (58., 30.),
                    (50., 36.),
                    (0., 36.),
                ];
                shape(&barrel, self.tip, window);
                shape(
                    &[(58., 15.), (66., 15.), (66., 29.), (58., 29.)],
                    body,
                    window,
                );
                let felt = [(66., 16.), (76., 19.), (76., 27.), (66., 28.)];
                shape(&felt, self.tip, window);
            }
            Kind::Lasso => {
                let barrel = [
                    (0., 14.),
                    (44., 14.),
                    (49., 17.),
                    (49., 27.),
                    (44., 30.),
                    (0., 30.),
                ];
                let gray = gray(if theme::dark() { 0xb9b9c0 } else { 0x6c6c73 });
                shape(&barrel, gray, window);
                let at = |x: f32, y: f32| from + point(px(x), px(y));
                let mut rope = PathBuilder::stroke(px(2.4)).dash_array(&[px(4.5), px(3.)]);
                rope.move_to(at(49., 22.));
                rope.cubic_bezier_to(at(76., 20.), at(52., 11.), at(73., 9.));
                rope.cubic_bezier_to(at(54., 28.), at(78., 29.), at(63., 34.));
                if let Ok(rope) = rope.build() {
                    window.paint_path(rope, self.tip);
                }
            }
        }
    }
}
