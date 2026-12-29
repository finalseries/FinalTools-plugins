//! A document on its way from the process that reads to the one with the windows, in as few bytes as it takes.
//!
//! Whoever took the document apart had a file that may have been made to break it. So nothing that comes from there is
//! believed: every number is looked at, what is in what is put together anew, and where links lead is judged here once more.

use std::ops::Range;

use crate::document::{Align, Block, Document, Kind, Leaf, Link, Open, Picture, Span, Style};
use crate::link::{judge, Goes, Nowhere};
use crate::plain::Plain;

const DOCUMENT: u8 = 0;
/// Each has the number after this one that is its place here.
const PLAIN: [Plain; 9] = [
    Plain::Size,
    Plain::Blocks,
    Plain::Inline,
    Plain::Cells,
    Plain::Links,
    Plain::Time,
    Plain::Memory,
    Plain::Broken,
    Plain::Part,
];

/// In the same way.
const NOWHERE: [Nowhere; 5] = [
    Nowhere::Blocked,
    Nowhere::File,
    Nowhere::Malformed,
    Nowhere::Fields,
    Nowhere::TooLong,
];

const CLOSE: u8 = 0;
const QUOTE: u8 = 1;
const LIST: u8 = 2;
const NUMBERED: u8 = 3;
const ITEM: u8 = 4;
const TO_DO: u8 = 5;
const DONE: u8 = 6;
const TABLE: u8 = 7;
const ROW: u8 = 8;
const HEAD: u8 = 9;
const FRONT: u8 = 10;
const PARAGRAPH: u8 = 11;
const TIGHT: u8 = 12;
const CODE: u8 = 13;
const MARKUP: u8 = 14;
const RULE: u8 = 15;
const CELL: u8 = 16;
/// And the levels after it.
const HEADING: u8 = 16;

/// How deep blocks may be in each other: a list and an item for each level, a table and its rows.
const DEEPEST: usize = 70;

pub(crate) fn pack(read: &Result<Document, Plain>) -> Vec<u8> {
    let document = match read {
        Ok(document) => document,
        Err(plain) => {
            let place = PLAIN.iter().position(|p| p == plain).unwrap_or(PLAIN.len());
            return vec![place as u8 + 1];
        }
    };
    let mut to = Vec::with_capacity(document.text.len() + document.blocks.len() * 6 + 64);
    to.push(DOCUMENT);
    put_text(&mut to, &document.text);
    put(&mut to, document.lines as usize);
    put(&mut to, document.links.len());
    for link in &document.links {
        put_text(&mut to, &link.to);
        put_text(&mut to, &link.title);
        // What was wrong with it may not be seen any more in how it is written now.
        let why = match link.goes {
            // One that is not in there is none that anybody knows, and then nothing here is believed.
            Goes::Nowhere(why) => NOWHERE
                .iter()
                .position(|w| *w == why)
                .map_or(usize::from(u8::MAX), |n| n + 1),
            _ => 0,
        };
        to.push(why as u8);
    }
    put(&mut to, document.pictures.len());
    for picture in &document.pictures {
        put_text(&mut to, &picture.at);
        put_text(&mut to, &picture.title);
    }
    put(&mut to, document.blocks.len());
    for block in &document.blocks {
        match block {
            Block::Close => to.push(CLOSE),
            Block::Open(open) => put_open(&mut to, open),
            Block::Leaf(leaf) => put_leaf(&mut to, document, leaf),
        }
    }
    to
}

fn put(to: &mut Vec<u8>, number: usize) {
    put_long(to, number as u64);
}

/// Seven bits in each byte, and whether there are more.
fn put_long(to: &mut Vec<u8>, mut number: u64) {
    while number >= 0x80 {
        to.push(number as u8 | 0x80);
        number >>= 7;
    }
    to.push(number as u8);
}

fn put_text(to: &mut Vec<u8>, text: &str) {
    put(to, text.len());
    to.extend_from_slice(text.as_bytes());
}

fn put_open(to: &mut Vec<u8>, open: &Open) {
    match open {
        Open::Quote => to.push(QUOTE),
        Open::List(None) => to.push(LIST),
        Open::List(Some(first)) => {
            to.push(NUMBERED);
            put_long(to, *first);
        }
        Open::Item(None) => to.push(ITEM),
        Open::Item(Some(false)) => to.push(TO_DO),
        Open::Item(Some(true)) => to.push(DONE),
        Open::Table(columns) => {
            to.push(TABLE);
            put(to, columns.len());
            to.extend(columns.iter().map(|align| match align {
                Align::None => 0,
                Align::Left => 1,
                Align::Middle => 2,
                Align::Right => 3,
            }));
        }
        Open::Row { is_head } => to.push(if *is_head { HEAD } else { ROW }),
    }
}

