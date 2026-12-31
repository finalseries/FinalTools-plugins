//! The colours: light, dark, or those of a contrast theme of Windows, which comes before both (SM-REQ-140).

use gpui::{rgb, Font, FontFallbacks, FontWeight, Global, Hsla};

use crate::system::{Contrast, Look};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    /// Behind all of the window.
    pub paper: u32,
    /// Behind the title of a list, and what stands out a little from a card.
    pub side: u32,
    pub card: u32,
    /// Behind what can be pressed, and the same while the pointer is over it.
    pub fill: u32,
    pub fill_hover: u32,
    /// Behind the one of several that is chosen, which stands out from `fill`.
    pub raised: u32,
    /// What only divides. Where something can be pressed it is `edge`.
    pub line: u32,
    pub edge: u32,
    pub text: u32,
    pub faint: u32,
    pub hover: u32,
    /// Behind the row that is chosen, and the text on it.
    pub chosen: u32,
    pub on_chosen: u32,
    /// Round what the keyboard is at. On `chosen` it is `on_chosen`.
    pub focus: u32,
    pub danger: u32,
    /// Behind the word of a button that ends something, which is white.
    pub ends: u32,
    pub notice: u32,
    /// Behind the mark of what is switched on.
    pub on: u32,
    /// The lines of a curve. The second is dashed, too (SM-REQ-638).
    pub lines: [u32; 2],
    /// What each thing that is measured has as its own.
    pub of: Measured,
    /// The same behind white text.
    pub filled: Measured,
    pub dark: bool,
    /// A contrast theme: what can be pressed has an edge, and nothing hangs on a shade.
    pub contrast: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Measured {
    pub processor: u32,
    pub memory: u32,
    pub disk: u32,
    pub card: u32,
    pub network: u32,
}

#[cfg(test)]
impl Measured {
    fn all(self) -> [u32; 5] {
        [
            self.processor,
            self.memory,
            self.disk,
            self.card,
            self.network,
        ]
    }
}

impl Global for Palette {}

impl Palette {
    /// For what is on `chosen`: in a contrast theme nothing but the text made for it can be read there.
    pub fn of_chosen(self) -> Palette {
        let fill = match self.contrast {
            true => self.chosen,
            false => 0x084cb4,
        };
        Palette {
            fill,
            text: self.on_chosen,
            faint: self.on_chosen,
            edge: self.on_chosen,
            hover: self.chosen,
            danger: self.on_chosen,
            focus: self.on_chosen,
            on: self.on_chosen,
            lines: [self.on_chosen; 2],
            ..self
        }
    }
}

const ON_WHITE: Measured = Measured {
    processor: 0x0a62e6,
    memory: 0x18863b,
    disk: 0xbc5600,
    card: 0x8147f0,
    network: 0x00809a,
};

const LIGHT: Palette = Palette {
    paper: 0xf2f2f6,
    side: 0xf8f8fb,
    card: 0xffffff,
    fill: 0xe8e8ed,
    fill_hover: 0xdcdce3,
    raised: 0xffffff,
    line: 0xe4e4ea,
    edge: 0x82828a,
    text: 0x1d1d1f,
    faint: 0x5f5f66,
    hover: 0xf0f0f5,
    chosen: 0x0a62e6,
    on_chosen: 0xffffff,
    focus: 0x0a6cff,
    danger: 0xc40013,
    ends: 0xd70015,
    notice: 0xfff4d6,
    on: 0x24963f,
    lines: [0x0a6cff, 0xbc5600],
    of: Measured {
        processor: 0x0a6cff,
        memory: 0x18863b,
        disk: 0xbc5600,
        card: 0x8a4dff,
        network: 0x00809a,
    },
    filled: ON_WHITE,
    dark: false,
    contrast: false,
};

