//! The two sets of colours. There is one for the whole program, as FinalTools has one.

use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{rgb, rgba, Hsla};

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
    /// Behind the text.
    paper 0xffffffff 0x1e1f22ff
    /// Behind sheets of paper.
    canvas 0xebeef2ff 0x141518ff
    /// Paper with ink on it. In the dark it is a little less bright.
    sheet 0xffffffff 0xf5f6f7ff
    /// The bars above and below it.
    bar 0xf6f7f8ff 0x26282cff
    line 0xdfe2e6ff 0x393c42ff
    text 0x1f2328ff 0xe3e5e8ff
    faint 0x6b727bff 0x9aa1abff
    hover 0xe6e9edff 0x35383eff
    /// A button that is on.
    pressed 0xd3e3fdff 0x2f4a73ff
    accent 0x2563ebff 0x79a9ffff
    /// Behind the white words of the button that is meant.
    button 0x2563ebff 0x2f63c8ff
    danger 0xb42318ff 0xff9c8fff
    /// Behind code.
    code 0xf4f5f7ff 0x292b30ff
    quote 0xcfd5dcff 0x4a4f57ff
    head 0xf1f3f6ff 0x2b2e33ff
    selection 0x3b82f64d 0x5b8def66
    found 0xffd54a66 0xb8901f66
}

/// What was found, on paper: that is light in the dark, too.
pub fn marked() -> Hsla {
    rgba(0xffc80080).into()
}

/// The one of them that is looked at.
pub fn hit() -> Hsla {
    rgba(0xff7a0073).into()
}

pub fn caret() -> Hsla {
    if dark() {
        rgb(0xf2f4f7).into()
    } else {
        rgb(0x111111).into()
    }
}
