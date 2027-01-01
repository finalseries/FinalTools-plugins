//! The icons, drawn for this window on a square of 24.

use std::borrow::Cow;

use gpui::prelude::*;
use gpui::{px, svg, AssetSource, Hsla, SharedString, Svg};

macro_rules! icons {
    ($($name:ident $body:literal)+) => {
        const ALL: &[(&str, &str)] = &[$((stringify!($name), concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000">"##, $body, "</svg>",
        ))),+];
        $(#[allow(non_upper_case_globals)] pub const $name: &str = stringify!($name);)+
    };
}

icons! {
    previous r##"<path d="M6 5h2.2v14H6zM19 5.6v12.8a.8.8 0 0 1-1.25.66L8.9 12.66a.8.8 0 0 1 0-1.32l8.85-6.4A.8.8 0 0 1 19 5.6z"/>"##
    next r##"<path d="M15.8 5H18v14h-2.2zM5 5.6v12.8a.8.8 0 0 0 1.25.66l8.85-6.4a.8.8 0 0 0 0-1.32L6.25 4.94A.8.8 0 0 0 5 5.6z"/>"##
    pause r##"<rect x="5.5" y="4" width="4.6" height="16" rx="1.3"/><rect x="13.9" y="4" width="4.6" height="16" rx="1.3"/>"##
    play r##"<path d="M7 4.7v14.6a1 1 0 0 0 1.53.85l11.7-7.3a1 1 0 0 0 0-1.7L8.53 3.85A1 1 0 0 0 7 4.7z"/>"##
    stop r##"<rect x="5.5" y="5.5" width="13" height="13" rx="2"/>"##
    shuffle r##"<path d="M3 7h3.2c1.5 0 2.8.7 3.7 2l4.2 6c.9 1.3 2.2 2 3.7 2H20M3 17h3.2c1.5 0 2.8-.7 3.7-2l.6-.9M13.5 9.9l.6-.9c.9-1.3 2.2-2 3.7-2H20M18 4.5 20.5 7 18 9.5M18 14.5l2.5 2.5-2.5 2.500" fill="none" stroke="#000" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>"##
    again r##"<path d="M4 11V10a4 4 0 0 1 4-4h11M16.500 3.500 19 6l-2.500 2.500M20 13v1a4 4 0 0 1-4 4H5M7.500 20.500 5 18l2.500-2.500" fill="none" stroke="#000" stroke-width="1.700" stroke-linecap="round" stroke-linejoin="round"/>"##
    again_one r##"<path d="M4 11V10a4 4 0 0 1 4-4h11M16.500 3.500 19 6l-2.500 2.500M20 13v1a4 4 0 0 1-4 4H5M7.500 20.500 5 18l2.500-2.500M10.800 10.700l1.500-1v4.800" fill="none" stroke="#000" stroke-width="1.700" stroke-linecap="round" stroke-linejoin="round"/>"##
    radio r##"<circle cx="12" cy="12" r="2"/><path d="M8.300 15.700a5.200 5.200 0 0 1 0-7.400M15.700 8.300a5.200 5.200 0 0 1 0 7.400M5.500 18.500a9.200 9.200 0 0 1 0-13M18.500 5.500a9.200 9.200 0 0 1 0 13" fill="none" stroke="#000" stroke-width="1.700" stroke-linecap="round"/>"##
    on_and_on r##"<path d="M8 8.300c-2.300 0-4 1.700-4 3.700s1.700 3.700 4 3.700c3.300 0 4.700-7.400 8-7.400 2.300 0 4 1.700 4 3.700s-1.700 3.700-4 3.700c-3.300 0-4.700-7.400-8-7.400z" fill="none" stroke="#000" stroke-width="1.800" stroke-linecap="round" stroke-linejoin="round"/>"##
    down r##"<path d="m7 9.500 5 5 5-5" fill="none" stroke="#000" stroke-width="1.800" stroke-linecap="round" stroke-linejoin="round"/>"##
    up r##"<path d="m7 14.500 5-5 5 5" fill="none" stroke="#000" stroke-width="1.800" stroke-linecap="round" stroke-linejoin="round"/>"##
    lock r##"<path d="M8 10.500V8a4 4 0 0 1 8 0v2.500" fill="none" stroke="#000" stroke-width="1.800"/><rect x="5.500" y="10.500" width="13" height="9.500" rx="2.200"/>"##
    queue r##"<path d="M4 6h15M4 11.500h15M4 17h6.500M17 13.500v7.500M13.250 17.250h7.500" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round"/>"##
    words r##"<path d="M4 7h16M4 12h11M4 17h13" fill="none" stroke="#000" stroke-width="1.800" stroke-linecap="round"/>"##
    sound r##"<path d="M4 9.500v5h3.200l4.800 4v-13l-4.800 4z"/><path d="M15 9.200a4 4 0 0 1 0 5.600M17.400 6.800a7.400 7.400 0 0 1 0 10.400" fill="none" stroke="#000" stroke-width="1.600" stroke-linecap="round"/>"##
    muted r##"<path d="M4 9.500v5h3.200l4.800 4v-13l-4.800 4z"/><path d="m15.500 9.700 4.600 4.600m0-4.600-4.600 4.600" fill="none" stroke="#000" stroke-width="1.600" stroke-linecap="round"/>"##
    speaker r##"<path d="M8 3h8a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zm4 3.200a1.500 1.500 0 1 0 0 3 1.500 1.500 0 0 0 0-3zm0 5a3.600 3.600 0 1 0 0 7.200 3.600 3.600 0 0 0 0-7.200z" fill-rule="evenodd"/>"##
    tv r##"<rect x="3" y="5" width="18" height="12" rx="2.200" fill="none" stroke="#000" stroke-width="1.700"/><path d="M8.500 20.200h7" stroke="#000" stroke-width="1.700" stroke-linecap="round"/>"##
    film r##"<circle cx="12" cy="12" r="9" fill="none" stroke="#000" stroke-width="1.800"/><path d="M10 8.700v6.600a.6.6 0 0 0 .92.500l5.100-3.300a.6.6 0 0 0 0-1l-5.100-3.300a.6.6 0 0 0-.92.500z"/>"##
    find r##"<circle cx="10.500" cy="10.500" r="6" fill="none" stroke="#000" stroke-width="1.800"/><path d="m15 15 4.500 4.500" stroke="#000" stroke-width="1.800" stroke-linecap="round"/>"##
    heart r##"<path d="M12 19.600C5.600 15.200 3.700 12.200 3.700 9.200a4.500 4.500 0 0 1 8.300-2.400 4.500 4.500 0 0 1 8.300 2.400c0 3-1.900 6-8.300 10.400z" fill="none" stroke="#000" stroke-width="1.700" stroke-linejoin="round"/>"##
    heart_full r##"<path d="M12 19.600C5.600 15.200 3.700 12.200 3.700 9.200a4.500 4.500 0 0 1 8.300-2.400 4.500 4.500 0 0 1 8.300 2.400c0 3-1.900 6-8.300 10.400z" stroke="#000" stroke-width="1.700" stroke-linejoin="round"/>"##
    save r##"<circle cx="12" cy="12" r="8.300" fill="none" stroke="#000" stroke-width="1.700"/><path d="M12 8.300v7.400M8.300 12h7.400" stroke="#000" stroke-width="1.700" stroke-linecap="round"/>"##
    more r##"<circle cx="6" cy="12" r="1.700"/><circle cx="12" cy="12" r="1.700"/><circle cx="18" cy="12" r="1.700"/>"##
    tick r##"<path d="m6 12.500 4 4 8-9" fill="none" stroke="#000" stroke-width="2.600" stroke-linecap="round" stroke-linejoin="round"/>"##
    beside r##"<rect x="3.500" y="5" width="17" height="14" rx="2.500" fill="none" stroke="#000" stroke-width="1.600"/><path d="M12 5v14" stroke="#000" stroke-width="1.600"/>"##
    open r##"<path d="M13.500 4.500h6v6M19.200 4.800 13.500 10.500M10.500 19.500h-6v-6M4.800 19.200l5.700-5.700" fill="none" stroke="#000" stroke-width="1.700" stroke-linecap="round" stroke-linejoin="round"/>"##
    close r##"<path d="m6.500 6.500 11 11m0-11-11 11" stroke="#000" stroke-width="1.700" stroke-linecap="round"/>"##
    up_next r##"<path d="M12.500 6H20M4 12h16M4 18h16M3.500 6h5.500M6.500 3.300 9.200 6 6.500 8.700" fill="none" stroke="#000" stroke-width="1.700" stroke-linecap="round" stroke-linejoin="round"/>"##
    forth r##"<path d="m9 6 6 6-6 6" fill="none" stroke="#000" stroke-width="1.800" stroke-linecap="round" stroke-linejoin="round"/>"##
    back r##"<path d="m15 6-6 6 6 6" fill="none" stroke="#000" stroke-width="1.800" stroke-linecap="round" stroke-linejoin="round"/>"##
    plus r##"<path d="M12 6v12M6 12h12" stroke="#000" stroke-width="1.800" stroke-linecap="round"/>"##
    minus r##"<path d="M6 12h12" stroke="#000" stroke-width="1.800" stroke-linecap="round"/>"##
    power r##"<path d="M12 4v7.500M7.500 6.800a7 7 0 1 0 9 0" fill="none" stroke="#000" stroke-width="1.700" stroke-linecap="round"/>"##
    note r##"<path d="M9 17.500V6.200a1 1 0 0 1 .78-.98l8-1.780A1 1 0 0 1 19 4.420V15.500a2.900 2.900 0 1 1-1.800-2.680V8.200L10.800 9.600v7.900A2.900 2.900 0 1 1 9 14.820z"/>"##
}

/// Gives them to GPUI by their names.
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
