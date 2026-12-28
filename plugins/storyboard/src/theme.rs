//! The two sets of colours. There is one for the whole program, as FinalTools has one. The page itself is white in both.

use gpui::{rgba, Hsla};

include!("../../../shared/theme.rs");

colors! {
    /// Behind the page.
    desk 0xe4e4e7ff 0x141518ff
    /// The bars around it.
    bar 0xfbfbfcff 0x232428ff
    line 0xe1e1e5ff 0x37393fff
    text 0x1c1c1eff 0xececf0ff
    faint 0x6e6e76ff 0x9b9ba4ff
    hover 0xececefff 0x33353bff
    /// Behind choices that lie next to each other.
    well 0xededf0ff 0x303237ff
    /// The one of them that is chosen.
    chosen 0xffffffff 0x55585fff
    accent 0xe8552dff 0xe8552dff
    /// Behind the tool in the hand.
    tinted 0xe8552d1f 0xe8552d40
    /// Behind text that is selected.
    selection 0xe8552d40 0xe8552d66
    danger 0xb42318ff 0xff9c8fff
}
