//! Blocks as a Word file, in the styles a new one has.
use lang::{tr, Spoken, Text};

use crate::blocks::flat;
use crate::md::{Align, Block, Inline, Kind, List, Marks, What};
use crate::photo;
use crate::word::edit::drawing;
use crate::word::pack::{self, Now, Pack, Parts};
use crate::word::xml::escape;
use crate::Images;

const NUMBERING: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml";
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
/// Between the margins of a new file, in twentieths of a point.
const ROOM: i32 = 8306;
/// The last number of a list in Word.
const MOST: u64 = 32767;
/// How far a level of a list is indented.
const STEP: i32 = 420;
/// The margin of a cell at its left and at its right.
const SIDE: i32 = 108;
const FIXED: &str =
    "<w:rFonts w:ascii=\"Consolas\" w:eastAsia=\"Microsoft YaHei\" w:hAnsi=\"Consolas\"/>";

/// Where a block is.
#[derive(Clone, Copy, Default)]
struct At {
    indent: i32,
    /// How many lists are around it.
    level: usize,
    quote: bool,
    /// How wide the cell of a table is that it is in.
    cell: Option<i32>,
}

impl At {
    /// How wide a thing here can be.
    fn room(&self) -> i32 {
        let room = || (ROOM - self.indent).max(ROOM / 4);
        self.cell.unwrap_or_else(room)
    }
}

struct Writer<'a> {
    now: Now<'a>,
    relations: pack::NewRelations,
    images: Images<'a>,
    out: String,
    /// The kinds of lists, and the lists: all of the first come before all of the second.
    kinds: String,
    lists: String,
    count: usize,
    /// The list of dots, once there is one: all of them are the same.
    dots: Option<usize>,
    drawings: u32,
}

pub fn make(blocks: &[Block], images: Images) -> Result<Vec<u8>, Spoken> {
    let wrong = Text::new("写不成 Word 文件", "Couldn’t make a Word document");
    let pack = Pack::open(pack::new().into())?;
    let mut parts = Parts::new();
    let mut writer = Writer {
        now: Now {
            pack: &pack,
            parts: &mut parts,
        },
        relations: pack::NewRelations::default(),
        images,
        out: String::new(),
        kinds: String::new(),
        lists: String::new(),
        count: 0,
        dots: None,
        drawings: 0,
    };
    writer.blocks(blocks, At::default());
    let Writer {
        mut now,
        relations,
        out,
        kinds,
        lists,
        count,
        ..
    } = writer;
    let styles = pack::kind(&pack, now.parts, "styles").ok_or(wrong)?;
    relations.write(&mut now).ok_or(wrong)?;
    if count > 0 {
        let head = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
        let all = format!("{head}<w:numbering xmlns:w=\"{W}\">{kinds}{lists}</w:numbering>");
        now.need("numbering", NUMBERING, &all).ok_or(wrong)?;
    }
    let whole = now.text(&styles).ok_or(wrong)?;
    let whole = whole.replace("</w:styles>", &(headings() + "</w:styles>"));
    now.parts.insert(styles, whole.into_bytes().into());
    let whole = now.text(&pack.main).ok_or(wrong)?;
    if !out.is_empty() {
        let whole = whole.replacen("<w:p/>", &out, 1);
        now.parts
            .insert(pack.main.clone(), whole.into_bytes().into());
    }
    pack.write(&parts).ok_or_else(|| wrong.into())
}

/// A new file has three.
fn headings() -> String {
    let one = |(n, size): (u8, u32)| {
        format!(
            "<w:style w:type=\"paragraph\" w:styleId=\"Heading{n}\"><w:name w:val=\"heading {n}\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:uiPriority w:val=\"9\"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before=\"180\" w:after=\"90\"/><w:outlineLvl w:val=\"{}\"/></w:pPr><w:rPr><w:b/><w:bCs/><w:sz w:val=\"{size}\"/><w:szCs w:val=\"{size}\"/></w:rPr></w:style>",
            n - 1
        )
    };
    [(4, 24), (5, 22), (6, 22)].map(one).concat()
}

