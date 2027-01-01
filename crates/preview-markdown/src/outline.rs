//! What a screen reader is told a document is made of. The blocks are in each other as in the document, and the links and
//! pictures are in the leaf whose runs they are.

use std::ops::Range;
use std::sync::{Arc, OnceLock};

use lang::tr;
use preview_window::body::brief_address;
use preview_window::outline::{Is, Node, Outline, Way};

use crate::document::{Block, Kind, Leaf, Open, Span};
use crate::flow::{Flow, What, NOTHING};

/// Where a block is among the others.
#[derive(Clone, Copy, Debug)]
struct Place {
    /// What it is in, or [`NOTHING`]. Of what closes one, that one.
    up: u32,
    /// What closes it, or itself.
    end: u32,
    /// How many are before it in what it is in.
    nth: u32,
    /// How many are in it.
    inside: u32,
    from: u32,
    to: u32,
    /// In how many lists it is, with itself.
    lists: u32,
}

pub(crate) struct Structure {
    flow: Arc<Flow>,
    /// Made when it is asked for first: most people have no screen reader.
    places: OnceLock<Vec<Place>>,
}

/// A block, and one of its runs if it is a link that begins there or a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Which {
    Block(u32),
    Link(u32, usize),
    Picture(u32, usize),
}

impl Which {
    fn of(node: u64) -> Which {
        let (block, run) = ((node >> 32) as u32, node as u32 as usize);
        match run {
            0 => Which::Block(block),
            run if run % 2 == 1 => Which::Link(block, run / 2),
            run => Which::Picture(block, run / 2 - 1),
        }
    }

    fn number(self) -> u64 {
        let (block, run) = match self {
            Which::Block(block) => (block, 0),
            Which::Link(block, run) => (block, 2 * run + 1),
            Which::Picture(block, run) => (block, 2 * run + 2),
        };
        u64::from(block) << 32 | run as u64
    }
}

/// How far the link goes that is in this run, in both ways.
fn link(runs: &[Span], run: usize) -> Range<usize> {
    let is_it = |other: &Span| other.link == runs[run].link;
    let before = runs[..run].iter().rev().take_while(|r| is_it(r)).count();
    let after = runs[run..].iter().take_while(|r| is_it(r)).count();
    run - before..run + after
}

impl Structure {
    pub fn new(flow: Arc<Flow>) -> Structure {
        Structure {
            flow,
            places: OnceLock::new(),
        }
    }

    fn places(&self) -> &[Place] {
        self.places.get_or_init(|| places(&self.flow))
    }

    fn block(&self, n: u32) -> Option<&Block> {
        self.flow.document.blocks.get(n as usize)
    }

    fn leaf(&self, n: u32) -> Option<(&Leaf, &[Span])> {
        match self.block(n)? {
            Block::Leaf(leaf) => {
                let runs = leaf.spans.start as usize..leaf.spans.end as usize;
                Some((leaf, self.flow.document.spans.get(runs)?))
            }
            _ => None,
        }
    }

    /// If there is a block that begins there.
    fn begins(&self, n: u32) -> Option<Which> {
        let begins = !matches!(self.block(n)?, Block::Close);
        begins.then_some(Which::Block(n))
    }

    /// The last block before that one, in the same.
    fn before(&self, n: u32) -> Option<Which> {
        let n = n.checked_sub(1)?;
        match self.block(n)? {
            // The first one is before all others in it.
            Block::Open(_) => None,
            Block::Close => Some(Which::Block(self.places()[n as usize].up)),
            Block::Leaf(_) => Some(Which::Block(n)),
        }
    }

