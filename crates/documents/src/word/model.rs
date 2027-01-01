//! The document of a Word file: paragraphs and tables that can be edited, and the rest as it is.
//!
//! Everything is held by [`Rc`], so a copy of the document costs nothing: undo keeps whole documents, and what two of
//! them have in common is the same block. A block that was not changed keeps the bytes it was read from.

use lang::{trf, Spoken, Text};
use std::rc::Rc;

use super::xml::{self, El, Node};

pub type Blocks = Vec<Rc<Block>>;

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Par(Par),
    Table(Table),
    /// A content control around whole paragraphs, such as a table of contents.
    Held(Held),
    /// Not understood. It stays where it is.
    Raw(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Par {
    /// The bytes it was read from, while it is as it was.
    pub src: Option<Rc<str>>,
    pub attrs: Vec<(String, String)>,
    /// `w:pPr`.
    pub props: Rc<El>,
    pub items: Vec<Item>,
}

/// A piece of a paragraph.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub what: What,
    /// `w:rPr`. Pieces that were in one run have the same.
    pub look: Rc<El>,
    /// The elements around the run, the outermost first: links, tracked changes, content controls.
    pub within: Vec<Rc<Wrap>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Text(String),
    Tab,
    /// A `w:br`.
    Break(El),
    /// A picture, an equation, a note: one place in the text.
    Object(Rc<Object>),
    /// Of no width, and the caret goes past it: a bookmark, a part of a field, text that is marked as deleted.
    Mark(Rc<Mark>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub xml: String,
    /// Whether it is inside a run.
    pub run: bool,
    pub kind: Pair,
}

/// Marks that belong together stay or go together.
#[derive(Clone, Debug, PartialEq)]
pub enum Pair {
    /// Where one was laid out or spell-checked. It may go.
    None,
    /// Stays: it has something in it that is not shown.
    Keep,
    /// Begins a range, by its kind and number.
    Begin(String),
    End(String),
    FieldBegin,
    FieldPart,
    /// What a field shows begins here.
    FieldShows,
    FieldEnd,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Object {
    pub xml: String,
    /// Whether it is inside a run.
    pub run: bool,
    /// What it is and all it says, in words, for what cannot be drawn.
    pub label: Spoken,
    pub picture: Option<Picture>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    /// The relation that leads to the file.
    pub rel: String,
    /// In EMU, 914400 to an inch.
    pub size: (i64, i64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Wrap {
    /// Its tag, and for a content control what comes before and after the content.
    pub open: String,
    pub close: String,
    pub kind: Within,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Within {
    Link {
        rel: Option<String>,
        anchor: Option<String>,
    },
    /// Text somebody added with changes tracked.
    Added,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub src: Option<Rc<str>>,
    pub open: String,
    pub close: String,
    pub blocks: Blocks,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub src: Option<Rc<str>>,
    pub attrs: Vec<(String, String)>,
    /// `w:tblPr` and `w:tblGrid`.
    pub props: Rc<El>,
    pub grid: Rc<El>,
    pub rows: Vec<Rc<Row>>,
    /// What stands after the last row.
    pub tail: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub src: Option<Rc<str>>,
    /// Bookmarks and the like that stand before it.
    pub lead: String,
    pub attrs: Vec<(String, String)>,
    /// `w:tblPrEx` and `w:trPr`.
    pub props: Vec<El>,
    pub cells: Vec<Rc<Cell>>,
    pub tail: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    pub src: Option<Rc<str>>,
    pub lead: String,
    pub attrs: Vec<(String, String)>,
    /// `w:tcPr`.
    pub props: Rc<El>,
    pub blocks: Blocks,
}

/// A whole `word/document.xml`.
#[derive(Clone, Debug)]
pub struct Tree {
    /// To the end of `<w:body>`.
    pub head: Rc<str>,
    pub blocks: Rc<Blocks>,
    /// From the last `w:sectPr`, which is about the page.
    pub tail: Rc<str>,
    /// That `w:sectPr`.
    pub page: Rc<El>,
}

impl What {
    /// How many places it takes: characters, or one for a thing.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        match self {
            What::Text(text) => text.chars().count(),
            What::Mark(_) => 0,
            _ => 1,
        }
    }
}

impl Par {
    pub fn new(props: Rc<El>) -> Par {
        Par {
            props,
            ..Default::default()
        }
    }

    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.items.iter().map(|i| i.what.len()).sum()
    }

    /// The words, with a stand-in for every other place.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for item in &self.items {
            match &item.what {
                What::Text(text) => out.push_str(text),
                What::Tab => out.push('\t'),
                What::Break(_) => out.push('\n'),
                What::Object(_) => out.push('\u{FFFC}'),
                What::Mark(_) => {}
            }
        }
        out
    }

    /// The end of a section: page size and columns of what comes before it.
    pub fn section(&self) -> Option<&El> {
        self.props.find("w:sectPr")
    }
}

