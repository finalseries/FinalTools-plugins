//! A document as one thing under another, each no higher than a few screens: that is all that has to be known to show some of
//! it. A long paragraph is several of them, and so is a long piece of code; a table is one for each row. It is made beside
//! the thread that draws, and does not change.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use lang::{tr, trf};
use preview_text::character::whole;
use preview_text::listing::Listing;
use preview_text::reading::Reading;
use preview_window::Script;

use crate::document::{Align, Block, Document, Kind, Leaf, Open, Picture, Span};
use crate::shots::Says;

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
/// So much is seen of where a picture is that is not shown, in characters. A picture may be written there itself.
const PLACE: usize = 300;

/// Of what is around nothing.
pub(crate) const NOTHING: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum What {
    /// Some of the text of a leaf, in bytes of [`Flow::reading`].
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
    /// Where it begins in [`Flow::reading`], with the marks it has. All parts of a row begin where the row does.
    pub at: u32,
    /// What it is in, of [`Flow::nests`], or [`NOTHING`].
    pub nest: u32,
    /// Where it is in the file.
    pub line: u32,
    /// How much room there is above it, in letters.
    pub above: f32,
}

/// A quote, or an item of a list.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Nest {
    /// What that is in, or [`NOTHING`].
    pub up: u32,
    /// The first of the items that are in it, which has its mark.
    pub first: u32,
    pub mark: Mark,
    /// Where the mark is in [`Flow::reading`]. A quote has none there.
    pub text: Range<u32>,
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
    pub has_pictures: bool,
}

/// What is read where a picture is.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Said {
    pub at: Range<u32>,
    /// What the document says in its place.
    pub called: Range<u32>,
    /// What a screen reader calls it by.
    pub name: Range<u32>,
    /// It is seen, and with it no more of what is read there than this.
    pub shown: Option<Range<u32>>,
}

/// What a [`Flow`] is made of, as often as one is made: each time something else is known of the pictures.
#[derive(Debug)]
pub(crate) struct Source {
    document: Document,
    code: Arc<Listing>,
    /// Which lines of that each code has, in order.
    lines: Vec<Range<u32>>,
    script: Script,
}

impl Source {
    /// None if it is not wanted any more.
    pub fn new(document: Document, stop: &AtomicBool) -> Option<Source> {
        let codes = document.blocks.iter().filter_map(|block| match block {
            Block::Leaf(leaf) => match &leaf.kind {
                Kind::Code(language) => Some((document.text(leaf), &**language)),
                Kind::Front => Some((document.text(leaf), "")),
                _ => None,
            },
            _ => None,
        });
        let (code, lines) = Listing::new(codes, stop)?;
        Some(Source {
            code: Arc::new(code),
            lines,
            script: script(&document.text),
            document,
        })
    }
}

#[derive(Debug, Default)]
pub(crate) struct Flow {
    /// Its text is not here any more. The places in it are of `reading`.
    pub document: Document,
    /// All that is seen, as it is read: each leaf with the marks before it, and each picture said to be one. Cells of a row are a
    /// tab apart, and everything else is a line of its own.
    pub reading: Reading,
    pub items: Vec<Item>,
    pub nests: Vec<Nest>,
    /// Of each list with numbers, how many digits the longest has.
    pub digits: Vec<u8>,
    pub tables: Vec<Table>,
    pub code: Arc<Listing>,
    /// How much further on each code is there than in the listing, by its block.
    pub shifts: HashMap<u32, usize>,
    /// Which lines of that each code has, by its block.
    pub codes: HashMap<u32, Range<u32>>,
    /// Where the parts end of those cells that have several.
    pub cuts: HashMap<u32, Vec<u32>>,
    pub script: Script,
    /// Each time there is one, in order.
    pub pictures: Vec<Said>,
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
        // One language: how a sentence ends in Chinese.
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
    // Dashes and quotes are in every language.
    let is_sign = |c: &char| *c >= '\u{1100}' && !('\u{2000}'..='\u{2E7F}').contains(c);
    let letters = text.chars().filter(is_sign).take(TOLD);
    // One language: ranges of characters.
    for c in letters {
        match c {
            'ぁ'..='ヿ' | 'ｦ'..='ﾟ' => kana += 1,
            '가'..='힣' | '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}' => hangul += 1,
            '㐀'..='鿿' => han += 1,
            _ => {}
        }
    }
    if hangul + han + kana == 0 {
        Script::Latin
    } else if hangul > han + kana {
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
    /// Its first cell, and where it begins.
    Row(u32, u32),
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
    text: String,
    /// Where the marks begin that are of what comes next.
    marks: Option<u32>,
    pieces: Vec<(usize, Range<usize>)>,
}

impl Mark {
    /// As it is read.
    pub fn text(self) -> Cow<'static, str> {
        match self {
            Mark::Quote => "".into(),
            Mark::Dot(deep) => ["•", "◦", "▪"][usize::from(deep) % 3].into(),
            Mark::Number(number, _) => format!("{number}.").into(),
            Mark::ToDo(true) => "☑".into(),
            Mark::ToDo(false) => "☐".into(),
        }
    }
}

