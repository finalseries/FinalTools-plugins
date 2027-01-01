//! The pad between its two sticks, each drawn once more from above, larger.

use std::time::Duration;

use gpui::prelude::*;
use gpui::{div, px, Animation, AnimationExt, Background, Context, Div, FontWeight, Hsla};
use lang::tr;

use super::{drawn, label, View};
use crate::say;
use crate::state::{button, Pad, PadId, Stick, Trigger};
use crate::svg::Sheet;
use crate::theme;

const BODY: &str = "M170 64C200 56 232 62 280 62S360 56 390 64C440 74 470 112 492 190C510 255 522 316 492 338C462 358 428 318 398 284C382 266 362 258 330 258H230C198 258 178 266 162 284C132 318 98 358 68 338C38 316 50 255 68 190C90 112 120 74 170 64Z";
const GRIP: &str = "M74 196C58 254 44 314 72 333c22 14 50-18 78-52-34-10-60-38-76-85z";
const TRIGGER: &str = "M136 62C142 42 158 33 180 32C196 32 204 38 207 50L208 60Z";
const BUMPER: &str = "M119 90C124 64 150 48 182 48C204 48 222 52 234 62L232 74L150 92Z";
/// How far a trigger is pressed, around it.
const ARC: &str = "M118 42C134 24 154 15 186 14";
const CROSS: &str = "M215 174h14q3 0 3 3v17h17q3 0 3 3v14q0 3-3 3h-17v17q0 3-3 3h-14q-3 0-3-3v-17h-17q-3 0-3-3v-14q0-3 3-3h17v-17q0-3 3-3z";
const ARROW: &str = "M222 179.500l5 7h-10z";
const PILL: &str =
    "M6.500 0h11C21 0 24 3 24 6.500S21 13 17.500 13h-11C3 13 0 10 0 6.500S3 0 6.500 0z";

const CORNER: (f32, f32) = (36., 4.);
const SIZE: (f32, f32) = (488., 350.);
const STICKS: [((f32, f32), u8); 2] = [((170., 134.), button::LS), ((338., 204.), button::RS)];
const FACES: [(&str, u8, (f32, f32)); 4] = [
    ("Y", button::Y, (392., 104.)),
    ("X", button::X, (361., 134.)),
    ("B", button::B, (423., 134.)),
    ("A", button::A, (392., 164.)),
];

fn face(pad: Option<&Pad>, button: u8) -> Background {
    match pad.map(|p| p.buttons.get(button)) {
        None => theme::part(),
        Some(Some(p)) if p.down => theme::pressed(),
        Some(Some(p)) if p.extra > 0 => theme::alarmed(),
        Some(Some(_)) => theme::part(),
        Some(None) => theme::quiet().into(),
    }
}

fn ink(pad: Option<&Pad>, button: u8) -> Hsla {
    match pad.map(|p| p.buttons.get(button)) {
        None => theme::ink(),
        Some(Some(p)) if p.down => theme::white(),
        Some(Some(p)) if p.extra > 0 => theme::on_alert(),
        Some(Some(_)) => theme::ink(),
        Some(None) => theme::sleep_ink(),
    }
}

