//! One item of a [`Flow`] as it is seen where it has so much room: Windows lays out its letters, and what is around them is
//! put beside them.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::btree_map::{BTreeMap, Entry};
use std::ops::Range;

use preview_text::body::HIGH as CODE_HIGH;
use preview_text::character::{begins_right, write};
use preview_window::body::Area;
use preview_window::look::{Color, Look};
use preview_window::{Aligned, Face, Painter, Prose, Set};

use crate::document::{Align, Kind, Leaf};
use crate::flow::{Flow, Item, Mark, What, NOTHING};
use crate::page::High;

/// From one row to the next, in letters.
const HIGH: f32 = 1.65;
const HEAD_HIGH: f32 = 1.35;
/// How large the letters of headings are, by level.
const HEADS: [f32; 6] = [1.9, 1.55, 1.3, 1.12, 1.0, 0.92];
/// Around code, in letters. Below it there is room for what moves it aside.
pub(crate) const PAD: f32 = 0.7;
const BELOW: f32 = 0.9;
/// In a cell, beside and above what is written there.
const BESIDE: f32 = 0.6;
const OVER: f32 = 0.35;
/// The bar that moves something aside, in units, with what is around it.
pub(crate) const BAR: f32 = 10.0;
/// In a table with more columns only those that are seen are laid out.
const COLUMNS: usize = 64;
/// All that is in it takes no more of the room than this, however deep it is.
const DEEP: f32 = 0.55;
/// So little tells which way a text goes.
const TOLD: usize = 4_000;

/// What the document's colours are besides those of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Inks {
    pub link: Color,
    /// Behind code, and behind the names of columns.
    pub code: Color,
    /// Around it.
    pub edge: Color,
}

