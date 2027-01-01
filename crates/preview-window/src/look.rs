//! The colours, as Windows is set: light, dark, or the ones the person picked for contrast.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Color(pub u8, pub u8, pub u8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub back: Color,
    pub text: Color,
    /// What is said besides.
    pub quiet: Color,
    /// A button that has nothing to do now, though it can be pressed.
    pub dim: Color,
    pub line: Color,
    /// Under the mouse, and what is written on it.
    pub hot: Color,
    pub on_hot: Color,
    /// What is switched on, and what is written on it.
    pub on: Color,
    pub on_on: Color,
    /// Around what has the focus.
    pub mark: Color,
    pub dark: bool,
    /// The person picked these for contrast: there are to be no others.
    pub contrast: bool,
}

pub const LIGHT: Look = Look {
    back: Color(0xF6, 0xF6, 0xF6),
    text: Color(0x1A, 0x1A, 0x1A),
    quiet: Color(0x55, 0x55, 0x55),
    dim: Color(0x62, 0x62, 0x62),
    line: Color(0xD8, 0xD8, 0xD8),
    hot: Color(0xE2, 0xE2, 0xE2),
    on_hot: Color(0x1A, 0x1A, 0x1A),
    on: Color(0x00, 0x5F, 0xB8),
    on_on: Color(0xFF, 0xFF, 0xFF),
    mark: Color(0x1A, 0x1A, 0x1A),
    dark: false,
    contrast: false,
};

pub const DARK: Look = Look {
    back: Color(0x20, 0x20, 0x20),
    text: Color(0xF5, 0xF5, 0xF5),
    quiet: Color(0xC0, 0xC0, 0xC0),
    dim: Color(0x9E, 0x9E, 0x9E),
    line: Color(0x3C, 0x3C, 0x3C),
    hot: Color(0x35, 0x35, 0x35),
    on_hot: Color(0xF5, 0xF5, 0xF5),
    on: Color(0x60, 0xCD, 0xFF),
    on_on: Color(0x00, 0x00, 0x00),
    mark: Color(0xF5, 0xF5, 0xF5),
    dark: true,
    contrast: false,
};

/// How well the one can be seen on the other, from 1 to 21.
/// <https://www.w3.org/TR/WCAG22/#dfn-contrast-ratio>
pub fn contrast(a: Color, b: Color) -> f64 {
    let part = |c: u8| {
        let c = f64::from(c) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let light = |c: Color| 0.2126 * part(c.0) + 0.7152 * part(c.1) + 0.0722 * part(c.2);
    let (a, b) = (light(a) + 0.05, light(b) + 0.05);
    a.max(b) / a.min(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_that_is_written_can_be_read() {
        for look in [LIGHT, DARK] {
            for (text, back) in [
                (look.text, look.back),
                (look.quiet, look.back),
                (look.dim, look.back),
                (look.on_hot, look.hot),
                (look.dim, look.hot),
                (look.on_on, look.on),
            ] {
                let is = contrast(text, back);
                assert!(is >= 4.5, "{text:?} on {back:?}: {is:.2}");
            }
            assert!(contrast(look.mark, look.back) >= 3.0);
            assert!(contrast(look.mark, look.hot) >= 3.0);
        }
    }
}