/// `None` draws one that nothing is known of, for the start.
pub fn picture(pad: Option<&Pad>, wide: f32) -> Div {
    let scale = wide / SIZE.0;
    let own = pad.cloned();
    let id = Some("pad-body".into());
    let picture = drawn(id, CORNER, SIZE, scale, move |sheet, window, _| {
        draw(own.as_ref(), sheet, window);
    });
    let at = |(x, y): (f32, f32)| (x - CORNER.0, y - CORNER.1);
    // One that is no Xbox pad has other names for them, or none.
    let named = pad.is_none_or(Pad::is_xbox);
    let faces = FACES.iter().filter(|_| named).map(|(name, button, place)| {
        label(*name, at(*place), 15., ink(pad, *button), scale).font_weight(FontWeight::SEMIBOLD)
    });
    let picture = picture.children(faces);
    let Some(pad) = pad else { return picture };
    let bumpers = [("LB", button::LB, 182.), ("RB", button::RB, 378.)];
    let bumpers = bumpers.into_iter().filter(|_| named);
    let bumpers = bumpers.map(|(name, button, x)| {
        let color = ink(Some(pad), button);
        label(name, at((x, 56.5)), 9.5, color, scale).font_weight(FontWeight::SEMIBOLD)
    });
    let triggers = pad.triggers.iter().zip([("LT", 80.), ("RT", 480.)]);
    let triggers = triggers.filter(|_| pad.parts.triggers);
    let triggers = triggers.map(|(trigger, (name, x))| {
        let color = if trigger.sticks() {
            theme::orange()
        } else {
            theme::dim()
        };
        let says = format!("{name} {:.0}%", trigger.at * 100.);
        label(says, at((x, 27.)), 13., color, scale)
    });
    picture.children(bumpers).children(triggers)
}

fn draw(pad: Option<&Pad>, sheet: &Sheet, window: &mut gpui::Window) {
    for (side, bumper) in [(0, button::LB), (1, button::RB)] {
        let sheet = match side {
            0 => *sheet,
            _ => sheet.mirrored(280.),
        };
        let trigger = pad.map(|p| &p.triggers[side]);
        let tried = trigger.is_none_or(|t| t.most > 0.);
        let color = match tried {
            true => theme::part(),
            false => theme::quiet().into(),
        };
        sheet.fill(TRIGGER, color, window);
        sheet.line(TRIGGER, 0.9, theme::edge(), window);
        sheet.fill(BUMPER, face(pad, bumper), window);
        sheet.line(BUMPER, 0.9, theme::edge(), window);
        if let (Some(trigger), true) = (trigger, pad.is_some_and(|p| p.parts.triggers)) {
            arc(trigger, &sheet, window);
        }
    }
    sheet.shadow(BODY, theme::shade(), window);
    sheet.fill(BODY, theme::body(), window);
    sheet.line(BODY, 0.9, theme::edge(), window);
    sheet.fill(GRIP, theme::grip(), window);
    sheet.mirrored(280.).fill(GRIP, theme::grip(), window);
    let light = gpui::white().opacity(if theme::dark() { 0.18 } else { 0.5 });
    sheet.line("M172 69c30-7 60-2 108-2s78-5 108 2", 1.5, light, window);

    for (side, (middle, button)) in STICKS.into_iter().enumerate() {
        sheet.disc(middle, 38., theme::hollow(), window);
        sheet.ring(middle, 38., 1., theme::edge_soft(), window);
        let stick = pad.map(|p| &p.sticks[side]);
        let (x, y) = stick.map_or((0., 0.), |s| s.at);
        let top = sheet.moved(x * 13., y * 13.);
        let shade = gpui::black().opacity(0.33);
        top.moved(0., 3.).disc(middle, 27., shade, window);
        let press = pad.and_then(|p| p.buttons.get(button));
        let color = match press {
            Some(p) if p.down => theme::pressed(),
            Some(p) if p.extra > 0 => theme::alarmed(),
            _ => theme::stick(),
        };
        top.disc(middle, 27., color, window);
        top.ring(middle, 19., 2., gpui::white().opacity(0.18), window);
        if stick.is_some_and(Stick::drifts) {
            sheet.ring(middle, 42., 3., theme::alert(), window);
        }
    }

    let middle = (222., 204.);
    sheet.disc(middle, 38., theme::hollow(), window);
    sheet.ring(middle, 38., 1., theme::edge_soft(), window);
    let ways = [button::UP, button::RIGHT, button::DOWN, button::LEFT];
    let tried = pad.is_none_or(|p| ways.iter().any(|b| p.buttons.seen(*b)));
    let color = match tried {
        true => theme::part(),
        false => theme::quiet().into(),
    };
    sheet.fill(CROSS, color, window);
    sheet.line(CROSS, 1., theme::edge(), window);
    for (quarters, way) in ways.into_iter().enumerate() {
        let press = pad.and_then(|p| p.buttons.get(way));
        let color = match press {
            Some(p) if p.down => theme::blue(),
            Some(p) if p.extra > 0 => theme::alert(),
            Some(_) => theme::ink().opacity(0.8),
            None => theme::sleep_ink().opacity(0.5),
        };
        sheet.turned(middle, quarters).fill(ARROW, color, window);
    }

    for (_, button, (x, y)) in FACES {
        sheet.disc((x, y + 1.5), 15.5, theme::edge_soft(), window);
        sheet.disc((x, y), 15., face(pad, button), window);
    }
    for (x, button) in [(236., button::VIEW), (300., button::MENU)] {
        sheet.moved(x, 126.).fill(PILL, face(pad, button), window);
    }
    let marks = "M243 130h7v5h-7zM246 130v-1.500h7v5h-3M306 130h12M306 132.500h12M306 135h12";
    sheet.line(marks, 1., theme::sleep_ink(), window);
    sheet.disc((280., 96.), 13., theme::hollow(), window);
}

