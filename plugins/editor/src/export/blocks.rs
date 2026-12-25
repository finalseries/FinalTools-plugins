//! What documents of other kinds say, as the blocks Markdown has.

use std::collections::HashMap;
use std::rc::Rc;

use crate::md::{Align, Block, Inline, Item, Kind, Link, List, Marks, Row, Table, What};
use crate::pdf::Written;
use crate::word::breaks::ideograph;
use crate::word::edit::{grid, merge, Merge};
use crate::word::model::{self, Within};
use crate::word::styles::{self, Look};
use crate::word::Editor;

fn text(text: impl Into<String>, marks: Marks) -> Inline {
    Inline::text(text, marks)
}

fn paragraph(runs: Vec<Inline>) -> Block {
    Block::new(Kind::Paragraph(runs))
}

/// Whether nothing is between two lines that are put together: Chinese has no spaces.
fn close(before: Option<char>, after: Option<char>) -> bool {
    let wide = |c: char| ideograph(c) || matches!(c as u32, 0x3000..=0x30FF | 0xFF00..=0xFFEF);
    matches!((before, after), (Some(a), Some(b)) if wide(a) && wide(b))
}

/// The runs of a paragraph with its lines of the source put together.
pub fn flat(runs: &[Inline]) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::with_capacity(runs.len());
    let mut last = None;
    for (i, run) in runs.iter().enumerate() {
        let What::Text(old) = &run.what else {
            last = None;
            out.push(run.clone());
            continue;
        };
        let mut new = String::with_capacity(old.len());
        let mut rest = old.chars().peekable();
        while let Some(c) = rest.next() {
            if c != '\n' {
                last = Some(c);
                new.push(c);
                continue;
            }
            let after = rest
                .peek()
                .copied()
                .or_else(|| match &runs.get(i + 1)?.what {
                    What::Text(text) => text.chars().next(),
                    _ => None,
                });
            if !close(last, after) {
                new.push(' ');
            }
        }
        out.push(text(new, run.marks.clone()));
    }
    out
}

/// Without what is there for programs and not for a reader: the settings at the beginning, comments, and the addresses
/// of links, which the links have themselves.
pub fn shown(blocks: Vec<Block>) -> Vec<Block> {
    let mut first = true;
    let reader = |block: &Block| {
        let first = std::mem::take(&mut first);
        let Kind::Raw(text) = &block.kind else {
            return true;
        };
        let text = text.trim();
        let settings = first && (text.starts_with("---") || text.starts_with("+++"));
        let comment = text.starts_with("<!--") && text.find("-->") == Some(text.len().max(3) - 3);
        let address = |l: &str| {
            let l = l.trim_start();
            l.starts_with('[') && !l.starts_with("[^") && l.contains("]:")
        };
        !(settings || comment || text.lines().all(address))
    };
    let mut reader = reader;
    blocks.into_iter().filter(|b| reader(b)).collect()
}

/// Calls `change` with the address of every picture. One it says no to becomes its words.
pub fn pictures(blocks: &mut [Block], change: &mut dyn FnMut(&mut String) -> bool) {
    fn runs(runs: &mut [Inline], change: &mut dyn FnMut(&mut String) -> bool) {
        for run in runs {
            if let What::Image { src, alt, .. } = &mut run.what {
                if !change(src) {
                    let words = if alt.is_empty() { "图片" } else { alt };
                    run.what = What::Text(format!("[{words}]"));
                }
            }
        }
    }
    for block in blocks {
        match &mut block.kind {
            Kind::Paragraph(all) | Kind::Heading(_, all) => runs(all, change),
            Kind::Table(table) => {
                let cells = table.rows.iter_mut().flat_map(|r| &mut r.cells);
                cells.for_each(|c| runs(c, change));
            }
            Kind::Quote(inner) => pictures(inner, change),
            Kind::List(list) => {
                for item in &mut list.items {
                    pictures(&mut item.blocks, change);
                }
            }
            Kind::Code { .. } | Kind::Rule | Kind::Raw(_) => {}
        }
    }
}