    fn to(&self, from: Option<Which>, way: Way) -> Option<Which> {
        let Some(from) = from else {
            return match way {
                Way::First => self.begins(0),
                Way::Last => self.before(self.flow.document.blocks.len() as u32),
                _ => None,
            };
        };
        match from {
            Which::Block(n) => {
                let place = self.places().get(n as usize)?;
                let is_leaf = place.end == n;
                match way {
                    Way::Up => (place.up != NOTHING).then_some(Which::Block(place.up)),
                    Way::Next => self.begins(place.end + 1),
                    Way::Back => self.before(n),
                    Way::First if is_leaf => self.after_run(n, 0),
                    Way::Last if is_leaf => self.before_run(n, self.leaf(n)?.1.len()),
                    Way::First => self.begins(n + 1),
                    Way::Last => self.before(place.end),
                }
            }
            Which::Link(n, run) => {
                let runs = self.leaf(n)?.1;
                let all = link(runs, run);
                let picture = |run: &usize| runs[*run].picture.is_some();
                let picture_of = |run| Which::Picture(n, run);
                match way {
                    Way::Up => Some(Which::Block(n)),
                    Way::Next => self.after_run(n, all.end),
                    Way::Back => self.before_run(n, all.start),
                    Way::First => all.clone().find(picture).map(picture_of),
                    Way::Last => all.clone().rev().find(picture).map(picture_of),
                }
            }
            Which::Picture(n, run) => {
                let runs = self.leaf(n)?.1;
                if runs.get(run)?.link.is_none() {
                    return match way {
                        Way::Up => Some(Which::Block(n)),
                        Way::Next => self.after_run(n, run + 1),
                        Way::Back => self.before_run(n, run),
                        _ => None,
                    };
                }
                let all = link(runs, run);
                let picture = |run: &usize| runs[*run].picture.is_some();
                let found = match way {
                    Way::Up => return Some(Which::Link(n, all.start)),
                    Way::Next => (run + 1..all.end).find(picture),
                    Way::Back => (all.start..run).rev().find(picture),
                    _ => None,
                };
                found.map(|run| Which::Picture(n, run))
            }
        }
    }

    /// The first link or picture of a leaf from that run on, where no link goes on from before.
    fn after_run(&self, n: u32, from: usize) -> Option<Which> {
        let runs = self.leaf(n)?.1;
        let found = runs[from..]
            .iter()
            .position(|run| run.link.is_some() || run.picture.is_some())?;
        let run = from + found;
        Some(match runs[run].link {
            Some(_) => Which::Link(n, run),
            None => Which::Picture(n, run),
        })
    }

    fn before_run(&self, n: u32, to: usize) -> Option<Which> {
        let runs = self.leaf(n)?.1;
        let run = runs[..to]
            .iter()
            .rposition(|run| run.link.is_some() || run.picture.is_some())?;
        Some(match runs[run].link {
            Some(_) => Which::Link(n, link(runs, run).start),
            None => Which::Picture(n, run),
        })
    }

    /// Where the runs of a leaf are.
    fn runs(&self, n: u32, runs: Range<usize>) -> Option<Range<usize>> {
        let (leaf, all) = self.leaf(n)?;
        let start = match runs.start {
            0 => leaf.text.start,
            start => all.get(start - 1)?.end,
        };
        Some(start as usize..all.get(runs.end.checked_sub(1)?)?.end as usize)
    }

    /// The table a cell is in, and in which row and column.
    fn in_table(&self, n: u32) -> Option<(u32, u32, u32)> {
        let place = self.places().get(n as usize)?;
        let row = self.places().get(place.up as usize)?;
        Some((row.up, row.nth, place.nth))
    }
}

