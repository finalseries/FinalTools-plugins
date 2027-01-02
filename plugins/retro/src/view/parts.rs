//! What the pages are made of.

use std::borrow::Cow;

use gpui::prelude::*;
use gpui::{div, px, rgba, svg, AssetSource, BoxShadow, Div, FontWeight, Hsla, SharedString};
use gpui::{Stateful, Svg};

use super::theme;

macro_rules! icons {
    ($($name:ident $body:literal)+) => {
        const ALL: &[(&str, &str)] = &[$((stringify!($name), concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round">"##, $body, "</svg>",
        ))),+];
        $(#[allow(non_upper_case_globals)] pub const $name: &str = stringify!($name);)+
    };
}

icons! {
    play r##"<path d="M7 4.6v14.8L19.200 12z" fill="#000"/>"##
    save r##"<path d="M6.500 3.500h11v17L12 16.200 6.500 20.500z"/>"##
    spots r##"<rect x="3.500" y="8" width="17" height="12" rx="2.500"/><path d="M6 4.800h12"/>"##
    cover r##"<rect x="3.500" y="5" width="17" height="14" rx="2.600"/><path d="M4 16.200l4.600-4.500 3.600 3.300 3-2.700 5 4.400M15.600 9.200h.01"/>"##
    keys r##"<rect x="2.500" y="6" width="19" height="12.500" rx="3"/><path d="M6.500 10h.01M10.200 10h.01M13.900 10h.01M17.500 10h.01M8 14.600h8"/>"##
    grid r##"<rect x="4" y="4" width="6.600" height="6.600" rx="1.600"/><rect x="13.400" y="4" width="6.600" height="6.600" rx="1.600"/><rect x="4" y="13.400" width="6.600" height="6.600" rx="1.600"/><rect x="13.400" y="13.400" width="6.600" height="6.600" rx="1.600"/>"##
    dots r##"<g fill="#000" stroke="none"><circle cx="5" cy="12" r="1.900"/><circle cx="12" cy="12" r="1.900"/><circle cx="19" cy="12" r="1.900"/></g>"##
    sound r##"<path d="M4 9.500v5h3.600L12.500 19V5L7.600 9.500z" fill="#000"/><path d="M16 9a4.200 4.200 0 0 1 0 6M18.600 6.400a8 8 0 0 1 0 11.200"/>"##
    muted r##"<path d="M4 9.500v5h3.600L12.500 19V5L7.600 9.500z" fill="#000"/><path d="m16 9.500 5 5m0-5-5 5"/>"##
    file r##"<path d="M12 5v14M5 12h14"/>"##
    pad r##"<rect x="2.500" y="6.800" width="19" height="11.400" rx="5.700"/><path d="M8 10.700v3.600M6.200 12.500h3.600M14.900 13.900h.01M17.600 11.200h.01"/>"##
    shell r##"<rect x="2.500" y="6" width="19" height="12.500" rx="3.200"/><rect x="8" y="9" width="8" height="6.500" rx="1" fill="#000"/><path d="M5.300 12.250h.01M18.700 12.250h.01"/>"##
    folder r##"<path d="M3.500 8V7a2.200 2.200 0 0 1 2.200-2.200h3.500l2.300 2.400h6.800A2.200 2.200 0 0 1 20.500 9.400v7.400a2.200 2.200 0 0 1-2.200 2.200H5.700a2.200 2.200 0 0 1-2.200-2.200z"/>"##
    out r##"<path d="M8 16 17 7M9.500 7H17v7.500"/>"##
    back r##"<path d="m14.500 5.500-6.500 6.500 6.500 6.500"/>"##
    onward r##"<path d="m9.500 5.500 6.500 6.500-6.500 6.500"/>"##
    look r##"<circle cx="10.500" cy="10.500" r="6.500"/><path d="m15.400 15.400 5.100 5.100"/>"##
    again r##"<path d="M5 12a7 7 0 1 0 2.300-5.200L4.800 9M4.800 4.600V9h4.400"/>"##
    friends r##"<circle cx="9" cy="8.300" r="3.400"/><path d="M2.800 19.200c.5-3.500 3-5.400 6.200-5.400s5.700 1.900 6.200 5.400M15.800 5.200a3.300 3.300 0 0 1 0 6.200M18.300 14.300c1.700.8 2.700 2.400 3 4.600"/>"##
    copy r##"<rect x="8.500" y="8.500" width="11.500" height="11.500" rx="2.600"/><path d="M15.500 5.500A2.300 2.300 0 0 0 13.200 4H6.400A2.400 2.400 0 0 0 4 6.400v6.800a2.300 2.300 0 0 0 1.500 2.300"/>"##
    remove r##"<circle cx="12" cy="12" r="8.500"/><path d="M8 12h8"/>"##
    close r##"<path d="m6.500 6.500 11 11m0-11-11 11"/>"##
}