/// A plain text: empty lines part its paragraphs, whose lines stay lines.
pub fn of_text(whole: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut runs: Vec<Inline> = Vec::new();
    for line in whole.lines().chain([""]) {
        if line.trim().is_empty() {
            if !runs.is_empty() {
                out.push(paragraph(std::mem::take(&mut runs)));
            }
            continue;
        }
        if !runs.is_empty() {
            let (what, marks) = (What::Break, Marks::default());
            runs.push(Inline { what, marks });
        }
        runs.push(text(line, Marks::default()));
    }
    out
}

/// The lines of the pages of a PDF. One that goes to the right edge goes on in the next.
pub fn of_pages(pages: &[Vec<Written>]) -> Vec<Block> {
    let mut out: Vec<String> = Vec::new();
    let mut open: Option<&Written> = None;
    for lines in pages {
        let right = lines.iter().map(|l| l.area.x1).fold(0., f64::max);
        for line in lines {
            let on = open.take().is_some_and(|l| {
                let near = line.area.y0 > l.area.y0 && line.area.y0 - l.area.y1 < 0.9 * l.size;
                // Or it is the next page, which begins above.
                let near = near || line.area.y1 < l.area.y0;
                near && (l.size - line.size).abs() < 0.1 * l.size
                    && line.area.x0 < l.area.x0 + l.size
            });
            match out.last_mut().filter(|_| on) {
                Some(last) => {
                    let (a, b) = (last.chars().next_back(), line.text.chars().next());
                    if !close(a, b) {
                        last.push(' ');
                    }
                    *last += &line.text;
                }
                None => out.push(line.text.clone()),
            }
            open = (line.area.x1 > right - 2.5 * line.size).then_some(line);
        }
    }
    let say = |line: String| paragraph(vec![text(line, Marks::default())]);
    out.into_iter().map(say).collect()
}

struct Reader<'a> {
    editor: &'a Editor,
    markers: HashMap<Vec<usize>, String>,
}

/// One paragraph of a list, before it is known which others are in it.
struct Listed {
    level: usize,
    /// None is a dot.
    number: Option<u64>,
    runs: Vec<Inline>,
}

pub fn of_word(editor: &Editor) -> Vec<Block> {
    let reader = Reader {
        editor,
        markers: styles::markers(editor.blocks(), editor.styles(), editor.lists()),
    };
    reader.blocks(editor.blocks(), &mut Vec::new())
}

/// Fonts whose letters are all as wide: what is written in them is code.
fn mono(look: &Look) -> bool {
    let name = look.latin.to_ascii_lowercase();
    ["consolas", "courier", "mono", "menlo", "lucida console"]
        .iter()
        .any(|m| name.contains(m))
}