/// Where a picture is, in one line and as far as anybody reads.
fn place(at: &str) -> String {
    let one = |c: char| if c.is_ascii_whitespace() { ' ' } else { c };
    let mut place: String = at.chars().take(PLACE).map(one).collect();
    let count = at.chars().count();
    if count > PLACE {
        place.push_str(&trf!(
            zh: ("…（共 {count} 个字符）"),
            en: ("… ({})", lang::count(count, "character", "characters")),
        ));
    }
    place
}

/// Writes what is read of a picture that is called `text`.
fn picture(text: &str, picture: &Picture, says: &Says, to: &mut String) -> Said {
    let start = to.len() as u32;
    // What is between its parts is as long as it is in the language it is written in.
    let bar = tr!("｜", " | ");
    to.push_str(tr!("[图片", "[Image"));
    if !text.is_empty() {
        to.push_str(tr!("：", ": "));
    }
    let name = to.len() as u32;
    to.push_str(text);
    let called = name..to.len() as u32;
    let mut shown = None;
    let more = match says {
        Says::Waits => String::new(),
        Says::Shown(None) => {
            shown = Some(0..0);
            String::new()
        }
        Says::Shown(Some(note)) => {
            let from = (to.len() + bar.len()) as u32;
            shown = Some(from..from + note.len() as u32);
            format!("{bar}{note}")
        }
        Says::Not(why) => format!("{bar}{}{bar}{}", why.text(), place(&picture.at)),
    };
    // Without a text of its own it is called by what comes after that.
    let skip = if text.is_empty() && !more.is_empty() {
        bar.len() as u32
    } else {
        0
    };
    to.push_str(&more);
    let name = name + skip..to.len() as u32;
    to.push(']');
    Said {
        at: start..to.len() as u32,
        called,
        name,
        shown,
    }
}

/// Puts the text of a leaf after `to`, and has the leaf and its runs be there.
fn write(
    leaf: &mut Leaf,
    runs: &mut [Span],
    from: &str,
    to: &mut String,
    mut written: impl FnMut(u32, &str, &mut String),
) {
    let start = to.len() as u32;
    let mut at = leaf.text.start as usize;
    for run in runs {
        let text = &from[at..run.end as usize];
        at = run.end as usize;
        match run.picture {
            Some(picture) => written(picture, text, to),
            None => to.push_str(text),
        }
        run.end = to.len() as u32;
    }
    leaf.text = start..to.len() as u32;
}

