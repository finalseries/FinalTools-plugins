//! A PDF made from nothing: pages of words, colours and pictures whose places are known already.

use std::collections::BTreeSet;
use std::sync::Arc;

use hayro::hayro_syntax::Pdf;
use hayro::kurbo::Rect;
use lang::{trf, Spoken};
use lopdf::{Dictionary, Document, Object, ObjectId};

use super::fonts::{Set, Style};
use super::paper::{array, array_of, name, Paper, Source};
use super::read::Text;

/// All in points from the upper left corner of the page.
pub enum Thing {
    Fill {
        area: Rect,
        color: u32,
    },
    Words {
        /// How far down the line is they stand on.
        base: f64,
        size: f64,
        /// What the font is called, and whether it is bold and slanted.
        font: (String, bool, bool),
        color: u32,
        /// Each with its left edge.
        letters: Vec<(char, f64)>,
    },
    Picture {
        area: Rect,
        /// Which of the pictures.
        nth: usize,
    },
    Link {
        area: Rect,
        to: String,
    },
}

/// Pages that are to be a file.
pub struct Drawn {
    pub pages: Vec<Vec<Thing>>,
    /// How large each of them is.
    pub sizes: Vec<(f64, f64)>,
    /// The bytes of picture files.
    pub pictures: Vec<Vec<u8>>,
}

fn ink(color: u32) -> String {
    let of = |shift: u32| f64::from(color >> shift & 255) / 255.;
    format!("{:.3} {:.3} {:.3} rg ", of(16), of(8), of(0))
}

/// A file of one empty page, to begin with.
fn empty(size: (f64, f64)) -> Result<Vec<u8>, Spoken> {
    let mut doc = Document::with_version("1.7");
    let pages = doc.new_object_id();
    let mut page = Dictionary::new();
    page.set("Type", name("Page"));
    page.set("Parent", pages);
    page.set("MediaBox", array([0., 0., size.0, size.1]));
    let page = doc.add_object(page);
    let mut all = Dictionary::new();
    all.set("Type", name("Pages"));
    all.set("Kids", vec![Object::Reference(page)]);
    all.set("Count", 1);
    doc.objects.insert(pages, all.into());
    let mut root = Dictionary::new();
    root.set("Type", name("Catalog"));
    root.set("Pages", pages);
    let root = doc.add_object(root);
    doc.trailer.set("Root", root);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes)
        .map_err(|e| Spoken::of(|| e.to_string()))?;
    Ok(bytes)
}

/// Letters that only tell how others are drawn.
fn silent(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ad}')
        || c.is_control()
}

/// What a file could not be given.
#[derive(Default)]
pub struct Missing {
    /// Letters no font has: there is a box in the place of each.
    pub letters: BTreeSet<char>,
    /// How many places of pictures are empty.
    pub pictures: usize,
}

struct Press {
    sets: Vec<(Style, Set)>,
    missing: Missing,
    /// How many letters each page has.
    counts: Vec<usize>,
}

impl Press {
    fn set(&mut self, (font, bold, slanted): &(String, bool, bool)) -> usize {
        let mut style = Style::like(font, 0);
        style.bold |= bold;
        style.slanted |= slanted;
        match self.sets.iter().position(|s| s.0 == style) {
            Some(known) => known,
            None => {
                self.sets.push((style, Set::new(style)));
                self.sets.len() - 1
            }
        }
    }