impl Reader<'_> {
    fn blocks(&self, blocks: &[Rc<model::Block>], path: &mut Vec<usize>) -> Vec<Block> {
        let mut out: Vec<Block> = Vec::new();
        let mut listed: Vec<Listed> = Vec::new();
        for (i, block) in blocks.iter().enumerate() {
            path.push(i);
            let new = match &**block {
                model::Block::Par(par) => {
                    let one = self.par(par, path);
                    match one {
                        Ok(Some(block)) => vec![block],
                        Ok(None) => vec![],
                        Err(item) => {
                            listed.push(item);
                            path.pop();
                            continue;
                        }
                    }
                }
                model::Block::Table(table) => vec![self.table(table, path)],
                model::Block::Held(held) => self.blocks(&held.blocks, path),
                model::Block::Raw(_) => vec![],
            };
            path.pop();
            out.extend(lists(std::mem::take(&mut listed)));
            for block in new {
                // The lines of code are a paragraph each.
                match (&block.kind, out.last_mut().map(|b| &mut b.kind)) {
                    (Kind::Code { text, .. }, Some(Kind::Code { text: before, .. })) => {
                        before.push('\n');
                        *before += text;
                    }
                    _ => out.push(block),
                }
            }
        }
        out.extend(lists(listed));
        out
    }

    /// A paragraph that is in a list is the error.
    fn par(&self, par: &model::Par, path: &[usize]) -> Result<Option<Block>, Listed> {
        let (styles, lists) = (self.editor.styles(), self.editor.lists());
        let set = styles.set(&par.props, &[], lists);
        let name = set.style.as_deref().and_then(|id| styles.get(id));
        let name = name.map_or(String::new(), |s| s.name.to_lowercase());
        let level = match &*name {
            "title" => Some(1),
            name => name.strip_prefix("heading ").and_then(|n| n.parse().ok()),
        };
        let level = level.map(|n: u8| n.clamp(1, 6));
        let runs = self.runs(par, level.is_some());
        let empty = |r: &Inline| matches!(&r.what, What::Text(t) if t.trim().is_empty());
        if runs.iter().all(empty) {
            let line = set.bottom.is_some() || set.top.is_some();
            return Ok(line.then(|| Block::new(Kind::Rule)));
        }
        if let Some(level) = level {
            return Ok(Some(Block::new(Kind::Heading(level, runs))));
        }
        if let (Some((_, level)), Some(marker)) = (set.list, self.markers.get(path)) {
            let digits: String = marker.chars().filter(char::is_ascii_digit).collect();
            let bullet = !marker.chars().any(char::is_alphanumeric);
            let number = (!bullet).then(|| digits.parse().unwrap_or(1));
            return Err(Listed {
                level,
                number,
                runs,
            });
        }
        let code = |r: &Inline| r.marks.code || matches!(r.what, What::Break) || empty(r);
        let bare = |r: &Inline| !matches!(r.what, What::Image { .. }) && r.marks.link.is_none();
        if runs.iter().all(|r| code(r) && bare(r)) {
            let mut text = String::new();
            for run in &runs {
                match &run.what {
                    What::Text(t) => text += t,
                    _ => text.push('\n'),
                }
            }
            let info = String::new();
            return Ok(Some(Block::new(Kind::Code { info, text })));
        }
        let block = paragraph(runs);
        Ok(Some(match &*name {
            "quote" | "intense quote" => Block::new(Kind::Quote(vec![block])),
            _ => block,
        }))
    }

    /// `plain` is without what the style of a heading already is.
    fn runs(&self, par: &model::Par, plain: bool) -> Vec<Inline> {
        let styles = self.editor.styles();
        let base = styles.base(&par.props, &[]);
        let mut out: Vec<Inline> = Vec::new();
        for item in &par.items {
            let look = styles.look(&base, &item.look);
            if look.hidden || item.what.len() == 0 {
                continue;
            }
            let link = item.within.iter().find_map(|w| match &w.kind {
                Within::Link { rel, anchor } => {
                    let to = rel.as_ref().and_then(|r| self.editor.address(r));
                    // A place in the same document has no name in the other file.
                    to.filter(|_| anchor.as_ref().is_none_or(|a| a.is_empty()) || rel.is_some())
                }
                _ => None,
            });
            let marks = Marks {
                bold: look.bold && !(plain && base.bold),
                italic: look.italic && !(plain && base.italic),
                strike: look.strike,
                code: mono(&look),
                link: link.map(|href| Link {
                    href,
                    title: String::new(),
                }),
            };
            let what = match &item.what {
                model::What::Text(text) if look.caps => What::Text(text.to_uppercase()),
                model::What::Text(text) => What::Text(text.clone()),
                model::What::Tab => What::Text("\t".into()),
                model::What::Break(e) if e.attr("w:type").is_some_and(|t| t != "textWrapping") => {
                    continue
                }
                model::What::Break(_) => What::Break,
                model::What::Object(object) => match &object.picture {
                    Some(picture) => What::Image {
                        src: picture.rel.clone(),
                        alt: "图片".into(),
                        title: String::new(),
                    },
                    None => What::Text(object.label.clone()),
                },
                model::What::Mark(_) => continue,
            };
            match (&what, out.last_mut()) {
                (What::Text(new), Some(last)) if last.marks == marks => {
                    if let What::Text(old) = &mut last.what {
                        *old += new;
                        continue;
                    }
                }
                _ => {}
            }
            out.push(Inline { what, marks });
        }
        // At the edges of a paragraph they mean nothing, and Markdown cannot say them.
        while matches!(out.last(), Some(r) if r.what == What::Break) {
            out.pop();
        }
        out
    }

    fn table(&self, table: &model::Table, path: &mut Vec<usize>) -> Block {
        let spans = grid(table);
        let wide = spans.iter().flatten().map(|s| s.0 + s.1).max().unwrap_or(0);
        let mut rows = Vec::new();
        for (r, (row, spans)) in table.rows.iter().zip(&spans).enumerate() {
            let mut cells = vec![Vec::new(); wide];
            for (c, (cell, &(at, _))) in row.cells.iter().zip(spans).enumerate() {
                if merge(cell) == Merge::On && r > 0 {
                    continue;
                }
                path.extend([r, c]);
                let blocks = self.blocks(&cell.blocks, path);
                path.truncate(path.len() - 2);
                cells[at] = one(&blocks);
            }
            let span = Default::default();
            rows.push(Row { cells, span });
        }
        // The first row is bold in Markdown anyway.
        if let Some(first) = rows.first_mut() {
            let words = |r: &&mut Inline| !matches!(r.what, What::Break);
            let mut runs: Vec<_> = first.cells.iter_mut().flatten().filter(words).collect();
            if runs.iter().all(|r| r.marks.bold) {
                runs.iter_mut().for_each(|r| r.marks.bold = false);
            }
        }
        let align = vec![Align::None; wide];
        Block::new(Kind::Table(Table { align, rows }))
    }
}

