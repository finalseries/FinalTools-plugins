//! The handheld around a game, drawn here and like none that was sold. What is held lights up on it.

use gpui::prelude::*;
use gpui::{
    canvas, div, linear_color_stop, linear_gradient, point, px, quad, rgba, size, Background,
    Bounds, BoxShadow, Corners, Div, FontWeight, Hsla, PathBuilder, Pixels, Point, Window,
};
use mgba_core::button;

use super::photo::Photo;
use super::stage::layer;

/// Where the game is in a panel: its middle, and how high it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    pub high: f32,
}

impl Spot {
    /// All of a panel.
    pub fn full(panel: (f32, f32)) -> Spot {
        Spot {
            x: panel.0 / 2.,
            y: panel.1 / 2.,
            high: panel.1,
        }
    }

    pub fn toward(self, to: Spot, part: f32) -> Spot {
        let between = |a: f32, b: f32| a + (b - a) * part;
        Spot {
            x: between(self.x, to.x),
            y: between(self.y, to.y),
            high: between(self.high, to.high),
        }
    }

    pub fn bounds(self, ratio: f32) -> Bounds<Pixels> {
        let wide = self.high * ratio;
        Bounds::new(
            point(px(self.x - wide / 2.), px(self.y - self.high / 2.)),
            size(px(wide), px(self.high)),
        )
    }
}

/// What is around a game.
pub enum Around {
    Drawn(Shell),
    Photo(Photo),
}

impl Around {
    pub fn spot(&self, panel: (f32, f32)) -> Spot {
        match self {
            Around::Drawn(shell) => Spot {
                high: shell.high,
                ..Spot::full(panel)
            },
            Around::Photo(photo) => photo.spot(),
        }
    }

    /// `picture` is where the game is painted now.
    pub fn paint(
        self,
        picture: Bounds<Pixels>,
        held: u16,
        goes: bool,
        corners: Corners<Pixels>,
    ) -> Div {
        match self {
            Around::Drawn(shell) => shell.paint(picture, held, goes, corners),
            Around::Photo(photo) => photo.paint(held, corners),
        }
    }
}

/// The panel that the numbers here are of.
const HIGH: f32 = 552.;
/// How far the keys reach to each side of their middle.
const REACH: f32 = 157.;
/// The middle of a cross, or of the two buttons, to one of its arms, or of them.
const ARM: f32 = 18.;
const LONG: f32 = 62.;
const APART: f32 = 34.7;
const TILT: f32 = -24.;

/// Where the parts are for a panel and a game.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shell {
    /// The game is for the console with the wide picture, which has two keys more.
    wide: bool,
    /// How high the picture is, and what of the glass is around it.
    high: f32,
    rim: f32,
    /// How large the parts are, and those beside the picture, for which there may be little room.
    all: f32,
    part: f32,
    left: Point<f32>,
    right: Point<f32>,
}

/// Whether a game is for the console with the wide picture.
pub fn is_wide(ratio: f32) -> bool {
    ratio > 1.3
}

impl Shell {
    /// None where there is no room for one beside the picture.
    pub fn of(panel: (f32, f32), ratio: f32) -> Option<Shell> {
        let all = panel.1 / HIGH;
        let wide = is_wide(ratio);
        let (high, rim) = match wide {
            true => (450. * all, 17. * all),
            false => (498. * all, 20. * all),
        };
        let side = (panel.0 - high * ratio) / 2. - rim;
        let part = (side / REACH).min(all);
        (part > all * 0.6).then(|| Shell {
            wide,
            high,
            rim,
            all,
            part,
            left: point(side / 2., panel.1 / 2.),
            right: point(panel.0 - side / 2., panel.1 / 2.),
        })
    }

    /// The two buttons, B first.
    fn round(&self) -> [Point<f32>; 2] {
        let (sin, cos) = TILT.to_radians().sin_cos();
        [-APART, APART].map(|far| {
            let far = far * self.part;
            point(self.right.x + far * cos, self.right.y + far * sin)
        })
    }

