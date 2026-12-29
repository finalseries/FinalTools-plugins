//! The colours: light, dark, or those of a contrast theme of Windows, which comes before both (SM-REQ-140).

use gpui::{rgb, Global, Hsla};

use crate::system::{Contrast, Look};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    /// Behind the page.
    pub paper: u32,
    /// Behind the list of pages.
    pub side: u32,
    pub card: u32,
    /// What only divides. Where something can be pressed it is `edge`.
    pub line: u32,
    pub edge: u32,
    pub text: u32,
    pub faint: u32,
    pub hover: u32,
    /// Behind the page that is shown and the choice that is made, and the text on it.
    pub chosen: u32,
    pub on_chosen: u32,
    /// Round what the keyboard is at.
    pub focus: u32,
    pub danger: u32,
    pub notice: u32,
    /// The lines of a curve. The second is dashed, too (SM-REQ-638).
    pub lines: [u32; 2],
    pub dark: bool,
}

impl Global for Palette {}

impl Palette {
    /// For what is on `chosen`: in a contrast theme nothing but the text made for it can be read there.
    pub fn of_chosen(self) -> Palette {
        Palette {
            text: self.on_chosen,
            faint: self.on_chosen,
            edge: self.on_chosen,
            hover: self.chosen,
            ..self
        }
    }
}

const LIGHT: Palette = Palette {
    paper: 0xf6f7f9,
    side: 0xedeff3,
    card: 0xffffff,
    line: 0xdde1e7,
    edge: 0x858d98,
    text: 0x1f2328,
    faint: 0x59616b,
    hover: 0xe2e6ec,
    chosen: 0xd6e4fd,
    on_chosen: 0x12305f,
    focus: 0x1d4ed8,
    danger: 0xa61b10,
    notice: 0xfff4d6,
    lines: [0x1d4ed8, 0xc2410c],
    dark: false,
};

const DARK: Palette = Palette {
    paper: 0x1e1f22,
    side: 0x18191b,
    card: 0x292b30,
    line: 0x3a3d44,
    edge: 0x868d97,
    text: 0xe8eaed,
    faint: 0xa7aeb8,
    hover: 0x35383e,
    chosen: 0x2b3f61,
    on_chosen: 0xe4edfd,
    focus: 0x8ab4ff,
    danger: 0xffa79b,
    notice: 0x3d3420,
    lines: [0x5b9bf5, 0xe0692f],
    dark: true,
};

/// `choice` is that of the setting: the system's, light, dark.
pub fn palette(choice: usize, look: &Look) -> Palette {
    if let Some(contrast) = look.contrast {
        return of_contrast(contrast);
    }
    match choice {
        1 => LIGHT,
        2 => DARK,
        _ if look.dark => DARK,
        _ => LIGHT,
    }
}

fn of_contrast(c: Contrast) -> Palette {
    Palette {
        paper: c.window,
        side: c.window,
        card: c.window,
        line: c.text,
        edge: c.text,
        text: c.text,
        // Grey is for what cannot be used there, and this can be read.
        faint: c.text,
        hover: c.window,
        chosen: c.highlight,
        on_chosen: c.on_highlight,
        focus: c.highlight,
        danger: c.text,
        notice: c.window,
        lines: [c.text; 2],
        dark: luminance(c.window) < 0.5,
    }
}

pub fn color(of: u32) -> Hsla {
    rgb(of).into()
}

/// As WCAG has it.
fn luminance(of: u32) -> f32 {
    let part = |shift: u32| {
        let v = (of >> shift & 0xff) as f32 / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ratio(a: u32, b: u32) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_and_what_can_be_pressed_stand_out() {
        assert!((ratio(0, 0xffffff) - 21.).abs() < 0.01);
        for p in [LIGHT, DARK] {
            for behind in [p.paper, p.side, p.card, p.hover, p.notice] {
                for text in [p.text, p.faint, p.danger] {
                    assert!(
                        ratio(text, behind) >= 4.5,
                        "{text:06x} on {behind:06x}: {}",
                        ratio(text, behind)
                    );
                }
            }
            assert!(ratio(p.on_chosen, p.chosen) >= 4.5);
            for behind in [p.paper, p.side, p.card, p.notice, p.chosen] {
                assert!(ratio(p.focus, behind) >= 3., "focus on {behind:06x}");
            }
            // The lines, and with the edge what is drawn where there is none (SM-REQ-639).
            for of in p.lines {
                assert!(ratio(of, p.card) >= 3., "{of:06x}: {}", ratio(of, p.card));
            }
            for behind in [p.paper, p.card, p.notice] {
                assert!(
                    ratio(p.edge, behind) >= 3.,
                    "edge on {behind:06x}: {}",
                    ratio(p.edge, behind)
                );
            }
        }
    }

    #[test]
    fn a_contrast_theme_comes_before_the_setting() {
        let mut look = Look {
            dark: true,
            contrast: None,
            text: 1.,
        };
        assert_eq!(palette(0, &look), DARK);
        assert_eq!(palette(1, &look), LIGHT);
        look.dark = false;
        assert_eq!(palette(0, &look), LIGHT);
        assert_eq!(palette(2, &look), DARK);
        let contrast = Contrast {
            window: 0,
            text: 0xffffff,
            highlight: 0x1aebff,
            on_highlight: 0,
            link: 0xffff00,
            gray: 0x3ff23f,
            button: 0,
            on_button: 0xffffff,
        };
        look.contrast = Some(contrast);
        for choice in 0..3 {
            let p = palette(choice, &look);
            assert_eq!(
                (p.paper, p.text, p.chosen, p.dark),
                (0, 0xffffff, 0x1aebff, true)
            );
        }
    }
}