/// All that a cell says in one paragraph: that is what a cell has in Markdown.
fn one(blocks: &[Block]) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::new();
    let mut add = |runs: Vec<Inline>| {
        if !out.is_empty() && !runs.is_empty() {
            let (what, marks) = (What::Break, Marks::default());
            out.push(Inline { what, marks });
        }
        out.extend(runs);
    };
    for block in blocks {
        match &block.kind {
            Kind::Paragraph(runs) | Kind::Heading(_, runs) => add(runs.clone()),
            Kind::Rule => {}
            _ => {
                let all = super::plain::make(std::slice::from_ref(block));
                let lines = all.lines().filter(|l| !l.trim().is_empty());
                lines.for_each(|l| add(vec![text(l.trim(), Marks::default())]));
            }
        }
    }
    out
}

/// Puts paragraphs of lists into the lists they are of.
fn lists(all: Vec<Listed>) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut rest = all.into_iter().peekable();
    while let Some(first) = rest.next() {
        let level = first.level;
        let mut blocks = vec![paragraph(first.runs)];
        let mut below = Vec::new();
        while let Some(next) = rest.next_if(|l| l.level > level) {
            below.push(next);
        }
        blocks.extend(lists(below));
        let item = Item {
            checked: None,
            blocks,
            span: Default::default(),
            mark: Default::default(),
            indent: Default::default(),
        };
        if let Some(Kind::List(list)) = out.last_mut().map(|b| &mut b.kind) {
            let next = list.start.map(|s| s + list.items.len() as u64);
            if next == first.number {
                list.items.push(item);
                continue;
            }
        }
        out.push(Block::new(Kind::List(List {
            start: first.number,
            items: vec![item],
        })));
    }
    out
}
