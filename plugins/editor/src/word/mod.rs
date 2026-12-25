//! Word files: reading, editing and writing them. What is not understood stays as it is in the file.

pub mod breaks;
pub mod cut;
pub mod edit;
pub mod layout;
pub mod model;
pub mod pack;
pub mod print;
pub mod styles;
#[cfg(test)]
mod tests;
pub mod view;
pub mod xml;

pub use edit::Editor;
pub use view::{Moved, WordView, SIZES};
