//! The two sets of colours. FinalTools' own ground shows through, so all but the letters lets some of it through too.

use gpui::{rgba, Hsla};

include!("../../../../shared/theme.rs");

colors! {
    text 0x1d1d1fff 0xf5f5f7ff
    soft 0x1d1d1fa8 0xf5f5f7a8
    /// The marks beside the line.
    faint 0x1d1d1f59 0xf5f5f759
    /// Behind what the pointer is on, and behind a choice.
    fill 0x0000000d 0xffffff14
    /// What stands out, such as the two amounts.
    raised 0xffffffc7 0xffffff17
    /// The row that is the answer's.
    chosen 0x2563eb1f 0x79a9ff33
    accent 0x2563ebff 0x79a9ffff
    danger 0xc22b1fff 0xff9c8fff
}
