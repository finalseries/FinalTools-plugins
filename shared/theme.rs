// Included in each theme so every plug-in owns its dark setting.
use std::sync::atomic::{AtomicBool, Ordering};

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