impl Flow {
    /// `says` is what is known of each picture. None if it is not wanted any more.
    pub fn new(source: &Source, says: &[Says], stop: &AtomicBool) -> Option<Flow> {
        let goes_on = || (!stop.load(Ordering::Relaxed)).then_some(());
        let (from, text) = (&source.document, &source.document.text);
        let mut document = Document {
            text: String::new(),
            blocks: from.blocks.clone(),
            spans: from.spans.clone(),
            links: from.links.clone(),
            // Where they are is in what is read, for those that are not seen.
            pictures: Vec::new(),
            headings: from.headings.clone(),
            lines: from.lines,
        };
        let mut builder = Builder {
            nest: NOTHING,
            flow: Flow {
                script: source.script,
                code: source.code.clone(),
                pictures: vec![Said::default(); from.pictures.len()],
                ..Flow::default()
            },
            ..Builder::default()
        };
        let mut lines = source.lines.iter().cloned();
        builder.text.reserve(text.len());
        let pictures = &from.pictures;
        let mut said = |n: u32, called: &str, to: &mut String| -> Option<Said> {
            let n = n as usize;
            let says = says.get(n).unwrap_or(&Says::Waits);
            Some(picture(called, pictures.get(n)?, says, to))
        };
        for (n, block) in document.blocks.iter_mut().enumerate() {
            if n % STEP == 0 {
                goes_on()?;
            }
            let n = n as u32;
            match block {
                Block::Open(open) => builder.open(n, open),
                Block::Close => builder.close(n),
                Block::Leaf(leaf) => {
                    let runs = leaf.spans.start as usize..leaf.spans.end as usize;
                    let runs = &mut document.spans[runs];
                    builder.leaf(n, leaf, runs, (text, &mut said), &mut lines);
                }
            }
        }
        goes_on()?;
        let mut flow = builder.flow;
        // Nothing comes after the last one.
        builder.text.pop();
        flow.reading = Reading::new(builder.text, &builder.pieces, &flow.code);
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

    pub fn text(&self, range: &Range<u32>) -> &str {
        &self.reading.text()[range.start as usize..range.end as usize]
    }

    /// The picture that place is in what is read of, though not where that begins.
    pub fn picture_at(&self, at: usize) -> Option<&Said> {
        let after = self
            .pictures
            .partition_point(|said| (said.at.start as usize) < at);
        let said = &self.pictures[after.checked_sub(1)?];
        (at < said.at.end as usize).then_some(said)
    }

    /// What is read and not seen, for a picture is seen there.
    pub fn hidden(&self) -> Vec<Range<usize>> {
        let shown = self.pictures.iter().filter_map(|said| {
            let note = said.shown.clone()?;
            Some(if note.is_empty() {
                [said.at.clone(), 0..0]
            } else {
                [said.at.start..note.start, note.end..said.at.end]
            })
        });
        let all = shown.flatten().filter(|range| !range.is_empty());
        all.map(|range| range.start as usize..range.end as usize)
            .collect()
    }

    /// Where that place is in `to`, which is of the same document with something else known of its pictures.
    pub fn there(&self, to: &Flow, at: usize) -> usize {
        let after = self
            .pictures
            .partition_point(|said| said.at.start as usize <= at);
        let Some(n) = after.checked_sub(1) else {
            return at;
        };
        let range = |said: &Said| said.at.start as usize..said.at.end as usize;
        let (from, into) = (range(&self.pictures[n]), range(&to.pictures[n]));
        if at >= from.end {
            return at - from.end + into.end;
        }
        // As far as both say the same.
        let (old, new) = (self.reading.text(), to.reading.text());
        let is_same = new[into.clone()].as_bytes();
        let is_same = is_same.starts_with(&old.as_bytes()[from.start..at]);
        if is_same {
            into.start + at - from.start
        } else {
            into.end
        }
    }

    /// The heading a link in the document means by that name ([`Document::heading`]).
    pub fn heading(&self, name: &str) -> Option<usize> {
        self.document.heading_of(self.reading.text(), name)
    }

    /// The item that place of the reading is in.
    pub fn item_at(&self, at: usize) -> usize {
        let after = self.items.partition_point(|item| item.at as usize <= at);
        let last = after.saturating_sub(1);
        let Some(item) = self.items.get(last) else {
            return 0;
        };
        let What::Row { part: parts, .. } = item.what else {
            return last;
        };
        let part = self.cell_at(item, at).map_or(0, |(block, leaf)| {
            let at = (at as u32).saturating_sub(leaf.text.start);
            let cuts = self.cuts.get(&block);
            // Where one ends the next one begins, but for the last.
            cuts.map_or(0, |c| c.partition_point(|end| *end <= at).min(c.len() - 1))
        });
        last - parts as usize + part
    }

    /// The cell of a row that place is in, or the last one before it.
    pub fn cell_at(&self, item: &Item, at: usize) -> Option<(u32, &Leaf)> {
        let blocks = &self.document.blocks[item.from as usize..item.to as usize];
        let after = blocks.partition_point(|block| match block {
            Block::Leaf(leaf) => leaf.text.start as usize <= at,
            _ => true,
        });
        let n = after.saturating_sub(1);
        match blocks.get(n)? {
            Block::Leaf(leaf) => Some((item.from + n as u32, leaf)),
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
    /// Where what comes next begins, with its marks.
    fn at(&mut self) -> u32 {
        self.marks.take().unwrap_or(self.text.len() as u32)
    }

    fn push(
        &mut self,
        what: What,
        block: u32,
        (from, to, at): (u32, u32, u32),
        line: u32,
        above: f32,
    ) {
        let is_first = self.flow.items.is_empty();
        self.is_list = false;
        self.flow.items.push(Item {
            what,
            block,
            from,
            to,
            at,
            nest: self.nest,
            line,
            above: if is_first { 0.0 } else { above },
        });
    }

    fn nest(&mut self, mark: Mark) {
        let says = mark.text();
        let start = self.text.len() as u32;
        if !says.is_empty() {
            self.marks.get_or_insert(start);
            self.text.extend([&says, " "]);
        }
        let nest = Nest {
            up: self.nest,
            first: self.flow.items.len() as u32,
            mark,
            text: start..start + says.len() as u32,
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
                    has_pictures: false,
                });
            }
            Open::Row { .. } => {
                let at = self.at();
                self.around.push(Around::Row(n + 1, at));
            }
        }
    }

