//! The window that stands in FinalTools' panel: all in common use on the left, and on the right the two that are looked at,
//! large, and their line.

mod board;
mod line;
#[cfg(test)]
mod tests;
pub mod theme;

pub use board::{Begin, Board};