fn read_par(el: &El, src: &str) -> Par {
    let mut par = Par {
        src: Some(src.into()),
        attrs: el.attrs.clone(),
        props: Rc::new(
            el.find("w:pPr")
                .cloned()
                .unwrap_or_else(|| El::new("w:pPr")),
        ),
        items: Vec::new(),
    };
    inline(&el.kids, &mut Vec::new(), &mut par.items);
    par
}

/// What may stand in a paragraph.
fn inline(kids: &[Node], within: &mut Vec<Rc<Wrap>>, out: &mut Vec<Item>) {
    let nothing = Rc::new(El::new("w:rPr"));
    for kid in kids {
        let Node::El(e) = kid else { continue };
        let mark = |kind| {
            What::Mark(Rc::new(Mark {
                xml: e.xml(),
                run: false,
                kind,
            }))
        };
        let id = |name: &str| format!("{name}{}", e.attr("w:id").unwrap_or_default());
        let what = match &*e.name {
            "w:pPr" => continue,
            "w:r" => {
                run(e, within, out);
                continue;
            }
            "w:hyperlink" | "w:ins" | "w:moveTo" | "w:smartTag" | "w:customXml" | "w:fldSimple"
            | "w:sdt" | "w:dir" | "w:bdo" => {
                let (wrap, inside) = wrap(e);
                if inside.is_empty() {
                    mark(Pair::Keep)
                } else {
                    let before = out.len();
                    within.push(Rc::new(wrap));
                    inline(inside, within, out);
                    within.pop();
                    if out.len() > before {
                        continue;
                    }
                    // Nothing in it is shown, and its settings stay.
                    mark(Pair::Keep)
                }
            }
            "w:proofErr" => mark(Pair::None),
            "m:oMath" | "m:oMathPara" => {
                let mut text = String::new();
                e.all_text(&["m:t"], &mut text);
                What::Object(Rc::new(Object {
                    xml: e.xml(),
                    run: false,
                    label: label(Text::new("公式", "Equation"), &text),
                    picture: None,
                }))
            }
            name => match name
                .strip_suffix("RangeStart")
                .or(name.strip_suffix("Start"))
            {
                Some(kind) => mark(Pair::Begin(id(kind))),
                None => match name.strip_suffix("RangeEnd").or(name.strip_suffix("End")) {
                    Some(kind) => mark(Pair::End(id(kind))),
                    None => mark(Pair::Keep),
                },
            },
        };
        out.push(Item {
            what,
            look: nothing.clone(),
            within: within.clone(),
        });
    }
}

