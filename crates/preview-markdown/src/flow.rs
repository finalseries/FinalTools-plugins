//! A document as one thing under another, each no higher than a few screens: that is all that has to be known to show some of
//! it. A long paragraph is several of them, and so is a long piece of code; a table is one for each row. It is made beside
//! the thread that draws, and does not change.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};

use preview_text::character::whole;
use preview_text::listing::Listing;
use preview_window::Script;

use crate::document::{Align, Block, Document, Kind, Leaf, Open, Span};

/// So many bytes of a text are laid out at once: 2,000 Chinese characters.
const LONG: usize = 6_000;
/// Or so many runs of letters that look different: of these each takes as long as many letters.
const RUNS: usize = 800;
/// And so many lines of code are one.
const LINES: u32 = 64;
/// Between two looks at whether this is wanted still.
const STEP: usize = 1_024;
/// No column is wider than so many letters, and none narrower.
pub(crate) const WIDEST: f32 = 22.0;
pub(crate) const NARROWEST: f32 = 1.5;
/// So many characters tell what a document is written in.
const TOLD: usize = 20_000;

/// Of what is around nothing.
pub(crate) const NOTHING: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum What {
    /// Some of the text of a leaf, in bytes of [`Document::text`].
    Text,
    /// Lines of [`Flow::code`].
    Code,
    Rule,
    /// Blocks that are the cells of a row, or the part of a row with this number if they are too long to be one.
    Row {
        table: u32,
        part: u32,
    },
    /// An item or a quote with nothing in it.
    Empty,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Item {
    pub what: What,
    /// The leaf, or the row.
    pub block: u32,
    pub from: u32,
    pub to: u32,
    /// What it is in, of [`Flow::nests`], or [`NOTHING`].
    pub nest: u32,
    /// Where it is in the file.
    pub line: u32,
    /// How much room there is above it, in letters.
    pub above: f32,
}

/// A quote, or an item of a list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Nest {
    /// What that is in, or [`NOTHING`].
    pub up: u32,
    /// The first of the items that are in it, which has its mark.
    pub first: u32,
    pub mark: Mark,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Mark {
    Quote,
    /// How deep that list is.
    Dot(u8),
    /// And of which list it is, for all of them have the same room.
    Number(u64, u32),
    ToDo(bool),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Table {
    pub columns: Vec<Align>,
    /// How wide each is, in letters, by the look of what is in it.
    pub wide: Vec<f32>,
    /// Its rows.
    pub items: Range<u32>,
    /// How long all that is written in it is.
    pub long: usize,
}

#[derive(Debug, Default)]
pub(crate) struct Flow {
    pub document: Document,
    pub items: Vec<Item>,
    pub nests: Vec<Nest>,
    /// Of each list with numbers, how many digits the longest has.
    pub digits: Vec<u8>,
    pub tables: Vec<Table>,
    pub code: Listing,
    /// Which lines of that each code has, by its block.
    pub codes: HashMap<u32, Range<u32>>,
    /// Where the parts end of those cells that have several.
    pub cuts: HashMap<u32, Vec<u32>>,
    pub script: Script,
}

/// Where a text is cut into parts that are laid out alone. Whoever sees it sees a row there that is not full, so that is where
/// a sentence ends if there is one. `runs` are all of its, and it begins at `start`
/// of what they are in.
fn cuts(text: &str, runs: &[Span], start: u32) -> Vec<u32> {
    let mut all = Vec::new();
    let mut from = 0;
    loop {
        let first = runs.partition_point(|run| (run.end - start) as usize <= from);
        let many = runs.get(first + RUNS);
        let many = many.map_or(text.len(), |run| (run.end - start) as usize);
        let most = LONG.min(many - from);
        if text.len() - from <= most {
            break;
        }
        let mut end = from + most;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let half = &text[from..end];
        // Not in the first half, or there would be many short ones.
        let is_late = |at: &usize| *at > most / 2;
        let after = |sign: char| half.rfind(sign).map(|at| at + sign.len_utf8());
        let sentence = ['。', '！', '？', '；'].into_iter().filter_map(after).max();
        let place = after('\n')
            .filter(is_late)
            .or(sentence.filter(is_late))
            .or(half.rfind(". ").map(|at| at + 2).filter(is_late))
            .or(after(' ').filter(is_late));
        from += place.unwrap_or_else(|| whole(&text[from..], most));
        all.push(from as u32);
    }
    all.push(text.len() as u32);
    all
}

/// How wide that is about, in letters. More than it needs is better than less.
fn letter(c: char) -> f32 {
    match c {
        'i' | 'j' | 'l' | 'I' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' | ' ' => 0.34,
        'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.98,
        'A'..='Z' => 0.76,
        ..='\u{2FF}' => 0.62,
        _ => 1.05,
    }
}

pub(crate) fn letters(text: &str) -> f32 {
    text.chars().map(letter).sum()
}

/// The same up to as wide as a column may be.
fn wide(text: &str) -> f32 {
    let mut all = 0.0;
    for c in text.chars() {
        all += letter(c);
        if all > WIDEST {
            return WIDEST;
        }
    }
    all
}

fn script(text: &str) -> Script {
    let (mut han, mut kana, mut hangul) = (0, 0, 0);
    let letters = text.chars().filter(|c| *c >= '\u{1100}').take(TOLD);
    for c in letters {
        match c {
            'ぁ'..='ヿ' | 'ｦ'..='ﾟ' => kana += 1,
            '가'..='힣' | '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}' => hangul += 1,
            '㐀'..='鿿' => han += 1,
            _ => {}
        }
    }
    if hangul > han + kana {
        Script::Korean
    } else if kana * 4 > han {
        // A word of it in a Chinese text is not much.
        Script::Japanese
    } else {
        Script::Chinese
    }
}

/// What is open.
enum Around {
    Nest(u32),
    /// The number of its next item, which list that is, and whether it has numbers.
    List(u64, u32, bool),
    Table(u32),
    Row(u32),
}

#[derive(Default)]
struct Builder {
    flow: Flow,
    around: Vec<Around>,
    nest: u32,
    /// In how many lists.
    lists: u8,
    /// A list has begun that is in no other one, and nothing was in it yet.
    is_list: bool,
    /// Where the last leaf is in the file.
    line: u32,
}

impl Flow {
    /// None if it is not wanted any more.
    pub fn new(document: Document, stop: &AtomicBool) -> Option<Flow> {
        let goes_on = || (!stop.load(Ordering::Relaxed)).then_some(());
        let codes = document.blocks.iter().filter_map(|block| match block {
            Block::Leaf(leaf) => match &leaf.kind {
                Kind::Code(language) => Some((document.text(leaf), &**language)),
                Kind::Front => Some((document.text(leaf), "")),
                _ => None,
            },
            _ => None,
        });
        let (code, lines) = Listing::new(codes, stop)?;
        let mut builder = Builder {
            nest: NOTHING,
            flow: Flow {
                script: script(&document.text),
                code,
                ..Flow::default()
            },
            ..Builder::default()
        };
        let mut lines = lines.into_iter();
        for (n, block) in document.blocks.iter().enumerate() {
            if n % STEP == 0 {
                goes_on()?;
            }
            let n = n as u32;
            match block {
                Block::Open(open) => builder.open(n, open),
                Block::Close => builder.close(n),
                Block::Leaf(leaf) => builder.leaf(n, leaf, &document, &mut lines),
            }
        }
        let mut flow = builder.flow;
        flow.document = document;
        flow.lines();
        Some(flow)
    }

    pub fn leaf(&self, item: &Item) -> Option<&Leaf> {
        match self.document.blocks.get(item.block as usize)? {
            Block::Leaf(leaf) => Some(leaf),
            _ => None,
        }
    }

    /// Those of a row, each with its block.
    pub fn cells(&self, item: &Item) -> impl Iterator<Item = (u32, &Leaf)> {
        (item.from..item.to).filter_map(|n| match &self.document.blocks[n as usize] {
            Block::Leaf(leaf) => Some((n, leaf)),
            _ => None,
        })
    }

    /// That part of a cell, in bytes of the document's text. What has fewer parts is not in the last ones.
    pub fn part(&self, block: u32, leaf: &Leaf, part: u32) -> Option<Range<u32>> {
        let Some(cuts) = self.cuts.get(&block) else {
            return (part == 0).then(|| leaf.text.clone());
        };
        let end = *cuts.get(part as usize)?;
        let start = part.checked_sub(1).map_or(0, |n| cuts[n as usize]);
        Some(leaf.text.start + start..leaf.text.start + end)
    }

    /// Whether the next one is another part of the same row.
    pub fn goes_on(&self, n: usize) -> bool {
        let part = |n: usize| match self.items.get(n)?.what {
            What::Row { part, .. } => Some(part),
            _ => None,
        };
        part(n).is_some() && part(n + 1).is_some_and(|part| part > 0)
    }

    /// The line after the last one that anything is in.
    fn end(&self) -> u32 {
        let last = self.items.last().map_or(0, |item| item.line);
        self.document.lines.max(last)
    }

    /// Says of the parts of one leaf in which line of the file each may be: those of a text are not as in the file.
    fn lines(&mut self) {
        let (mut end, mut last) = (self.items.len(), self.end());
        while end > 0 {
            let block = self.items[end - 1].block;
            let mut from = end - 1;
            while from > 0 && self.items[from - 1].block == block {
                from -= 1;
            }
            let first = self.items[from].line.min(last);
            let is_text = self.items[from].what == What::Text;
            let count = (end - from) as u64;
            for (n, item) in self.items[from..end].iter_mut().enumerate() {
                if is_text {
                    let more = u64::from(last - first) * n as u64 / count;
                    item.line = first + more as u32;
                }
                item.line = item.line.min(last);
            }
            (end, last) = (from, first);
        }
    }

    /// The one that is seen where that line of the file is, and how much of it is before that.
    pub fn at_line(&self, line: usize) -> (usize, f32) {
        let after = self.items.partition_point(|i| i.line as usize <= line);
        // Several may be in one line.
        let last = after.saturating_sub(1);
        let of = self.items.get(last).map_or(0, |item| item.line);
        let n = self.items[..last].partition_point(|item| item.line < of);
        if line <= of as usize || self.items.is_empty() {
            return (n, 0.0);
        }
        let next = self.items.get(after).map_or(self.end(), |next| next.line);
        let part = (line - of as usize) as f32 / next.saturating_sub(of).max(1) as f32;
        (last, part.min(1.0))
    }

    /// In which line of the file that part of an item is.
    pub fn line_at(&self, n: usize, part: f32) -> usize {
        let Some(item) = self.items.get(n) else {
            return 0;
        };
        let next = self.items.get(n + 1).map_or(self.end(), |next| next.line);
        let more = (next - item.line) as f32 * part.clamp(0.0, 1.0);
        // As much as adding up may leave out.
        let line = item.line as usize + (more + 0.01) as usize;
        line.min(self.end().saturating_sub(1).max(item.line) as usize)
    }
}

impl Builder {
    fn push(&mut self, what: What, block: u32, (from, to): (u32, u32), line: u32, above: f32) {
        let is_first = self.flow.items.is_empty();
        self.is_list = false;
        self.flow.items.push(Item {
            what,
            block,
            from,
            to,
            nest: self.nest,
            line,
            above: if is_first { 0.0 } else { above },
        });
    }

    fn nest(&mut self, mark: Mark) {
        let nest = Nest {
            up: self.nest,
            first: self.flow.items.len() as u32,
            mark,
        };
        self.nest = self.flow.nests.len() as u32;
        self.flow.nests.push(nest);
        self.around.push(Around::Nest(self.nest));
    }

    fn open(&mut self, n: u32, open: &Open) {
        match open {
            Open::Quote => self.nest(Mark::Quote),
            Open::List(first) => {
                self.is_list = self.lists == 0;
                self.lists = self.lists.saturating_add(1);
                let number = self.flow.digits.len() as u32;
                if first.is_some() {
                    self.flow.digits.push(1);
                }
                let list = Around::List(first.unwrap_or(0), number, first.is_some());
                self.around.push(list);
            }
            Open::Item(done) => {
                let mut mark = Mark::Dot(self.lists.saturating_sub(1));
                if let Some(Around::List(next, list, true)) = self.around.last_mut() {
                    mark = Mark::Number(*next, *list);
                    let digits = next.checked_ilog10().unwrap_or(0) as u8 + 1;
                    let all = &mut self.flow.digits[*list as usize];
                    *all = digits.max(*all);
                    *next = next.saturating_add(1);
                }
                self.nest(done.map_or(mark, Mark::ToDo));
            }
            Open::Table(columns) => {
                let first = self.flow.items.len() as u32;
                self.around
                    .push(Around::Table(self.flow.tables.len() as u32));
                self.flow.tables.push(Table {
                    wide: vec![NARROWEST; columns.len()],
                    columns: columns.clone(),
                    items: first..first,
                    long: 0,
                });
            }
            Open::Row { .. } => self.around.push(Around::Row(n + 1)),
        }
    }

    fn close(&mut self, n: u32) {
        match self.around.pop() {
            Some(Around::Nest(nest)) => {
                let of = self.flow.nests[nest as usize];
                if of.first as usize == self.flow.items.len() {
                    let line = self
                        .flow
                        .items
                        .last()
                        .map_or(0, |item| item.line)
                        .max(self.line);
                    self.push(What::Empty, n, (0, 0), line, 0.2);
                }
                self.nest = of.up;
            }
            Some(Around::List(..)) => self.lists -= 1,
            Some(Around::Row(first)) => self.row(first, n),
            Some(Around::Table(table)) => {
                self.flow.tables[table as usize].items.end = self.flow.items.len() as u32;
            }
            None => {}
        }
    }

    fn row(&mut self, first: u32, end: u32) {
        let Some(Around::Table(table)) = self.around.last() else {
            return;
        };
        let table = *table;
        let cuts = &self.flow.cuts;
        let parts = if cuts.is_empty() {
            1
        } else {
            let of = |n| cuts.get(&n).map_or(1, |cuts| cuts.len() as u32);
            (first..end).map(of).max().unwrap_or(1)
        };
        let is_first =
            self.flow.tables[table as usize].items.start as usize == self.flow.items.len();
        let line = self.line;
        for part in 0..parts {
            let above = if is_first && part == 0 { 0.9 } else { 0.0 };
            self.push(
                What::Row { table, part },
                first - 1,
                (first, end),
                line,
                above,
            );
        }
    }

    fn leaf(
        &mut self,
        n: u32,
        leaf: &Leaf,
        document: &Document,
        lines: &mut impl Iterator<Item = Range<u32>>,
    ) {
        let text = document.text(leaf);
        let runs = &document.spans[leaf.spans.start as usize..leaf.spans.end as usize];
        self.line = leaf.line;
        match &leaf.kind {
            Kind::Cell => {
                let Some(Around::Row(first)) = self.around.last() else {
                    return;
                };
                let column = (n - first) as usize;
                let table = self.around.iter().rev().find_map(|around| match around {
                    Around::Table(table) => Some(*table),
                    _ => None,
                });
                let Some(table) = table.map(|table| &mut self.flow.tables[table as usize]) else {
                    return;
                };
                table.long += text.len();
                if let Some(all) = table.wide.get_mut(column) {
                    *all = all.max(wide(text));
                }
                if text.len() > LONG || runs.len() > RUNS {
                    self.flow.cuts.insert(n, cuts(text, runs, leaf.text.start));
                }
            }
            Kind::Rule => self.push(What::Rule, n, (0, 0), leaf.line, 1.2),
            Kind::Code(_) | Kind::Front => {
                let lines = lines.next().unwrap_or_default();
                self.flow.codes.insert(n, lines.clone());
                // What says where code begins has a line of its own.
                let before = u32::from(leaf.kind != Kind::Front);
                let (mut from, mut above) = (lines.start, 0.9);
                loop {
                    let to = (from + LINES).min(lines.end);
                    let line = leaf.line + from - lines.start;
                    let line = if from > lines.start {
                        line + before
                    } else {
                        line
                    };
                    self.push(What::Code, n, (from, to), line, above);
                    (from, above) = (to, 0.0);
                    if from >= lines.end {
                        break;
                    }
                }
            }
            Kind::Paragraph { .. } | Kind::Heading(_) | Kind::Markup => {
                let mut above = match &leaf.kind {
                    Kind::Paragraph { is_tight: true } if !self.is_list => 0.2,
                    Kind::Heading(level) => [1.7, 1.5, 1.3, 1.1, 1.0, 1.0][usize::from(level - 1)],
                    _ => 0.9,
                };
                let mut from = leaf.text.start;
                for cut in cuts(text, runs, leaf.text.start) {
                    let to = leaf.text.start + cut;
                    self.push(What::Text, n, (from, to), leaf.line, above);
                    (from, above) = (to, 0.0);
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::read;

    pub fn flow(text: &str) -> Flow {
        let by = Instant::now() + Duration::from_secs(10);
        let document = read(text, text.len() as u64, by).unwrap();
        Flow::new(document, &AtomicBool::new(false)).unwrap()
    }

    fn whats(flow: &Flow) -> Vec<What> {
        flow.items.iter().map(|item| item.what).collect()
    }

    #[test]
    fn one_thing_comes_under_another() {
        let flow = flow("# a\n\nb\n\n---\n\n```rs\nc\nd\n```\n\n|e|f|\n|-|-|\n|g|h|\n|i|j|\n");
        let row = What::Row { table: 0, part: 0 };
        let is = [
            What::Text,
            What::Text,
            What::Rule,
            What::Code,
            row,
            row,
            row,
        ];
        assert_eq!(whats(&flow), is);
        let lines: Vec<_> = flow.items.iter().map(|item| item.line).collect();
        assert_eq!(lines, [0, 2, 4, 6, 11, 13, 14]);
        assert_eq!(flow.tables[0].items, 4..7);
        assert_eq!(flow.items[0].above, 0.0);
        let cells: Vec<_> = flow.cells(&flow.items[5]).collect();
        let cells: Vec<_> = cells.iter().map(|(_, l)| flow.document.text(l)).collect();
        assert_eq!(cells, ["g", "h"]);
    }

    #[test]
    fn the_first_in_an_item_has_its_mark() {
        let flow = flow("9. a\n\n   b\n10. > c\n    - [x] d\n    -\n");
        let marks: Vec<_> = flow
            .nests
            .iter()
            .map(|nest| (nest.first, nest.mark))
            .collect();
        let is = [
            (0, Mark::Number(9, 0)),
            (2, Mark::Number(10, 0)),
            (2, Mark::Quote),
            (3, Mark::ToDo(true)),
            (4, Mark::Dot(1)),
        ];
        assert_eq!(marks, is);
        assert_eq!(flow.digits, [2]);
        // What begins a quote is as far from what is above that as if it were in none.
        assert_eq!(flow.items[1].above, 0.9);
        assert_eq!(flow.items[2].above, 0.9);
        assert_eq!(whats(&flow)[4], What::Empty);
        let nests: Vec<_> = flow.items.iter().map(|item| item.nest).collect();
        assert_eq!(nests, [0, 0, 2, 3, 4]);
        assert_eq!(
            (flow.nests[2].up, flow.nests[3].up, flow.nests[1].up),
            (1, 1, NOTHING)
        );
    }

    #[test]
    fn what_is_long_is_in_parts() {
        let sentence = "這是一個很長的段落裡的一句話，之後還有很多。";
        let text = sentence.repeat(2_000);
        let flow = flow(&format!("{text}\n\na\n\n```\n{}```\n", "b\n".repeat(200)));
        let parts: Vec<_> = flow.items.iter().filter(|i| i.block == 0).collect();
        assert!(parts.len() > 20);
        let mut at = 0;
        for part in &parts {
            assert_eq!(part.from, at);
            at = part.to;
            let text = &flow.document.text[part.from as usize..part.to as usize];
            assert!(text.len() <= LONG && text.ends_with('。'));
        }
        assert_eq!(at as usize, text.len());
        let code: Vec<_> = flow.items.iter().filter(|i| i.what == What::Code).collect();
        let lines: Vec<_> = code.iter().map(|i| (i.from, i.to, i.line)).collect();
        assert_eq!(
            lines,
            [(0, 64, 4), (64, 128, 69), (128, 192, 133), (192, 200, 197)]
        );
    }

    #[test]
    fn a_text_without_an_end_is_cut_between_two_characters() {
        for one in ["a", "中", "👨‍👩‍👧", "e\u{301}", " "] {
            let text = one.repeat(30_000 / one.len());
            let mut from = 0;
            for cut in cuts(&text, &[], 0) {
                assert!(cut as usize - from <= LONG && cut as usize > from);
                from = cut as usize;
                assert!(from.is_multiple_of(one.len()), "{one:?} {from}");
            }
            assert_eq!(from, text.len());
        }
        assert_eq!(cuts("", &[], 0), [0]);
        assert_eq!(
            cuts(&"\u{301}".repeat(LONG), &[], 0).last(),
            Some(&(2 * LONG as u32))
        );
    }

    #[test]
    fn what_has_many_runs_is_in_more_parts() {
        let flow = flow(&"`a` b ".repeat(5_000));
        let mut at = 0;
        for item in &flow.items {
            let runs = &flow.document.spans;
            let runs = runs
                .iter()
                .filter(|run| run.end > item.from && run.end <= item.to);
            assert!(runs.count() <= RUNS + 1 && item.from == at);
            at = item.to;
        }
        assert_eq!(at as usize, flow.document.text.len());
        assert!(flow.items.len() > 12);
    }

    #[test]
    fn a_cell_that_is_long_has_its_row_go_on() {
        let long = "字".repeat(LONG);
        let flow = flow(&format!("|a|b|\n|-|-|\n|{long}|c|\n|d|e|\n"));
        let parts: Vec<_> = flow
            .items
            .iter()
            .map(|item| match item.what {
                What::Row { part, .. } => part,
                _ => panic!(),
            })
            .collect();
        assert_eq!(parts, [0, 0, 1, 2, 0]);
        let goes_on: Vec<_> = (0..5).map(|n| flow.goes_on(n)).collect();
        assert_eq!(goes_on, [false, true, true, false, false]);
        let mut all = String::new();
        for item in &flow.items[1..4] {
            let What::Row { part, .. } = item.what else {
                panic!()
            };
            for (n, cell) in flow.cells(item) {
                let range = flow.part(n, cell, part);
                let range = range.map(|r| r.start as usize..r.end as usize);
                all.push_str(&flow.document.text[range.unwrap_or_default()]);
            }
        }
        assert_eq!(all.matches('字').count(), LONG);
        assert_eq!(all.matches('c').count(), 1);
    }

    #[test]
    fn a_line_of_the_file_is_found_again() {
        let text = format!("a\n\n{}\n\nb\n\n> c\n>\n> - d\n", "字。\n".repeat(5_000));
        let flow = flow(&text);
        for line in [0, 2, 100, 2_500, 4_990, 5_003, 5_005, 5_007] {
            let (n, part) = flow.at_line(line);
            let back = flow.line_at(n, part);
            assert!(back.abs_diff(line) <= 1, "{line} is {back}");
        }
        assert_eq!(flow.at_line(1_000_000).0, flow.items.len() - 1);
        // Nothing comes after this one.
        let last = self::flow(&"字。\n".repeat(5_000));
        assert!(last.items.len() > 2);
        for line in [0, 1, 2_500, 4_999] {
            let (n, part) = last.at_line(line);
            assert!(last.line_at(n, part).abs_diff(line) <= 1, "{line}");
        }
        assert_eq!(last.line_at(last.items.len() - 1, 1.0), 4_999);
        // What begins in that line is seen from where it begins, in however many parts it is.
        let row = self::flow(&format!(
            "a\n\n|a|\n|-|\n|{}|\n|b|\n\nc\n",
            "字".repeat(LONG)
        ));
        assert_eq!(row.items.iter().filter(|item| item.line == 4).count(), 3);
        assert_eq!(row.at_line(4), (2, 0.0));
        assert_eq!(Flow::default().at_line(3), (0, 0.0));
        assert_eq!(Flow::default().line_at(0, 0.5), 0);
        assert!(flow.items.is_sorted_by_key(|item| item.line));
    }

    #[test]
    fn it_is_known_whose_signs_there_are() {
        for (text, is) in [
            ("hello", Script::Chinese),
            ("中文，還有一個かな。這是一段中文", Script::Chinese),
            ("これは日本語の文章です", Script::Japanese),
            ("이것은 한국어 문장 漢字", Script::Korean),
        ] {
            assert_eq!(flow(text).script, is, "{text}");
        }
    }

    #[test]
    fn who_does_not_want_it_does_not_wait() {
        let document = flow("a").document;
        assert!(Flow::new(document, &AtomicBool::new(true)).is_none());
    }
}