impl Writer<'_> {
    /// `props` are those of the paragraph besides its indent, which `indent` is, and what comes before and after that.
    fn par(&mut self, before: &str, indent: &str, after: &str, runs: &str) {
        self.out += "<w:p>";
        if !(before.is_empty() && indent.is_empty() && after.is_empty()) {
            self.out += &format!("<w:pPr>{before}{indent}{after}</w:pPr>");
        }
        self.out += &format!("{runs}</w:p>");
    }

    fn blocks(&mut self, blocks: &[Block], at: At) {
        let indent = match at.indent {
            0 => String::new(),
            n => format!("<w:ind w:left=\"{n}\"/>"),
        };
        for block in blocks {
            match &block.kind {
                Kind::Paragraph(runs) => {
                    let runs = self.runs(runs, at, false);
                    self.par("", &indent, "", &runs);
                }
                Kind::Heading(level, runs) => {
                    let runs = self.runs(runs, at, false);
                    let n = (*level).clamp(1, 6);
                    let style = format!("<w:pStyle w:val=\"Heading{n}\"/>");
                    self.par(&style, &indent, "", &runs);
                }
                Kind::Code { text, .. } => self.code(text.trim_end_matches('\n'), &indent),
                Kind::Raw(text) => self.code(text, &indent),
                Kind::Rule => {
                    let line = "<w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"1\" w:color=\"BFBFBF\"/></w:pBdr>";
                    self.par(line, &indent, "", "");
                }
                Kind::Quote(blocks) => {
                    let (indent, quote) = (at.indent + STEP, true);
                    self.blocks(
                        blocks,
                        At {
                            indent,
                            quote,
                            ..at
                        },
                    );
                }
                Kind::List(list) => self.list(list, at),
                Kind::Table(table) => {
                    let wide = table.rows.iter().map(|r| r.cells.len()).max().unwrap_or(0);
                    if wide > 0 {
                        self.table(table, wide, at);
                    }
                }
            }
        }
    }

    fn code(&mut self, text: &str, indent: &str) {
        let mut run = format!("<w:r><w:rPr>{FIXED}<w:sz w:val=\"20\"/></w:rPr>");
        put(text, &mut run);
        run += "</w:r>";
        let before = "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"F5F5F5\"/><w:spacing w:line=\"264\" w:lineRule=\"auto\"/>";
        self.par(before, indent, "", &run);
    }

    /// A list of a kind of its own: two of one kind would count on from each other.
    fn number(&mut self, start: Option<u64>, level: usize) -> usize {
        if let (None, Some(dots)) = (start, self.dots) {
            return dots;
        }
        self.count += 1;
        let n = self.count;
        let mut kind = format!(
            "<w:abstractNum w:abstractNumId=\"{n}\"><w:multiLevelType w:val=\"hybridMultilevel\"/>"
        );
        for i in 0..9 {
            let (format, text) = match start {
                None => ("bullet", ["•", "◦", "▪"][i % 3].to_owned()),
                Some(_) => ("decimal", format!("%{}.", i + 1)),
            };
            let first = start.filter(|_| i == level).unwrap_or(1);
            let left = STEP * (i as i32 + 1);
            kind += &format!("<w:lvl w:ilvl=\"{i}\"><w:start w:val=\"{first}\"/><w:numFmt w:val=\"{format}\"/><w:lvlText w:val=\"{text}\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"{left}\" w:hanging=\"{STEP}\"/></w:pPr></w:lvl>");
        }
        self.kinds += &(kind + "</w:abstractNum>");
        self.lists += &format!("<w:num w:numId=\"{n}\"><w:abstractNumId w:val=\"{n}\"/></w:num>");
        if start.is_none() {
            self.dots = Some(n);
        }
        n
    }

    fn list(&mut self, list: &List, at: At) {
        let level = at.level.min(8);
        // Word counts no further: there the numbers are text.
        let count = list.items.len() as u64;
        let far = list.start.filter(|n| n.saturating_add(count) > MOST + 1);
        let id = match far {
            None => self.number(list.start, level),
            Some(_) => 0,
        };
        let inner = At {
            indent: at.indent + STEP,
            level: at.level + 1,
            ..at
        };
        let left = inner.indent;
        let indent = format!("<w:ind w:left=\"{left}\" w:hanging=\"{STEP}\"/>");
        for (n, item) in list.items.iter().enumerate() {
            // The mark stands before the first paragraph, and before nothing when the item begins with another block.
            let (first, rest) = match item.blocks.split_first() {
                Some((block, rest)) => match &block.kind {
                    Kind::Paragraph(runs) => (&runs[..], rest),
                    _ => (&[][..], &item.blocks[..]),
                },
                None => (&[][..], &[][..]),
            };
            let runs = self.runs(first, inner, false);
            let after = "<w:spacing w:after=\"40\"/>";
            let number = format!(
                "<w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{id}\"/></w:numPr>{after}"
            );
            let mark = item.checked.map(|done| if done { "☑" } else { "☐" });
            if let Some(start) = far {
                let number = start.saturating_add(n as u64);
                let mark = mark.map_or(String::new(), |mark| format!("{mark} "));
                let mark = format!(
                    "<w:r><w:t>{number}.</w:t><w:tab/><w:t xml:space=\"preserve\">{mark}</w:t></w:r>{runs}"
                );
                self.par(after, &indent, "", &mark);
                self.blocks(rest, inner);
                continue;
            }
            match mark {
                // A box stands where the dot would, and after a number: the items below it count on.
                Some(mark) if list.start.is_none() => {
                    let mark = format!("<w:r><w:t>{mark}</w:t><w:tab/></w:r>{runs}");
                    self.par(after, &indent, "", &mark);
                }
                Some(mark) => {
                    let mark =
                        format!("<w:r><w:t xml:space=\"preserve\">{mark} </w:t></w:r>{runs}");
                    self.par(&number, &indent, "", &mark);
                }
                None => self.par(&number, &indent, "", &runs),
            }
            self.blocks(rest, inner);
        }
    }

    fn table(&mut self, table: &crate::md::Table, wide: usize, at: At) {
        let each = at.room() / wide as i32;
        let sides = ["top", "left", "bottom", "right", "insideH", "insideV"];
        let line = |side| {
            format!("<w:{side} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"A6A6A6\"/>")
        };
        let lines = sides.map(line).concat();
        self.out += &format!("<w:tbl><w:tblPr><w:tblW w:w=\"{}\" w:type=\"dxa\"/><w:tblInd w:w=\"{}\" w:type=\"dxa\"/><w:tblBorders>{lines}</w:tblBorders><w:tblLayout w:type=\"fixed\"/><w:tblCellMar><w:top w:w=\"40\" w:type=\"dxa\"/><w:left w:w=\"{SIDE}\" w:type=\"dxa\"/><w:bottom w:w=\"40\" w:type=\"dxa\"/><w:right w:w=\"{SIDE}\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr><w:tblGrid>{}</w:tblGrid>",
            each * wide as i32,
            at.indent,
            format!("<w:gridCol w:w=\"{each}\"/>").repeat(wide)
        );
        // Between the margins of its cell, which the table has at each side.
        let inner = At {
            cell: Some((each - 2 * SIDE).max(1)),
            ..At::default()
        };
        for (n, row) in table.rows.iter().enumerate() {
            self.out += if n == 0 {
                "<w:tr><w:trPr><w:tblHeader/></w:trPr>"
            } else {
                "<w:tr>"
            };
            for c in 0..wide {
                let cell = row.cells.get(c).map_or(&[][..], |c| c);
                let runs = self.runs(cell, inner, n == 0);
                self.out += &format!("<w:tc><w:tcPr><w:tcW w:w=\"{each}\" w:type=\"dxa\"/>");
                if n == 0 {
                    self.out += "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"F2F2F2\"/>";
                }
                self.out += "</w:tcPr>";
                let align = match table.align.get(c) {
                    Some(Align::Center) => "<w:jc w:val=\"center\"/>",
                    Some(Align::Right) => "<w:jc w:val=\"right\"/>",
                    _ => "",
                };
                self.par("<w:spacing w:after=\"0\"/>", "", align, &runs);
                self.out += "</w:tc>";
            }
            self.out += "</w:tr>";
        }
        self.out += "</w:tbl>";
        // Word makes one of two tables with nothing between them, and wants a paragraph at the end of the file.
        self.par("<w:spacing w:after=\"0\"/>", "", "", "");
    }

    fn runs(&mut self, runs: &[Inline], at: At, bold: bool) -> String {
        let mut out = String::new();
        for run in flat(runs) {
            let mut marks = run.marks;
            marks.bold |= bold;
            marks.link = marks.link.filter(|l| outside(&l.href));
            let mut inside = look(&marks, at.quote);
            match &run.what {
                What::Text(text) => put(text, &mut inside),
                What::Break => inside += "<w:br/>",
                What::Raw(text) if text == "<br>" => inside += "<w:br/>",
                What::Raw(text) => put(text, &mut inside),
                What::Image { src, alt, .. } => match self.image(src, at) {
                    Some(drawing) => inside += &drawing,
                    None if alt.is_empty() => put(tr!("[图片]", "[Image]"), &mut inside),
                    None => put(&format!("[{alt}]"), &mut inside),
                },
            }
            let run = format!("<w:r>{inside}</w:r>");
            let rel = marks.link.map(|l| self.relations.hyperlink(&l.href));
            out += &match rel {
                Some(rel) => format!("<w:hyperlink r:id=\"{rel}\">{run}</w:hyperlink>"),
                None => run,
            };
        }
        out
    }

    fn image(&mut self, src: &str, at: At) -> Option<String> {
        let (bytes, end, (w, h)) = photo::ready(&(self.images)(src)?)?;
        let rel = self.relations.picture(&mut self.now, &bytes, end)?;
        // A pixel is 9525 of these, and a twentieth of a point 635. No wider than the text, and no higher than a page.
        let (w, h) = (i64::from(w) * 9525, i64::from(h) * 9525);
        let most = (i64::from(at.room()) * 635, 13_000 * 635);
        let fit = (most.0 as f64 / w as f64)
            .min(most.1 as f64 / h as f64)
            .min(1.);
        let size = |n: i64| ((n as f64 * fit) as i64).max(9525);
        self.drawings += 1;
        Some(drawing(&rel, self.drawings, (size(w), size(h))))
    }
}