/// The tags of an element around runs, and what is in it.
fn wrap(e: &El) -> (Wrap, &[Node]) {
    let (mut open, mut close) = (String::new(), String::new());
    e.open(&mut open, false);
    e.close(&mut close);
    let kind = match &*e.name {
        "w:hyperlink" => Within::Link {
            rel: e.attr("r:id"),
            anchor: e.attr("w:anchor"),
        },
        "w:ins" | "w:moveTo" => Within::Added,
        _ => Within::Other,
    };
    let mut inside = &e.kids[..];
    if e.name == "w:sdt" {
        // Its settings come first, then one element with the content.
        let is = |k: &Node| matches!(k, Node::El(e) if e.name == "w:sdtContent");
        let Some(at) = e.kids.iter().position(is) else {
            return (Wrap { open, close, kind }, &[]);
        };
        for (n, kid) in e.kids.iter().enumerate() {
            let side = if n < at { &mut open } else { &mut close };
            match kid {
                Node::El(content) if n == at => {
                    content.open(&mut open, false);
                    // The closing tags come in the order the elements end.
                    close = format!("</{}>", content.name);
                    inside = &content.kids;
                }
                Node::El(other) => other.write(side),
                Node::Raw(raw) => side.push_str(raw),
            }
        }
        e.close(&mut close);
    } else {
        // Settings of a smart tag, of custom XML or of a field.
        let settings =
            |e: &El| e.name.ends_with("Pr") && e.name != "w:pPr" || e.name == "w:fldData";
        while let Some((first, rest)) = inside.split_first() {
            match first {
                Node::El(e) if settings(e) => e.write(&mut open),
                Node::Raw(raw) if raw.trim().is_empty() => {}
                _ => break,
            }
            inside = rest;
        }
    }
    (Wrap { open, close, kind }, inside)
}

fn label(kind: Text, text: &str) -> Spoken {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return kind.into();
    }
    Spoken::of(|| trf!("{kind}：{text}", "{kind}: {text}"))
}

impl Object {
    /// The label as it is shown among the words: only how it begins.
    pub fn short(&self) -> String {
        // Once: between two looks at it the language may be another.
        let label: &str = &self.label;
        // One language: what `label` puts after the kind, in either.
        let rest = label
            .split_once(['：', ':'])
            .map(|(_, rest)| rest.trim_start());
        let begins = rest.map_or(0, |rest| label.len() - rest.len());
        match label[begins..].char_indices().nth(24) {
            Some((end, _)) => format!("{}…", &label[..begins + end]),
            None => label.into(),
        }
    }
}

fn run(e: &El, within: &[Rc<Wrap>], out: &mut Vec<Item>) {
    let look = e.find("w:rPr").cloned().unwrap_or(El::new("w:rPr"));
    let look = Rc::new(look);
    for kid in e.els() {
        let mark = |kind| {
            What::Mark(Rc::new(Mark {
                xml: kid.xml(),
                run: true,
                kind,
            }))
        };
        let object = |label: Spoken, picture| {
            What::Object(Rc::new(Object {
                xml: kid.xml(),
                run: true,
                label,
                picture,
            }))
        };
        let what = match &*kid.name {
            "w:rPr" => continue,
            "w:t" => {
                let text = kid.text();
                if text.is_empty() {
                    continue;
                }
                // Line ends in the file are spaces to Word.
                What::Text(text.replace("\r\n", " ").replace(['\r', '\n', '\t'], " "))
            }
            "w:tab" => What::Tab,
            "w:br" | "w:cr" => What::Break(kid.clone()),
            "w:noBreakHyphen" => object(Text::same("-").into(), None),
            "w:lastRenderedPageBreak" => mark(Pair::None),
            "w:softHyphen" | "w:delText" | "w:delInstrText" | "w:annotationRef" => mark(Pair::Keep),
            "w:instrText" => mark(Pair::FieldPart),
            "w:fldChar" => mark(match kid.attr("w:fldCharType").as_deref() {
                Some("begin") => Pair::FieldBegin,
                Some("separate") => Pair::FieldShows,
                Some("end") => Pair::FieldEnd,
                _ => Pair::Keep,
            }),
            "w:footnoteReference" | "w:endnoteReference" => {
                object(Text::new("[注]", "[Note]").into(), None)
            }
            "w:footnoteRef" | "w:endnoteRef" => object(Text::new("[注]", "[Note]").into(), None),
            "w:commentReference" => {
                let id = kid.attr("w:id").unwrap_or_default();
                // It goes with the range it is about.
                mark(Pair::End(format!("w:commentReference{id}")))
            }
            "w:sym" => object(Spoken::of(|| symbol(kid)), None),
            "w:drawing" | "w:pict" | "w:object" | "mc:AlternateContent" => {
                let picture = picture(kid);
                let mut text = String::new();
                // The second of two choices says the same again.
                let first = kid.find("mc:Choice").unwrap_or(kid);
                first.all_text(&["w:t", "a:t"], &mut text);
                let kind = if first.deep("wps:txbx").is_some() || first.deep("v:textbox").is_some()
                {
                    Text::new("文本框", "Text Box")
                } else if first.deep("c:chart").is_some() {
                    Text::new("图表", "Chart")
                } else if first.deep("dgm:relIds").is_some() {
                    Text::same("SmartArt")
                } else if kid.name == "w:object" {
                    Text::new("嵌入的对象", "Embedded object")
                } else if picture.is_some() {
                    Text::new("图片", "Image")
                } else {
                    Text::new("图形", "Shape")
                };
                object(label(kind, &text), picture)
            }
            "w:ptab" => object(Text::same("\u{3000}").into(), None),
            "w:pgNum" | "w:dayLong" | "w:dayShort" | "w:monthLong" | "w:monthShort"
            | "w:yearLong" | "w:yearShort" => object(Text::new("[域]", "[Field]").into(), None),
            _ => mark(Pair::Keep),
        };
        out.push(Item {
            what,
            look: look.clone(),
            within: within.to_vec(),
        });
    }
}

