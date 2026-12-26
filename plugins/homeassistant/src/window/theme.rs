//! The two sets of colours. Most are laid thinly on FinalTools' own ground, which shows through the window.

use gpui::{rgba, Hsla, Rgba};

use crate::home::{Entity, Kind};

include!("../../../../shared/theme.rs");

colors! {
    /// In place of FinalTools' own, where there is none.
    ground 0xf1f3f6ff 0x1d1e21ff
    /// Behind what lies over the rest.
    raised 0xffffffff 0x2b2c30ff
    text 0x1d1d1fff 0xf5f5f7ff
    soft 0x1d1d1fb0 0xf5f5f7b0
    faint 0x1d1d1f8c 0xf5f5f78c
    line 0x00000014 0xffffff1a
    /// Behind something that is off, and something that is on.
    fill 0x0000000d 0xffffff12
    lit 0xffffffeb 0xffffff33
    /// The same two under the pointer.
    fill_hover 0x00000017 0xffffff1f
    lit_hover 0xffffffff 0xffffff42
    /// Behind the one of the places, or of a list, that it is.
    chosen 0x00000014 0xffffff1f
    /// Behind what can be pulled.
    track 0x00000014 0xffffff1a
    accent 0x2563ebff 0x8ab4ffff
    on_accent 0xffffffff 0x10141cff
    danger 0xc42b1cff 0xff9c8fff
    good 0x2ea05aff 0x5fd08aff
    shadow 0x0000001f 0x00000066
}

/// The colour of a thing that is on, which its picture has too.
pub fn tone(entity: &Entity) -> Hsla {
    let color = match entity.kind() {
        Kind::Lock | Kind::Alarm => 0xd9483bff,
        Kind::Cover if entity.is_door() => 0xe8950cff,
        Kind::Switch | Kind::Fan | Kind::Climate | Kind::Cover | Kind::Media => 0x3b82f6ff,
        _ => 0xe8950cff,
    };
    rgba(color).into()
}

/// From one to the other.
pub fn mix(from: Hsla, to: Hsla, part: f32) -> Hsla {
    let (from, to) = (Rgba::from(from), Rgba::from(to));
    let at = |a: f32, b: f32| a + (b - a) * part;
    // By how much of each is there, or a colour nobody sees would show on the way.
    let a = at(from.a, to.a);
    let of = |x: f32, y: f32| match a > 0. {
        true => at(x * from.a, y * to.a) / a,
        false => 0.,
    };
    let (r, g, b) = (of(from.r, to.r), of(from.g, to.g), of(from.b, to.b));
    Rgba { r, g, b, a }.into()
}