const DARK: Palette = Palette {
    paper: 0x161618,
    side: 0x28282c,
    card: 0x222226,
    fill: 0x2f2f35,
    fill_hover: 0x3d3d44,
    raised: 0x5b5b63,
    line: 0x35353a,
    edge: 0x8a8a92,
    text: 0xf5f5f7,
    faint: 0xacacb3,
    hover: 0x2c2c31,
    chosen: 0x0a62e6,
    on_chosen: 0xffffff,
    focus: 0x64b0ff,
    danger: 0xff8a82,
    ends: 0xcf3128,
    notice: 0x3d3420,
    on: 0x2a9a47,
    lines: [0x3b98ff, 0xff9f2e],
    of: Measured {
        processor: 0x3b98ff,
        memory: 0x32d05a,
        disk: 0xff9f2e,
        card: 0xa97bff,
        network: 0x3cc4dc,
    },
    filled: ON_WHITE,
    dark: true,
    contrast: false,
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
        fill: c.window,
        fill_hover: c.window,
        raised: c.highlight,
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
        ends: c.window,
        notice: c.window,
        on: c.highlight,
        lines: [c.text; 2],
        of: Measured {
            processor: c.text,
            memory: c.text,
            disk: c.text,
            card: c.text,
            network: c.text,
        },
        // There what is chosen has the colours for that.
        filled: Measured {
            processor: c.highlight,
            memory: c.highlight,
            disk: c.highlight,
            card: c.highlight,
            network: c.highlight,
        },
        contrast: true,
        dark: luminance(c.window) < 0.5,
    }
}

pub fn color(of: u32) -> Hsla {
    rgb(of).into()
}

/// What all of the window is written in. The first of the others that has a character is taken for it, and not every
/// Windows 11 has the first.
pub fn font() -> Font {
    in_family("Segoe UI Variable Text")
}

/// The same for large numbers and titles.
pub fn display() -> Font {
    in_family("Segoe UI Variable Display")
}

fn in_family(family: &'static str) -> Font {
    let others = ["Noto Sans SC", "Microsoft YaHei UI", "Segoe UI"];
    Font {
        family: family.into(),
        features: Default::default(),
        fallbacks: Some(FontFallbacks::from_fonts(others.map(String::from).to_vec())),
        weight: FontWeight::NORMAL,
        style: Default::default(),
    }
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
            for behind in [p.paper, p.side, p.card, p.fill, p.hover, p.notice] {
                for text in [p.text, p.faint, p.danger] {
                    assert!(
                        ratio(text, behind) >= 4.5,
                        "{text:06x} on {behind:06x}: {}",
                        ratio(text, behind)
                    );
                }
            }
            // On a row that is chosen the ring has the colour of its text.
            assert!(ratio(p.on_chosen, p.chosen) >= 4.5);
            assert_eq!(p.of_chosen().focus, p.on_chosen);
            assert!(ratio(p.text, p.raised) >= 4.5);
            assert!(ratio(p.text, p.fill_hover) >= 4.5);
            assert!(ratio(0xffffff, p.ends) >= 4.5);
            assert!(ratio(0xffffff, p.on) >= 3.);
            for filled in p.filled.all() {
                assert!(ratio(0xffffff, filled) >= 4.5, "{filled:06x}");
            }
            let chosen = p.of_chosen();
            assert!(ratio(chosen.text, chosen.fill) >= 4.5);
            // They are words, too.
            for of in p.of.all() {
                assert!(ratio(of, p.card) >= 4.5, "{of:06x}");
            }
            for behind in [p.paper, p.side, p.card, p.fill, p.notice] {
                assert!(ratio(p.focus, behind) >= 3., "focus on {behind:06x}");
            }
            // The lines, and with the edge what is drawn where there is none (SM-REQ-639).
            for of in p.lines.into_iter().chain(p.of.all()) {
                assert!(ratio(of, p.card) >= 3., "{of:06x}: {}", ratio(of, p.card));
            }
            for behind in [p.paper, p.card, p.fill, p.notice] {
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
                (p.paper, p.text, p.chosen, p.dark, p.contrast),
                (0, 0xffffff, 0x1aebff, true, true)
            );
        }
    }
}
