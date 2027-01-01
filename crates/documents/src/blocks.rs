//! What documents of other kinds say, as the blocks Markdown has.

use lang::tr;
use std::cell::OnceCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::md::{
    only_addresses, Align, Block, Inline, Item, Kind, Link, List, Marks, Row, Table, What,
};
use crate::word::breaks::ideograph;
use crate::word::edit::{grid, merge, Merge};
use crate::word::model::{self, Within};
use crate::word::pack::Targets;
use crate::word::styles::{self, Look, Marker};
use crate::word::Editor;

fn paragraph(runs: Vec<Inline>) -> Block {
    Block::new(Kind::Paragraph(runs))
}

/// Whether nothing is between two lines that are put together: Chinese has no spaces.
pub fn close(before: Option<char>, after: Option<char>) -> bool {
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
        out.push(Inline::text(new, run.marks.clone()));
    }
    out
}

/// Without what is there for programs and not for a reader: the settings at the beginning, comments, and the addresses
/// of links, which the links have themselves.
pub fn shown(mut blocks: Vec<Block>) -> Vec<Block> {
    let settings = blocks.first().is_some_and(|b| match &b.kind {
        Kind::Raw(text) => text.trim().starts_with("---") || text.trim().starts_with("+++"),
        _ => false,
    });
    if settings {
        blocks.remove(0);
    }
    for_reader(&mut blocks);
    blocks
}

fn for_reader(blocks: &mut Vec<Block>) {
    blocks.retain_mut(|block| match &mut block.kind {
        Kind::Raw(text) => {
            if let Some(rest) = without_comments(text) {
                *text = rest;
            }
            !only_addresses(text)
        }
        Kind::Quote(inner) => {
            let had = !inner.is_empty();
            for_reader(inner);
            !(had && inner.is_empty())
        }
        Kind::List(list) => {
            let items = list.items.iter_mut();
            items.for_each(|i| for_reader(&mut i.blocks));
            true
        }
        Kind::Paragraph(runs) | Kind::Heading(_, runs) => says_more(runs),
        Kind::Table(table) => {
            for cell in table.rows.iter_mut().flat_map(|r| &mut r.cells) {
                says_more(cell);
            }
            true
        }
        Kind::Code { .. } | Kind::Rule => true,
    });
}

/// Takes the comments out of a paragraph. Whether it was more than these.
fn says_more(runs: &mut Vec<Inline>) -> bool {
    let had = runs.len();
    runs.retain(|r| match &r.what {
        What::Raw(text) => without_comments(text).is_none_or(|t| !t.is_empty()),
        _ => true,
    });
    let empty = |r: &Inline| match &r.what {
        What::Text(text) => text.trim().is_empty(),
        what => *what == What::Break,
    };
    runs.len() == had || !runs.iter().all(empty)
}

/// HTML without its comments, and without the lines that had nothing else. None when it has none.
fn without_comments(html: &str) -> Option<String> {
    if !html.trim_start().starts_with('<') {
        return None;
    }
    let (mut out, mut rest, mut had) = (String::new(), html, false);
    while let Some(at) = rest.find('<') {
        out += &rest[..at];
        rest = &rest[at..];
        if !rest.starts_with("<!--") {
            let (tag, after) = rest.split_at(tag_len(rest));
            out += tag;
            rest = after;
            continue;
        }
        had = true;
        // `<!-->` is a whole one. One that does not end goes on to the end of the text.
        rest = rest[2..].find("-->").map_or("", |end| &rest[2 + end + 3..]);
        if out.is_empty() || out.ends_with('\n') {
            rest = rest.strip_prefix('\n').unwrap_or(rest);
        }
    }
    had.then(|| out + rest)
}

/// How long the tag is that a text begins with, with what is only text to a browser in elements such as scripts.
fn tag_len(text: &str) -> usize {
    let mut all = text.char_indices().skip(1).peekable();
    if !all
        .peek()
        .is_some_and(|(_, c)| c.is_ascii_alphabetic() || *c == '/')
    {
        return 1;
    }
    let mut quote = None;
    let end = all.find(|&(_, c)| {
        match quote {
            Some(q) if q == c => quote = None,
            None if matches!(c, '"' | '\'') => quote = Some(c),
            _ => {}
        }
        quote.is_none() && c == '>'
    });
    // Without an end all the rest is in it, as in a browser.
    let Some((end, _)) = end else {
        return text.len();
    };
    let name = text[1..end].split(|c: char| c.is_ascii_whitespace() || c == '/');
    let name = name.map(str::to_ascii_lowercase).next().unwrap_or_default();
    if !matches!(&*name, "script" | "style" | "textarea" | "title") {
        return end + 1;
    }
    let closes = |at: &usize| {
        let after = &text.as_bytes()[*at + 2..];
        let name = name.as_bytes();
        after.len() >= name.len() && after[..name.len()].eq_ignore_ascii_case(name)
    };
    let mut ends = text[end..].match_indices("</").map(|(at, _)| end + at);
    ends.find(closes).unwrap_or(text.len())
}

