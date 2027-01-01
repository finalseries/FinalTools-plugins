//! The icons, drawn for this window with one line on a square of 24.

use std::borrow::Cow;
use std::sync::{Arc, LazyLock};

use gpui::prelude::*;
use gpui::{rems, svg, AssetSource, Hsla, Image, ImageFormat, SharedString, Svg};

macro_rules! icons {
    ($($name:ident $body:literal)+) => {
        const ALL: &[(&str, &str)] = &[$((stringify!($name), concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">"##,
            $body, "</svg>",
        ))),+];
        $(#[allow(non_upper_case_globals)] pub const $name: &str = stringify!($name);)+
    };
}

icons! {
    processes r##"<path d="M3 12h4l2.5-7 5 14L17 12h4"/>"##
    performance r##"<path d="M4 18a9 9 0 1 1 16 0"/><path d="M12 14l4-5"/>"##
    history r##"<circle cx="12" cy="12" r="8.500"/><path d="M12 7.500V12l3 2"/>"##
    startup r##"<path d="M12 3.500v8"/><path d="M7 6.800a7.500 7.500 0 1 0 10 0"/>"##
    services r##"<path d="M12 3l7.500 4.300v8.900L12 20.500l-7.500-4.300V7.300z"/><path d="M4.800 7.500L12 11.700l7.200-4.200M12 11.700v8.600"/>"##
    links r##"<circle cx="12" cy="12" r="8.500"/><path d="M3.500 12h17M12 3.500c3 2.600 3 14.400 0 17M12 3.500c-3 2.600-3 14.400 0 17"/>"##
    settings r##"<circle cx="12" cy="12" r="3"/><path d="M12 3v2.600M12 18.400V21M3 12h2.600M18.400 12H21M5.600 5.600l1.900 1.900M16.500 16.500l1.900 1.900M18.400 5.600l-1.900 1.900M7.500 16.500l-1.900 1.900"/>"##
    find r##"<circle cx="10.500" cy="10.500" r="6.500"/><path d="M15.500 15.500L20 20"/>"##
    pause r##"<path d="M9 6v12M15 6v12"/>"##
    play r##"<path d="M8 5.500l10 6.500-10 6.500z"/>"##
    more r##"<path d="M6 12h.01M12 12h.01M18 12h.01" stroke-width="2.800"/>"##
    beside r##"<rect x="3.500" y="5" width="17" height="14" rx="2.500"/><path d="M14.500 5v14"/>"##
    shield r##"<path d="M12 3l7.500 3v5.500c0 4.500-3.100 7.800-7.500 9.500-4.400-1.700-7.500-5-7.500-9.500V6z"/>"##
    lock r##"<rect x="5.500" y="10.500" width="13" height="9" rx="2"/><path d="M8.500 10.500V8a3.500 3.500 0 0 1 7 0v2.500"/>"##
    closed r##"<path d="M9 5l7 7-7 7" stroke-width="2.600"/>"##
    opened r##"<path d="M5 9l7 7 7-7" stroke-width="2.600"/>"##
    before r##"<path d="M15 5l-7 7 7 7" stroke-width="2.600"/>"##
    first r##"<path d="M17.500 5l-7 7 7 7M6 5.500v13" stroke-width="2.200"/>"##
    last r##"<path d="M6.500 5l7 7-7 7M18 5.500v13" stroke-width="2.200"/>"##
    plus r##"<path d="M12 5.500v13M5.500 12h13"/>"##
    tick r##"<path d="M5.500 12.500l4.200 4.200 8.800-9.400" stroke-width="3"/>"##
    smaller r##"<path d="M4 12h16"/>"##
    larger r##"<rect x="4.500" y="4.500" width="15" height="15" rx="2.500"/>"##
    as_before r##"<rect x="4" y="8" width="12" height="12" rx="2.200"/><path d="M8.500 4.500H17a2.500 2.500 0 0 1 2.500 2.500v8.500"/>"##
    command r##"<rect x="3.500" y="5" width="17" height="14" rx="2.500"/><path d="M7.500 9.500l3 2.500-3 2.500M12.500 15h4"/>"##
    folder r##"<path d="M3.500 7.500a2 2 0 0 1 2-2h4l2 2.500h7a2 2 0 0 1 2 2v6.500a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/>"##
    above r##"<path d="M12 19V6M6.500 11L12 5.500l5.500 5.500"/>"##
    go r##"<path d="M5 12h13M12.500 6l6 6-6 6"/>"##
    copy r##"<rect x="8.500" y="8.500" width="11" height="11" rx="2.500"/><path d="M15.500 8.500V7A2.500 2.500 0 0 0 13 4.500H7A2.500 2.500 0 0 0 4.500 7v6A2.500 2.500 0 0 0 7 15.500h1.500"/>"##
    info r##"<circle cx="12" cy="12" r="8.500"/><path d="M12 11v5M12 7.900h.01" stroke-width="2"/>"##
    program r##"<rect x="3.500" y="5" width="17" height="14" rx="2.500"/><path d="M3.500 9h17"/>"##
    close r##"<path d="M5 5l14 14M19 5L5 19"/>"##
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

/// `size` is in lengths of the text.
pub fn icon(name: &'static str, size: f32, color: Hsla) -> Svg {
    svg()
        .path(name)
        .size(rems(size))
        .flex_none()
        .text_color(color)
}

/// That of the program itself.
pub fn own() -> Arc<Image> {
    static OWN: LazyLock<Arc<Image>> = LazyLock::new(|| {
        let bytes = include_bytes!("../window.png").to_vec();
        Arc::new(Image::from_bytes(ImageFormat::Png, bytes))
    });
    OWN.clone()
}
