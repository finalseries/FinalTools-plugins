//! What a text is made of, for a screen reader: its headings, lists, tables and links, one in another, each with the part of the
//! text it is.

use std::ops::Range;

/// What there is one of in a text. The numbers are those of an [`Outline`] and mean nothing in another one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub is: Is,
    pub at: Range<usize>,
    /// The part of the text it is called by. Nothing for what has no name.
    pub name: Range<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Is {
    Text,
    /// Of level 1 to 6.
    Heading(u8),
    /// Letters as they are written, and what they are of.
    Source(&'static str),
    Quote,
    List {
        has_numbers: bool,
    },
    Item {
        /// The first one is 1.
        nth: u32,
        of: u32,
        /// In how many lists it is.
        deep: u32,
        /// If it is something to do.
        is_done: Option<bool>,
    },
    Table {
        rows: u32,
        columns: u32,
    },
    Row,
    /// The first ones are 0.
    Cell {
        row: u32,
        column: u32,
        is_head: bool,
    },
    Rule,
    Link,
    Picture,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// To what it is in.
    Up,
    Next,
    Back,
    /// To the first in it.
    First,
    Last,
}

/// It does not change. All of it is asked for on the thread of the windows, and only if there is a screen reader.
pub trait Outline: Send + Sync {
    fn get(&self, node: u64) -> Option<Node>;

    /// What is there from a node, or from the whole of the text, which has no number: none for that, too.
    fn step(&self, from: Option<u64>, way: Way) -> Option<u64>;

    /// The innermost one with that byte of the text in it.
    fn at(&self, place: usize) -> Option<u64>;

    /// Where a link leads, as [`crate::body::Body::leads`] has it.
    fn leads(&self, _node: u64) -> Option<String> {
        None
    }

    /// A cell of a table.
    fn cell(&self, table: u64, row: u32, column: u32) -> Option<u64>;
}