    fn words(&mut self, thing: &Thing, high: f64, out: &mut String) {
        let Thing::Words {
            base,
            size,
            font,
            color,
            letters,
        } = thing
        else {
            return;
        };
        let nth = self.set(font);
        let set = &mut self.sets[nth].1;
        let y = high - base;
        // The font, and where the next letter would come by itself.
        let mut open: Option<(usize, f64)> = None;
        *out += &ink(*color);
        for &(c, x) in letters {
            if silent(c) {
                continue;
            }
            let mut own = [0; 4];
            let run = set.runs(c.encode_utf8(&mut own)).or_else(|c| {
                self.missing.letters.insert(c);
                set.runs("□")
            });
            let Some(run) = run.ok().and_then(|r| r.into_iter().next()) else {
                continue;
            };
            if let Some(count) = self.counts.last_mut() {
                *count += 1;
            }
            match open {
                Some((font, pen)) if font == run.font => {
                    let off = (pen - x) / size * 1000.;
                    if off.abs() > 1. {
                        *out += &format!("> {off:.0} <");
                    }
                }
                _ => {
                    if open.is_some() {
                        *out += ">] TJ ";
                    }
                    let slant = if set.flat(run.font) { 0.21 } else { 0. };
                    let bold = if set.thin(run.font) {
                        // A line around the letters makes them as thick as Windows shows them.
                        let line = ink(*color).replace("rg", "RG");
                        format!("{line}{:.3} w 2 Tr", size * 0.03)
                    } else {
                        "0 Tr".into()
                    };
                    *out += &format!(
                        "{bold} /F{nth}x{} {size:.2} Tf 1 0 {slant} 1 {x:.2} {y:.2} Tm [<",
                        run.font
                    );
                }
            }
            run.bytes.iter().for_each(|b| *out += &format!("{b:02X}"));
            open = Some((run.font, x + run.wide * size));
        }
        if open.is_some() {
            *out += ">] TJ ";
        }
    }
}

impl Drawn {
    /// The file, and what is not in it.
    pub fn write(&self) -> Result<(Vec<u8>, Missing), Spoken> {
        let first = self
            .sizes
            .first()
            .ok_or(lang::Text::new("写不出 PDF", "Couldn’t make the PDF"))?;
        let mut paper = Paper::open(empty(*first)?)?;
        let first = paper.leaves()[0].id;
        let mut press = Press {
            sets: Vec::new(),
            missing: Missing::default(),
            counts: Vec::new(),
        };
        paper.change(0, |p| self.fill(p, first, &mut press))?;
        let mut bytes = Vec::new();
        let done = paper.doc.save_to(&mut bytes);
        done.map_err(|e| Spoken::of(|| trf!("写不出 PDF：{e}", "Couldn’t make the PDF: {e}")))?;
        // It is read again, as others will.
        let bytes = Arc::new(bytes);
        let wrong = lang::Text::new(
            "写出来的 PDF 和排好的不一样，没有导出",
            "Not exported, because the PDF that was written doesn’t match the layout",
        );
        let made = Pdf::new(bytes.clone()).map_err(|_| wrong)?;
        let pages = made.pages();
        let same = |(page, count): (_, &usize)| Text::of(page).letters.len() == *count;
        if pages.len() != press.counts.len() || !pages.iter().zip(&press.counts).all(same) {
            return Err(wrong.into());
        }
        drop(made);
        let bytes = Arc::try_unwrap(bytes).unwrap_or_else(|b| b.to_vec());
        Ok((bytes, press.missing))
    }

    fn fill(&self, p: &mut Paper, first: ObjectId, press: &mut Press) -> Result<(), Spoken> {
        let mut pictures = Dictionary::new();
        let mut there = Vec::new();
        for (n, bytes) in self.pictures.iter().enumerate() {
            let id = p.picture(bytes);
            if let Some(id) = id {
                pictures.set(format!("P{n}"), id);
            }
            there.push(id.is_some());
        }
        let root = p
            .dict(first)
            .and_then(|d| d.get(b"Parent").ok()?.as_reference().ok());
        let root = root.ok_or(lang::Text::new("写不出 PDF", "Couldn’t make the PDF"))?;
        let with = p.add(Dictionary::new());
        let mut kids = Vec::new();
        for (things, size) in self.pages.iter().zip(&self.sizes) {
            press.counts.push(0);
            let (draw, links) = page(things, size.1, &there, press);
            let draw = p.add_stream(Dictionary::new(), draw.into_bytes());
            let mut page = Dictionary::new();
            page.set("Type", name("Page"));
            page.set("Parent", root);
            page.set("MediaBox", array([0., 0., size.0, size.1]));
            page.set("Resources", with);
            page.set("Contents", draw);
            if !links.is_empty() {
                page.set("Annots", links);
            }
            let id = match kids.is_empty() {
                true => {
                    p.put(first, page);
                    first
                }
                false => p.add(page),
            };
            kids.push(Object::Reference(id));
        }
        let mut all = p.dict(root).cloned().unwrap_or_default();
        all.set("Count", kids.len() as i64);
        all.set("Kids", kids);
        p.put(root, all);
        let mut fonts = Dictionary::new();
        for (n, (_, set)) in press.sets.iter().enumerate() {
            for (font, id) in set.embed(p)? {
                fonts.set(format!("F{n}x{font}"), id);
            }
        }
        let mut all = Dictionary::new();
        all.set("Font", fonts);
        all.set("XObject", pictures);
        p.put(with, all);
        Ok(())
    }
}

