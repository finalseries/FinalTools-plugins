//! The two sets of colours, near those of FinalTools' own panels.

use gpui::{rgba, Hsla};
use line_field::Colors;

include!("../../../shared/theme.rs");

colors! {
    /// Behind the answer.
    paper 0xf6f7f9ff 0x1e1f22ff
    /// Behind the list.
    side 0xedeff3ff 0x18191bff
    /// What stands out from both, such as the two amounts.
    card 0xffffffff 0x292b30ff
    line 0xdde1e7ff 0x3a3d44ff
    text 0x1f2328ff 0xe8eaedff
    faint 0x646c76ff 0x9aa1abff
    hover 0xe2e6ecff 0x25272bff
    /// The row that is the answer's.
    chosen 0xd6e4fdff 0x2b3f61ff
    accent 0x2563ebff 0x79a9ffff
    danger 0xb42318ff 0xff9c8fff
    selection 0x3b82f64d 0x5b8def66
}

/// Those of a box for text.
pub fn field() -> Colors {
    Colors {
        text: text(),
        hint: faint(),
        selection: selection(),
        caret: text(),
    }
}