    /// The glass is around the picture on its whole way.
    fn paint(
        self,
        picture: Bounds<Pixels>,
        held: u16,
        goes: bool,
        corners: Corners<Pixels>,
    ) -> Div {
        let colors = Colors::of(self.wide);
        let letters = self.round().into_iter().zip(["B", "A"]).map(|(at, name)| {
            let wide = 40. * self.part;
            div()
                .absolute()
                .left(px(at.x - wide / 2.))
                .top(px(at.y - wide / 2.))
                .size(px(wide))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(19. * self.part))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(gpui::white().opacity(0.94))
                .child(name)
        });
        let parts = canvas(
            |_, _, _| {},
            move |whole, (), window, _| {
                filled(whole, corners, down(colors.body), window);
                let mut pen = Pen {
                    origin: whole.origin,
                    large: self.all,
                    window,
                };
                if self.wide {
                    self.shoulders(&colors, held, &mut pen);
                }
                let mut glass = picture.dilate(px(self.rim));
                glass.origin += whole.origin;
                pen.glass(glass, 22.6 * self.all);
                pen.large = self.part;
                self.light(goes, &mut pen);
                self.cross(&colors, held, &mut pen);
                self.small(&colors, held, &mut pen);
                self.buttons(&colors, held, &mut pen);
                self.speaker(&colors, &mut pen);
            },
        );
        layer().child(parts.size_full()).children(letters)
    }

    fn shoulders(&self, colors: &Colors, held: u16, pen: &mut Pen) {
        for (at, key) in [(self.left, button::L), (self.right, button::R)] {
            let at = point(at.x, 0.);
            let bounds = pen.bounds(at, (0., 2.), (96., 24.));
            pen.key(bounds, 9., colors.key, held & key != 0, colors.lit);
        }
    }

    fn light(&self, goes: bool, pen: &mut Pen) {
        let color: Hsla = rgba(if goes { 0x5be37dff } else { 0xffb340ff }).into();
        for (wide, strong) in [(20., 0.22), (8., 1.)] {
            pen.disc(self.left, (0., -127.), wide, color.opacity(strong));
        }
    }

    fn cross(&self, colors: &Colors, held: u16, pen: &mut Pen) {
        pen.disc(self.left, (0., 0.), 139., colors.well);
        let [across, along] = [(LONG * 2., ARM * 2.), (ARM * 2., LONG * 2.)]
            .map(|s| pen.bounds(self.left, (0., 0.), s));
        let round = Corners::all(px(6. * pen.large));
        for bounds in [across, along] {
            pen.shadow(bounds, round, 0.34);
        }
        let mut shape = PathBuilder::fill();
        // Around it, from the left end of the upper arm.
        let (a, l, r) = (ARM, LONG, 6.);
        let quarter = [(-a, -l + r, -a + r, -l), (a - r, -l, a, -l + r)];
        let turned = |x: f32, y: f32, turn: usize| match turn {
            0 => (x, y),
            1 => (-y, x),
            2 => (-x, -y),
            _ => (y, -x),
        };
        for turn in 0..4 {
            for (n, (x, y, to_x, to_y)) in quarter.into_iter().enumerate() {
                let from = pen.at(self.left, turned(x, y, turn));
                match (turn, n) {
                    (0, 0) => shape.move_to(from),
                    _ => shape.line_to(from),
                }
                let radius = px(r * pen.large);
                let to = pen.at(self.left, turned(to_x, to_y, turn));
                shape.arc_to(point(radius, radius), px(0.), false, true, to);
            }
            shape.line_to(pen.at(self.left, turned(a, -a, turn)));
        }
        shape.close();
        pen.path(shape, down(colors.key));
        let keys = [button::UP, button::RIGHT, button::DOWN, button::LEFT];
        for (turn, key) in keys.into_iter().enumerate() {
            let is = held & key != 0;
            if is {
                let mut arm = PathBuilder::fill();
                let radius = px(r * pen.large);
                arm.move_to(pen.at(self.left, turned(-a, -a, turn)));
                for (x, y, to_x, to_y) in quarter {
                    arm.line_to(pen.at(self.left, turned(x, y, turn)));
                    let to = pen.at(self.left, turned(to_x, to_y, turn));
                    arm.arc_to(point(radius, radius), px(0.), false, true, to);
                }
                arm.line_to(pen.at(self.left, turned(a, -a, turn)));
                arm.close();
                pen.path(arm, colors.lit.into());
            }
            let mut arrow = PathBuilder::fill();
            arrow.move_to(pen.at(self.left, turned(0., -51., turn)));
            arrow.line_to(pen.at(self.left, turned(6., -41.5, turn)));
            arrow.line_to(pen.at(self.left, turned(-6., -41.5, turn)));
            arrow.close();
            let strong = if is { 0.95 } else { 0.3 };
            pen.path(arrow, gpui::white().opacity(strong).into());
        }
        pen.disc(self.left, (0., 0.), 22., gpui::black().opacity(0.24));
    }

    /// Select and start.
    fn small(&self, colors: &Colors, held: u16, pen: &mut Pen) {
        for (x, key) in [(-29., button::SELECT), (29., button::START)] {
            let bounds = pen.bounds(self.left, (x, 127.), (41., 13.));
            pen.key(bounds, 6.5, colors.key, held & key != 0, colors.lit);
        }
    }

    fn buttons(&self, colors: &Colors, held: u16, pen: &mut Pen) {
        let [b, a] = self.round();
        // What they lie in: two half circles, and what is between them.
        let far = 33.5;
        let (sin, cos) = TILT.to_radians().sin_cos();
        let (x, y) = (-sin * far, cos * far);
        let radius = px(far * pen.large);
        let mut well = PathBuilder::fill();
        well.move_to(pen.at(b, (x, y)));
        well.arc_to(
            point(radius, radius),
            px(0.),
            false,
            true,
            pen.at(b, (-x, -y)),
        );
        well.line_to(pen.at(a, (-x, -y)));
        well.arc_to(
            point(radius, radius),
            px(0.),
            false,
            true,
            pen.at(a, (x, y)),
        );
        well.close();
        pen.path(well, colors.well.into());
        for (at, key) in [(b, button::B), (a, button::A)] {
            let is = held & key != 0;
            // Pressed, it is lower.
            let wide = if is { 49. } else { 52. };
            let bounds = pen.bounds(at, (0., 0.), (wide, wide));
            let round = Corners::all(bounds.size.width / 2.);
            if is {
                let glow = BoxShadow::new(px(0.), px(0.), colors.glow.opacity(0.9));
                let glow = glow.blur_radius(px(20. * pen.large));
                pen.window.paint_drop_shadows(bounds, round, &[glow]);
            } else {
                pen.shadow(bounds, round, 0.34);
            }
            let color = if is { colors.pressed } else { colors.button };
            filled(bounds, round, down(color), pen.window);
        }
    }

    fn speaker(&self, colors: &Colors, pen: &mut Pen) {
        for row in 0..4 {
            for column in 0..5 {
                let at = ((column as f32 - 2.) * 14.7, 113. + row as f32 * 14.7);
                pen.disc(self.right, at, 6.6, colors.hole);
            }
        }
    }
}