impl Outline for Structure {
    fn get(&self, node: u64) -> Option<Node> {
        let which = Which::of(node);
        let (n, run) = match which {
            Which::Block(n) => {
                let place = self.places().get(n as usize)?;
                let at = place.from as usize..place.to as usize;
                let nothing = at.start..at.start;
                let (is, name) = match self.block(n)? {
                    Block::Close => return None,
                    Block::Open(open) => match open {
                        Open::Quote => (Is::Quote, nothing),
                        Open::List(first) => {
                            let has_numbers = first.is_some();
                            (Is::List { has_numbers }, nothing)
                        }
                        Open::Item(is_done) => {
                            let of = self.places().get(place.up as usize)?;
                            let is = Is::Item {
                                nth: place.nth + 1,
                                of: of.inside,
                                deep: place.lists,
                                is_done: *is_done,
                            };
                            // What else is in it is told of by itself.
                            let first = self.leaf(n + 1).map(|(leaf, _)| &leaf.text);
                            let name = first.map(|at| at.start as usize..at.end as usize);
                            (is, name.unwrap_or(nothing))
                        }
                        Open::Table(columns) => {
                            let is = Is::Table {
                                rows: place.inside,
                                columns: columns.len() as u32,
                            };
                            (is, nothing)
                        }
                        Open::Row { .. } => (Is::Row, at.clone()),
                    },
                    Block::Leaf(leaf) => match &leaf.kind {
                        Kind::Front => (Is::Source(tr!("文档属性", "front matter")), at.clone()),
                        Kind::Code(_) => (Is::Source(tr!("代码", "code")), at.clone()),
                        Kind::Markup => (Is::Source(tr!("HTML 源代码", "HTML source")), at.clone()),
                        Kind::Paragraph { .. } => (Is::Text, at.clone()),
                        Kind::Heading(level) => (Is::Heading(*level), at.clone()),
                        Kind::Rule => (Is::Rule, nothing),
                        Kind::Cell => {
                            let (_, row, column) = self.in_table(n)?;
                            let of = self.block(place.up)?;
                            let is_head = matches!(of, Block::Open(Open::Row { is_head: true }));
                            let is = Is::Cell {
                                row,
                                column,
                                is_head,
                            };
                            (is, at.clone())
                        }
                    },
                };
                return Some(Node { is, at, name });
            }
            Which::Link(n, run) | Which::Picture(n, run) => (n, run),
        };
        let span = self.leaf(n)?.1.get(run)?;
        if matches!(which, Which::Link(..)) {
            span.link?;
            let at = self.runs(n, link(self.leaf(n)?.1, run))?;
            let name = at.clone();
            return Some(Node {
                is: Is::Link,
                at,
                name,
            });
        }
        let at = self.runs(n, run..run + 1)?;
        // It is known to be a picture without its text saying so.
        let said = self.flow.pictures.get(span.picture? as usize)?;
        let name = said.name.start as usize..said.name.end as usize;
        Some(Node {
            is: Is::Picture,
            at,
            name,
        })
    }

    fn step(&self, from: Option<u64>, way: Way) -> Option<u64> {
        self.to(from.map(Which::of), way).map(Which::number)
    }

    fn at(&self, place: usize) -> Option<u64> {
        let item = self.flow.items.get(self.flow.item_at(place))?;
        let mut n = match item.what {
            What::Row { .. } => self
                .flow
                .cell_at(item, place)
                .map_or(item.block, |(n, _)| n),
            What::Empty => self.places().get(item.block as usize)?.up,
            _ => item.block,
        };
        // A mark is not of the leaf that comes after it.
        while self.places().get(n as usize)?.from as usize > place {
            n = self.places()[n as usize].up;
        }
        let Some((_, runs)) = self.leaf(n) else {
            return Some(Which::Block(n).number());
        };
        let run = runs.partition_point(|run| run.end as usize <= place);
        let which = match runs.get(run) {
            Some(span) if span.picture.is_some() => Which::Picture(n, run),
            Some(span) if span.link.is_some() => Which::Link(n, link(runs, run).start),
            _ => Which::Block(n),
        };
        Some(which.number())
    }

    fn leads(&self, node: u64) -> Option<String> {
        let Which::Link(n, run) = Which::of(node) else {
            return None;
        };
        let link = self.leaf(n)?.1.get(run)?.link?;
        let link = self.flow.document.links.get(link as usize)?;
        Some(brief_address(&link.to))
    }

    fn cell(&self, table: u64, row: u32, column: u32) -> Option<u64> {
        let Which::Block(n) = Which::of(table) else {
            return None;
        };
        let Block::Open(Open::Table(columns)) = self.block(n)? else {
            return None;
        };
        let columns = columns.len() as u32;
        let is_there = row < self.places()[n as usize].inside && column < columns;
        // Each row is as many cells as there are columns, and what opens and closes it.
        let cell = is_there.then(|| n + 1 + row * (columns + 2) + 1 + column)?;
        self.leaf(cell).map(|_| Which::Block(cell).number())
    }
}

