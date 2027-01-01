//! The mouse, with what it did written beside it.

use gpui::prelude::*;
use gpui::{black, div, linear_color_stop, linear_gradient, px, Background, Div, FontWeight};
use lang::{tr, trf};

use super::drawn;
use crate::say;
use crate::state::{Button, Mouse};
use crate::svg::Sheet;
use crate::theme;

const BODY: &str = "M110 6C166 6 200 42 203 104C204.500 134 199.500 158 199 184C198.500 212 203 236 202 266C200 320 160 354 110 354S20 320 18 266C17 236 21.500 212 21 184C20.500 158 15.500 134 17 104C20 42 54 6 110 6Z";
/// The left half of the body below the buttons.
const FLANK: &str = "M110 169V354C60 354 20 320 18 266C17 236 21.500 212 21 184C21 180 21 175 21 171C50 163 80 160 110 159Z";
const LEFT: &str =
    "M109.200 9.500C57 10 24 46 20.800 104C20 130 27 150 25 167C54 159 82 157 109.200 157Z";
const FORWARD: &str = "M18 176C18.500 187 17.500 197 15.500 207Q16 210 19 210L28 209C30 197 31 187 30.500 176Q30 172 26 172L21 172Q18 172 18 176Z";
const BACK: &str = "M14.500 217C12 228 10.500 239 10.500 250Q11 254 14 254L22 253Q25 252 25 249C25 238 27 227 28.500 217Q28 213 25 213L18 213Q15 213 14.500 217Z";
const WHEEL: &str = "M110 42C117.700 42 124 48.300 124 56V98C124 105.700 117.700 112 110 112C102.300 112 96 105.700 96 98V56C96 48.300 102.300 42 110 42Z";
const TYRE: &str = "M110 50C115 50 119 54 119 59V95C119 100 115 104 110 104C105 104 101 100 101 95V59C101 54 105 50 110 50Z";

/// `None` draws one that nothing is known of, for the start.
pub fn picture(mouse: Option<&Mouse>, high: f32) -> Div {
    let mouse = mouse.cloned();
    let id = Some("mouse-body".into());
    let size = (220., 360.);
    let scale = high / 360.;
    drawn(id, (0., 0.), size, scale, move |sheet, window, _| {
        let press = |b| mouse.as_ref().and_then(|m| m.buttons.get(b));
        let tried = |b| mouse.is_none() || press(b).is_some();
        let face = |b| -> Background {
            match press(b) {
                Some(p) if p.down => theme::pressed(),
                Some(p) if p.extra > 0 => theme::alarmed(),
                _ if tried(b) => theme::part(),
                _ => theme::quiet().into(),
            }
        };
        sheet.shadow(BODY, theme::shade(), window);
        sheet.fill(BODY, theme::body(), window);
        sheet.line(BODY, 0.9, theme::edge(), window);
        // Darker towards the sides, as something round is.
        let round = linear_gradient(
            90.,
            linear_color_stop(black().opacity(0.13), 0.),
            linear_color_stop(black().opacity(0.), 0.55),
        );
        sheet.fill(FLANK, round, window);
        let round = linear_gradient(
            90.,
            linear_color_stop(black().opacity(0.), 0.45),
            linear_color_stop(black().opacity(0.13), 1.),
        );
        let other = sheet.mirrored(110.);
        other.fill(FLANK, round, window);
        sheet.fill(LEFT, face(Button::Left), window);
        other.fill(LEFT, face(Button::Right), window);
        let seam = "M23 169C78 155.500 142 155.500 197 169";
        sheet.line(seam, 1.2, theme::edge(), window);
        let light = gpui::white().opacity(0.28);
        sheet.moved(0., 2.).line(seam, 1., light, window);
        sheet.line("M110 9v148", 1.2, theme::edge(), window);
        sheet.fill(WHEEL, theme::hollow(), window);
        sheet.line(WHEEL, 1., theme::edge_soft(), window);
        let tyre = match press(Button::Middle) {
            Some(p) if p.down => theme::pressed(),
            Some(p) if p.extra > 0 => theme::alarmed(),
            _ => theme::stick(),
        };
        sheet.fill(TYRE, tyre, window);
        for y in [60., 68.5, 77., 85.5, 94.] {
            let light = gpui::white().opacity(0.22);
            (sheet.moved(0., y)).line("M103.500 0h13", 1.6, light, window);
        }
        for (path, button) in [(FORWARD, Button::Forward), (BACK, Button::Back)] {
            sheet.fill(path, face(button), window);
            match tried(button) {
                true => sheet.line(path, 0.9, theme::edge(), window),
                false => sheet.dashes(path, 0.9, [3., 2.5], theme::sleep_ink(), window),
            }
        }
    })
}

