//! What a document says, and how that is put together.

use std::collections::HashMap;
use std::ops::Range;

use crate::link::Goes;
use crate::punctuation::is_punctuation;

/// All of it is in lists with numbers into each other, and nothing in it is as deep as the document was: whoever goes
/// through it needs no more of the stack for one that is made to be deep.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Document {
    /// All that is seen, one [`Leaf`] after another with nothing in between.
    pub text: String,
    pub blocks: Vec<Block>,
    pub spans: Vec<Span>,
    /// Each once, however often it is referred to.
    pub links: Vec<Link>,
    /// Each time there is one, in order.
    pub pictures: Vec<Picture>,
    /// Which of the blocks are headings, in order.
    pub headings: Vec<u32>,
    /// How many lines the file has up to the end of the last leaf.
    pub lines: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// What is up to the [`Block::Close`] that goes with it is in this.
    Open(Open),
    Close,
    Leaf(Leaf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Open {
    Quote,
    /// With the number of its first item, if they have numbers.
    List(Option<u64>),
    /// Whether it is done, if it is something to do.
    Item(Option<bool>),
    /// Of rows, which are of cells: as many in each as there are columns here.
    Table(Vec<Align>),
    Row {
        is_head: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    None,
    Left,
    Middle,
    Right,
}

/// What has text, and nothing else in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leaf {
    pub kind: Kind,
    /// Of [`Document::text`].
    pub text: Range<u32>,
    /// Of [`Document::spans`]: together they are all of the text.
    pub spans: Range<u32>,
    /// The bytes of what was read that it comes from.
    pub source: Range<u32>,
    /// The line these begin in, from 0 on.
    pub line: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// What is before the document itself, as it is written.
    Front,
    Paragraph {
        /// In a list whose items are not apart.
        is_tight: bool,
    },
    /// Of level 1 to 6.
    Heading(u8),
    /// With what it says its language is, which may be anything.
    Code(Box<str>),
    /// HTML, as it is written.
    Markup,
    Rule,
    Cell,
}

/// A run of letters that look the same. It begins where the one before it ends, or the leaf does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    /// Of [`Document::text`].
    pub end: u32,
    pub style: Style,
    /// Of [`Document::links`].
    pub link: Option<u32>,
    /// Of [`Document::pictures`]. The text is what is said in place of the picture, and may be none.
    pub picture: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub is_slanted: bool,
    pub is_bold: bool,
    pub is_struck: bool,
    pub is_code: bool,
    /// HTML, as it is written.
    pub is_markup: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// All of where it leads, as it is shown, copied and opened: these are the same.
    pub to: String,
    pub title: String,
    pub goes: Goes,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Where it is, as the document says it ([`crate::picture::names`]).
    pub at: String,
    pub title: String,
}

impl Document {
    pub fn text(&self, leaf: &Leaf) -> &str {
        &self.text[leaf.text.start as usize..leaf.text.end as usize]
    }

    /// The runs of a leaf, each with its text.
    pub fn runs<'a>(&'a self, leaf: &Leaf) -> impl Iterator<Item = (&'a Span, &'a str)> {
        self.runs_of(&self.text, leaf)
    }

    fn runs_of<'a>(
        &'a self,
        text: &'a str,
        leaf: &Leaf,
    ) -> impl Iterator<Item = (&'a Span, &'a str)> {
        let mut at = leaf.text.start as usize;
        let spans = &self.spans[leaf.spans.start as usize..leaf.spans.end as usize];
        spans.iter().map(move |span| {
            let run = &text[at..span.end as usize];
            at = span.end as usize;
            (span, run)
        })
    }

    /// The block of the heading that a link in the document means by `name` ([`Goes::Here`]). One whose name another has
    /// before it gets a number after it, the first that makes it a name of its own: `name`, `name-1`, `name-2`.
    pub fn heading(&self, name: &str) -> Option<usize> {
        self.heading_of(&self.text, name)
    }

    /// The same where the text is not here but `text`.
    pub(crate) fn heading_of(&self, text: &str, name: &str) -> Option<usize> {
        // Of each name that is taken, the last number that was put after it.
        let mut taken: HashMap<String, usize> = HashMap::new();
        self.headings
            .iter()
            .map(|block| *block as usize)
            .find(|block| {
                let first = self.name(text, *block);
                let mut own = first.clone();
                let mut number = taken.get(&first).copied();
                while let Some(last) = number.filter(|_| taken.contains_key(&own)) {
                    own = format!("{first}-{}", last + 1);
                    number = Some(last + 1);
                }
                if let Some(last) = number {
                    taken.insert(first, last);
                }
                let is_it = own == name;
                taken.insert(own, 0);
                is_it
            })
    }

    /// What the heading at `block` is called without a number.
    fn name(&self, text: &str, block: usize) -> String {
        let Some(Block::Leaf(leaf)) = self.blocks.get(block) else {
            return String::new();
        };
        let runs = self.runs_of(text, leaf);
        let seen = runs.filter(|(span, _)| span.picture.is_none());
        let letters = seen.flat_map(|(_, text)| text.chars());
        letters
            .filter_map(|c| match c {
                '-' | '_' => Some(c),
                c if c.is_whitespace() => Some('-'),
                c if is_punctuation(c) => None,
                c => Some(c.to_ascii_lowercase()),
            })
            .collect()
    }
}
