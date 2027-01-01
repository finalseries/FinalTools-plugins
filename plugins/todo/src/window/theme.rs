//! The two sets of colours.

use gpui::{rgba, Hsla};

include!("../../../../shared/theme.rs");

colors! {
    card 0xffffffff 0x2c2c2fff
    ink 0x1d1d1fff 0xf5f5f7ff
    ink2 0x6e6e73ff 0xa1a1a6ff
    line 0x0000001a 0xffffff1f
    /// Behind a button of no weight.
    fill 0x00000017 0xffffff20
    /// Around what has the keyboard.
    blue 0x0071e3ff 0x2997ffff
    /// Behind white words.
    button 0x0071e3ff 0x0071e3ff
}
