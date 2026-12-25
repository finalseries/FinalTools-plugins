//! The two sets of colours, near those of FinalTools' own panels.

use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{rgba, Hsla};
use line_field::Colors;

static DARK: AtomicBool = AtomicBool::new(false);

pub fn set_dark(dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
}

pub fn dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

macro_rules! colors {
    ($($(#[$note:meta])* $name:ident $light:literal $dark:literal)+) => {
        $($(#[$note])* pub fn $name() -> Hsla {
            rgba(if dark() { $dark } else { $light }).into()
        })+
    };
}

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
