//! The empty canvas: three of the person's pictures like photographs on a table, and one line to begin with. The window can
//! turn no picture, so they are turned here.

use gpui::{div, img, px, AnyElement, FontWeight, MouseButton, MouseDownEvent};
use image::{Rgba, RgbaImage};
use lang::{tr, trf};

use super::parts::tip;
use super::shown::{Look, Shown};
use super::*;

/// A photograph's side and how round it is, and that of the picture it is in with its shadow; all as they are seen.
const SIDE: f32 = 112.;
const ROUND: f32 = 18.;
const ALL: f32 = 176.;
/// It is made twice as fine.
const FINE: f32 = 2.;

/// How far a place is from a square with round corners, less than nothing within it.
fn off(x: f32, y: f32, half: f32) -> f32 {
    let (x, y) = (x.abs() - half + ROUND, y.abs() - half + ROUND);
    x.max(0.).hypot(y.max(0.)) + x.max(y).min(0.) - ROUND
}

/// The middle of a picture as a photograph with a soft shadow, turned by so many degrees.
pub(super) fn card(picture: &RgbaImage, turned: f32) -> RgbaImage {
    let (sin, cos) = turned.to_radians().sin_cos();
    let (w, h) = (picture.width() as f32, picture.height() as f32);
    let short = w.min(h);
    let at = |x: f32, y: f32| {
        let of = |v: f32, side: f32| {
            let v = side / 2. + v / SIDE * short - 0.5;
            v.clamp(0., side - 1.)
        };
        let (x, y) = (of(x, w), of(y, h));
        let next = |v: f32, side: u32| ((v as u32) + 1).min(side - 1);
        let (l, t) = (x as u32, y as u32);
        let (r, b) = (next(x, picture.width()), next(y, picture.height()));
        let (fx, fy) = (x.fract(), y.fract());
        std::array::from_fn::<f32, 4, _>(|c| {
            let p = |x, y| f32::from(picture.get_pixel(x, y).0[c]);
            let above = p(l, t) * (1. - fx) + p(r, t) * fx;
            let below = p(l, b) * (1. - fx) + p(r, b) * fx;
            above * (1. - fy) + below * fy
        })
    };
    let side = (ALL * FINE) as u32;
    RgbaImage::from_fn(side, side, |x, y| {
        let of = |v: u32| (v as f32 + 0.5) / FINE - ALL / 2.;
        let (x, y) = (of(x), of(y));
        let turn = |x: f32, y: f32| (x * cos + y * sin, y * cos - x * sin);
        let (px, py) = turn(x, y);
        let on = (0.5 - off(px, py, SIDE / 2.) * FINE).clamp(0., 1.);
        let (sx, sy) = turn(x, y - 7.);
        let far = (1. - (off(sx, sy, SIDE / 2.) + 6.) / 26.).clamp(0., 1.);
        let shadow = far * far * 0.2 * (1. - on);
        let own = at(px, py);
        let alpha = on * own[3] / 255.;
        let all = alpha + shadow;
        let color = |c: usize| {
            let v = if all > 0. { own[c] * alpha / all } else { 0. };
            v.round() as u8
        };
        Rgba([color(0), color(1), color(2), (all * 255.).round() as u8])
    })
}