fn arc(trigger: &Trigger, sheet: &Sheet, window: &mut gpui::Window) {
    sheet.line(ARC, 7., theme::quiet(), window);
    if trigger.at > 0.005 {
        let color = if trigger.sticks() {
            theme::alert()
        } else {
            theme::blue()
        };
        sheet.line_to(ARC, trigger.at, 7., color, window);
    }
}

/// A stick from above: where it is, the circle it should go along and the way it went.
fn scope(side: usize, stick: &Stick, scale: f32) -> Div {
    const FAR: f32 = 54.;
    const MIDDLE: (f32, f32) = (65., 65.);
    let bad = stick.drifts();
    let (x, y) = stick.at;
    let round = stick.round;
    let whole = stick.error().is_some();
    let id = Some(("pad-scope", side).into());
    let size = (130., 130.);
    drawn(id, (0., 0.), size, scale, move |sheet, window, _| {
        let color = if bad { theme::alert() } else { theme::blue() };
        sheet.disc(MIDDLE, 62., theme::well(), window);
        let faint = theme::dim().opacity(0.5);
        sheet.dashed_ring(MIDDLE, FAR, 1., [2., 3.], faint, window);
        let at = |part: usize| {
            let turn = part as f32 / Stick::PARTS as f32 * std::f32::consts::TAU;
            let far = round[part] * FAR;
            (MIDDLE.0 + far * turn.cos(), MIDDLE.1 + far * turn.sin())
        };
        let seen = |part: &usize| round[*part] > 0.;
        if whole {
            let mut points: Vec<_> = (0..Stick::PARTS).filter(seen).map(at).collect();
            points.push(points[0]);
            sheet.trace(&points, 2.2, color, window);
        } else {
            // Each part that hangs together.
            let mut points = Vec::new();
            for part in 0..=Stick::PARTS {
                let part = part % Stick::PARTS;
                if seen(&part) {
                    points.push(at(part));
                } else {
                    sheet.trace(&points, 2.2, color, window);
                    points.clear();
                }
            }
            sheet.trace(&points, 2.2, color, window);
        }
        let faint = theme::dim().opacity(0.8);
        sheet.line("M65 57v16M57 65h16", 1., faint, window);
        let dot = (MIDDLE.0 + x * FAR, MIDDLE.1 + y * FAR);
        sheet.trace(&[MIDDLE, dot], 2., color, window);
        let r = if bad { 5.5 } else { 7. };
        sheet.disc(dot, r + 1., theme::paper(), window);
        let fill = if bad {
            theme::alarmed()
        } else {
            theme::pressed()
        };
        sheet.disc(dot, r - 1., fill, window);
    })
}

