//! What is read of something that is more than text, one line after another, as it is gone through, selected, copied and looked
//! through: the letters are where they are seen, and nothing is known here of how.

use std::ops::Range;
use std::sync::Arc;

use preview_window::body::Letters;

use crate::doc::Doc;
use crate::listing::Listing;

/// It is made once, beside the thread that draws, and does not change.
#[derive(Clone, Debug, Default)]
pub struct Reading {
    pub(crate) doc: Arc<Doc>,
}

impl Reading {
    /// `codes` says where the pieces of `listing` are in it, and which lines of that each is: as in the listing, no more of a
    /// line of them is read than is seen of it.
    pub fn new(text: String, codes: &[(usize, Range<usize>)], listing: &Listing) -> Reading {
        let doc = Arc::new(Doc::with(text, codes, &listing.doc));
        Reading { doc }
    }

    pub fn text(&self) -> &str {
        self.doc.text(0..self.doc.end())
    }

    pub fn letters(&self) -> Arc<dyn Letters> {
        self.doc.clone()
    }
}
