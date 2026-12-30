//! The two sets of colours. The pictures have the colours here, so everything else is grey, and the accent is only on the one
//! thing to do next.

use gpui::{rgba, Hsla};

include!("../../../../shared/theme.rs");

colors! {
    /// Behind everything.
    desk 0xf5f5f7ff 0x161617ff
    /// What lies over the canvas: the box, the library, menus.
    panel 0xffffffff 0x2e2e31ff
    /// A card on the canvas itself.
    card 0xffffffff 0x242427ff
    /// The edge of what lies over the canvas, and in the dark the light on top of it.
    edge 0x00000014 0xffffff24
    gleam 0x00000000 0xffffff3d
    text 0x1d1d1fff 0xf5f5f7ff
    faint 0x6e6e73ff 0xa1a1a6ff
    pale 0xa1a1a6ff 0x6e6e73ff
    /// Behind what the mouse is on, and behind choices.
    fill 0x7878801f 0x7878804d
    /// The choice that is made.
    chosen 0xffffffff 0x636366ff
    wire 0xc7c7ccff 0x48484aff
    hot 0x6e6e73ff 0xa1a1a6ff
    ring 0x1d1d1fd9 0xf5f5f7e0
    accent 0xe8552dff 0xe8552dff
    accent_over 0xd4481fff 0xf06a44ff
    selection 0xe8552d40 0xe8552d66
    danger 0xb42318ff 0xff9c8fff
    /// Behind a picture that is looked at.
    stage 0xf5f5f7ff 0x0b0b0cff
}
