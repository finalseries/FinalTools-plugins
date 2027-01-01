//! The two sets of colours of the library. A game is on dark ground in both.

use gpui::{rgba, Hsla};

include!("../../../../shared/theme.rs");

colors! {
    /// The wall.
    ground 0xf5f5f7ff 0x17171aff
    ink 0x1d1d1fff 0xf5f5f7ff
    dim 0x6e6e73ff 0xa1a1a8ff
    /// Written on what has the colour of the letters.
    paper 0xffffffff 0x1f1f1fff
    well 0x0000000e 0xffffff1a
    well_on 0x0000001c 0xffffff2e
    /// A cover that is not there yet.
    blank 0xe6e6eaff 0x26262bff
    key 0xffffffff 0x2f2f35ff
    line 0x0000001f 0xffffff24
    shade 0x00000014 0x00000047
    accent 0x0071e3ff 0x0a84ffff
    /// What takes something away.
    red 0xd70015ff 0xff6961ff
    menu 0xfffffffa 0x2a2a2ffa
}