/// A character of a font of symbols, as near as other fonts have it.
fn symbol(e: &El) -> String {
    let code = e
        .attr("w:char")
        .and_then(|c| u32::from_str_radix(&c, 16).ok());
    let font = e.attr("w:font").unwrap_or_default();
    code.and_then(|c| glyph(&font, c)).unwrap_or('□').into()
}

/// Bullets and boxes of the fonts of symbols Word uses, as other fonts have them.
pub fn glyph(font: &str, code: u32) -> Option<char> {
    let low = if (0xF000..0xF100).contains(&code) {
        code - 0xF000
    } else {
        code
    };
    let font = font.to_ascii_lowercase();
    let found = if font.starts_with("wingdings 2") {
        match low {
            0x52 => '☑',
            0x51 | 0x54 => '☒',
            0xA3 | 0x2A => '☐',
            0x50 => '✓',
            0x4F => '✗',
            _ => return None,
        }
    } else if font.starts_with("wingdings") {
        match low {
            0x6C => '●',
            0x6D => '❍',
            0x6E => '■',
            0x6F | 0xA8 | 0x71 => '□',
            0x75 => '◆',
            0x76 => '❖',
            0x9F => '•',
            0xA7 => '▪',
            0xD8 => '➢',
            0xE0 => '→',
            0xDF => '←',
            0xE8 => '➔',
            0xFC => '✓',
            0xFB => '✗',
            0xFD | 0x78 => '☒',
            0xFE => '☑',
            0x4A => '☺',
            _ => return None,
        }
    } else if font.starts_with("symbol") {
        match low {
            0xB7 => '•',
            0xA8 => '♦',
            0xB0 => '°',
            0xB1 => '±',
            0xB4 => '×',
            0xB8 => '÷',
            0xA3 => '≤',
            0xB3 => '≥',
            0xB9 => '≠',
            0xAE => '→',
            0x61 => 'α',
            0x62 => 'β',
            0x6D => 'μ',
            0x70 => 'π',
            0x57 => 'Ω',
            0x44 => 'Δ',
            _ => return None,
        }
    } else {
        return char::from_u32(code).filter(|c| !('\u{E000}'..='\u{F8FF}').contains(c));
    };
    Some(found)
}

fn picture(e: &El) -> Option<Picture> {
    let rel = e.deep("a:blip").and_then(|b| b.attr("r:embed"));
    if let Some(rel) = rel {
        let extent = e.deep("wp:extent")?;
        let side = |name| extent.number(name).map(i64::from);
        return Some(Picture {
            rel,
            size: (side("cx")?, side("cy")?),
        });
    }
    // The older way to write it.
    let rel = e.deep("v:imagedata")?.attr("r:id")?;
    let style = e.deep("v:shape")?.attr("style")?;
    let side = |name: &str| {
        let value = style
            .split(';')
            .find_map(|s| s.trim().strip_prefix(name)?.strip_prefix(':'))?;
        let number = value.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        let unit = match &value[number.len()..] {
            "in" => 914400.,
            "px" => 9525.,
            "cm" => 360000.,
            "mm" => 36000.,
            _ => 12700.,
        };
        Some((number.trim().parse::<f64>().ok()?.clamp(0., 5000.) * unit) as i64)
    };
    Some(Picture {
        rel,
        size: (side("width")?, side("height")?),
    })
}