type Two = (Hsla, Hsla);

struct Colors {
    body: Two,
    key: Two,
    button: Two,
    pressed: Two,
    /// A key that is held, and what shines from under a button.
    lit: Hsla,
    glow: Hsla,
    well: Hsla,
    hole: Hsla,
}

impl Colors {
    fn of(wide: bool) -> Colors {
        let one = |v: u32| Hsla::from(rgba(v));
        let two = |a, b| (one(a), one(b));
        match wide {
            true => Colors {
                body: two(0x3a3d44ff, 0x24262bff),
                key: two(0x53565eff, 0x15161aff),
                button: two(0xff9068ff, 0xf65f30ff),
                pressed: two(0xffc2a4ff, 0xff8c5fff),
                lit: one(0xff7a4aff),
                glow: one(0xff7a4aff),
                well: one(0x0000002e),
                hole: one(0x0e0f12a6),
            },
            false => Colors {
                body: two(0xf3eee6ff, 0xd9d1c5ff),
                key: two(0x4c4d52ff, 0x262525ff),
                button: two(0xf17c5aff, 0xdf4a25ff),
                pressed: two(0xffb79fff, 0xfb7a53ff),
                lit: one(0xf4683fff),
                glow: one(0xf4683fff),
                well: one(0x8d84782e),
                hole: one(0x8d847899),
            },
        }
    }
}

