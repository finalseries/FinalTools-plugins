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
    overview r##"<path d="M4 20h16M7 16.500v-4M12 16.500V6M17 16.500v-7"/>"##
    settings r##"<circle cx="12" cy="12" r="3"/><path d="M12 3v2.600M12 18.400V21M3 12h2.600M18.400 12H21M5.600 5.600l1.900 1.900M16.500 16.500l1.900 1.900M18.400 5.600l-1.900 1.900M7.500 16.500l-1.900 1.900"/>"##
    privacy r##"<path d="M12 3l7.500 3v5.500c0 4.500-3.100 7.800-7.500 9.500-4.400-1.700-7.500-5-7.500-9.500V6z"/>"##
    about r##"<circle cx="12" cy="12" r="8.500"/><path d="M12 11v5M12 7.900h.01" stroke-width="2"/>"##
    not_started r##"<circle cx="12" cy="12" r="7.800" stroke-width="2.700"/>"##
    recording r##"<circle cx="12" cy="12" r="9.100" fill="#000" stroke="none"/>"##
    paused r##"<path d="M7.800 5.900v12.200M16.200 5.900v12.200" stroke-width="4.500"/>"##
    unable r##"<path d="M5.500 5.500l13 13M18.500 5.500l-13 13" stroke-width="3.500"/>"##
    attention r##"<path d="M12 4L21 19.500H3z"/><path d="M12 10v4M12 16.800h.01" stroke-width="2"/>"##
    smaller r##"<path d="M4 12h16"/>"##
    larger r##"<rect x="4.500" y="4.500" width="15" height="15" rx="2.500"/>"##
    as_before r##"<rect x="4" y="8" width="12" height="12" rx="2.200"/><path d="M8.500 4.500H17a2.500 2.500 0 0 1 2.500 2.500v8.500"/>"##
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
