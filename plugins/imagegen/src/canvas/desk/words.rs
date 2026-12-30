//! The boxes that are typed in.

mod theme {
    pub use crate::canvas::theme::{accent as blue, pale as ink3, selection, text as ink};
}
#[path = "../../../../../shared/text_field.rs"]
mod field;

pub(super) use field::{Field, Said};