/// Addresses that lead somewhere from any place this file may be put.
fn outside(href: &str) -> bool {
    let low = href.to_ascii_lowercase();
    ["http://", "https://", "mailto:"]
        .iter()
        .any(|s| low.starts_with(s))
}

fn look(marks: &Marks, quote: bool) -> String {
    let mut out = String::new();
    if marks.code {
        out += FIXED;
    }
    for (on, name) in [
        (marks.bold, "b"),
        (marks.italic, "i"),
        (marks.strike, "strike"),
    ] {
        if on {
            out += &format!("<w:{name}/>");
        }
    }
    if marks.link.is_some() {
        out += "<w:color w:val=\"0563C1\"/><w:u w:val=\"single\"/>";
    } else if quote {
        out += "<w:color w:val=\"595959\"/>";
    }
    if marks.code {
        out += "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"F0F0F0\"/>";
    }
    match out.is_empty() {
        true => out,
        false => format!("<w:rPr>{out}</w:rPr>"),
    }
}

/// Words in a run.
fn put(text: &str, out: &mut String) {
    for (n, line) in text.split('\n').enumerate() {
        if n > 0 {
            *out += "<w:br/>";
        }
        for (n, part) in line.trim_end_matches('\r').split('\t').enumerate() {
            if n > 0 {
                *out += "<w:tab/>";
            }
            if !part.is_empty() {
                *out += &format!("<w:t xml:space=\"preserve\">{}</w:t>", escape(part));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::md::Source;
    use crate::word::Editor;

    #[test]
    fn docx_relationships_follow_first_use_across_links_and_pictures() {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(2, 1)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let href = "https://example.org/?a=1&b=2";
        let source = Source::new(&format!(
            "1. [first]({href}) [![pic](a.png)](mailto:a@b.c) ![again](a.png) [last]({href})"
        ));
        let bytes = make(&source.blocks, &|_| Some(png.get_ref().clone())).unwrap();
        let pack = Pack::open(bytes.into()).unwrap();
        let parts = Parts::new();
        let main = pack::text(&pack, &parts, &pack.main).unwrap();
        assert_eq!(main.matches(r#"r:id="rId2""#).count(), 2);
        assert_eq!(main.matches(r#"r:embed="rId3""#).count(), 2);
        assert!(main.contains(r#"r:id="rId4""#));
        let targets = [
            "word/styles.xml",
            href,
            "word/media/image1.png",
            "mailto:a@b.c",
            "word/numbering.xml",
        ];
        for (n, expected) in targets.iter().enumerate() {
            let id = format!("rId{}", n + 1);
            assert_eq!(pack::target(&pack, &parts, &id).as_deref(), Some(*expected));
        }
    }

    #[test]
    fn editing_an_exported_link_leaves_its_other_use_alone() {
        let source = Source::new("[a](https://example.org) [b](https://example.org)");
        let bytes = make(&source.blocks, &|_| None).unwrap();
        let mut editor = Editor::open(bytes.into()).unwrap();
        assert!(editor.set_link("https://example.org/?x=1&y=2"));
        let editor = Editor::open(editor.write().unwrap().into()).unwrap();
        let blocks = crate::blocks::of_word(&editor);
        let Kind::Paragraph(runs) = &blocks[0].kind else {
            panic!()
        };
        let links: Vec<_> = runs
            .iter()
            .filter_map(|r| r.marks.link.as_ref().map(|l| l.href.as_str()))
            .collect();
        assert_eq!(
            links,
            ["https://example.org/?x=1&y=2", "https://example.org"]
        );
    }
}
