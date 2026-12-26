//! The two sets of colours. There is one for the whole program, as FinalTools has one.

use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{linear_color_stop, linear_gradient, rgba, Background, Hsla};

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

/// From the first above to the second below.
macro_rules! gradients {
    ($($(#[$note:meta])* $name:ident $light:literal $light_below:literal $dark:literal $dark_below:literal)+) => {
        $($(#[$note])* pub fn $name() -> Background {
            let (above, below) = if dark() { ($dark, $dark_below) } else { ($light, $light_below) };
            down(rgba(above).into(), rgba(below).into())
        })+
    };
}

pub fn down(above: Hsla, below: Hsla) -> Background {
    let (above, below) = (linear_color_stop(above, 0.), linear_color_stop(below, 1.));
    linear_gradient(180., above, below)
}

colors! {
    /// FinalTools' own ground, where it is not there to show through.
    base 0xffffffff 0x1f1f1fff
    ink 0x1d1d1fff 0xf5f5f7ff
    dim 0x6a6a70ff 0xa1a1a8ff
    /// Under what can be pressed.
    well 0x0000000d 0xffffff14
    /// The one of three that is chosen.
    chosen 0xffffffff 0x5a5a61ff
    hair 0x00000014 0xffffff1c
    blue 0x0071e3ff 0x2f8fffff
    /// Under white words.
    button 0x0071e3ff 0x1f74deff
    /// Words of it, and marks of it.
    orange 0xc25e00ff 0xffb052ff
    alert 0xf58a0cff 0xe88410ff
    on_alert 0x2b1500ff 0x2b1500ff
    green 0x1f7a37ff 0x4cd471ff
    /// The light on the upper edge of a board.
    shine 0xffffffcc 0xffffff26
    /// A key that was not tried, sunk into the board.
    sleep 0xc3c6d099 0x0000002e
    sleep_ink 0x5b5d66ff 0xa2a4adff
    sleep_shade 0x0000001f 0x00000066
    sleep_shine 0xffffffcc 0xffffff0d
    cap_line 0x00000024 0x00000080
    /// A part of a mouse or a pad that was not tried.
    quiet 0xd3d5dcff 0x3b3d44ff
    edge 0xa9acb6ff 0x17181bff
    edge_soft 0xa9acb680 0x17181b80
    shade 0x1a1d2938 0x00000099
    pop 0xffffffff 0x3a3b41ff
    paper 0xfbfbfdff 0x26262aff
    close 0xc42b1cff 0xc42b1cff
    white 0xffffffff 0xffffffff
}

gradients! {
    page 0xfbfbfdff 0xeeeff3ff 0x26262aff 0x131315ff
    deck 0xe9eaeeff 0xcfd1d8ff 0x3a3b41ff 0x26272bff
    cap 0xffffffff 0xf1f2f5ff 0x62646dff 0x4b4d55ff
    pressed 0x3a97ffff 0x0071e3ff 0x62adffff 0x2f8fffff
    alarmed 0xffb04dff 0xf58a0cff 0xffb95eff 0xe88410ff
    body 0xffffffff 0xd9dbe2ff 0x55575fff 0x2b2c31ff
    part 0xfdfdfeff 0xe6e7ecff 0x6a6c75ff 0x4a4c54ff
    hollow 0xc4c7d0ff 0xe6e8edff 0x1b1c1fff 0x33343aff
    stick 0x5b5e68ff 0x2e3037ff 0x8b8e99ff 0x4c4e57ff
    grip 0xd3d6de00 0xd3d6deb3 0x23242800 0x232428b3
}