fn read_table(e: &El, src: &str) -> Option<Table> {
    let mut table = Table {
        src: Some(src.into()),
        attrs: e.attrs.clone(),
        props: Rc::new(El::new("w:tblPr")),
        grid: Rc::new(El::new("w:tblGrid")),
        ..Default::default()
    };
    let mut lead = String::new();
    for kid in e.els() {
        match &*kid.name {
            "w:tblPr" => table.props = Rc::new(kid.clone()),
            "w:tblGrid" => table.grid = Rc::new(kid.clone()),
            _ => read_rows(kid, &mut table.rows, &mut lead)?,
        }
    }
    table.tail = lead;
    (!table.rows.is_empty()).then_some(table)
}

/// The rows an element of a table is or has in it. The tags of a content control around some of them stand between the
/// rows, as bookmarks do.
fn read_rows(kid: &El, rows: &mut Vec<Rc<Row>>, lead: &mut String) -> Option<()> {
    match &*kid.name {
        "w:tr" => rows.push(Rc::new(read_row(kid, std::mem::take(lead))?)),
        "w:sdt" | "w:customXml" => {
            let (wrap, inside) = wrap(kid);
            lead.push_str(&wrap.open);
            for kid in inside {
                match kid {
                    Node::El(kid) => read_rows(kid, rows, lead)?,
                    Node::Raw(raw) => lead.push_str(raw),
                }
            }
            lead.push_str(&wrap.close);
        }
        _ => kid.write(lead),
    }
    Some(())
}

fn read_row(e: &El, lead: String) -> Option<Row> {
    let mut row = Row {
        src: Some(e.xml().into()),
        lead,
        attrs: e.attrs.clone(),
        ..Default::default()
    };
    let mut lead = String::new();
    for kid in e.els() {
        match &*kid.name {
            "w:tblPrEx" | "w:trPr" => row.props.push(kid.clone()),
            _ => read_cells(kid, &mut row.cells, &mut lead),
        }
    }
    row.tail = lead;
    (!row.cells.is_empty()).then_some(row)
}

/// As [`read_rows`], for the cells of a row.
fn read_cells(kid: &El, cells: &mut Vec<Rc<Cell>>, lead: &mut String) {
    match &*kid.name {
        "w:tc" => {
            let mut cell = Cell {
                src: Some(kid.xml().into()),
                lead: std::mem::take(lead),
                attrs: kid.attrs.clone(),
                props: Rc::new(kid.find("w:tcPr").cloned().unwrap_or(El::new("w:tcPr"))),
                blocks: Vec::new(),
            };
            for block in kid.els().filter(|e| e.name != "w:tcPr") {
                cell.blocks.push(Rc::new(read_block(block, &block.xml())));
            }
            if !cell.blocks.iter().any(|b| matches!(**b, Block::Par(_))) {
                let empty = Par::new(Rc::new(El::new("w:pPr")));
                cell.blocks.push(Rc::new(Block::Par(empty)));
            }
            cells.push(Rc::new(cell));
        }
        "w:sdt" | "w:customXml" => {
            let (wrap, inside) = wrap(kid);
            lead.push_str(&wrap.open);
            for kid in inside {
                match kid {
                    Node::El(kid) => read_cells(kid, cells, lead),
                    Node::Raw(raw) => lead.push_str(raw),
                }
            }
            lead.push_str(&wrap.close);
        }
        _ => kid.write(lead),
    }
}