impl Inks {
    pub fn of(look: &Look) -> Inks {
        if look.contrast {
            // A link is under a line, whatever its colour.
            Inks {
                link: look.text,
                code: look.back,
                edge: look.text,
            }
        } else if look.dark {
            Inks {
                link: Color(0x7A, 0xC7, 0xFF),
                code: Color(0x2B, 0x2B, 0x2B),
                edge: Color(0x45, 0x45, 0x45),
            }
        } else {
            Inks {
                link: Color(0x00, 0x57, 0xA8),
                code: Color(0xEC, 0xEC, 0xEC),
                edge: Color(0xD0, 0xD0, 0xD0),
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tint {
    Link,
    Quiet,
}

/// Letters that are laid out.
#[derive(Debug, Default)]
pub(crate) struct Words {
    pub text: String,
    faces: Vec<(Range<usize>, Face)>,
    tints: Vec<(Range<usize>, Tint)>,
    /// Which of them are code, that has something behind it.
    codes: Vec<Range<usize>>,
    /// Where these are, once somebody asked: Windows looks for each of them anew.
    behind: OnceCell<Vec<Area>>,
    pub set: Set,
    pub high: f32,
}

/// How letters are to be laid out.
#[derive(Clone, Copy)]
struct How {
    size: f32,
    high: f32,
    room: Option<f32>,
    aligned: Aligned,
    is_bold: bool,
    is_markup: bool,
}

impl Words {
    /// What is seen of that part of a leaf.
    fn of(flow: &Flow, leaf: &Leaf, part: &Range<u32>, how: How) -> Words {
        let document = &flow.document;
        let all = &document.spans[leaf.spans.start as usize..leaf.spans.end as usize];
        // One without any text is where its picture is, and may be the first.
        let first = if part.start == leaf.text.start {
            0
        } else {
            all.partition_point(|span| span.end <= part.start)
        };
        let mut words = Words::default();
        let mut signs = Vec::new();
        for (n, span) in all.iter().enumerate().skip(first) {
            let start = n.checked_sub(1).map_or(leaf.text.start, |n| all[n].end);
            if start > part.end || start == part.end && span.end > start {
                break;
            }
            let from = words.text.len();
            let is_same = |n: Option<usize>| {
                let other = n.and_then(|n| all.get(n));
                other.is_some_and(|other| other.picture == span.picture)
            };
            let is_picture = span.picture.is_some();
            // Only in the part it begins in.
            if is_picture && start >= part.start && !is_same(n.checked_sub(1)) {
                words.text.push_str("[图片");
                if span.end > start {
                    words.text.push('：');
                }
            }
            let text = start.max(part.start) as usize..span.end.min(part.end) as usize;
            write(&document.text[text], &mut words.text, &mut signs);
            if is_picture && span.end <= part.end && !is_same(Some(n + 1)) {
                words.text.push(']');
            }
            let here = from..words.text.len();
            if here.is_empty() {
                continue;
            }
            let style = span.style;
            let face = Face {
                is_bold: style.is_bold || how.is_bold,
                is_slanted: style.is_slanted,
                is_struck: style.is_struck,
                is_under: span.link.is_some(),
                is_code: style.is_code || style.is_markup || how.is_markup,
            };
            if face != Face::default() {
                words.faces.push((here.clone(), face));
            }
            if style.is_code {
                words.codes.push(here.clone());
            }
            let tint = if span.link.is_some() {
                Some(Tint::Link)
            } else if is_picture || style.is_markup {
                Some(Tint::Quiet)
            } else {
                None
            };
            words.tints.extend(tint.map(|tint| (here, tint)));
        }
        words.sign(signs);
        words
    }

    /// What was written out is quiet, whatever it is in.
    fn sign(&mut self, signs: Vec<Range<usize>>) {
        if signs.is_empty() {
            return;
        }
        let mut all = Vec::new();
        let mut signs = signs.into_iter().peekable();
        for (range, tint) in std::mem::take(&mut self.tints) {
            let mut from = range.start;
            while let Some(sign) = signs.next_if(|sign| sign.start < range.end) {
                if from < sign.start.min(range.end) && sign.start >= range.start {
                    all.push((from..sign.start, tint));
                }
                from = from.max(sign.end);
                all.push((sign, Tint::Quiet));
            }
            if from < range.end {
                all.push((from..range.end, tint));
            }
        }
        all.extend(signs.map(|sign| (sign, Tint::Quiet)));
        self.tints = all;
    }

    fn lay(mut self, to: &Painter, flow: &Flow, from_right: bool, how: How) -> Words {
        self.set = to.set(&Prose {
            text: &self.text,
            size: how.size,
            high: how.high,
            room: how.room,
            script: flow.script,
            aligned: how.aligned,
            from_right,
            faces: &self.faces,
        });
        self.high = how.high;
        self
    }

    fn all(&self) -> f32 {
        self.set.rows.len() as f32 * self.high
    }

    /// Draws them from there on. Of what is behind them only what is seen.
    pub fn draw(&self, press: &Press, (x, y): (f32, f32)) {
        let to = press.to;
        let Some(laid) = &self.set.laid else {
            return;
        };
        let inks = Inks::of(to.look);
        if !self.codes.is_empty() && !to.look.contrast {
            let behind = self.behind.get_or_init(|| {
                let all = laid.areas(&self.text, &self.codes).into_iter();
                all.map(|piece| piece.area).collect()
            });
            // They are in the order of the text, which goes down.
            let first = behind.partition_point(|area| area.y + area.h + y <= press.seen.start);
            let seen = behind[first..].iter().copied();
            for mut area in seen.take_while(|area| area.y + y < press.seen.end) {
                let less = self.high * 0.1;
                (area.x, area.y) = (area.x + x - 1.0, area.y + y + less);
                (area.w, area.h) = (area.w + 2.0, (area.h - 2.0 * less).max(1.0));
                to.fill(area, inks.code);
            }
        }
        let colour = |tint: &Tint| match tint {
            Tint::Link => inks.link,
            Tint::Quiet => to.look.quiet,
        };
        let colours: Vec<_> = self
            .tints
            .iter()
            .map(|(r, t)| (r.clone(), colour(t)))
            .collect();
        to.laid(laid, &self.text, (x, y), &colours, &[], |_| {});
    }
}

/// The room there is for the document, in units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Room {
    /// Of the letters.
    pub size: f32,
    pub wide: f32,
}

/// What is beside an item, for each thing it is in.
#[derive(Debug)]
pub(crate) enum Beside {
    /// A line all along it, from there on if the item is the first.
    Quote {
        x: f32,
        is_first: bool,
    },
    Mark {
        x: f32,
        words: Words,
    },
    ToDo {
        x: f32,
        is_done: bool,
    },
}

/// An item that is laid out.
#[derive(Debug)]
pub(crate) struct Laid {
    /// How far it is from the left edge, and how much room it has from there on.
    pub x: f32,
    pub wide: f32,
    /// How much of it is nothing, above it.
    pub above: f32,
    pub beside: Vec<Beside>,
    pub what: Placed,
}

#[derive(Debug)]
pub(crate) enum Placed {
    Text(Words),
    /// Where its first line is from the upper edge of what is behind it.
    Code {
        above: f32,
        high: f32,
    },
    Rule,
    Row(Cells),
    Empty,
}

#[derive(Debug)]
pub(crate) struct Cells {
    /// Where each column begins, and where the last one ends.
    pub edges: Vec<f32>,
    /// Those that were laid out, by column.
    laid: RefCell<BTreeMap<usize, Words>>,
    /// Where the letters begin, and how high there is room for them.
    over: f32,
    high: Cell<f32>,
    /// How far it was moved, and how much there was room for, when those that are seen were laid out last.
    seen_at: Cell<Option<(f32, f32)>>,
    is_head: bool,
    pub is_last: bool,
}

impl Cells {
    /// Of the edges, those from the last one that is before what is seen, up to the first one after it.
    fn around(&self, aside: f32, wide: f32) -> (usize, usize) {
        let first = self.edges.partition_point(|edge| *edge <= aside);
        let last = self.edges.partition_point(|edge| *edge < aside + wide);
        (first.saturating_sub(1), last)
    }

    /// The columns that are seen.
    fn seen(&self, aside: f32, wide: f32) -> Range<usize> {
        let (first, last) = self.around(aside, wide);
        first..last.min(self.edges.len() - 1).max(first)
    }
}

/// Lays out what is seen.
pub(crate) struct Press<'a> {
    pub to: &'a Painter<'a>,
    pub flow: &'a Flow,
    pub room: Room,
    /// From where to where down something is seen.
    pub seen: Range<f32>,
    /// How wide the columns of a table are, in letters.
    pub columns: &'a dyn Fn(u32) -> std::rc::Rc<[f32]>,
}

impl Press<'_> {
    pub fn dots(&self, n: f32) -> f32 {
        (n * self.to.scale()).round() / self.to.scale()
    }

    /// How thick a thin line is, so that it is as sharp as any.
    pub fn thin(&self) -> f32 {
        self.dots(1.0).max(1.0 / self.to.scale())
    }

    /// From one row of code to the next.
    pub fn code_high(&self) -> f32 {
        self.dots(self.room.size * CODE_HIGH)
    }

    /// What it is in: how far that has it to the right, and what is seen of that.
    fn beside(&self, n: usize, item: &Item) -> (f32, Vec<Beside>) {
        let (flow, size) = (self.flow, self.room.size);
        let mut chain = Vec::new();
        let mut at = item.nest;
        while let Some(nest) = flow.nests.get(at as usize).filter(|_| at != NOTHING) {
            let more = match nest.mark {
                Mark::Quote => 1.2,
                Mark::Dot(_) | Mark::ToDo(_) => 1.6,
                Mark::Number(_, list) => {
                    let digits = flow.digits.get(list as usize).copied().unwrap_or(1);
                    (f32::from(digits) * 0.62 + 1.0).max(1.6)
                }
            };
            chain.push((nest, more * size));
            at = nest.up;
        }
        let all: f32 = chain.iter().map(|(_, more)| more).sum();
        let most = self.room.wide * DEEP;
        let less = if all > most { most / all } else { 1.0 };
        let (mut x, mut beside) = (0.0, Vec::new());
        for (nest, more) in chain.into_iter().rev() {
            let (from, more) = (x, more * less);
            x += more;
            let is_first = nest.first as usize == n;
            match nest.mark {
                Mark::Quote => beside.push(Beside::Quote { x: from, is_first }),
                _ if !is_first => {}
                Mark::ToDo(is_done) => beside.push(Beside::ToDo { x: from, is_done }),
                Mark::Dot(_) | Mark::Number(..) => {
                    let text = match nest.mark {
                        Mark::Number(number, _) => format!("{number}."),
                        Mark::Dot(deep) => ["•", "◦", "▪"][usize::from(deep) % 3].into(),
                        _ => String::new(),
                    };
                    let how = How {
                        size,
                        high: self.dots(size * HIGH),
                        // A number of any length is in one row.
                        room: None,
                        aligned: Aligned::Left,
                        is_bold: false,
                        is_markup: false,
                    };
                    let words = Words {
                        text,
                        ..Words::default()
                    };
                    let words = words.lay(self.to, flow, false, how);
                    let x = from + (more - 0.4 * size - words.set.wide).max(0.0);
                    beside.push(Beside::Mark { x, words });
                }
            }
        }
        (x, beside)
    }

    pub fn lay(&self, n: usize) -> (High, Laid) {
        let (flow, size) = (self.flow, self.room.size);
        let item = &flow.items[n];
        let (x, beside) = self.beside(n, item);
        let wide = (self.room.wide - x).max(size);
        let above = self.dots(item.above * size);
        let mut rows = Vec::new();
        let (what, high) = match item.what {
            What::Text => {
                let Some(leaf) = flow.leaf(item) else {
                    return Default::default();
                };
                let words = self.text(leaf, item.from..item.to, wide);
                let starts = words.set.rows.iter().enumerate();
                rows.extend(starts.map(|(n, at)| (*at as u32, above + n as f32 * words.high)));
                let high = words.all();
                (Placed::Text(words), high)
            }
            What::Code => {
                let all = flow.codes.get(&item.block).cloned().unwrap_or_default();
                let high = self.code_high();
                let over = if item.from == all.start {
                    self.dots(PAD * size)
                } else {
                    0.0
                };
                let mut y = over;
                for line in item.from..item.to {
                    rows.push((line, above + y));
                    y += flow.code.rows(line as usize) as f32 * high;
                }
                if all.is_empty() {
                    y += high;
                }
                if item.to == all.end {
                    y += self.dots((BELOW * size).max(BAR));
                }
                (Placed::Code { above: over, high }, y)
            }
            What::Rule => (Placed::Rule, self.dots(0.4 * size)),
            What::Row { table, part } => {
                let (cells, high) = self.row(n, item, table, part, wide);
                (Placed::Row(cells), high)
            }
            What::Empty => (Placed::Empty, self.dots(HIGH * size)),
        };
        if rows.is_empty() {
            rows.push((0, above));
        }
        let all = above + high;
        let laid = Laid {
            x,
            wide,
            above,
            beside,
            what,
        };
        (High { all, rows }, laid)
    }

    fn text(&self, leaf: &Leaf, part: Range<u32>, wide: f32) -> Words {
        let size = self.room.size;
        let head = match leaf.kind {
            Kind::Heading(level) => Some(HEADS[usize::from(level - 1)]),
            _ => None,
        };
        let is_markup = leaf.kind == Kind::Markup;
        let high = if head.is_some() { HEAD_HIGH } else { HIGH };
        let large = head.unwrap_or(1.0) * size;
        let how = How {
            size: large,
            high: self.dots(large * high),
            room: Some(wide),
            aligned: Aligned::Start,
            is_bold: head.is_some(),
            is_markup,
        };
        let from_right = !is_markup && begins_right(self.first(leaf));
        Words::of(self.flow, leaf, &part, how).lay(self.to, self.flow, from_right, how)
    }

    /// As much of it as tells which way it goes.
    fn first(&self, leaf: &Leaf) -> &str {
        let text = self.flow.document.text(leaf);
        let mut end = text.len().min(TOLD);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        &text[..end]
    }

    fn how(&self, room: Option<f32>, align: Align, is_head: bool) -> How {
        let size = self.room.size;
        How {
            size,
            high: self.dots(size * HIGH),
            room,
            aligned: match align {
                Align::None => Aligned::Start,
                Align::Left => Aligned::Left,
                Align::Middle => Aligned::Middle,
                Align::Right => Aligned::Right,
            },
            is_bold: is_head,
            is_markup: false,
        }
    }

    /// Lays out a cell in so much room, or as wide as it gets.
    fn cell(
        &self,
        leaf: &Leaf,
        part: &Range<u32>,
        room: Option<f32>,
        align: Align,
        is_head: bool,
    ) -> Words {
        let how = self.how(room, align, is_head);
        let from_right = begins_right(self.first(leaf));
        Words::of(self.flow, leaf, part, how).lay(self.to, self.flow, from_right, how)
    }

    /// How wide each column has to be, in letters, for a table that is not too large to look at all of it.
    pub fn measure(&self, table: u32) -> Vec<f32> {
        let table = &self.flow.tables[table as usize];
        let mut all = vec![0.0_f32; table.columns.len()];
        for n in table.items.clone() {
            let item = &self.flow.items[n as usize];
            if !matches!(item.what, What::Row { part: 0, .. }) {
                continue;
            }
            for ((_, leaf), wide) in self.flow.cells(item).zip(&mut all) {
                let words = self.cell(leaf, &leaf.text, None, Align::Left, n == table.items.start);
                *wide = wide.max(words.set.wide / self.room.size);
            }
        }
        all
    }

    fn row(&self, n: usize, item: &Item, table: u32, part: u32, wide: f32) -> (Cells, f32) {
        let (flow, size) = (self.flow, self.room.size);
        let of = &flow.tables[table as usize];
        let is_head = of.items.start as usize == n - part as usize;
        let columns = (self.columns)(table);
        let mut edges = Vec::with_capacity(columns.len() + 1);
        let mut x = 0.0;
        edges.push(x);
        edges.extend(columns.iter().map(|column| {
            x += self.dots((column + 2.0 * BESIDE) * size);
            x
        }));
        let over = if part == 0 {
            self.dots(OVER * size)
        } else {
            0.0
        };
        let row = self.dots(size * HIGH);
        let mut high = row;
        let mut laid = BTreeMap::new();
        for (column, (block, leaf)) in flow.cells(item).enumerate() {
            let Some(range) = flow.part(block, leaf, part) else {
                continue;
            };
            let room = columns[column] * size;
            if of.columns.len() <= COLUMNS {
                let words = self.cell(leaf, &range, Some(room), of.columns[column], is_head);
                high = high.max(words.all());
                laid.insert(column, words);
            } else {
                // About so many. Those that are seen are laid out before they are, see `see`.
                let how = self.how(Some(room), of.columns[column], is_head);
                let text = Words::of(flow, leaf, &range, how).text;
                let rows = (crate::flow::letters(&text) * 1.15 / columns[column]).ceil();
                high = high.max(rows * row);
            }
        }
        let is_last = of.items.end as usize == n + 1;
        let mut all = over + high;
        if !flow.goes_on(n) {
            all += self.dots(OVER * size) + self.thin();
        }
        if is_last && x > wide {
            all += self.dots(BAR);
        }
        let cells = Cells {
            edges,
            laid: laid.into(),
            over,
            high: high.into(),
            seen_at: Cell::default(),
            is_head,
            is_last: is_last && x > wide,
        };
        (cells, all)
    }

    /// Of a row with many columns, lays out those that are seen when it is moved to the left by `aside`. How much higher it has
    /// to be for them than was thought.
    pub fn see(&self, n: usize, cells: &Cells, aside: f32, wide: f32) -> f32 {
        let item = &self.flow.items[n];
        let What::Row { table, part } = item.what else {
            return 0.0;
        };
        let of = &self.flow.tables[table as usize];
        let is_done = cells.seen_at.replace(Some((aside, wide))) == Some((aside, wide));
        if of.columns.len() <= COLUMNS || is_done {
            return 0.0;
        }
        let seen = cells.seen(aside, wide);
        let mut laid = cells.laid.borrow_mut();
        // What was seen is not kept once it is far away.
        laid.retain(|column, _| seen.contains(column));
        let first = seen.start;
        for (n, (block, leaf)) in self
            .flow
            .cells(item)
            .skip(first)
            .take(seen.len())
            .enumerate()
        {
            let column = first + n;
            let Entry::Vacant(free) = laid.entry(column) else {
                continue;
            };
            if let Some(range) = self.flow.part(block, leaf, part) {
                let edges = cells.edges[column + 1] - cells.edges[column];
                let room = edges - 2.0 * BESIDE * self.room.size;
                let align = of.columns[column];
                free.insert(self.cell(leaf, &range, Some(room), align, cells.is_head));
            }
        }
        let high = laid.values().map(Words::all).fold(0.0, f32::max);
        let more = (high - cells.high.get()).max(0.0);
        cells.high.set(cells.high.get() + more);
        more
    }

    /// Draws the cells of a row that are seen, which is moved to the left by `aside`.
    pub fn draw_cells(
        &self,
        n: usize,
        cells: &Cells,
        (x, y): (f32, f32),
        high: f32,
        aside: f32,
        wide: f32,
    ) {
        let item = &self.flow.items[n];
        let What::Row { part, .. } = item.what else {
            return;
        };
        let (look, inks) = (self.to.look, Inks::of(self.to.look));
        self.see(n, cells, aside, wide);
        let size = self.room.size;
        let end = cells.edges.last().copied().unwrap_or(0.0).min(aside + wide);
        let area = |from: f32, to: f32| Area {
            x: x + from - aside,
            y,
            w: to - from,
            h: high,
        };
        if cells.is_head && !look.contrast {
            self.to.fill(area(aside, end), inks.code);
        }
        let laid = cells.laid.borrow();
        for column in cells.seen(aside, wide) {
            if let Some(words) = laid.get(&column) {
                let from = x + cells.edges[column] - aside + BESIDE * size;
                words.draw(self, (from, y + cells.over));
            }
        }
        let (first, last) = cells.around(aside, wide);
        let thin = self.thin();
        let all = cells.edges.last().copied().unwrap_or(0.0);
        for edge in &cells.edges[first..last.max(first)] {
            // The last one is still in the table.
            let from = edge.min(all - thin);
            self.to.fill(area(from, from + thin), inks.edge);
        }
        let across = |y: f32| Area {
            y,
            h: thin,
            ..area(aside, end)
        };
        if cells.is_head && part == 0 {
            self.to.fill(across(y), inks.edge);
        }
        if !self.flow.goes_on(n) {
            self.to.fill(across(y + high - thin), inks.edge);
        }
    }
}

impl Default for Laid {
    fn default() -> Laid {
        Laid {
            x: 0.0,
            wide: 0.0,
            above: 0.0,
            beside: Vec::new(),
            what: Placed::Empty,
        }
    }
}

#[cfg(test)]
mod tests {
    use preview_text::listing::colours;
    use preview_window::look::{contrast, DARK, LIGHT};