fn places(flow: &Flow) -> Vec<Place> {
    let blocks = &flow.document.blocks;
    let mut all: Vec<Place> = Vec::with_capacity(blocks.len());
    let mut open: Vec<u32> = Vec::new();
    // Each quote and each item has one, in order.
    let mut nests = flow.nests.iter();
    let (mut outside, mut last) = (0, 0);
    for (n, block) in blocks.iter().enumerate() {
        let n = n as u32;
        let up = open.last().copied().unwrap_or(NOTHING);
        if matches!(block, Block::Close) {
            let place = |end, from| Place {
                up,
                end,
                nth: 0,
                inside: 0,
                from,
                to: from,
                lists: 0,
            };
            all.push(place(n, last));
            if let Some(of) = open.pop().and_then(|of| all.get_mut(of as usize)) {
                // Nothing was in it.
                of.from = of.from.min(last);
                (of.end, of.to) = (n, last);
            }
            continue;
        }
        let (count, lists) = match all.get_mut(up as usize) {
            Some(of) => (&mut of.inside, of.lists),
            None => (&mut outside, 0),
        };
        let nth = *count;
        *count += 1;
        let (from, to, more) = match block {
            Block::Leaf(leaf) => (leaf.text.start, leaf.text.end, 0),
            Block::Open(Open::Quote | Open::Item(_)) => {
                let mark = nests.next().map_or(last..last, |nest| nest.text.clone());
                // With what is between that and what comes after it.
                let end = mark.end + u32::from(!mark.is_empty());
                (mark.start, end, 0)
            }
            Block::Open(Open::List(_)) => (NOTHING, last, 1),
            _ => (NOTHING, last, 0),
        };
        if from != NOTHING {
            last = to;
            // What they are in begins there too, if nothing was in it yet.
            for of in open.iter().rev() {
                let of = &mut all[*of as usize];
                if of.from != NOTHING {
                    break;
                }
                of.from = from;
            }
        }
        if matches!(block, Block::Open(_)) {
            open.push(n);
        }
        all.push(Place {
            up,
            end: n,
            nth,
            inside: 0,
            from,
            to,
            lists: lists + more,
        });
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::tests::flow;

    fn of(text: &str) -> Structure {
        Structure::new(Arc::new(flow(text)))
    }

    /// Everything as it is met, each with how deep it is and what it is called.
    fn all(of: &Structure) -> Vec<(usize, Is, String)> {
        let (mut all, mut deep, mut now) = (Vec::new(), 0_usize, of.step(None, Way::First));
        while let Some(node) = now {
            let is = of.get(node).unwrap();
            let name = &of.flow.reading.text()[is.name.clone()];
            all.push((deep, is.is, name.to_owned()));
            now = of.step(Some(node), Way::First);
            if now.is_some() {
                deep += 1;
                continue;
            }
            let mut up = Some(node);
            while let Some(from) = up {
                now = of.step(Some(from), Way::Next);
                if now.is_some() {
                    break;
                }
                up = of.step(Some(from), Way::Up);
                deep = deep.saturating_sub(1);
            }
        }
        all
    }

    const ALL: &str = "# a [b](c)\n\n1. d\n2. - [x] e\n   - [ ]\n\n> f ![g](h) i\n\n---\n\n\
        |j|k|\n|-|-|\n|[![l](m) n](o)|![](p)|\n\n```rs\nq\n```\n\nr\n";

    #[test]
    fn everything_is_met_in_what_it_is_in() {
        let of = of(ALL);
        let item = |nth, of, deep, is_done| Is::Item {
            nth,
            of,
            deep,
            is_done,
        };
        let cell = |row, column| Is::Cell {
            row,
            column,
            is_head: row == 0,
        };
        let list = |has_numbers| Is::List { has_numbers };
        let (rows, columns) = (2, 2);
        let is = [
            (0, Is::Heading(1), "a b"),
            (1, Is::Link, "b"),
            (0, list(true), ""),
            (1, item(1, 2, 1, None), "d"),
            (2, Is::Text, "d"),
            (1, item(2, 2, 1, None), ""),
            (2, list(false), ""),
            (3, item(1, 2, 2, Some(true)), "e"),
            (4, Is::Text, "e"),
            (3, item(2, 2, 2, Some(false)), ""),
            (0, Is::Quote, ""),
            (1, Is::Text, "f [图片：g] i"),
            (2, Is::Picture, "g"),
            (0, Is::Rule, ""),
            (0, Is::Table { rows, columns }, ""),
            (1, Is::Row, "j\tk"),
            (2, cell(0, 0), "j"),
            (2, cell(0, 1), "k"),
            (1, Is::Row, "[图片：l] n\t[图片]"),
            (2, cell(1, 0), "[图片：l] n"),
            (3, Is::Link, "[图片：l] n"),
            (4, Is::Picture, "l"),
            (2, cell(1, 1), "[图片]"),
            (3, Is::Picture, ""),
            (0, Is::Source("代码"), "q"),
            (0, Is::Text, "r"),
        ];
        let is = is.map(|(deep, is, name)| (deep, is, name.to_owned()));
        assert_eq!(all(&of), is);
    }

    #[test]
    fn the_way_back_is_the_same() {
        let of = of(ALL);
        let mut around = vec![None];
        while let Some(up) = around.pop() {
            let mut there = Vec::new();
            let mut now = of.step(up, Way::First);
            while let Some(node) = now {
                assert_eq!(of.step(Some(node), Way::Up), up);
                there.push(node);
                now = of.step(Some(node), Way::Next);
            }
            let mut back = Vec::new();
            let mut now = of.step(up, Way::Last);
            while let Some(node) = now {
                back.push(node);
                now = of.step(Some(node), Way::Back);
            }
            back.reverse();
            assert_eq!(back, there);
            around.extend(there.into_iter().map(Some));
        }
    }

    #[test]
    fn a_place_is_in_the_innermost() {
        let of = of(ALL);
        let text = of.flow.reading.text();
        let is = |what: &str| {
            let node = of.at(text.find(what).unwrap()).unwrap();
            of.get(node).unwrap().is
        };
        assert_eq!(is("a b"), Is::Heading(1));
        assert_eq!(is("b\n"), Is::Link);
        assert_eq!(is("d"), Is::Text);
        assert!(matches!(
            is("1. "),
            Is::Item {
                nth: 1,
                deep: 1,
                ..
            }
        ));
        assert!(matches!(
            is("☑"),
            Is::Item {
                nth: 1,
                deep: 2,
                ..
            }
        ));
        assert_eq!(is("g]"), Is::Picture);
        assert_eq!(is(" i"), Is::Text);
        assert!(matches!(
            is("k"),
            Is::Cell {
                row: 0,
                column: 1,
                ..
            }
        ));
        assert_eq!(is("n\t"), Is::Link);
        assert_eq!(is("q"), Is::Source("代码"));
        assert_eq!(of.at(text.len()), of.step(None, Way::Last));
        // Whatever it is, it is there.
        for (place, _) in text.char_indices() {
            let node = of.get(of.at(place).unwrap()).unwrap();
            assert!(node.at.start <= place && place <= node.at.end, "{place}");
        }
    }

    #[test]
    fn a_cell_is_found_by_its_row_and_column() {
        let of = of("a\n\n|b|c|\n|-|-|\n|d|\n|e|f|\n");
        let table = of.step(None, Way::Last).unwrap();
        let says = |row, column| {
            let node = of.get(of.cell(table, row, column)?)?;
            Some(&of.flow.reading.text()[node.name])
        };
        assert_eq!(says(0, 1), Some("c"));
        assert_eq!(says(1, 0), Some("d"));
        assert_eq!(says(1, 1), Some(""));
        assert_eq!(says(2, 1), Some("f"));
        assert_eq!((says(3, 0), says(0, 2)), (None, None));
        assert_eq!(of.cell(of.step(None, Way::First).unwrap(), 0, 0), None);
    }

    #[test]
    fn nothing_is_made_of_nothing() {
        let of = of("");
        assert_eq!(of.step(None, Way::First), None);
        assert_eq!(of.step(None, Way::Last), None);
        assert_eq!((of.at(0), of.get(0)), (None, None));
    }

    #[test]
    fn what_is_empty_has_a_place() {
        let of = of("a\n\n- \n- b\n\n>\n");
        let list = of.step(of.step(None, Way::First), Way::Next).unwrap();
        let first = of.step(Some(list), Way::First).unwrap();
        let text = of.flow.reading.text();
        assert_eq!(&text[of.get(first).unwrap().at], "• ");
        assert_eq!(of.at(text.find('•').unwrap()), Some(first));
        let quote = of.step(None, Way::Last).unwrap();
        assert_eq!(of.get(quote).unwrap().is, Is::Quote);
    }
}