/// Puts what an element says about namespaces on what is in it as well. A run is not kept as an element, and a paragraph
/// may go into another one: what stands in them has to say itself what its names mean.
fn spread(e: &mut El) {
    const AROUND: &[&str] = &[
        "w:tbl",
        "w:tr",
        "w:tc",
        "w:p",
        "w:r",
        "w:hyperlink",
        "w:ins",
        "w:moveTo",
        "w:smartTag",
        "w:customXml",
        "w:fldSimple",
        "w:sdt",
        "w:sdtContent",
        "w:dir",
        "w:bdo",
    ];
    if !AROUND.contains(&&*e.name) {
        return;
    }
    let spaces = e.attrs.iter().filter(|a| a.0.starts_with("xmlns"));
    let spaces: Vec<_> = spaces.cloned().collect();
    for kid in &mut e.kids {
        let Node::El(kid) = kid else { continue };
        for space in &spaces {
            if !kid.attrs.iter().any(|a| a.0 == space.0) {
                kid.attrs.push(space.clone());
            }
        }
        spread(kid);
    }
}

pub fn read_block(e: &El, src: &str) -> Block {
    match &*e.name {
        "w:p" => Block::Par(read_par(e, src)),
        "w:tbl" => read_table(e, src).map_or_else(|| Block::Raw(src.into()), Block::Table),
        "w:sdt" | "w:customXml" => {
            let (wrap, inside) = wrap(e);
            let blocks: Blocks = inside
                .iter()
                .filter_map(|k| match k {
                    Node::El(e) => Some(Rc::new(read_block(e, &e.xml()))),
                    Node::Raw(_) => None,
                })
                .collect();
            if !blocks.iter().any(|b| !matches!(**b, Block::Raw(_))) {
                return Block::Raw(src.into());
            }
            Block::Held(Held {
                src: Some(src.into()),
                open: wrap.open,
                close: wrap.close,
                blocks,
            })
        }
        _ => Block::Raw(src.into()),
    }
}

impl Tree {
    /// Reads `word/document.xml`. None when it is not written as Word and all others write it.
    pub fn read(text: &str) -> Option<Tree> {
        let begin = xml::begin(text)?;
        let (document, mut at, empty) = xml::tag(text, begin)?;
        if document.name != "w:document" || empty {
            return None;
        }
        // A background may stand before the body.
        loop {
            at += text[at..].find('<')?;
            if text[at..].starts_with("<w:body") {
                break;
            }
            if text[at..].starts_with("</") {
                return None;
            }
            if text[at..].starts_with("<!--") {
                at += text[at..].find("-->")? + 3;
                continue;
            }
            at = xml::element(text, at)?.1;
        }
        let (body, mut at, empty) = xml::tag(text, at)?;
        if body.name != "w:body" || empty {
            return None;
        }
        let head = &text[..at];
        let mut blocks = Vec::new();
        let mut page = El::new("w:sectPr");
        let mut from = at;
        loop {
            at += text[at..].find('<')?;
            if text[at..].starts_with("</") {
                break;
            }
            if text[at..].starts_with("<!--") {
                at += text[at..].find("-->")? + 3;
                continue;
            }
            let (mut el, end) = xml::element(text, at)?;
            if el.name == "w:sectPr" {
                page = el;
                break;
            }
            if text[at..end].contains("xmlns") {
                spread(&mut el);
            }
            blocks.push(Rc::new(read_block(&el, &text[from..end])));
            at = end;
            from = end;
        }
        // The rest has to end as it should.
        let rest = &text[from..];
        if !rest.contains("</w:body>") || !rest.trim_end().ends_with("</w:document>") {
            return None;
        }
        if !blocks.iter().any(|b| matches!(**b, Block::Par(_))) {
            blocks.push(Rc::new(Block::Par(Par::new(Rc::new(El::new("w:pPr"))))));
        }
        Some(Tree {
            head: head.into(),
            blocks: Rc::new(blocks),
            tail: rest.into(),
            page: Rc::new(page),
        })
    }

    pub fn write(&self) -> String {
        let mut out = String::with_capacity(self.head.len() + self.tail.len() + 4096);
        out.push_str(&self.head);
        write_blocks(&self.blocks, &mut out);
        out.push_str(&self.tail);
        out
    }
}

fn write_blocks(blocks: &[Rc<Block>], out: &mut String) {
    for block in blocks {
        block.write(out);
    }
}