    fn close(&mut self, n: u32) {
        match self.around.pop() {
            Some(Around::Nest(nest)) => {
                let of = &self.flow.nests[nest as usize];
                let up = of.up;
                if of.first as usize == self.flow.items.len() {
                    let line = self
                        .flow
                        .items
                        .last()
                        .map_or(0, |item| item.line)
                        .max(self.line);
                    let at = self.at();
                    self.push(What::Empty, n, (0, 0, at), line, 0.2);
                    self.text.push('\n');
                }
                self.nest = up;
            }
            Some(Around::List(..)) => self.lists -= 1,
            Some(Around::Row(first, at)) => self.row(first, n, at),
            Some(Around::Table(table)) => {
                self.flow.tables[table as usize].items.end = self.flow.items.len() as u32;
            }
            None => {}
        }
    }

    fn row(&mut self, first: u32, end: u32, at: u32) {
        // After the last cell the row ends.
        if first < end {
            self.text.pop();
        }
        self.text.push('\n');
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
                (first, end, at),
                line,
                above,
            );
        }
    }

    fn leaf(
        &mut self,
        n: u32,
        leaf: &mut Leaf,
        runs: &mut [Span],
        (from, said): (
            &str,
            &mut impl FnMut(u32, &str, &mut String) -> Option<Said>,
        ),
        lines: &mut impl Iterator<Item = Range<u32>>,
    ) {
        let at = self.at();
        let mut shown = false;
        let mut has_pictures = false;
        write(leaf, runs, from, &mut self.text, |n, called, to| {
            if let Some(said) = said(n, called, to) {
                has_pictures = true;
                shown |= said.shown.is_some();
                self.flow.pictures[n as usize] = said;
            }
        });
        let end = if leaf.kind == Kind::Cell { '\t' } else { '\n' };
        self.text.push(end);
        let text = &self.text[leaf.text.start as usize..leaf.text.end as usize];
        self.line = leaf.line;
        match &leaf.kind {
            Kind::Cell => {
                let Some(Around::Row(first, _)) = self.around.last() else {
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
                table.has_pictures |= has_pictures;
                if let Some(all) = table.wide.get_mut(column) {
                    // How wide a picture is nobody knows here.
                    *all = all.max(if shown { WIDEST } else { wide(text) });
                }
                if text.len() > LONG || runs.len() > RUNS {
                    self.flow.cuts.insert(n, cuts(text, runs, leaf.text.start));
                }
            }
            Kind::Rule => self.push(What::Rule, n, (0, 0, at), leaf.line, 1.2),
            Kind::Code(_) | Kind::Front => {
                let lines = lines.next().unwrap_or_default();
                self.flow.codes.insert(n, lines.clone());
                let all = lines.start as usize..lines.end as usize;
                let start = self.flow.code.range(all.clone()).start;
                let shift = leaf.text.start as usize - start;
                self.flow.shifts.insert(n, shift);
                if !all.is_empty() {
                    self.pieces.push((leaf.text.start as usize, all));
                }
                // What says where code begins has a line of its own.
                let before = u32::from(leaf.kind != Kind::Front);
                let (mut from, mut above, mut at) = (lines.start, 0.9, at);
                loop {
                    let to = (from + LINES).min(lines.end);
                    let line = leaf.line + from - lines.start;
                    let line = if from > lines.start {
                        line + before
                    } else {
                        line
                    };
                    self.push(What::Code, n, (from, to, at), line, above);
                    (from, above) = (to, 0.0);
                    let next = self.flow.code.range(to as usize..to as usize).start;
                    at = (next + shift) as u32;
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
                let (mut from, mut at) = (leaf.text.start, at);
                for cut in cuts(text, runs, leaf.text.start) {
                    let to = leaf.text.start + cut;
                    self.push(What::Text, n, (from, to, at), leaf.line, above);
                    (from, at, above) = (to, to, 0.0);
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
    use crate::shot::Why;

    pub fn source(text: &str) -> Source {
        let by = Instant::now() + Duration::from_secs(10);
        let document = read(text, text.len() as u64, by).unwrap();
        Source::new(document, &AtomicBool::new(false)).unwrap()
    }

    pub fn flow_as(text: &str, says: &[Says]) -> Flow {
        Flow::new(&source(text), says, &AtomicBool::new(false)).unwrap()
    }

    pub fn flow(text: &str) -> Flow {
        flow_as(text, &[])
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
        let cells: Vec<_> = cells.iter().map(|(_, l)| flow.text(&l.text)).collect();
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
    fn it_is_read_as_it_is_seen() {
        let text = "# a ![b *c*](d) ![](e)\n\n9. f\n\n   g\n10. > h\n    - [x] i\n    -\n\n---\n\n\
            ```\nj\n\tk\n```\n\n```\n```\n\n|l|m|\n|-|-|\n|n||\n\n- - o\n";
        let flow = flow(text);
        let is = "a [图片：b c] [图片]\n9. f\ng\n10. h\n☑ i\n◦ \n\nj\n\tk\n\nl\tm\nn\t\n• ◦ o";
        assert_eq!(flow.reading.text(), is);
        // Each item begins where the line does that it is, and is found there and up to its end.
        let mut ends = flow.items[1..].iter().map(|item| item.at as usize);
        for (n, item) in flow.items.iter().enumerate() {
            let at = item.at as usize;
            assert!(at == 0 || is.as_bytes()[at - 1] == b'\n', "{n}");
            for at in at..ends.next().unwrap_or(is.len() + 1) {
                assert_eq!(flow.item_at(at), n, "{at}");
            }
        }
        let marks: Vec<_> = flow
            .nests
            .iter()
            .map(|nest| flow.text(&nest.text))
            .collect();
        assert_eq!(marks, ["9.", "10.", "", "☑", "◦", "•", "◦"]);
        // What is read of the code is as far from where it is in that as is said.
        let code = flow
            .items
            .iter()
            .find(|item| item.what == What::Code)
            .unwrap();
        let range = flow.code.range(code.from as usize..code.to as usize);
        assert_eq!(range.start + flow.shifts[&code.block], code.at as usize);
        assert_eq!(flow.heading("a--"), Some(0));
        let empty = self::flow("");
        assert_eq!((empty.reading.text(), empty.item_at(5)), ("", 0));
    }

    #[test]
    fn a_place_in_a_long_cell_is_in_a_part_of_its_row() {
        let long = "字".repeat(LONG);
        let flow = flow(&format!("|a|b|\n|-|-|\n|{long}|{long}|\n|d|e|\n"));
        let text = flow.reading.text();
        let first = flow.items[1].at as usize;
        for cell in [first, first + long.len() + 1] {
            for (more, is) in [
                (0, 1),
                (LONG - 3, 1),
                (LONG, 2),
                (3 * LONG - 3, 3),
                (3 * LONG, 3),
            ] {
                assert_eq!(flow.item_at(cell + more), is, "{more}");
            }
        }
        assert_eq!(flow.item_at(text.find('d').unwrap()), 4);
        assert_eq!(flow.item_at(text.len()), 4);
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
            let text = flow.text(&(part.from..part.to));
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
        assert_eq!(at as usize, flow.reading.text().len());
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
                all.push_str(flow.text(&range.unwrap_or_default()));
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
            ("It’s — “hello”…", Script::Latin),
            (&*format!("{}你好", "‘".repeat(TOLD)), Script::Chinese),
            ("中文，還有一個かな。這是一段中文", Script::Chinese),
            ("これは日本語の文章です", Script::Japanese),
            ("이것은 한국어 문장 漢字", Script::Korean),
        ] {
            assert_eq!(flow(text).script, is, "{text}");
        }
    }

    #[test]
    fn who_does_not_want_it_does_not_wait() {
        let not = AtomicBool::new(true);
        assert!(Flow::new(&source("a"), &[], &not).is_none());
    }

    const PICTURES: &str =
        "a ![b *c*](d.png) e\n\n![](//f/g.png)\n\n|h|\n|-|\n|![i](j&#9;k.png)|\n";

    fn note(text: &str) -> Says {
        Says::Shown(Some(text.into()))
    }

    #[test]
    fn what_is_known_of_a_picture_is_read_where_it_is() {
        let says = [Says::Waits, Says::Not(Why::Web), Says::Shown(None)];
        let flow = flow_as(PICTURES, &says);
        let web = Why::Web.text();
        let is = format!("a [图片：b c] e\n[图片｜{web}｜//f/g.png]\nh\n[图片：i]");
        assert_eq!(flow.reading.text(), is);
        let names = |flow: &Flow| -> Vec<String> {
            let names = flow
                .pictures
                .iter()
                .map(|said| flow.text(&said.name).into());
            names.collect()
        };
        assert_eq!(names(&flow), ["b c", &format!("{web}｜//f/g.png"), "i"]);
        let shown: Vec<_> = flow.pictures.iter().map(|p| p.shown.is_some()).collect();
        assert_eq!(shown, [false, false, true]);
        assert!(flow.tables[0].has_pictures);

        let says = [Says::Not(Why::NotFound), note("x"), Says::Not(Why::Damaged)];
        let flow = flow_as(PICTURES, &says);
        let (not, bad) = (Why::NotFound.text(), Why::Damaged.text());
        // A tab in a cell would begin another one.
        let is = format!("a [图片：b c｜{not}｜d.png] e\n[图片｜x]\nh\n[图片：i｜{bad}｜j k.png]");
        assert_eq!(flow.reading.text(), is);
        assert_eq!(names(&flow)[1], "x");
        assert_eq!(flow.text(&flow.pictures[1].shown.clone().unwrap()), "x");
        let hidden = flow.hidden().into_iter();
        let hidden: Vec<_> = hidden.map(|at| &flow.reading.text()[at]).collect();
        assert_eq!(hidden, ["[图片｜", "]"]);
    }

    #[test]
    fn a_place_is_the_same_whatever_is_known_of_the_pictures() {
        let source = source(PICTURES);
        let new = |says: &[Says]| Flow::new(&source, says, &AtomicBool::new(false)).unwrap();
        let all = [
            new(&[]),
            new(&[Says::Not(Why::NotFound), Says::Not(Why::Web), note("動 x")]),
            new(&[note("y"), Says::Shown(None), Says::Not(Why::Late)]),
        ];
        for from in &all {
            for to in &all {
                let (text, other) = (from.reading.text(), to.reading.text());
                for (at, c) in text.char_indices() {
                    let there = from.there(to, at);
                    let is_in = |flow: &Flow, at| flow.picture_at(at).is_some();
                    if is_in(from, at) {
                        assert!(is_in(to, there) || is_in(to, there - 1));
                    } else {
                        assert!(other[there..].starts_with(c), "{at} {c:?}");
                    }
                }
                assert_eq!(from.there(to, text.len()), other.len());
            }
        }
    }

    #[test]
    fn a_picture_that_is_written_there_itself_is_not_all_read() {
        let place = "x".repeat(PLACE);
        for (more, end) in [("", String::new()), ("字", "…（共 306 个字符）".into())] {
            let text = format!("![a](data:{place}{more})");
            let flow = flow_as(&text, &[Says::Not(Why::NotAllowed)]);
            let read = flow.reading.text();
            if more.is_empty() {
                assert!(read.len() < PLACE + 200, "{read}");
            } else {
                assert!(read.ends_with(&format!("{end}]")), "{read}");
            }
        }
    }

    #[test]
    fn a_picture_is_read_in_english_too() {
        lang::with(lang::Lang::En, || {
            let text = "a ![b c](d.png) ![](//f/g.png) ![h](i.png)";
            let says = [Says::Not(Why::NotFound), Says::Not(Why::Web), note("x")];
            let flow = flow_as(text, &says);
            let (not, web) = (Why::NotFound.text(), Why::Web.text());
            let is = format!(
                "a [Image: b c | {not} | d.png] [Image | {web} | //f/g.png] [Image: h | x]"
            );
            assert_eq!(flow.reading.text(), is);
            let named = [
                format!("b c | {not} | d.png"),
                format!("{web} | //f/g.png"),
                "h | x".into(),
            ];
            let names = flow.pictures.iter().map(|said| flow.text(&said.name));
            assert_eq!(names.collect::<Vec<_>>(), named);
            let hidden = flow.hidden().into_iter().map(|range| &is[range]);
            assert_eq!(hidden.collect::<Vec<_>>(), ["[Image: h | ", "]"]);
        });
    }
}
