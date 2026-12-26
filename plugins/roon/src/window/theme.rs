//! The two sets of colours. What stands out has the colour of the cover ([`Tint`]).

use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{hsla, rgba, Hsla, Rgba};
use line_field::Colors;

static DARK: AtomicBool = AtomicBool::new(false);

pub fn set_dark(dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
}

pub fn dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

macro_rules! colors {
    ($($(#[$note:meta])* $name:ident $light:literal $dark:literal)+) => {
        $($(#[$note])* pub fn $name() -> Hsla {
            rgba(if dark() { $dark } else { $light }).into()
        })+
    };
}

colors! {
    /// Behind what plays.
    base 0xf5f5f8ff 0x1e1e21ff
    /// Behind the list beside it.
    pane 0xfdfdfeff 0x161618ff
    /// Behind a menu.
    raised 0xffffffff 0x2b2b2fff
    text 0x1d1d1fff 0xf5f5f7ff
    soft 0x1d1d1fa8 0xf5f5f7a8
    /// What cannot be pressed now.
    faint 0x1d1d1f59 0xf5f5f759
    line 0x00000014 0xffffff17
    /// Behind what the pointer is on, and behind fields.
    fill 0x0000000e 0xffffff17
    track 0x00000021 0xffffff33
    /// A cover that is not there.
    blank 0xe6e6ebff 0x2c2c30ff
    /// What is on the air.
    live 0xd92d48ff 0xff5c72ff
    selection 0x3b82f64d 0x5b8def66
}

/// The box to search in.
pub fn field() -> Colors {
    Colors {
        text: text(),
        hint: soft(),
        selection: selection(),
        caret: text(),
    }
}

/// How a cover colours the rest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tint {
    pub color: Hsla,
    /// What is written on it.
    pub on: Hsla,
}

/// The hue and the saturation of a cover, or none for one without colours.
pub fn tint(of: Option<(f32, f32)>) -> Tint {
    let on: Hsla = rgba(if dark() { 0x161618ff } else { 0xffffffff }).into();
    let Some((hue, saturation)) = of else {
        let color = rgba(if dark() { 0xd8d8deff } else { 0x48484dff }).into();
        return Tint { color, on };
    };
    let (mut light, step, enough) = match dark() {
        true => (0.7, 0.01, 7.0),
        false => (0.46, -0.01, 4.8),
    };
    let saturation = saturation.clamp(0.3, 0.62);
    let mut color = hsla(hue, saturation, light, 1.);
    // Yellow is lighter than blue: until it can be read on.
    while contrast(color, on) < enough && (0.1..0.95).contains(&light) {
        light += step;
        color = hsla(hue, saturation, light, 1.);
    }
    Tint { color, on }
}

/// As WCAG has it.
fn contrast(a: Hsla, b: Hsla) -> f32 {
    let light = |c: Hsla| {
        let c = Rgba::from(c);
        let part = |v: f32| match v <= 0.04045 {
            true => v / 12.92,
            false => ((v + 0.055) / 1.055).powf(2.4),
        };
        0.2126 * part(c.r) + 0.7152 * part(c.g) + 0.0722 * part(c.b) + 0.05
    };
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_on_any_cover_s_colour_can_be_read() {
        for hue in 0..36 {
            for saturation in [0.1, 0.5, 1.] {
                let tint = tint(Some((hue as f32 / 36., saturation)));
                let contrast = contrast(tint.color, tint.on);
                assert!(contrast >= 4.5, "{hue} {saturation}: {contrast}");
            }
        }
        let none = tint(None);
        assert!(contrast(none.color, none.on) > 4.5);
    }
}