fn put_leaf(to: &mut Vec<u8>, document: &Document, leaf: &Leaf) {
    to.push(match &leaf.kind {
        Kind::Front => FRONT,
        Kind::Paragraph { is_tight: false } => PARAGRAPH,
        Kind::Paragraph { is_tight: true } => TIGHT,
        Kind::Heading(level) => HEADING + level,
        Kind::Code(_) => CODE,
        Kind::Markup => MARKUP,
        Kind::Rule => RULE,
        Kind::Cell => CELL,
    });
    if let Kind::Code(language) = &leaf.kind {
        put_text(to, language);
    }
    for number in [leaf.source.start, leaf.source.end, leaf.line] {
        put(to, number as usize);
    }
    put(to, leaf.spans.len());
    for (span, text) in document.runs(leaf) {
        let style = span.style;
        let bits = [
            style.is_slanted,
            style.is_bold,
            style.is_struck,
            style.is_code,
            style.is_markup,
            span.link.is_some(),
            span.picture.is_some(),
        ];
        let bits = bits
            .iter()
            .rev()
            .fold(0, |all, bit| all << 1 | u8::from(*bit));
        to.push(bits);
        put(to, text.len());
        for number in [span.link, span.picture].into_iter().flatten() {
            put(to, number as usize);
        }
    }
}

/// What [`pack`] made. [`Plain::Broken`] for whatever it cannot have made.
pub(crate) fn unpack(bytes: &[u8]) -> Result<Document, Plain> {
    match bytes.split_first() {
        Some((&DOCUMENT, rest)) => document(&mut From(rest)).ok_or(Plain::Broken),
        Some((place, [])) => {
            let plain = PLAIN.get(usize::from(*place) - 1);
            Err(plain.copied().unwrap_or(Plain::Broken))
        }
        _ => Err(Plain::Broken),
    }
}

struct From<'a>(&'a [u8]);

impl<'a> From<'a> {
    fn byte(&mut self) -> Option<u8> {
        let (first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(*first)
    }

    fn long(&mut self) -> Option<u64> {
        let mut number = 0;
        for at in (0..64).step_by(7) {
            let byte = self.byte()?;
            let part = u64::from(byte & 0x7F);
            if part << at >> at != part {
                return None;
            }
            number |= part << at;
            if byte < 0x80 {
                return Some(number);
            }
        }
        None
    }

    fn number(&mut self) -> Option<u32> {
        self.long()?.try_into().ok()
    }

    fn text(&mut self) -> Option<&'a str> {
        let long = self.number()? as usize;
        let (text, rest) = self.0.split_at_checked(long)?;
        self.0 = rest;
        std::str::from_utf8(text).ok()
    }

    /// How many there are of something that takes at least a byte each: no room is made for more than there can be.
    fn count(&mut self) -> Option<usize> {
        let count = self.number()? as usize;
        (count <= self.0.len()).then_some(count)
    }
}

/// What is open, as far as it says what may be in it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Within {
    Quote,
    List,
    Item,
    /// With so many columns, and as many of its rows' cells that are still to come.
    Table(u32),
    Row(u32),
}

