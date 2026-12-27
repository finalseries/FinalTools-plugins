//! The keyboard. A key that was not tried lies sunk in the board, one that was stands out of it, one that is held is pressed
//! in and blue.

use gpui::prelude::*;
use gpui::{div, px, Background, BoxShadow, Div, FontWeight};

use super::shadow;
use crate::keys::{Key, KEYS};
use crate::state::State;
use crate::theme;

/// A letter key, with the gap after it.
const UNIT: f32 = 36.5;
const ROW: f32 = UNIT * 1.03;
const GAP: f32 = 4.;
const EDGE: f32 = 15.;

fn deck(scale: f32) -> Div {
    let s = move |n: f32| px(n * scale);
    let fall = BoxShadow {
        spread_radius: s(-14.),
        ..shadow(0., 26. * scale, 44. * scale, theme::shade())
    };
    let shine = BoxShadow {
        inset: true,
        ..shadow(0., 1., 0., theme::shine())
    };
    div()
        .relative()
        .flex_none()
        .w(s(852.))
        .h(s(264.))
        .rounded(s(18.))
        .bg(theme::deck())
        .shadow(vec![
            fall,
            shadow(0., 2., 5., gpui::rgba(0x00000022).into()),
            shine,
        ])
}

fn place(key: &Key, scale: f32) -> Div {
    let s = move |n: f32| px(n * scale);
    div()
        .absolute()
        .left(s(EDGE + key.x * UNIT))
        .top(s(EDGE + key.y * ROW))
        .w(s(key.w * UNIT - GAP))
        .h(s(key.h * ROW - GAP))
        .rounded(s(6.5))
}

fn asleep(key: Div) -> Div {
    let sunk = BoxShadow {
        inset: true,
        ..shadow(0., 1., 2., theme::sleep_shade())
    };
    key.bg(theme::sleep())
        .text_color(theme::sleep_ink())
        .shadow(vec![sunk, shadow(0., 1., 0., theme::sleep_shine())])
}

/// Without a word on it, for the start.
pub fn small(scale: f32) -> Div {
    let keys = KEYS.iter().map(|k| place(k, scale).bg(theme::sleep()));
    deck(scale).children(keys)
}

pub fn keyboard(state: &State, scale: f32) -> Div {
    deck(scale).children(KEYS.iter().map(|key| cap(key, state, scale)))
}

fn cap(key: &Key, state: &State, scale: f32) -> Div {
    let s = move |n: f32| px(n * scale);
    let press = state.keys.get(key.code);
    let extra = press.map_or(0, |p| p.extra);
    let raised = |d: Div, face: Background| {
        let line = BoxShadow {
            spread_radius: px(0.5),
            ..shadow(0., 0., 0., theme::cap_line())
        };
        let light = BoxShadow {
            inset: true,
            ..shadow(0., 1., 0., gpui::rgba(0xffffff40).into())
        };
        d.bg(face).font_weight(FontWeight::MEDIUM).shadow(vec![
            shadow(0., 1.5, 2., theme::cap_line()),
            line,
            light,
        ])
    };
    let mut cap = place(key, scale);
    cap = match press {
        Some(press) if press.down => {
            // A little smaller and lower than the others.
            let (w, h) = (key.w * UNIT - GAP, key.h * ROW - GAP);
            let (x, y) = (w * 0.0175, h * 0.0175);
            let sunk = BoxShadow {
                inset: true,
                ..shadow(0., 1., 3., gpui::rgba(0x00000044).into())
            };
            cap.left(s(EDGE + key.x * UNIT + x))
                .top(s(EDGE + key.y * ROW + y + 1.))
                .w(s(w - 2. * x))
                .h(s(h - 2. * y))
                .bg(theme::pressed())
                .text_color(theme::white())
                .font_weight(FontWeight::MEDIUM)
                .shadow(vec![sunk])
        }
        Some(press) if press.extra > 0 => raised(cap, theme::alarmed())
            .text_color(theme::on_alert())
            .font_weight(FontWeight::BOLD),
        Some(_) => raised(cap, theme::cap()).text_color(theme::ink()),
        None => asleep(cap),
    };
    let word = key.cap.chars().count() > 1;
    let function = word && key.cap.starts_with('F');
    let words = div().child(key.cap);
    let cap = cap.flex().line_height(s(13.));
    let cap = if function {
        cap.items_center().justify_center().text_size(s(10.))
    } else if word && key.w == 1. {
        cap.items_center().justify_center().text_size(s(9.))
    } else if word {
        // On the outer side, as on a real one.
        let right = key.x > 9. && key.x < 15.;
        cap.items_end()
            .pb(s(4.))
            .px(s(6.))
            .text_size(s(10.))
            .when(right, |d| d.justify_end())
    } else {
        cap.items_center()
            .justify_center()
            .line_height(s(17.))
            .text_size(s(12.5))
            .when(extra > 0, |d| d.items_end().pb(s(3.)))
    };
    let twice = div()
        .absolute()
        .right(s(3.))
        .top(s(2.))
        .text_size(s(8.5))
        .line_height(s(10.))
        .font_weight(FontWeight::BOLD)
        .child("×2");
    cap.child(words).when(extra > 0, |d| d.child(twice))
}
