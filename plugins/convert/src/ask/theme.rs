//! The two sets of colours.

use gpui::{rgba, Hsla};

include!("../../../../shared/theme.rs");

colors! {
    window 0xfafafcff 0x262629ff
    /// Behind what can be typed into or pressed.
    fill 0x7676801f 0x76768047
    /// The same under the pointer.
    over 0x76768033 0x76768066
    line 0x3c3c4321 0xffffff1a
    ink 0x1d1d1fff 0xf5f5f7ff
    ink2 0x3c3c43bd 0xebebf5ad
    /// What is chosen of two.
    thumb 0xffffffff 0x6b6b70ff
    blue 0x0071e3ff 0x0a84ffff
    /// Behind white words.
    button 0x0071e3ff 0x0071e3ff
    selection 0x0071e340 0x0a84ff66
    /// Behind a picture.
    ground 0xe4e4e9ff 0x161618ff
}