fn document(from: &mut From) -> Option<Document> {
    let mut document = Document {
        text: from.text()?.into(),
        lines: from.number()?,
        ..Document::default()
    };
    let count = from.count()?;
    document.links.reserve_exact(count);
    for _ in 0..count {
        let (to, title) = (from.text()?, from.text()?);
        let title = title.into();
        // It has to be right on both sides: whoever took it apart may only be more careful than this.
        let (to, goes) = judge(to);
        let goes = match from.byte()? {
            0 => goes,
            why => Goes::Nowhere(*NOWHERE.get(usize::from(why) - 1)?),
        };
        document.links.push(Link { to, title, goes });
    }
    let count = from.count()?;
    document.pictures.reserve_exact(count);
    for _ in 0..count {
        let (at, title) = (from.text()?.into(), from.text()?.into());
        document.pictures.push(Picture { at, title });
    }
    let count = from.count()?;
    document.blocks.reserve_exact(count);
    let mut around: Vec<Within> = Vec::new();
    for n in 0..count {
        let tag = from.byte()?;
        let block = if tag == CLOSE {
            match around.pop()? {
                Within::Row(left) if left > 0 => return None,
                _ => Block::Close,
            }
        } else if (QUOTE..=HEAD).contains(&tag) {
            let (open, within) = open(from, tag, around.last())?;
            around.push(within);
            if around.len() > DEEPEST {
                return None;
            }
            Block::Open(open)
        } else {
            match (tag, around.last_mut()) {
                (CELL, Some(Within::Row(left))) => *left = left.checked_sub(1)?,
                (CELL, _) | (_, Some(Within::List | Within::Table(_) | Within::Row(_))) => {
                    return None
                }
                (FRONT, _) if n > 0 => return None,
                _ => {}
            }
            if tag > HEADING {
                document.headings.push(n as u32);
            }
            Block::Leaf(leaf(from, tag, &mut document)?)
        };
        document.blocks.push(block);
    }
    let end = document.blocks.iter().rev().find_map(|block| match block {
        Block::Leaf(leaf) => Some(leaf.text.end),
        _ => None,
    });
    let is_all = around.is_empty() && from.0.is_empty();
    (is_all && end.unwrap_or(0) as usize == document.text.len()).then_some(document)
}

fn open(from: &mut From, tag: u8, around: Option<&Within>) -> Option<(Open, Within)> {
    let is_in = match tag {
        ITEM | TO_DO | DONE => around == Some(&Within::List),
        ROW | HEAD => matches!(around, Some(Within::Table(_))),
        _ => matches!(around, None | Some(Within::Quote | Within::Item)),
    };
    if !is_in {
        return None;
    }
    Some(match tag {
        QUOTE => (Open::Quote, Within::Quote),
        LIST => (Open::List(None), Within::List),
        NUMBERED => (Open::List(Some(from.long()?)), Within::List),
        ITEM => (Open::Item(None), Within::Item),
        TO_DO => (Open::Item(Some(false)), Within::Item),
        DONE => (Open::Item(Some(true)), Within::Item),
        TABLE => {
            let count = from.count()?;
            let columns = (0..count).map(|_| {
                Some(match from.byte()? {
                    0 => Align::None,
                    1 => Align::Left,
                    2 => Align::Middle,
                    3 => Align::Right,
                    _ => return None,
                })
            });
            let columns = columns.collect::<Option<Vec<_>>>()?;
            (!columns.is_empty()).then_some(())?;
            (Open::Table(columns), Within::Table(count as u32))
        }
        _ => {
            let Some(Within::Table(columns)) = around else {
                return None;
            };
            let is_head = tag == HEAD;
            (Open::Row { is_head }, Within::Row(*columns))
        }
    })
}

/// The next one, whose text begins where that of the last one ends.
fn leaf(from: &mut From, tag: u8, document: &mut Document) -> Option<Leaf> {
    let kind = match tag {
        FRONT => Kind::Front,
        PARAGRAPH => Kind::Paragraph { is_tight: false },
        TIGHT => Kind::Paragraph { is_tight: true },
        CODE => Kind::Code(from.text()?.into()),
        MARKUP => Kind::Markup,
        RULE => Kind::Rule,
        CELL => Kind::Cell,
        _ if (1..=6).contains(&(tag - HEADING)) => Kind::Heading(tag - HEADING),
        _ => return None,
    };
    let source = from.number()?..from.number()?;
    let line = from.number()?;
    let count = from.count()?;
    let last = |spans: &[Span]| spans.last().map_or(0, |span| span.end);
    let (first, start) = (document.spans.len(), last(&document.spans));
    for _ in 0..count {
        let span = span(from, last(&document.spans), document)?;
        document.spans.push(span);
    }
    let text: Range<u32> = start..last(&document.spans);
    Some(Leaf {
        kind,
        text,
        spans: first as u32..document.spans.len() as u32,
        source,
        line,
    })
}

