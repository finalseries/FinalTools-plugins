//! The two sets of colours.

use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{rgba, Hsla};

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
    window 0xf5f5f7ff 0x1e1e20ff
    /// What lies on it.
    card 0xffffffff 0x2c2c2fff
    /// Behind a device.
    disc 0xffffffff 0x39393dff
    ink 0x1d1d1fff 0xf5f5f7ff
    ink2 0x6e6e73ff 0xa1a1a6ff
    ink3 0x76767bff 0x8e8e93ff
    line 0x0000001a 0xffffff1f
    /// Under the pointer, and behind a button of no weight.
    fill 0x0000000d 0xffffff12
    fill2 0x00000017 0xffffff20
    /// Words that do something, and how far it is.
    blue 0x0071e3ff 0x2997ffff
    /// Behind white words.
    button 0x0071e3ff 0x0071e3ff
    red 0xd70015ff 0xff6961ff
    green 0x248a3dff 0x32d74bff
    amber 0xa85a00ff 0xffb340ff
    selection 0x0071e340 0x2997ff59
    /// Where files may be dropped.
    drop 0x0071e314 0x2997ff1a
}