impl View {
    pub(super) fn pad_stage(&self, scale: f32, cx: &Context<Self>) -> Div {
        let s = move |n: f32| px(n * scale);
        let Some(pad) = self.state.known_pad() else {
            return div().child(picture(None, 470. * scale)).opacity(0.45);
        };
        let slot = match pad.id {
            PadId::Xbox(slot) => Some(slot),
            PadId::Other(_) => None,
        };
        let side = |side: usize| {
            if !pad.parts.sticks[side] {
                return div().w(s(150.));
            }
            let stick = &pad.sticks[side];
            let shake = match side {
                0 => tr!("左边震一下", "Vibrate Left"),
                _ => tr!("右边震一下", "Vibrate Right"),
            };
            let ink = |d: Div, other| {
                d.text_color(match stick.drifts() {
                    true => theme::orange(),
                    false => other,
                })
            };
            let name = div()
                .mt(s(10.))
                .text_size(s(15.))
                .line_height(s(21.))
                .font_weight(FontWeight::SEMIBOLD);
            let says = div().line_height(s(18.));
            div()
                .w(s(150.))
                .flex()
                .flex_col()
                .items_center()
                .text_size(s(13.))
                .child(scope(side, stick, scale))
                .child(ink(name, theme::ink()).child(say::STICKS[side].s()))
                .child(ink(says, theme::dim()).child(say::stick(stick)))
                .when_some(slot.filter(|_| pad.there), |d, slot| {
                    // Another pad has other buttons: one is not pressed on the one and let go on the other.
                    let button = self
                        .pressable(("shake", slot as usize * 2 + side))
                        .mt(s(20.))
                        .h(s(32.))
                        .px(s(16.))
                        .rounded(s(16.))
                        .bg(theme::well())
                        .hover(|d| d.bg(theme::hair()))
                        .child(shake)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.shake(PadId::Xbox(slot), side, cx)
                        }));
                    d.child(button)
                })
        };
        // The numbers below want room.
        let wide = if pad.is_xbox() { 470. } else { 400. };
        let picture = div().relative().child(picture(Some(pad), wide * scale));
        let picture = match self.shakes {
            0 => picture.into_any_element(),
            n => {
                let shake = Animation::new(Duration::from_millis(400));
                picture
                    .with_animation(("shaking", n), shake, |d, t| {
                        // It goes to and fro seven times, and ends where it was.
                        let far = (t * 7. * std::f32::consts::TAU).sin() * 2.;
                        d.left(px(far))
                    })
                    .into_any_element()
            }
        };
        let row = div()
            .flex()
            .items_center()
            .gap(s(22.))
            .child(side(0))
            .child(picture)
            .child(side(1));
        div()
            .flex()
            .flex_col()
            .items_center()
            .child(row)
            .when(!pad.is_xbox(), |d| d.child(numbers(pad, scale)))
    }
}

/// The buttons of a pad that does not say where they are.
fn numbers(pad: &Pad, scale: f32) -> Div {
    let s = move |n: f32| px(n * scale);
    let all = (0..pad.parts.buttons).map(|n| {
        let button = n + button::OTHER;
        div()
            .w(s(28.))
            .h(s(22.))
            .rounded(s(11.))
            .flex()
            .items_center()
            .justify_center()
            .text_size(s(11.))
            .bg(face(Some(pad), button))
            .text_color(ink(Some(pad), button))
            .child((n + 1).to_string())
    });
    div()
        .mt(s(14.))
        .max_w(s(700.))
        .flex()
        .flex_wrap()
        .justify_center()
        .gap(s(6.))
        .children(all)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_paths_are_whole() {
        for path in [
            super::BODY,
            super::GRIP,
            super::TRIGGER,
            super::BUMPER,
            super::ARC,
            super::CROSS,
            super::ARROW,
            super::PILL,
        ] {
            assert!(crate::svg::tests::is_whole(path), "{path}");
        }
    }
}