/// Calls `change` with the address of every picture. One it says no to becomes its words.
pub fn pictures(blocks: &mut [Block], change: &mut dyn FnMut(&mut String) -> bool) {
    fn runs(runs: &mut [Inline], change: &mut dyn FnMut(&mut String) -> bool) {
        for run in runs {
            if let What::Image { src, alt, .. } = &mut run.what {
                if !change(src) {
                    let words = if alt.is_empty() {
                        tr!("图片", "Image")
                    } else {
                        alt
                    };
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
        runs.push(Inline::text(line, Marks::default()));
    }
    out
}

struct Reader<'a> {
    editor: &'a Editor,
    targets: OnceCell<Targets<'a>>,
    markers: HashMap<Vec<usize>, Marker>,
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
        targets: OnceCell::new(),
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
        // One that shows nothing before its words is a paragraph as others are.
        let marker = self.markers.get(path).filter(|m| !m.text.is_empty());
        if let (Some((_, level)), Some(marker)) = (set.list, marker) {
            let number = marker.number.map(|n| n.max(0) as u64);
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
                // A place in the same document has no name in the other file.
                Within::Link { rel: Some(id), .. } => {
                    self.targets.get_or_init(|| self.editor.targets()).get(id)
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
                    // A new page or column is a new line where there are no pages, unless there is one already.
                    match out.last() {
                        None => continue,
                        Some(r) if r.what == What::Break => continue,
                        Some(_) => What::Break,
                    }
                }
                model::What::Break(_) => What::Break,
                model::What::Object(object) => match &object.picture {
                    Some(picture) => What::Image {
                        src: picture.rel.clone(),
                        alt: tr!("图片", "Image").into(),
                        title: String::new(),
                    },
                    None => What::Text(object.label.to_string()),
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
pub fn one(blocks: &[Block]) -> Vec<Inline> {
    let end = Inline {
        what: What::Break,
        marks: Marks::default(),
    };
    lines(blocks).join(&end)
}

/// What blocks say, with the marks of lists before their items. None of the lines is empty but those in code.
fn lines(blocks: &[Block]) -> Vec<Vec<Inline>> {
    let plain = |words: &str| Inline::text(words, Marks::default());
    let mut out: Vec<Vec<Inline>> = Vec::new();
    for block in blocks {
        match &block.kind {
            Kind::Paragraph(runs) | Kind::Heading(_, runs) if runs.is_empty() => {}
            Kind::Paragraph(runs) | Kind::Heading(_, runs) => out.push(runs.clone()),
            Kind::Rule => {}
            Kind::Code { text, .. } => {
                let code = Marks {
                    code: true,
                    ..Default::default()
                };
                let line = |l: &str| match l.trim() {
                    "" => vec![],
                    _ => vec![Inline::text(l, code.clone())],
                };
                out.extend(text.trim_matches('\n').lines().map(line));
            }
            Kind::Raw(text) => {
                let lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
                out.extend(lines.map(|l| vec![plain(l)]));
            }
            Kind::Quote(inner) => out.extend(lines(inner)),
            Kind::List(list) => {
                for (n, item) in list.items.iter().enumerate() {
                    let mark = match list.start {
                        Some(start) => format!("{}. ", start.saturating_add(n as u64)),
                        None => "- ".into(),
                    };
                    let mut all = lines(&item.blocks);
                    match all.first_mut() {
                        Some(first) => first.insert(0, plain(&mark)),
                        None => all.push(vec![plain(mark.trim_end())]),
                    }
                    out.extend(all);
                }
            }
            Kind::Table(table) => {
                for row in &table.rows {
                    if row.cells.iter().all(Vec::is_empty) {
                        continue;
                    }
                    let mut line = row.cells.join(&plain("\t"));
                    for run in &mut line {
                        if run.what == What::Break {
                            *run = plain(" ");
                        }
                    }
                    out.push(line);
                }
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