    use super::*;
    use crate::flow::tests::flow;

    fn how() -> How {
        How {
            size: 14.0,
            high: 20.0,
            room: None,
            aligned: Aligned::Start,
            is_bold: false,
            is_markup: false,
        }
    }

    fn words(text: &str) -> Words {
        let flow = flow(text);
        let leaf = flow.leaf(&flow.items[0]).unwrap();
        Words::of(&flow, leaf, &leaf.text, how())
    }

    #[test]
    fn all_that_is_written_can_be_read() {
        for look in [LIGHT, DARK] {
            let inks = Inks::of(&look);
            let plain = [look.text, look.quiet, inks.link];
            let code = colours(look.dark);
            for back in [look.back, inks.code] {
                for with in plain.iter().chain(&code) {
                    let is = contrast(*with, back);
                    assert!(is >= 4.5, "{with:?} on {back:?}: {is:.2}");
                }
            }
        }
    }

    #[test]
    fn who_picked_the_colours_gets_no_others() {
        for dark in [false, true] {
            let look = Look {
                back: Color(1, 1, 1),
                text: Color(2, 2, 2),
                quiet: Color(3, 3, 3),
                dark,
                contrast: true,
                ..LIGHT
            };
            let inks = Inks::of(&look);
            let own = [look.back, look.text, look.quiet];
            assert!([inks.link, inks.code, inks.edge]
                .iter()
                .all(|ink| own.contains(ink)));
        }
    }