fn down(colors: Two) -> Background {
    linear_gradient(
        180.,
        linear_color_stop(colors.0, 0.),
        linear_color_stop(colors.1, 1.),
    )
}

pub fn filled(
    bounds: Bounds<Pixels>,
    round: Corners<Pixels>,
    color: impl Into<Background>,
    window: &mut Window,
) {
    let none = gpui::transparent_black();
    window.paint_quad(quad(bounds, round, color, px(0.), none, Default::default()));
}

/// Paints parts around a middle.
struct Pen<'a> {
    origin: Point<Pixels>,
    large: f32,
    window: &'a mut Window,
}

impl Pen<'_> {
    fn at(&self, middle: Point<f32>, (x, y): (f32, f32)) -> Point<Pixels> {
        let x = middle.x + x * self.large;
        let y = middle.y + y * self.large;
        self.origin + point(px(x), px(y))
    }

    fn bounds(&self, middle: Point<f32>, at: (f32, f32), of: (f32, f32)) -> Bounds<Pixels> {
        let from = (at.0 - of.0 / 2., at.1 - of.1 / 2.);
        let of = size(px(of.0 * self.large), px(of.1 * self.large));
        Bounds::new(self.at(middle, from), of)
    }

    fn disc(&mut self, middle: Point<f32>, at: (f32, f32), wide: f32, color: Hsla) {
        let bounds = self.bounds(middle, at, (wide, wide));
        let round = Corners::all(bounds.size.width / 2.);
        filled(bounds, round, color, self.window);
    }

    fn path(&mut self, path: PathBuilder, color: Background) {
        if let Ok(path) = path.build() {
            self.window.paint_path(path, color);
        }
    }

    fn shadow(&mut self, bounds: Bounds<Pixels>, round: Corners<Pixels>, strong: f32) {
        let falls = px(4. * self.large);
        let shadow = BoxShadow::new(px(0.), falls, gpui::black().opacity(strong));
        let shadow = shadow.blur_radius(px(9. * self.large));
        self.window.paint_drop_shadows(bounds, round, &[shadow]);
    }

    fn key(&mut self, bounds: Bounds<Pixels>, round: f32, color: Two, held: bool, lit: Hsla) {
        let round = Corners::all(px(round * self.large));
        self.shadow(bounds, round, 0.34);
        match held {
            true => filled(bounds, round, lit, self.window),
            false => filled(bounds, round, down(color), self.window),
        }
    }

    fn glass(&mut self, bounds: Bounds<Pixels>, round: f32) {
        let color = Hsla::from(rgba(0x0b0c0eff));
        let line = gpui::white().opacity(0.13);
        let round = Corners::all(px(round));
        let glass = quad(bounds, round, color, px(1.), line, Default::default());
        self.window.paint_quad(glass);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_beside_the_picture_and_in_the_panel() {
        for ratio in [240. / 160., 160. / 144.] {
            for panel in [(980., 552.), (980., 480.), (1960., 1104.)] {
                let shell = Shell::of(panel, ratio).unwrap();
                let side = (panel.0 - shell.high * ratio) / 2. - shell.rim;
                assert!(shell.high + shell.rim * 2. < panel.1);
                let [b, a] = shell.round();
                let far = 33.5 * shell.part;
                assert!(a.x + far <= panel.0 && b.x - far >= panel.0 - side);
                assert!(shell.left.x - 69.5 * shell.part >= 0.);
                assert!(shell.left.x + 69.5 * shell.part <= side);
            }
        }
        // As high as it is wide: the picture is all there is room for.
        assert_eq!(Shell::of((700., 552.), 1.5), None);
    }
}