/// Gives the icons to GPUI by their names.
pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, name: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let icon = ALL.iter().find(|i| i.0 == name);
        Ok(icon.map(|i| Cow::Borrowed(i.1.as_bytes())))
    }

    fn list(&self, _: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(ALL.iter().map(|i| i.0.into()).collect())
    }
}

pub fn icon(name: &'static str, size: f32, color: Hsla) -> Svg {
    svg()
        .path(name)
        .size(px(size))
        .flex_none()
        .text_color(color)
}

/// On which ground a button is: the library's, or that of a game.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum On {
    Library,
    Game,
}

impl On {
    fn ink(self) -> Hsla {
        match self {
            On::Library => theme::ink(),
            On::Game => gpui::white(),
        }
    }

    pub fn well(self) -> (Hsla, Hsla) {
        match self {
            On::Library => (theme::well(), theme::well_on()),
            On::Game => (rgba(0xffffff2b).into(), rgba(0xffffff4d).into()),
        }
    }
}

/// The one that is meant.
pub fn main(
    id: &'static str,
    name: &'static str,
    label: impl Into<SharedString>,
    on: On,
) -> Stateful<Div> {
    let (ground, ink) = match on {
        On::Library => (theme::ink(), theme::paper()),
        On::Game => (gpui::white(), rgba(0x111111ff).into()),
    };
    div()
        .id(id)
        .h(px(44.))
        .pl(px(19.))
        .pr(px(26.))
        .rounded_full()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(7.))
        .cursor_pointer()
        .bg(ground)
        .text_color(ink)
        .text_size(px(15.5))
        .font_weight(FontWeight::SEMIBOLD)
        .hover(|d| d.opacity(0.9))
        .active(|d| d.opacity(0.75))
        .occlude()
        .child(icon(name, 18., ink))
        .child(label.into())
}

/// One of the others: an icon, and words beside it for some.
pub fn other(
    id: &'static str,
    name: &'static str,
    words: Option<SharedString>,
    on: On,
) -> Stateful<Div> {
    let (well, well_on) = on.well();
    let button = div()
        .id(id)
        .h(px(44.))
        .min_w(px(44.))
        .rounded_full()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .cursor_pointer()
        .bg(well)
        .text_color(on.ink())
        .text_size(px(14.5))
        .hover(move |d| d.bg(well_on))
        .active(|d| d.opacity(0.75))
        .occlude()
        .child(icon(name, 20., on.ink()));
    match words {
        Some(words) => button.pl(px(14.)).pr(px(18.)).child(words),
        None => button,
    }
}

/// A round one with its name under it, over a game.
pub fn named(
    id: &'static str,
    name: &'static str,
    words: impl Into<SharedString>,
) -> Stateful<Div> {
    let (well, well_on) = On::Game.well();
    div()
        .id(id)
        .group(id)
        .w(px(66.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.))
        .cursor_pointer()
        .occlude()
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(gpui::white().opacity(0.82))
        .active(|d| d.opacity(0.75))
        .child(
            div()
                .size(px(46.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(well)
                .group_hover(id, move |d| d.bg(well_on))
                .child(icon(name, 20., gpui::white())),
        )
        .child(words.into())
}

/// One line of the menu.
pub fn line(
    id: &'static str,
    name: &'static str,
    words: &'static str,
    color: Hsla,
) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(36.))
        .px(px(11.))
        .rounded(px(9.))
        .flex()
        .items_center()
        .gap(px(10.))
        .cursor_pointer()
        .text_size(px(14.))
        .text_color(color)
        .hover(|d| d.bg(theme::well()))
        .active(|d| d.opacity(0.75))
        .child(icon(name, 17., color))
        .child(words)
}

pub fn float() -> Vec<BoxShadow> {
    vec![
        BoxShadow::new(px(0.), px(18.), rgba(0x00000038).into()).blur_radius(px(44.)),
        BoxShadow::new(px(0.), px(0.), theme::line()).spread_radius(px(0.5)),
    ]
}