    #[test]
    fn each_run_looks_as_it_is_written() {
        let words = words("a **b** `c` [d *e*](http://f) ~~g~~ <h>");
        assert_eq!(words.text, "a b c d e g <h>");
        let of = |text: &str| {
            let at = words.text.find(text).unwrap();
            let face = words.faces.iter().find(|(range, _)| range.contains(&at));
            let tint = words.tints.iter().find(|(range, _)| range.contains(&at));
            (face.map(|f| f.1).unwrap_or_default(), tint.map(|t| t.1))
        };
        assert_eq!(of("a"), (Face::default(), None));
        assert!(of("b").0.is_bold && of("c").0.is_code && of("g").0.is_struck);
        assert!(of("d").0.is_under && of("e").0.is_under && of("e").0.is_slanted);
        assert_eq!((of("d").1, of("e").1), (Some(Tint::Link), Some(Tint::Link)));
        assert!(of("<h>").0.is_code && of("<h>").1 == Some(Tint::Quiet));
        assert_eq!((words.codes.len(), &words.codes[0]), (1, &(4..5)));
    }

    #[test]
    fn a_picture_is_said_to_be_one() {
        assert_eq!(words("a ![b *c*](d.png) e").text, "a [图片：b c] e");
        assert_eq!(words("![](d.png)").text, "[图片]");
        assert_eq!(words("![](d.png)![](e.png)").text, "[图片][图片]");
        assert_eq!(words("x![](d.png)").text, "x[图片]");
        // One that is said at length is one still.
        let flow = flow(&format!("![{}](d.png)", "字".repeat(5_000)));
        let leaf = flow.leaf(&flow.items[0]).unwrap();
        assert!(flow.items.len() > 2);
        let parts = flow.items.iter().map(|i| i.from..i.to);
        let parts: String = parts
            .map(|part| Words::of(&flow, leaf, &part, how()).text)
            .collect();
        assert_eq!(parts, Words::of(&flow, leaf, &leaf.text, how()).text);
        assert_eq!(parts.matches(['[', ']']).count(), 2);
    }