fn span(from: &mut From, start: u32, document: &Document) -> Option<Span> {
    let bits = from.byte()?;
    let is = |bit: u8| bits >> bit & 1 == 1;
    let end = start.checked_add(from.number()?)?;
    if bits > 0x7F || !document.text.is_char_boundary(end as usize) {
        return None;
    }
    let mut one_of = |is: bool, count: usize| {
        if !is {
            return Some(None);
        }
        let number = from.number()?;
        ((number as usize) < count).then_some(Some(number))
    };
    Some(Span {
        end,
        style: Style {
            is_slanted: is(0),
            is_bold: is(1),
            is_struck: is(2),
            is_code: is(3),
            is_markup: is(4),
        },
        link: one_of(is(5), document.links.len())?,
        picture: one_of(is(6), document.pictures.len())?,
    })
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::read;

    const ALL: &str = "---\na: 1\n---\n\n# 標題 *a* `b`\n\n> 1. x\n> 2. - [ ] y\n>    - [x] **z**\n\n\
        ```rust\nfn a() {}\n```\n\n| a | b |\n|:-:|--:|\n| [c](http://d.e \"t\") | ![f](g.png) |\n| h |\n\n\
        <b>i</b>\n\n<div>\nj\n</div>\n\n---\n\nk\\\nl ~~m~~ [n][o] ![][o]\n\n[o]: javascript:p\n\n####### q\n###### r\n";

    fn taken_apart(text: &str) -> Document {
        let by = Instant::now() + Duration::from_secs(10);
        read(text, text.len() as u64, by).unwrap()
    }

    #[test]
    fn what_is_packed_is_the_same_again() {
        for text in [ALL, "", "\n\n", "a", "- \n- \n", "|a|\n|-|"] {
            let document = Ok(taken_apart(text));
            assert_eq!(unpack(&pack(&document)), document, "{text}");
        }
        for plain in PLAIN {
            assert_eq!(unpack(&pack(&Err(plain))), Err(plain));
        }
        assert_eq!(unpack(&[]), Err(Plain::Broken));
        assert_eq!(unpack(&[200]), Err(Plain::Broken));
    }

    #[test]
    fn a_link_that_leads_nowhere_still_does() {
        let document = taken_apart(
            "[a](<http://b.c/&#10;d>) [e](mailto:f&#13;g@h.i) [j](javascript:k) \
             [l](mailto:m@n.o?bcc=p@q.r) [s](t.txt)",
        );
        let all: Vec<_> = document.links.iter().map(|link| &link.goes).collect();
        assert!(
            all.iter().all(|goes| matches!(goes, Goes::Nowhere(_))),
            "{all:?}"
        );
        assert_eq!(unpack(&pack(&Ok(document.clone()))), Ok(document));
    }

    /// Whoever goes through it afterwards may rely on all of this.
    fn is_sound(document: &Document) {
        let mut open = Vec::new();
        let mut end = 0;
        for block in &document.blocks {
            match block {
                Block::Open(is) => open.push(is),
                Block::Close => assert!(open.pop().is_some()),
                Block::Leaf(leaf) => {
                    assert_eq!(leaf.text.start, end);
                    end = leaf.text.end;
                    document.runs(leaf).for_each(drop);
                    let is_cell = matches!(open.last(), Some(Open::Row { .. }));
                    assert_eq!(leaf.kind == Kind::Cell, is_cell);
                }
            }
        }
        assert!(open.is_empty());
        for heading in &document.headings {
            let block = &document.blocks[*heading as usize];
            assert!(matches!(block, Block::Leaf(leaf) if matches!(leaf.kind, Kind::Heading(_))));
        }
    }

    #[test]
    fn nothing_else_is_believed() {
        let packed = pack(&Ok(taken_apart(ALL)));
        is_sound(&unpack(&packed).unwrap());
        for end in 0..packed.len() {
            assert_eq!(unpack(&packed[..end]), Err(Plain::Broken));
        }
        let mut taken = 0;
        for at in 1..packed.len() {
            for with in [
                0,
                1,
                2,
                7,
                16,
                0x7F,
                0x80,
                0xFF,
                packed[at] ^ 1,
                packed[at] ^ 0x20,
            ] {
                let mut other = packed.clone();
                other[at] = with;
                if let Ok(document) = unpack(&other) {
                    is_sound(&document);
                    taken += 1;
                }
            }
        }
        // A letter is as good as another.
        assert!(taken > 100, "{taken}");
    }

    #[test]
    fn it_does_not_take_much_room() {
        let text = "*a* **b** [c](http://d) `e`\n\n- f\n\n".repeat(20_000);
        let document = taken_apart(&text);
        let packed = pack(&Ok(document));
        assert!(packed.len() < 3 * text.len(), "{}", packed.len());
    }
}
