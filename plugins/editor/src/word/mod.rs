//! Word files in a window: how they are laid out, shown and printed. Reading, editing and writing them is in `documents`.

pub mod layout;
pub mod print;
#[cfg(test)]
mod tests;
pub mod view;

pub use documents::word::{breaks, cut, edit, model, pack, styles, xml, Editor};
pub use view::{Moved, WordView, SIZES};