pub fn stage(mouse: &Mouse, scale: f32) -> Div {
    let s = move |n: f32| px(n * scale);
    let wires = |sheet: &Sheet, window: &mut gpui::Window, _: &mut gpui::App| {
        let color = theme::dim().opacity(0.45);
        let paths = "M176 62h148M176 186h118M176 226h114M584 62H436M584 144H440L396 100";
        sheet.line(paths, 1., color, window);
        for at in [(324., 62.), (436., 62.), (396., 100.)] {
            sheet.disc(at, 2.5, theme::dim(), window);
        }
    };
    let told = |button| match mouse.buttons.get(button) {
        Some(p) if p.extra > 0 => (
            tr!("出了两次", "Registered twice").to_owned(),
            theme::orange(),
            theme::orange(),
        ),
        Some(p) => (say::clicks(p.times), theme::ink(), theme::dim()),
        None => (
            tr!("还没测", "Not tested").into(),
            theme::dim(),
            theme::dim(),
        ),
    };
    let note = |name: &'static str, (says, ink, dim): (String, _, _), y: f32| {
        div()
            .absolute()
            .top(s(y))
            .text_size(s(13.))
            .line_height(s(18.))
            .text_color(dim)
            .child(
                div()
                    .text_size(s(15.))
                    .line_height(s(20.))
                    .text_color(ink)
                    .when(ink != dim || ink == theme::orange(), |d| {
                        d.font_weight(FontWeight::SEMIBOLD)
                    })
                    .child(name),
            )
            .child(says)
    };
    let left = |name, button, y| note(name, told(button), y).right(s(590.)).text_right();
    let turned = mouse.up + mouse.down;
    let pressed = mouse.buttons.times(Button::Middle);
    let bad = mouse.slips > 0 || (mouse.buttons.get(Button::Middle)).is_some_and(|p| p.extra > 0);
    let wheel = match (turned, pressed) {
        (0, 0) => (
            tr!("还没测", "Not tested").to_owned(),
            theme::dim(),
            theme::dim(),
        ),
        _ => {
            let says = say::turned(mouse);
            match bad {
                true => (says, theme::orange(), theme::orange()),
                false => (says, theme::ink(), theme::dim()),
            }
        }
    };
    let wheel = note(tr!("滚轮和中键", "Wheel and middle"), wheel, 126.)
        .left(s(590.))
        .when(turned + pressed > 0, |d| {
            d.child(div().child(match mouse.slips {
                0 => trf!(zh: ("按下 {pressed} 次"), en: ("{}", say::clicks(pressed))),
                n => trf!(
                    zh: ("往回跳了 {n} 次"),
                    en: ("Jumped back {}", lang::count(n, "time", "times"))
                ),
            }))
        });
    let id = Some("mouse-wires".into());
    drawn(id, (0., 0.), (760., 362.), scale, wires)
        .child(
            div()
                .absolute()
                .left(s(279.))
                .top(s(10.))
                .child(picture(Some(mouse), 330. * scale)),
        )
        .child(left(tr!("左键", "Left"), Button::Left, 44.))
        .child(left(tr!("前进", "Forward"), Button::Forward, 168.))
        .child(left(tr!("后退", "Back"), Button::Back, 210.))
        .child(note(tr!("右键", "Right"), told(Button::Right), 44.).left(s(590.)))
        .child(wheel)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_paths_are_whole() {
        for path in [
            super::BODY,
            super::FLANK,
            super::LEFT,
            super::FORWARD,
            super::BACK,
            super::WHEEL,
            super::TYRE,
        ] {
            assert!(crate::svg::tests::is_whole(path), "{path}");
        }
    }
}