fn tag(name: &str, attrs: &[(String, String)]) -> String {
    let mut out = String::new();
    El {
        name: name.into(),
        attrs: attrs.to_vec(),
        kids: Vec::new(),
    }
    .open(&mut out, false);
    out
}

fn write_props(props: &El, out: &mut String) {
    if !props.kids.is_empty() || !props.attrs.is_empty() {
        props.write(out);
    }
}

impl Block {
    pub fn write(&self, out: &mut String) {
        match self {
            Block::Raw(raw) => out.push_str(raw),
            Block::Par(par) => par.write(out),
            Block::Held(held) => match &held.src {
                Some(src) => out.push_str(src),
                None => {
                    out.push_str(&held.open);
                    write_blocks(&held.blocks, out);
                    out.push_str(&held.close);
                }
            },
            Block::Table(table) => match &table.src {
                Some(src) => out.push_str(src),
                None => table.write(out),
            },
        }
    }
}

impl Table {
    fn write(&self, out: &mut String) {
        out.push_str(&tag("w:tbl", &self.attrs));
        self.props.write(out);
        self.grid.write(out);
        for row in &self.rows {
            out.push_str(&row.lead);
            if let Some(src) = &row.src {
                out.push_str(src);
                continue;
            }
            out.push_str(&tag("w:tr", &row.attrs));
            row.props.iter().for_each(|p| p.write(out));
            for cell in &row.cells {
                out.push_str(&cell.lead);
                if let Some(src) = &cell.src {
                    out.push_str(src);
                    continue;
                }
                out.push_str(&tag("w:tc", &cell.attrs));
                write_props(&cell.props, out);
                write_blocks(&cell.blocks, out);
                // Word does not open a file where a cell ends with something else.
                if !matches!(cell.blocks.last().map(|b| &**b), Some(Block::Par(_))) {
                    out.push_str("<w:p/>");
                }
                out.push_str("</w:tc>");
            }
            out.push_str(&row.tail);
            out.push_str("</w:tr>");
        }
        out.push_str(&self.tail);
        out.push_str("</w:tbl>");
    }
}

impl Par {
    fn write(&self, out: &mut String) {
        if let Some(src) = &self.src {
            return out.push_str(src);
        }
        out.push_str(&tag("w:p", &self.attrs));
        write_props(&self.props, out);
        let mut open: Vec<Rc<Wrap>> = Vec::new();
        // The run that is open, by its look.
        let mut run: Option<Rc<El>> = None;
        for item in &self.items {
            let inside = match &item.what {
                What::Object(o) => o.run,
                What::Mark(m) => m.run,
                _ => true,
            };
            let same = open
                .iter()
                .zip(&item.within)
                .take_while(|(a, b)| Rc::ptr_eq(a, b))
                .count();
            let other = same < open.len() || same < item.within.len();
            if run.is_some() && (other || !inside || run.as_ref() != Some(&item.look)) {
                out.push_str("</w:r>");
                run = None;
            }
            while open.len() > same {
                let done = open.pop().expect("an open element");
                out.push_str(&done.close);
            }
            for wrap in &item.within[same..] {
                out.push_str(&wrap.open);
                open.push(wrap.clone());
            }
            if inside && run.is_none() {
                out.push_str("<w:r>");
                write_props(&item.look, out);
                run = Some(item.look.clone());
            }
            match &item.what {
                What::Text(text) => {
                    let plain = text.starts_with(' ') || text.ends_with(' ') || text.contains("  ");
                    out.push_str(if plain {
                        "<w:t xml:space=\"preserve\">"
                    } else {
                        "<w:t>"
                    });
                    out.push_str(&xml::escape(text));
                    out.push_str("</w:t>");
                }
                What::Tab => out.push_str("<w:tab/>"),
                What::Break(e) => e.write(out),
                What::Object(o) => out.push_str(&o.xml),
                What::Mark(m) => out.push_str(&m.xml),
            }
        }
        if run.is_some() {
            out.push_str("</w:r>");
        }
        while let Some(done) = open.pop() {
            out.push_str(&done.close);
        }
        out.push_str("</w:p>");
    }
}
