//! What a Markdown file says, without how it is spelled. Two blocks are equal when they say the same.

use std::ops::Range;

/// Where something stands in the source. It is not part of what is said: every two are equal.
#[derive(Clone, Debug, Default)]
pub struct Span(pub Range<usize>);

impl PartialEq for Span {
    fn eq(&self, _: &Span) -> bool {
        true
    }
}

impl Eq for Span {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub kind: Kind,
    /// Whole lines, from after the marks of the blocks around it to the end of its last line.
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Paragraph(Vec<Inline>),
    Heading(u8, Vec<Inline>),
    Code {
        /// All that stands after the fence.
        info: String,
        text: String,
    },
    Quote(Vec<Block>),
    List(List),
    Table(Table),
    Rule,
    /// Source this program shows as it is: HTML, front matter, footnotes, link definitions.
    Raw(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct List {
    /// The first number of a numbered list.
    pub start: Option<u64>,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// A task, done or not.
    pub checked: Option<bool>,
    pub blocks: Vec<Block>,
    pub span: Span,
    /// The bullet or number alone.
    pub mark: Span,
    /// How many columns after the outer block's content this one's begins; as a span, since it is spelling too.
    pub indent: Span,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    None,
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub align: Vec<Align>,
    /// The first is the header.
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub cells: Vec<Vec<Inline>>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Inline {
    pub what: What,
    pub marks: Marks,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum What {
    /// `\n` is a line that ends in the source and goes on in the same paragraph.
    Text(String),
    Break,
    Image {
        src: String,
        alt: String,
        title: String,
    },
    /// Source shown as it is: an HTML tag, a formula, the number of a footnote.
    Raw(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Marks {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<Link>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Link {
    pub href: String,
    pub title: String,
}

impl Block {
    pub fn new(kind: Kind) -> Block {
        Block {
            kind,
            span: Span::default(),
        }
    }
}

impl Inline {
    pub fn text(text: impl Into<String>, marks: Marks) -> Inline {
        Inline {
            what: What::Text(text.into()),
            marks,
        }
    }
}

/// One spelling for what is the same in Markdown: runs of text joined, no spaces at the ends of lines, no empty
/// paragraphs. Both what is read and what is on the screen go through this before they are compared.
pub fn canon(blocks: Vec<Block>) -> Vec<Block> {
    let mut out = Vec::with_capacity(blocks.len());
    for mut block in blocks {
        block.kind = match block.kind {
            Kind::Paragraph(runs) => {
                let runs = lines(runs);
                if runs.is_empty() {
                    continue;
                }
                Kind::Paragraph(runs)
            }
            Kind::Heading(level, runs) => Kind::Heading(level, one_line(runs)),
            Kind::Quote(blocks) => Kind::Quote(canon(blocks)),
            Kind::List(list) => Kind::List(List {
                start: list.start,
                items: list
                    .items
                    .into_iter()
                    .map(|item| Item {
                        blocks: canon(item.blocks),
                        ..item
                    })
                    .collect(),
            }),
            Kind::Table(mut table) => {
                let wide = table.rows.first().map_or(0, |r| r.cells.len());
                table.align.resize(wide, Align::None);
                for row in &mut table.rows {
                    let cells = std::mem::take(&mut row.cells);
                    row.cells = cells.into_iter().map(one_line).collect();
                    row.cells.resize(wide, Vec::new());
                }
                Kind::Table(table)
            }
            Kind::Raw(text) => {
                let text = text.trim_end();
                if text.trim().is_empty() {
                    continue;
                }
                Kind::Raw(text.into())
            }
            Kind::Code { info, text } => Kind::Code {
                info: info.trim().into(),
                text,
            },
            Kind::Rule => Kind::Rule,
        };
        out.push(block);
    }
    out
}

/// A heading or a cell, which is one line in the source.
pub(super) fn one_line(runs: Vec<Inline>) -> Vec<Inline> {
    let runs = runs.into_iter().map(|mut run| {
        run.what = match run.what {
            What::Break => What::Raw("<br>".into()),
            What::Text(text) => What::Text(text.replace('\n', " ")),
            other => other,
        };
        run
    });
    lines(runs.collect())
}

fn blank(c: char) -> bool {
    c == ' ' || c == '\t'
}

pub(super) fn lines(runs: Vec<Inline>) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::with_capacity(runs.len());
    // Whether the line has nothing yet, so that a space here would be at its start.
    let mut fresh = true;
    for mut run in runs {
        if let What::Text(text) = &mut run.what {
            if run.marks.code {
                *text = text.replace('\n', " ");
            } else {
                let mut tidy = String::with_capacity(text.len());
                for c in text.chars() {
                    if blank(c) && fresh {
                        continue;
                    }
                    if c == '\n' {
                        tidy.truncate(tidy.trim_end_matches(blank).len());
                        if tidy.is_empty() {
                            trim_last(&mut out);
                        }
                        // An empty line would end the paragraph.
                        if fresh {
                            continue;
                        }
                    }
                    fresh = c == '\n';
                    tidy.push(c);
                }
                *text = tidy;
            }
            if text.is_empty() {
                continue;
            }
            if let Some(Inline {
                what: What::Text(before),
                marks,
            }) = out.last_mut()
            {
                if *marks == run.marks {
                    before.push_str(text);
                    fresh &= !run.marks.code;
                    continue;
                }
            }
            fresh &= !run.marks.code;
        } else if run.what == What::Break {
            // The mark of a break says nothing, and there is none before the first word.
            run.marks = Marks::default();
            trim_last(&mut out);
            if out.is_empty() {
                continue;
            }
            fresh = true;
        } else {
            fresh = false;
        }
        out.push(run);
    }
    loop {
        trim_last(&mut out);
        match out.last_mut() {
            Some(last) if last.what == What::Break => drop(out.pop()),
            Some(Inline {
                what: What::Text(text),
                marks,
            }) if !marks.code && text.ends_with('\n') => {
                text.pop();
                if text.is_empty() {
                    out.pop();
                }
            }
            _ => return out,
        }
    }
}

/// Takes the spaces off the end of what is there.
fn trim_last(out: &mut Vec<Inline>) {
    while let Some(Inline {
        what: What::Text(text),
        marks,
    }) = out.last_mut()
    {
        if marks.code {
            return;
        }
        text.truncate(text.trim_end_matches(blank).len());
        if !text.is_empty() {
            return;
        }
        out.pop();
    }
}
