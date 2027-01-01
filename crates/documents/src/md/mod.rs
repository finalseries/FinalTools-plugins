//! Markdown read into blocks that know where they stood in the file, and written back so that what was not changed keeps
//! every byte: spaces, line breaks, the style of its marks.

mod ast;
mod diff;
mod inline;
mod parse;
mod write;

pub use ast::{canon, Align, Block, Inline, Item, Kind, Link, List, Marks, Row, Table, What};
pub use diff::matches;
pub(crate) use parse::only_addresses;
pub use parse::{parse, Source};
pub use write::{write, Written};

#[cfg(test)]
mod any;
#[cfg(test)]
mod tests;
