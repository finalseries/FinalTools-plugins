//! The two sets of colours. There is one for the whole program, as FinalTools has one. The pictures are white in both.

use gpui::{rgba, Hsla};

include!("../../../shared/theme.rs");

colors! {
    /// Behind everything.
    desk 0xececeeff 0x17181aff
    /// What lies on it: cards, buttons and the row of shots.
    bar 0xffffffff 0x2a2b2fff
    line 0x00000014 0xffffff1c
    text 0x1c1c1eff 0xf0f0f3ff
    faint 0x6c6c73ff 0x9d9da6ff
    /// What is not there yet, or cannot be done now.
    pale 0xa9a9b0ff 0x66666eff
    hover 0x0000000d 0xffffff14
    /// Behind choices that lie next to each other.
    well 0x0000000d 0xffffff14
    /// The one of them that is chosen.
    chosen 0xffffffff 0x55575eff
    accent 0xe8552dff 0xe8552dff
    /// Behind text that is selected.
    selection 0xe8552d40 0xe8552d66
    danger 0xb42318ff 0xff9c8fff
}