    #[test]
    fn what_would_not_be_seen_is_written_out() {
        let words = words("a\u{202E}b [c\u{200B}d](http://e) \u{2066}");
        assert_eq!(words.text, "a[U+202E]b c[U+200B]d [U+2066]");
        let tints: Vec<_> = words
            .tints
            .iter()
            .map(|(range, tint)| (&words.text[range.clone()], *tint))
            .collect();
        let is = [
            ("[U+202E]", Tint::Quiet),
            ("c", Tint::Link),
            ("[U+200B]", Tint::Quiet),
            ("d", Tint::Link),
            ("[U+2066]", Tint::Quiet),
        ];
        assert_eq!(tints, is);
    }

    #[test]
    fn a_part_of_a_text_is_as_it_is_in_all_of_it() {
        let text = "**中文**。[鏈接](http://a) `code` ".repeat(600);
        let flow = flow(&text);
        let leaf = flow.leaf(&flow.items[0]).unwrap();
        let all = Words::of(&flow, leaf, &leaf.text, how());
        assert!(flow.items.len() > 2);
        let (mut said, mut faces) = (String::new(), 0);
        for item in &flow.items {
            let part = Words::of(&flow, leaf, &(item.from..item.to), how());
            for (range, face) in &part.faces {
                let at = said.len() + range.start;
                let is = all.faces.iter().find(|(range, _)| range.contains(&at));
                assert_eq!(is.map(|(_, face)| face), Some(face));
                faces += 1;
            }
            said += &part.text;
        }
        assert_eq!(said, all.text);
        assert!(faces >= all.faces.len());
    }
}