impl Desk {
    /// What there is to say as long as nothing is on the canvas.
    pub(super) fn welcome(&mut self, left: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.board.graph.nodes.is_empty() {
            return None;
        }
        let paths: Vec<PathBuf> = self
            .shelf
            .all
            .iter()
            .take(3)
            .map(|i| i.path.clone())
            .collect();
        let (w, h) = self.room;
        let middle = left + (w - left) / 2.;
        let open = self
            .moves
            .to(Key::Fan, if self.shelf.fan { 1. } else { 0. });
        let count = paths.len();
        // The last one lies on top, in the middle.
        let places: &[f32] = match count {
            3 => &[-1., 1., 0.],
            2 => &[-0.5, 0.5],
            _ => &[0.],
        };
        let mut fan = Vec::new();
        for (n, (path, k)) in paths.into_iter().zip(places).enumerate() {
            let shown = self.picture(&path, Look::Fan((k * 9.) as i8), cx);
            let Shown::There(image) = shown else { continue };
            let x = middle + k * (72. + 26. * open) - ALL / 2.;
            let y = h / 2. - 131. + k * k * (9. - 2. * open) - ALL / 2.;
            // The empty edge around it is not to be taken hold of.
            let edge = (ALL - SIDE) / 2.;
            let held = path.clone();
            fan.push(
                img(image)
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .size(px(ALL))
                    .into_any_element(),
            );
            fan.push(
                div()
                    .id(("fan", n))
                    .absolute()
                    .left(px(x + edge))
                    .top(px(y + edge))
                    .size(px(SIDE))
                    .cursor(gpui::CursorStyle::OpenHand)
                    .tooltip(tip(tr!(
                        "拖到下面接着改，或点开看",
                        "Drag down to change it, or click to view"
                    )))
                    .on_hover(cx.listener(|d, on: &bool, _, cx| {
                        d.shelf.fan = *on;
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |d, e: &MouseDownEvent, _, cx| {
                            d.take_from_shelf(held.clone(), e, cx);
                        }),
                    )
                    .into_any_element(),
            );
        }
        let draw = self.usual();
        let pays = self.can_pay(draw.lane);
        let line = match (pays, draw.lane, count) {
            (false, Lane::Account, _) => tr!(
                "先登录 ChatGPT，或填一个密钥，就能画了",
                "To start creating, sign in to ChatGPT or add an API key"
            )
            .to_string(),
            (false, ..) => tr!(
                "先填好密钥，或登录 ChatGPT，就能画了",
                "To start creating, add your API key or sign in to ChatGPT"
            )
            .to_string(),
            (true, Lane::Account, _) => {
                let who = if self.wallet.by_codex() {
                    tr!(
                        "用 Codex 登录的 ChatGPT 订阅画，不另收费。",
                        "Uses the ChatGPT subscription you’re signed in to in Codex, at no extra cost."
                    )
                } else {
                    tr!(
                        "用 ChatGPT 订阅画，不另收费。",
                        "Uses your ChatGPT subscription, at no extra cost."
                    )
                };
                match count {
                    0 => who.to_string(),
                    _ => trf!(
                        "{who}也可以把上面的图拖下来接着改。",
                        "{who} You can also drag an image down from above to change it."
                    ),
                }
            }
            (true, ..) => trf!(
                "用 {} 画，从你的密钥扣。",
                "Creates with {}, charged to your key.",
                draw.model_name()
            ),
        };
        let button = (!pays).then(|| {
            div()
                .id("go_to_account")
                .mt(px(10.))
                .px(px(14.))
                .h(px(32.))
                .flex()
                .items_center()
                .rounded(px(16.))
                .bg(theme::fill())
                .text_color(theme::text())
                .cursor(gpui::CursorStyle::PointingHand)
                .hover(|s| s.opacity(0.8))
                .on_click(cx.listener(|d, _, _, cx| d.open_sheet(cx)))
                .child(tr!("登录或填密钥", "Sign In or Add a Key"))
        });
        let title = div()
            .absolute()
            .left(px(left))
            .right_0()
            .top(px(h / 2. - if count > 0 { 38. } else { 62. }))
            .text_center()
            .text_size(px(30.))
            .line_height(px(44.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(WHAT.s());
        let below = div()
            .absolute()
            .left(px(left))
            .right_0()
            .top(px(h / 2. + 124.))
            .px(px(24.))
            .flex()
            .flex_col()
            .items_center()
            .text_center()
            .text_color(theme::faint())
            .child(line)
            .children(button);
        let all = div()
            .absolute()
            .inset_0()
            .children(fan)
            .child(title)
            .child(below);
        Some(all.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_photograph_is_turned_and_has_round_corners_and_a_shadow() {
        let red = RgbaImage::from_pixel(300, 200, Rgba([200, 30, 30, 255]));
        for turned in [0., 9., -9.] {
            let card = card(&red, turned);
            let side = card.width();
            let at = |x: f32, y: f32| {
                let of = |v: f32| ((v + ALL / 2.) * FINE) as u32;
                card.get_pixel(of(x), of(y)).0
            };
            assert_eq!(at(0., 0.), [200, 30, 30, 255]);
            assert_eq!(at(0., -40.)[3], 255);
            assert!(at(0., 64.)[3] > 10 && at(0., 64.)[3] < 90, "the shadow");
            assert!(at(55., 55.)[3] < 90, "a corner");
            for (x, y) in [(0, 0), (side - 1, 0), (0, side - 1), (side - 1, side - 1)] {
                assert_eq!(card.get_pixel(x, y).0[3], 0);
            }
        }
        let (left, right) = (card(&red, 9.), card(&red, -9.));
        assert_ne!(left, right);
    }
}
