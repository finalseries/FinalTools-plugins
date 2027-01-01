//! PDF files: looking at them, writing on them, changing their text and their pages.
//!
//! A page nobody touched is drawn from the file as it is. What was changed is changed in the file's own objects, each of
//! which is kept as it was before, so a change can be taken back and a file is only added to where that is enough.

mod fonts;
mod made;
mod notes;
mod pages;
mod paper;
mod press;
mod read;
mod sheet;
#[cfg(test)]
pub(crate) mod tests;
mod tokens;
mod view;
mod words;

pub use hayro::kurbo::Rect as Area;
pub use made::{Drawn, Missing, Thing, Words, Written};
pub use notes::{Kind as NoteKind, Look, Note};
pub use paper::Paper;
pub use sheet::Insert;
pub use view::{Chosen, Found, PdfView, Refused, Told, Tool, Typed, MARKERS};
