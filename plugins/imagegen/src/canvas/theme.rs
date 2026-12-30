//! The two sets of colours, FinalTools' light and dark.

use gpui::{rgba, Hsla};

include!("../../../../shared/theme.rs");

colors! {
    /// Behind everything, and the dots on it.
    desk 0xf0f0f2ff 0x161718ff
    dots 0x0000001f 0xffffff1c
    /// What lies on it: boxes, buttons and menus.
    card 0xffffffff 0x26272aff
    line 0x0000001a 0xffffff1f
    text 0x1c1c1eff 0xf0f0f3ff
    faint 0x6c6c73ff 0x9d9da6ff
    pale 0xa9a9b0ff 0x6c6c75ff
    hover 0x0000000d 0xffffff14
    /// Behind pictures, texts and choices in a box.
    well 0x00000009 0xffffff0f
    accent 0xe8552dff 0xe8552dff
    accent_over 0xd4481fff 0xf06a44ff
    selection 0xe8552d40 0xe8552d66
    danger 0xb42318ff 0xff9c8fff
    /// Links and sockets for words; those for pictures have `accent`.
    words 0x3478f6ff 0x5b9bffff
    veil 0x000000b8 0x000000c8
}