/// What draws a page this high, and its links.
fn page(things: &[Thing], high: f64, there: &[bool], press: &mut Press) -> (String, Vec<Object>) {
    // From the lower left corner, as pages have it.
    let turned = |r: &Rect| Rect::new(r.x0, high - r.y1, r.x1, high - r.y0);
    let mut out = String::new();
    let mut links = Vec::new();
    for thing in things {
        match thing {
            Thing::Fill { area, color } => {
                let r = turned(area);
                let (w, h) = (r.width(), r.height());
                out += &ink(*color);
                out += &format!("{:.2} {:.2} {w:.2} {h:.2} re f ", r.x0, r.y0);
            }
            Thing::Words { .. } => {
                out += "BT ";
                press.words(thing, high, &mut out);
                out += "ET ";
            }
            Thing::Picture { area, nth } if there.get(*nth) == Some(&true) => {
                let r = turned(area);
                let (w, h) = (r.width(), r.height());
                let place = format!("{w:.2} 0 0 {h:.2} {:.2} {:.2}", r.x0, r.y0);
                out += &format!("q {place} cm /P{nth} Do Q ");
            }
            Thing::Picture { .. } => press.missing.pictures += 1,
            Thing::Link { area, to } => {
                let mut does = Dictionary::new();
                does.set("S", name("URI"));
                does.set("URI", Object::string_literal(address(to)));
                let mut link = Dictionary::new();
                link.set("Type", name("Annot"));
                link.set("Subtype", name("Link"));
                link.set("Rect", array_of(turned(area)));
                link.set("Border", array([0., 0., 0.]));
                link.set("A", does);
                links.push(link.into());
            }
        }
    }
    (out, links)
}

/// An address in the letters one may have.
fn address(to: &str) -> String {
    let mut out = String::new();
    for b in to.bytes() {
        match b {
            b' '..=b'~' if b != b' ' => out.push(b.into()),
            _ => out += &format!("%{b:02X}"),
        }
    }
    out
}

/// A line of a page: what it says, where it is and how high its letters are.
#[derive(Clone, Debug)]
pub struct Written {
    pub text: String,
    pub area: Rect,
    pub size: f64,
}

/// The pages of a file as they are now, to be read where nobody waits for it.
pub struct Words {
    file: Arc<Pdf>,
    pages: Vec<Source>,
}

impl Words {
    pub fn of(paper: &Paper) -> Words {
        Words {
            file: paper.file(),
            pages: paper.leaves().iter().map(|l| l.source()).collect(),
        }
    }

    /// The lines of each page.
    pub fn read(&self) -> Vec<Vec<Written>> {
        let read = |source: &Source| {
            let text = match source {
                Source::File(n) => Text::of(&self.file.pages()[*n]),
                Source::Own(own) => Text::of(&own.pages()[0]),
            };
            let line = |(nth, (_, area)): (usize, &(usize, Rect))| {
                let range = text.line(nth);
                let first = text.letters[range.clone()].iter().find(|l| !l.hidden);
                let size = first.map_or(0., |l| l.size);
                Written {
                    text: text.words(range).trim_end().into(),
                    area: *area,
                    size,
                }
            };
            let lines = text.lines.iter().enumerate().map(line);
            lines.filter(|l| !l.text.trim().is_empty()).collect()
        };
        self.pages.iter().map(read).collect()
    }
}
