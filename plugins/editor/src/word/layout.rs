//! From a document to lines of text, boxes of tables and pictures, each with its place on the sheet. The sheet is as
//! wide as the paper and has no pages. Sizes are in pixels at the zoom that is set.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{px, rgb, Font, FontFallbacks, FontStyle, FontWeight, ShapedLine, TextRun, Window};

use super::breaks::{self, LineRange, OBJECT};
use super::cut::Pos;
use super::edit::{self, Editor, Merge};
use super::model::{Block, Object, Par, Picture, Table, What, Within};
use super::styles::{self, Align, Lists, Look, Marker, Set, Stop, Styles};
use super::xml::El;

/// The colour of words that name none.
pub const INK: u32 = 0x1f1f1f;
const LINK: u32 = 0x0563c1;
const NOTE: u32 = 0x8a8a8a;
const ADDED: u32 = 0x1a7f37;

/// The text of a paragraph as it is shown.
#[derive(Default)]
pub struct Shown {
    pub chars: Vec<char>,
    pub(super) looks: Vec<Rc<Look>>,
    /// The place in the paragraph before each character.
    off: Vec<u32>,
    /// Whether the caret goes there. The number of a list is shown, but is no part of the text.
    own: Vec<bool>,
    pictures: HashMap<usize, Picture>,
    /// Where a new page begins. Only laid out for paper: on the screen a line says it.
    pub(super) turns: Vec<usize>,
    /// The part an input method is composing.
    composing: Option<(usize, usize)>,
}

impl Shown {
    fn push(&mut self, text: &str, look: &Rc<Look>, off: usize, step: usize, own: bool) {
        for (i, c) in text.chars().enumerate() {
            self.chars.push(c);
            self.looks.push(look.clone());
            self.off.push((off + i * step) as u32);
            self.own.push(own);
        }
    }

    /// Where a place in the paragraph is in what is shown.
    pub fn place(&self, off: usize) -> usize {
        if off == 0 {
            let first = self.own.iter().position(|&o| o);
            return first.unwrap_or(self.chars.len());
        }
        let mut all = (0..self.chars.len()).rev();
        let before = all.find(|&i| self.own[i] && (self.off[i] as usize) < off);
        before.map_or_else(|| self.place(0), |i| i + 1)
    }

    pub(super) fn place_range(&self, (a, b): (usize, usize)) -> (usize, usize) {
        (self.place(a), self.place(b))
    }

    /// The place in the paragraph of one in what is shown.
    pub fn offset(&self, at: usize) -> usize {
        let mut all = (0..at.min(self.chars.len())).rev();
        all.find(|&i| self.own[i])
            .map_or(0, |i| self.off[i] as usize + 1)
    }
}

#[test]
fn search_ranges_in_the_shown_paragraph() {
    let mut shown = Shown::default();
    let look = Rc::new(Look::default());
    shown.push("1.\t", &look, 0, 0, false);
    shown.push("A", &look, 0, 1, true);
    // Two hidden characters, then an object with a three-character label.
    shown.push("[图]", &look, 3, 0, true);
    shown.push("ni", &look, 4, 0, false);
    shown.composing = Some((7, 9));
    shown.push("好\nB", &look, 4, 1, true);

    assert_eq!(shown.place_range((0, 1)), (3, 4));
    assert_eq!(shown.place_range((1, 3)), (4, 4));
    assert_eq!(shown.place_range((3, 4)), (4, 7));
    assert_eq!(shown.place_range((4, 5)), (7, 10));
    assert_eq!(shown.place_range((3, 7)), (4, 12));
}

pub struct Piece {
    pub x: f32,
    /// Below the baseline.
    pub dy: f32,
    pub line: Rc<ShapedLine>,
}

pub struct Shot {
    /// The place of it in what is shown.
    pub at: usize,
    pub x: f32,
    pub w: f32,
    pub h: f32,
    pub rel: String,
}

pub struct Line {
    pub y: f32,
    pub h: f32,
    pub base: f32,
    /// Above and below the baseline.
    ink: (f32, f32),
    pub start: usize,
    pub end: usize,
    /// The left edge of each character and the right edge of the last.
    pub xs: Vec<f32>,
    pub pieces: Vec<Piece>,
    /// Colours behind words.
    pub backs: Vec<(f32, f32, u32)>,
    /// Under and through words, from the top of the line.
    pub bars: Vec<Rect>,
    pub shots: Vec<Shot>,
}

impl Line {
    pub fn x(&self, at: usize) -> f32 {
        self.xs[at.clamp(self.start, self.end) - self.start]
    }
}

pub struct Laid {
    pub shown: Shown,
    pub lines: Vec<Line>,
    /// Empty above the first line, and below the last.
    before: f32,
    after: f32,
    pub h: f32,
    pub(super) set: Set,
    /// From the left indent to the right one.
    across: (f32, f32),
}

impl Laid {
    /// The line a place is on. A place where the text wraps is the start of the next line.
    pub fn line_of(&self, at: usize) -> usize {
        self.lines.iter().rposition(|l| l.start <= at).unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: u32,
}

impl Rect {
    fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

pub struct ParBox {
    pub path: Vec<usize>,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub par: Rc<Laid>,
    /// Where it begins and ends to the mouse. `par.h` has space that is left out beside some paragraphs.
    pub span: (f32, f32),
}

/// A table or a cell, and which paragraphs are in it.
pub struct Area {
    pub path: Vec<usize>,
    pub at: Rect,
    pars: (usize, usize),
}

#[derive(Default)]
pub struct Sheet {
    pub pars: Vec<ParBox>,
    pub rects: Vec<Rect>,
    pub tables: Vec<Area>,
    pub cells: Vec<Area>,
    pub w: f32,
    pub h: f32,
}

/// What an input method has not finished yet.
pub struct Composing {
    pub at: Pos,
    pub text: String,
    pub look: Look,
}

/// What the style of a table says about one of its cells.
#[derive(Default)]
struct Dress {
    run: Vec<El>,
    par: Vec<El>,
    fill: Option<u32>,
    edges: Edges,
    /// Where text stands in a cell that is taller: 0 at the top, 1 in the middle, 2 at the bottom.
    down: u8,
}

/// The outer one is whether anything is said about it, the inner one is the line.
type Edge = Option<Option<(u32, u32)>>;

/// Top, right, bottom, left, and the ones between rows and between columns.
#[derive(Clone, Copy, Default)]
struct Edges([Edge; 6]);

impl Edges {
    fn read(e: Option<&El>) -> Edges {
        let one = |names: &[&str]| {
            let e = names.iter().find_map(|n| e?.find(n))?;
            Some(styles::line(e))
        };
        Edges([
            one(&["w:top"]),
            one(&["w:right", "w:end"]),
            one(&["w:bottom"]),
            one(&["w:left", "w:start"]),
            one(&["w:insideH"]),
            one(&["w:insideV"]),
        ])
    }

    fn over(&mut self, other: Edges) {
        for (own, new) in self.0.iter_mut().zip(other.0) {
            *own = new.or(*own);
        }
    }

    /// The four of a cell, which is at some sides of what these are about.
    fn cell(self, at: [bool; 4]) -> Edges {
        let [top, right, bottom, left, across, down] = self.0;
        let pick = |on, outer: Edge, inner: Edge| if on { outer } else { inner };
        let mut out = [None; 6];
        out[0] = pick(at[0], top, across);
        out[1] = pick(at[1], right, down);
        out[2] = pick(at[2], bottom, across);
        out[3] = pick(at[3], left, down);
        Edges(out)
    }
}

struct Known {
    block: Rc<Block>,
    width: u32,
    marker: Option<Marker>,
    dress: *const Dress,
    fill: Option<u32>,
    laid: Rc<Laid>,
    pass: u64,
}

/// What stays the same while a document is laid out.
struct Work<'a> {
    editor: &'a Editor,
    styles: Rc<Styles>,
    lists: Rc<Lists>,
    markers: HashMap<Vec<usize>, Marker>,
    composing: Option<&'a Composing>,
    pages: Rc<[Page]>,
    window: &'a Window,
}

/// The paper of a section and what is between its margins, in pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub wide: f32,
    pub high: f32,
    pub top: f32,
    pub bottom: f32,
    left: f32,
    /// Of the text, from the left margin on.
    width: f32,
    /// The height of a line of its grid.
    pitch: Option<f32>,
}

impl Page {
    /// From a `w:sectPr`.
    pub fn of(page: &El, zoom: f32) -> Page {
        let twips = |t: i32| t as f32 / 15. * zoom;
        let of = |part: &str, name: &str, other: i32| {
            let n = page.find(part).and_then(|e| e.number(name));
            twips(n.unwrap_or(other).clamp(-31680, 31680))
        };
        let wide = of("w:pgSz", "w:w", 11906).max(60. * zoom);
        let left = of("w:pgMar", "w:left", 1800).max(0.);
        let right = of("w:pgMar", "w:right", 1800).max(0.);
        let grid = page.find("w:docGrid").filter(|g| {
            let kind = g.attr("w:type").unwrap_or_default();
            matches!(&*kind, "lines" | "linesAndChars" | "snapToChars")
        });
        let pitch = grid
            .and_then(|g| g.number("w:linePitch"))
            .filter(|p| *p > 0);
        Page {
            wide,
            high: of("w:pgSz", "w:h", 16838).max(60. * zoom),
            top: of("w:pgMar", "w:top", 1440).abs(),
            bottom: of("w:pgMar", "w:bottom", 1440).abs(),
            left,
            width: (wide - left - right).max(40. * zoom),
            pitch: pitch.map(twips),
        }
    }

    /// From the upper margin to the lower one.
    pub fn room(&self) -> f32 {
        self.high - self.top - self.bottom
    }
}

/// What a cell passes on to the paragraphs in it.
#[derive(Clone)]
struct Inside {
    dress: Rc<Dress>,
    fill: Option<u32>,
}

type Shapes = HashMap<(Rc<Look>, bool, String), Rc<ShapedLine>>;

#[derive(Default)]
pub struct Layouter {
    pub zoom: f32,
    /// The paper of each section, on which no picture is higher than a page and nothing is that only the screen shows.
    /// On the screen all of a document is on the paper of its last section.
    paper: Option<Rc<[Page]>>,
    /// The section that is being laid out.
    nth: usize,
    pass: u64,
    looks: HashMap<Look, Rc<Look>>,
    /// Short pieces of text, which come again and again.
    shapes: Shapes,
    pars: HashMap<*const Block, Known>,
    dresses: HashMap<(Option<String>, Vec<&'static str>), Rc<Dress>>,
    plain: Rc<Dress>,
    /// The styles and lists everything above was laid out with.
    of: Option<(Rc<Styles>, Rc<Lists>)>,
}

fn dark(color: u32) -> bool {
    let of = |shift: u32| (color >> shift & 255) as f32;
    of(16) * 0.3 + of(8) * 0.59 + of(0) * 0.11 < 96.
}

impl Layouter {
    /// To lay a document out whose sections have these pages.
    pub fn paper(pages: Rc<[Page]>) -> Layouter {
        Layouter {
            zoom: 1.,
            paper: Some(pages),
            ..Default::default()
        }
    }

    /// Forgets what was laid out, for another zoom.
    pub fn reset(&mut self, zoom: f32) {
        *self = Layouter {
            zoom,
            ..Default::default()
        };
    }

    /// Twentieths of a point to pixels.
    fn twips(&self, t: i32) -> f32 {
        t as f32 / 15. * self.zoom
    }

    fn intern(&mut self, look: Look) -> Rc<Look> {
        let own = self.looks.entry(look);
        own.or_insert_with_key(|l| Rc::new(l.clone())).clone()
    }

    pub(super) fn size(&self, look: &Look) -> f32 {
        let full = look.size as f32 / 1.5 * self.zoom;
        if look.shift == 0 {
            full
        } else {
            full * 0.65
        }
    }

    fn shape(
        &mut self,
        look: &Rc<Look>,
        wide: bool,
        text: String,
        window: &Window,
    ) -> Rc<ShapedLine> {
        let short = text.len() <= 6;
        let key = (look.clone(), wide, text);
        if let Some(line) = short.then(|| self.shapes.get(&key)).flatten() {
            return line.clone();
        }
        let family = if wide { &look.east } else { &look.latin };
        let others = [&*look.east, "SimSun", "Microsoft YaHei", "Segoe UI Symbol"];
        let others = others.map(|f| styles::installed(f).to_owned()).to_vec();
        let run = TextRun {
            len: key.2.len(),
            font: Font {
                family: styles::installed(family).to_owned().into(),
                features: Default::default(),
                fallbacks: Some(FontFallbacks::from_fonts(others)),
                weight: if look.bold {
                    FontWeight::BOLD
                } else {
                    FontWeight::NORMAL
                },
                style: if look.italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                },
            },
            color: rgb(look.color.unwrap_or(INK)).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let size = px(self.size(look));
        let system = window.text_system();
        let line = Rc::new(system.shape_line(key.2.clone().into(), size, &[run], None));
        if short {
            self.shapes.insert(key, line.clone());
        }
        line
    }

    // ---- paragraphs ----

    fn show(&mut self, work: &Work, par: &Par, base: &Look, back: Option<u32>, out: &mut Shown) {
        let mut off = 0;
        let mut last: Option<(*const El, bool, bool, Rc<Look>)> = None;
        for item in &par.items {
            let step = item.what.len();
            if step == 0 {
                continue;
            }
            let link = item
                .within
                .iter()
                .any(|w| matches!(w.kind, Within::Link { .. }));
            let added = item.within.iter().any(|w| w.kind == Within::Added);
            let known = last
                .as_ref()
                .filter(|l| (l.0, l.1, l.2) == (Rc::as_ptr(&item.look), link, added));
            let look = match known {
                Some(l) => l.3.clone(),
                None => {
                    let mut look = work.styles.look(base, &item.look);
                    if added {
                        look.color = Some(ADDED);
                        look.underline = true;
                    } else if look.color.is_none() {
                        if link {
                            look.color = Some(LINK);
                            look.underline = true;
                        } else if look.back.or(back).is_some_and(dark) {
                            look.color = Some(0xffffff);
                        }
                    }
                    let look = self.intern(look);
                    last = Some((Rc::as_ptr(&item.look), link, added, look.clone()));
                    look
                }
            };
            match &item.what {
                _ if look.hidden => {}
                What::Text(text) if look.caps => {
                    let up = |c: char| {
                        let mut up = c.to_uppercase();
                        up.next().filter(|_| up.next().is_none()).unwrap_or(c)
                    };
                    let text: String = text.chars().map(up).collect();
                    out.push(&text, &look, off, 1, true);
                }
                What::Text(text) => out.push(text, &look, off, 1, true),
                What::Tab => out.push("\t", &look, off, 1, true),
                What::Break(e) => {
                    let kind = e.attr("w:type");
                    if self.paper.is_some() {
                        out.push("\n", &look, off, 0, true);
                        if kind.as_deref() == Some("page") {
                            out.turns.push(out.chars.len());
                        }
                        off += step;
                        continue;
                    }
                    let name = match kind.as_deref() {
                        Some("page") => "┄┄┄┄ 分页 ┄┄┄┄",
                        Some("column") => "┄┄┄┄ 分栏 ┄┄┄┄",
                        _ => "",
                    };
                    let note = self.intern(Look {
                        color: Some(NOTE),
                        ..(*look).clone()
                    });
                    out.push(name, &note, off, 0, false);
                    out.push("\n", &look, off, 0, true);
                }
                What::Object(object) => self.object(object, &look, off, out),
                What::Mark(_) => {}
            }
            off += step;
        }
    }

    fn object(&mut self, object: &Object, look: &Rc<Look>, off: usize, out: &mut Shown) {
        if let Some(picture) = &object.picture {
            out.pictures.insert(out.chars.len(), picture.clone());
            return out.push("\u{FFFC}", look, off, 0, true);
        }
        let look = if object.label.chars().count() < 2 {
            look.clone()
        } else {
            self.intern(Look {
                color: Some(NOTE),
                back: Some(0xf0f0f0),
                underline: false,
                ..(**look).clone()
            })
        };
        out.push(&object.label, &look, off, 0, true);
    }

    fn paragraph(
        &mut self,
        work: &Work,
        path: &[usize],
        par: &Par,
        inside: &Inside,
        width: f32,
    ) -> Laid {
        let (styles, lists) = (&work.styles, &work.lists);
        let set = styles.set(&par.props, &inside.dress.par, lists);
        let base = styles.base(&par.props, &inside.dress.run);
        let back = set.back.or(inside.fill);
        let none = El::new("w:rPr");
        let mark = styles.look(&base, par.props.find("w:rPr").unwrap_or(&none));
        let mut shown = Shown::default();
        if let (Some(Marker { text, .. }), Some(level)) = (
            work.markers.get(path),
            set.list.and_then(|l| lists.level(l)),
        ) {
            let mut look = styles.look(&mark, &level.look);
            look.underline = level.look.on("w:u").is_some() && look.underline;
            if look.color.is_none() && back.is_some_and(dark) {
                look.color = Some(0xffffff);
            }
            let look = self.intern(look);
            shown.push(text, &look, 0, 0, false);
            let part = match &*level.part {
                "space" => " ",
                "nothing" => "",
                _ => "\t",
            };
            shown.push(part, &look, 0, 0, false);
        }
        let mark = self.intern(mark);
        self.show(work, par, &base, back, &mut shown);
        if let Some(c) = work
            .composing
            .filter(|c| c.at.path == path && !c.text.is_empty())
        {
            let at = shown.place(c.at.at);
            let look = self.intern(Look {
                underline: true,
                ..c.look.clone()
            });
            let mut add = Shown::default();
            add.push(&c.text, &look, c.at.at, 0, false);
            let n = add.chars.len();
            shown.chars.splice(at..at, add.chars);
            shown.looks.splice(at..at, add.looks);
            shown.off.splice(at..at, add.off);
            shown.own.splice(at..at, add.own);
            let old = std::mem::take(&mut shown.pictures).into_iter();
            shown.pictures = old
                .map(|(i, p)| (if i >= at { i + n } else { i }, p))
                .collect();
            shown.composing = Some((at, at + n));
        }
        self.flow(work, set, &mark, shown, width)
    }

    /// The end of the stretch from `i` that is drawn in one: one look, one font.
    fn stretch(shown: &Shown, wide: &[bool], i: usize) -> usize {
        let same = |&e: &usize| {
            wide[e] == wide[i]
                && Rc::ptr_eq(&shown.looks[e], &shown.looks[i])
                && !matches!(shown.chars[e], '\t' | '\n' | OBJECT)
        };
        (i + 1..shown.chars.len())
            .take_while(same)
            .last()
            .unwrap_or(i)
            + 1
    }

    /// How wide each character is, and how large each picture.
    fn measure(
        &mut self,
        shown: &Shown,
        wide: &[bool],
        room: f32,
        work: &Work,
    ) -> (Vec<f32>, HashMap<usize, (f32, f32)>) {
        let paper = self.paper.is_some();
        let most = paper.then(|| work.pages[self.nth].room() * 0.96);
        let n = shown.chars.len();
        let mut adv = vec![0f32; n];
        let mut pictures = HashMap::new();
        let mut i = 0;
        while i < n {
            if let Some(p) = shown.pictures.get(&i) {
                let (w, h) = (
                    p.size.0 as f32 / 9525. * self.zoom,
                    p.size.1 as f32 / 9525. * self.zoom,
                );
                let high = most.map_or(1., |most| most / h.max(1.));
                let fit = (room / w.max(1.)).min(high).min(1.);
                pictures.insert(i, (w * fit, h * fit));
                adv[i] = w * fit;
                i += 1;
                continue;
            }
            if matches!(shown.chars[i], '\t' | '\n') {
                i += 1;
                continue;
            }
            let e = Self::stretch(shown, wide, i);
            let line = self.shape(
                &shown.looks[i],
                wide[i],
                shown.chars[i..e].iter().collect(),
                work.window,
            );
            let (mut at, mut x) = (0, 0.);
            for k in i..e {
                at += shown.chars[k].len_utf8();
                let to = if k + 1 == e {
                    f32::from(line.width())
                } else {
                    f32::from(line.x_for_index(at))
                };
                adv[k] = to - x;
                x = to;
            }
            i = e;
        }
        (adv, pictures)
    }

    fn flow(&mut self, work: &Work, set: Set, mark: &Rc<Look>, shown: Shown, width: f32) -> Laid {
        let em = shown
            .looks
            .first()
            .map_or(self.size(mark), |l| self.size(l));
        let along = |chars: i32, twips: i32| match chars {
            0 => self.twips(twips),
            n => n as f32 / 100. * em,
        };
        let left = along(set.left_chars, set.left);
        let first = (left + along(set.first_chars, set.first)).max(-left.abs() - 40. * self.zoom);
        let right = (width - along(set.right_chars, set.right)).max(left.max(first) + 8.);

        let wide = breaks::wide(&shown.chars);
        let (mut adv, pictures) = self.measure(&shown, &wide, right - left, work);
        let natural = adv.clone();
        // Word leaves a quarter of a character between Chinese and Latin letters or digits.
        for i in 1..shown.chars.len() {
            let (a, b) = (shown.chars[i - 1], shown.chars[i]);
            let latin = |c: char| c.is_ascii_alphanumeric();
            if breaks::ideograph(a) && latin(b) || latin(a) && breaks::ideograph(b) {
                adv[i - 1] += self.size(&shown.looks[i]) * 0.25;
            }
        }
        let every = self.twips(work.editor.tab());
        let mut stops: Vec<_> = set.tabs.iter().map(|t| (self.twips(t.0), t.1)).collect();
        if first < left {
            stops.push((left, Stop::Left));
        }
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        let chars = &shown.chars;
        let tab = |x: f32, i: usize, adv: &[f32]| {
            let Some(&(at, stop)) = stops.iter().find(|s| s.0 > x + 0.5) else {
                return ((x / every).floor() + 1.) * every - x;
            };
            let rest = (i + 1..chars.len()).take_while(|&k| !matches!(chars[k], '\t' | '\n'));
            let after: f32 = rest.map(|k| adv[k]).sum();
            let to = match stop {
                Stop::Left => at,
                Stop::Center => at - after / 2.,
                Stop::Right => at.min(right) - after,
            };
            (to - x).max(1.)
        };
        let ranges = breaks::lines(chars, &wide, &mut adv, first, left, right, &tab);

        let pitch = work.pages[self.nth].pitch.filter(|_| set.grid);
        let row = pitch.unwrap_or_else(|| self.twips(312));
        let space = |lines: i32, twips: i32| match lines {
            0 => self.twips(twips),
            n => n as f32 / 100. * row,
        };
        let before = space(set.before_lines, set.before);
        let after = space(set.after_lines, set.after);
        let mut y = before;
        let mut lines = Vec::with_capacity(ranges.len());
        for (n, r) in ranges.iter().enumerate() {
            let start = if n == 0 { first } else { left };
            let mut line = self.line(
                work,
                &set,
                mark,
                &shown,
                &wide,
                (&adv, &natural),
                &pictures,
                r,
                (start, right),
            );
            let tall = line.ink.0 + line.ink.1;
            line.h = if set.exact {
                self.twips(set.line)
            } else if set.least {
                tall.max(self.twips(set.line))
            } else {
                let on_grid = |p: f32| (tall / p - 0.02).ceil().max(1.) * p;
                pitch.map_or(tall, on_grid) * set.line as f32 / 240.
            };
            line.y = y;
            line.base = (line.h - tall) / 2. + line.ink.0;
            line.bars.iter_mut().for_each(|b| b.y += line.base);
            y += line.h;
            lines.push(line);
        }
        Laid {
            shown,
            lines,
            before,
            after,
            h: y + after,
            set,
            across: (left.min(first), right),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn line(
        &mut self,
        work: &Work,
        set: &Set,
        mark: &Rc<Look>,
        shown: &Shown,
        wide: &[bool],
        (adv, natural): (&[f32], &[f32]),
        pictures: &HashMap<usize, (f32, f32)>,
        r: &LineRange,
        (start, right): (f32, f32),
    ) -> Line {
        let mut adv = adv[r.start..r.end].to_vec();
        let room = right - start - r.width;
        let mut x = start;
        match set.align {
            Align::Center => x += room / 2.,
            Align::Right => x += room,
            Align::Justify if !r.last && room > 0. => {
                let gaps = breaks::gaps(&shown.chars, wide, r);
                for &g in &gaps {
                    adv[g - r.start] += room / gaps.len() as f32;
                }
            }
            _ => {}
        }
        let mut xs = Vec::with_capacity(adv.len() + 1);
        xs.push(x);
        for a in &adv {
            x += a;
            xs.push(x);
        }
        let mut out = Line {
            y: 0.,
            h: 0.,
            base: 0.,
            ink: (0., 0.),
            start: r.start,
            end: r.end,
            xs,
            pieces: Vec::new(),
            backs: Vec::new(),
            bars: Vec::new(),
            shots: Vec::new(),
        };
        let x = |i: usize| out.xs[i - r.start];
        let (mut above, mut below) = (0f32, 0f32);
        let mut i = r.start;
        while i < r.end {
            let look = shown.looks[i].clone();
            if let Some(&(w, h)) = pictures.get(&i) {
                above = above.max(h);
                out.shots.push(Shot {
                    at: i,
                    x: x(i),
                    w,
                    h,
                    rel: shown.pictures[&i].rel.clone(),
                });
                i += 1;
                continue;
            }
            let size = self.size(&look);
            let dy = match look.shift {
                0 => 0.,
                1 => -size * 0.5,
                _ => size * 0.2,
            };
            let mut e = i + 1;
            if !matches!(shown.chars[i], '\t' | '\n') {
                // What was moved apart is drawn apart.
                let same = |k: usize| (adv[k - r.start] - natural[k]).abs() < 0.01;
                let end = Self::stretch(shown, wide, i).min(r.end);
                while e < end && same(e - 1) {
                    e += 1;
                }
                let line = self.shape(
                    &look,
                    wide[i],
                    shown.chars[i..e].iter().collect(),
                    work.window,
                );
                above = above.max(f32::from(line.ascent) - dy);
                below = below.max(f32::from(line.descent) + dy);
                out.pieces.push(Piece { x: x(i), dy, line });
            }
            if shown.chars[i] != '\n' {
                if let Some(color) = look.back {
                    out.backs.push((x(i), x(e), color));
                }
                let mut bar = |y: f32| {
                    out.bars.push(Rect {
                        x: x(i),
                        y: dy + y,
                        w: x(e) - x(i),
                        h: (size / 18.).max(1.),
                        color: look.color.unwrap_or(INK),
                    });
                };
                if look.underline {
                    bar(size * 0.13);
                }
                if look.strike {
                    bar(-size * 0.3);
                }
            }
            i = e;
        }
        if out.pieces.is_empty() && out.shots.is_empty() {
            let look = shown.looks.get(r.start).unwrap_or(mark).clone();
            let line = self.shape(&look, true, "国".into(), work.window);
            (above, below) = (line.ascent.into(), line.descent.into());
        }
        out.ink = (above, below);
        out
    }

    // ---- the document ----

    pub fn document(
        &mut self,
        editor: &Editor,
        composing: Option<&Composing>,
        window: &Window,
    ) -> Sheet {
        let (styles, lists) = (editor.styles().clone(), editor.lists().clone());
        let same =
            |of: &(Rc<Styles>, Rc<Lists>)| Rc::ptr_eq(&of.0, &styles) && Rc::ptr_eq(&of.1, &lists);
        if !self.of.as_ref().is_some_and(same) {
            self.pars.clear();
            self.dresses.clear();
            self.of = Some((styles.clone(), lists.clone()));
        }
        self.pass += 1;
        self.nth = 0;
        let pages = self.paper.clone();
        let pages = pages.unwrap_or_else(|| Rc::new([Page::of(editor.page(), self.zoom)]));
        let work = Work {
            editor,
            markers: styles::markers(editor.blocks(), &styles, &lists),
            styles,
            lists,
            composing,
            pages,
            window,
        };
        let mut out = Sheet {
            w: work.pages[0].wide,
            ..Default::default()
        };
        let inside = Inside {
            dress: self.plain.clone(),
            fill: None,
        };
        let y = self.blocks(
            &work,
            editor.blocks(),
            &inside,
            &mut Vec::new(),
            None,
            work.pages[0].top,
            &mut out,
        );
        out.h = y + work.pages[self.nth].bottom;
        // What was not met belongs to an older text.
        if self.pars.len() > out.pars.len() * 2 + 64 {
            let pass = self.pass;
            self.pars.retain(|_, k| k.pass == pass);
        }
        if self.shapes.len() > 20_000 {
            self.shapes.clear();
        }
        out
    }

    fn known(
        &mut self,
        work: &Work,
        path: &[usize],
        block: &Rc<Block>,
        par: &Par,
        inside: &Inside,
        width: f32,
    ) -> Rc<Laid> {
        if work.composing.is_some_and(|c| c.at.path == path) {
            return Rc::new(self.paragraph(work, path, par, inside, width));
        }
        let marker = work.markers.get(path);
        let dress = Rc::as_ptr(&inside.dress);
        if let Some(k) = self.pars.get_mut(&Rc::as_ptr(block)) {
            let same = (k.width, k.dress, k.fill) == (width.to_bits(), dress, inside.fill);
            if same && k.marker.as_ref() == marker {
                k.pass = self.pass;
                return k.laid.clone();
            }
        }
        let laid = Rc::new(self.paragraph(work, path, par, inside, width));
        let known = Known {
            block: block.clone(),
            width: width.to_bits(),
            marker: marker.cloned(),
            dress,
            fill: inside.fill,
            laid: laid.clone(),
            pass: self.pass,
        };
        self.pars.insert(Rc::as_ptr(&known.block), known);
        laid
    }

    /// `room` is from where on and how wide a cell is; what is in none has the width of its section.
    #[allow(clippy::too_many_arguments)]
    fn blocks(
        &mut self,
        work: &Work,
        blocks: &[Rc<Block>],
        inside: &Inside,
        path: &mut Vec<usize>,
        room: Option<(f32, f32)>,
        mut y: f32,
        out: &mut Sheet,
    ) -> f32 {
        let mut last: Option<Rc<Laid>> = None;
        for (i, block) in blocks.iter().enumerate() {
            path.push(i);
            let page = &work.pages[self.nth];
            let (x, w) = room.unwrap_or((page.left, page.width));
            match &**block {
                Block::Par(par) => {
                    let laid = self.known(work, path, block, par, inside, w);
                    let set = &laid.set;
                    let near = last.as_ref().filter(|l| l.set.style == set.style);
                    let mut top = laid.before;
                    if let Some(l) = near {
                        // Paragraphs of one style can do without the space between them.
                        if set.contextual {
                            top = 0.;
                        }
                        if l.set.contextual {
                            y -= l.after;
                            if let Some(p) = out.pars.last_mut() {
                                p.span.1 = y;
                            }
                        }
                    }
                    let begins = y;
                    y -= laid.before - top;
                    let (from, to) = laid.across;
                    let body = Rect {
                        x: x + from,
                        y: y + laid.before,
                        w: to - from,
                        h: laid.h - laid.before - laid.after,
                        color: 0,
                    };
                    if let Some(color) = set.back {
                        out.rects.push(Rect { color, ..body });
                    }
                    // Paragraphs with the same borders have them around all of them.
                    let next = blocks.get(i + 1).map(|b| &**b);
                    let same = |other: &Set| (other.top, other.bottom) == (set.top, set.bottom);
                    let thick = |w: u32| (w as f32 / 6. * self.zoom).max(1.);
                    if let Some((w, color)) = set
                        .top
                        .filter(|_| !last.as_ref().is_some_and(|l| same(&l.set)))
                    {
                        let h = thick(w);
                        let y = body.y - h - 1.;
                        out.rects.push(Rect {
                            y,
                            h,
                            color,
                            ..body
                        });
                    }
                    let joined = matches!(next, Some(Block::Par(p)) if set.bottom.is_some()
                        && same(&work.styles.set(&p.props, &inside.dress.par, &work.lists)));
                    if let Some((w, color)) = set.bottom.filter(|_| !joined) {
                        let (y, h) = (body.y + body.h + 1., thick(w));
                        out.rects.push(Rect {
                            y,
                            h,
                            color,
                            ..body
                        });
                    }
                    if par.section().is_some() && self.paper.is_none() {
                        let y = y + laid.h - 1.;
                        for n in 0..(w / 8.) as usize {
                            let x = x + n as f32 * 8.;
                            out.rects.push(Rect {
                                x,
                                y,
                                w: 4.,
                                h: 1.,
                                color: 0xc4c9d0,
                            });
                        }
                    }
                    out.pars.push(ParBox {
                        path: path.clone(),
                        x,
                        y,
                        w,
                        par: laid.clone(),
                        span: (begins, y + laid.h),
                    });
                    y += laid.h;
                    last = Some(laid);
                    if room.is_none() && self.paper.is_some() && par.section().is_some() {
                        self.nth = (self.nth + 1).min(work.pages.len() - 1);
                        last = None;
                    }
                }
                Block::Held(held) => {
                    y = self.blocks(work, &held.blocks, inside, path, room, y, out);
                    last = None;
                }
                Block::Table(table) => {
                    y = self.table(work, table, path, (x, w), y, out);
                    last = None;
                }
                Block::Raw(_) => {}
            }
            path.pop();
        }
        y
    }

    // ---- tables ----

    /// What the style of a table says about cells to which `parts` of it apply.
    fn dress(
        &mut self,
        styles: &Styles,
        id: Option<&str>,
        parts: Vec<&'static str>,
        own: &Edges,
        at: [bool; 4],
    ) -> (Rc<Dress>, Edges) {
        let key = (id.map(str::to_owned), parts);
        let known = self.dresses.get(&key).cloned();
        let dress = known.unwrap_or_else(|| {
            let mut dress = Dress::default();
            let chain = styles.table_chain(id);
            let whole = chain.iter().map(|s| &s.el);
            let part = |name: &'static str| {
                let of = move |e: &&El| {
                    e.name == "w:tblStylePr" && e.attr("w:type").as_deref() == Some(name)
                };
                chain.iter().filter_map(move |s| s.el.els().find(of))
            };
            let all: Vec<&El> = whole.chain(key.1.iter().flat_map(|n| part(n))).collect();
            for e in all {
                dress.run.extend(e.find("w:rPr").cloned());
                dress.par.extend(e.find("w:pPr").cloned());
                let Some(cell) = e.find("w:tcPr") else {
                    continue;
                };
                if let Some(shade) = cell.find("w:shd") {
                    dress.fill = styles::fill(Some(shade));
                }
                dress.down = down(cell).unwrap_or(dress.down);
                dress.edges.over(Edges::read(cell.find("w:tcBorders")));
            }
            let dress = Rc::new(dress);
            self.dresses.insert(key.clone(), dress.clone());
            dress
        });
        let mut edges = own.cell(at);
        // A part of the style that is one row or column has its own outer lines.
        let row = key
            .1
            .iter()
            .any(|p| p.ends_with("Row") || p.ends_with("Horz"));
        let column = key
            .1
            .iter()
            .any(|p| p.ends_with("Col") || p.ends_with("Vert"));
        let at = [at[0] || row, at[1] || column, at[2] || row, at[3] || column];
        edges.over(dress.edges.cell(at));
        (dress, edges)
    }

    fn table(
        &mut self,
        work: &Work,
        table: &Table,
        path: &mut Vec<usize>,
        (x, w): (f32, f32),
        top: f32,
        out: &mut Sheet,
    ) -> f32 {
        let id = table.props.val("w:tblStyle");
        let chain = work.styles.table_chain(id.as_deref());
        // From the style to the table itself; the last to say something is right.
        let mut said: Vec<&El> = chain.iter().filter_map(|s| s.el.find("w:tblPr")).collect();
        said.push(&table.props);
        let say = |name: &str| said.iter().rev().find_map(|p| p.find(name));
        let mut own = Edges::default();
        for p in &said {
            own.over(Edges::read(p.find("w:tblBorders")));
        }
        let zoom = self.zoom;
        let margin = move |of: Option<&El>, names: [&str; 2]| {
            let of = of?;
            let e = of.find(names[0]).or_else(|| of.find(names[1]))?;
            Some(e.number("w:w")?.clamp(0, 5000) as f32 / 15. * zoom)
        };
        let sides = [
            ["w:left", "w:start"],
            ["w:right", "w:end"],
            ["w:top"; 2],
            ["w:bottom"; 2],
        ];
        let usual = [self.twips(108), self.twips(108), 0., 0.];
        let mut pads = usual;
        for (pad, side) in pads.iter_mut().zip(sides) {
            let all = said.iter().rev();
            *pad = all
                .filter_map(|p| margin(p.find("w:tblCellMar"), side))
                .next()
                .unwrap_or(*pad);
        }

        let spans = edit::grid(table);
        let count = spans.iter().flatten().map(|s| s.0 + s.1).max().unwrap_or(0);
        if count == 0 {
            return top;
        }
        let grid = table.grid.els().filter(|e| e.name == "w:gridCol");
        let mut wide: Vec<f32> = grid
            .map(|e| self.twips(e.number("w:w").unwrap_or(0).max(0)))
            .collect();
        wide.resize(count, 0.);
        if wide.iter().any(|w| *w < 1.) {
            // The grid says nothing; the cells may.
            for (cells, row) in spans.iter().zip(&table.rows) {
                for (&(a, n), cell) in cells.iter().zip(&row.cells) {
                    let own = cell.props.find("w:tcW");
                    let own = own.filter(|e| e.attr("w:type").as_deref() == Some("dxa"));
                    if let Some(own) = own.and_then(|e| e.number("w:w")).filter(|_| n == 1) {
                        wide[a] = wide[a].max(self.twips(own.max(0)));
                    }
                }
            }
            let (some, empty) = (
                wide.iter().sum::<f32>(),
                wide.iter().filter(|w| **w < 1.).count(),
            );
            let each = ((w - some) / empty.max(1) as f32).max(w / count as f32 / 2.);
            wide.iter_mut().filter(|w| **w < 1.).for_each(|w| *w = each);
        }
        let full: f32 = wide.iter().sum();
        let share = say("w:tblW").filter(|e| e.attr("w:type").as_deref() == Some("pct"));
        let share = share.and_then(|e| e.number("w:w")).filter(|n| *n > 0);
        let want = share.map_or(full, |n| w * n as f32 / 5000.);
        // A table that is wider than the paper would run off it.
        let fit = want.min(w * 1.08) / full;
        let mut xs = vec![0f32];
        for w in &wide {
            xs.push(xs[xs.len() - 1] + w * fit);
        }
        let full = xs[count];
        let jc = table.props.val("w:jc").unwrap_or_default();
        let x = match &*jc {
            "center" => x + (w - full) / 2.,
            "right" | "end" => x + w - full,
            _ => {
                let indent = say("w:tblInd").and_then(|e| e.number("w:w"));
                x + indent.map_or(-pads[0].min(usual[0]), |n| self.twips(n))
            }
        };
        let shape = Shape::of(table, &said, spans, count);

        let mut ys = vec![top];
        // The fills and lines of a table are under those of a table inside it.
        let under = out.rects.len();
        let first = out.pars.len();
        let mut boxes: Vec<CellBox> = Vec::new();
        for (r, row) in table.rows.iter().enumerate() {
            let y = ys[r];
            let props = row.props.iter().find(|p| p.name == "w:trPr");
            let tall = props.and_then(|p| p.find("w:trHeight"));
            let fixed = tall.is_some_and(|e| e.attr("w:hRule").as_deref() == Some("exact"));
            let least = tall.and_then(|e| e.number("w:val")).unwrap_or(0);
            let mut h = self.twips(least.max(0));
            for (c, cell) in row.cells.iter().enumerate() {
                let (a, n) = shape.spans[r][c];
                if edit::merge(cell) == Merge::On && r > 0 {
                    continue;
                }
                let end = shape.last(table, r, a, n);
                let at = [r == 0, a + n >= count, end + 1 == table.rows.len(), a == 0];
                let (dress, mut edges) =
                    self.dress(&work.styles, id.as_deref(), shape.parts(r, a, n), &own, at);
                edges.over(Edges::read(cell.props.find("w:tcBorders")));
                let fill = match cell.props.find("w:shd") {
                    Some(shade) => styles::fill(Some(shade)),
                    None => dress.fill,
                };
                let inside = Inside { dress, fill };
                let own = cell.props.find("w:tcMar");
                let pad = |n: usize| margin(own, sides[n]).unwrap_or(pads[n]);
                let left = x + xs[a] + pad(0);
                let width = (xs[a + n] - xs[a] - pad(0) - pad(1)).max(8.);
                let (pars, rects) = (out.pars.len(), out.rects.len());
                path.extend([r, c]);
                let bottom = self.blocks(
                    work,
                    &cell.blocks,
                    &inside,
                    path,
                    Some((left, width)),
                    y + pad(2),
                    out,
                ) + pad(3);
                if end == r && !fixed {
                    h = h.max(bottom - y);
                }
                boxes.push(CellBox {
                    path: path.clone(),
                    row: (r, end),
                    x: (x + xs[a], x + xs[a + n]),
                    tall: bottom - y,
                    down: down(&cell.props).unwrap_or(inside.dress.down),
                    fill,
                    edges,
                    pars: (pars, out.pars.len()),
                    rects: (rects, out.rects.len()),
                });
                path.truncate(path.len() - 2);
            }
            // The last row of merged cells takes what of their text is left.
            for b in boxes.iter().filter(|b| b.row.1 == r && b.row.0 < r) {
                h = h.max(b.tall - (y - ys[b.row.0]));
            }
            ys.push(y + h.max(4.));
        }
        let mut drawn = Vec::new();
        for b in boxes {
            let at = Rect {
                x: b.x.0,
                y: ys[b.row.0],
                w: b.x.1 - b.x.0,
                h: ys[b.row.1 + 1] - ys[b.row.0],
                color: b.fill.unwrap_or(0),
            };
            let dy = (at.h - b.tall).max(0.) * f32::from(b.down) / 2.;
            if dy > 0. {
                out.pars[b.pars.0..b.pars.1]
                    .iter_mut()
                    .for_each(|p| p.y += dy);
                out.rects[b.rects.0..b.rects.1]
                    .iter_mut()
                    .for_each(|r| r.y += dy);
                let inner =
                    |a: &&mut Area| a.path.len() > b.path.len() && a.path.starts_with(&b.path);
                out.cells
                    .iter_mut()
                    .filter(inner)
                    .for_each(|a| a.at.y += dy);
                out.tables
                    .iter_mut()
                    .filter(inner)
                    .for_each(|a| a.at.y += dy);
            }
            if b.fill.is_some() {
                drawn.push((0, at));
            }
            for (n, edge) in b.edges.0.iter().take(4).enumerate() {
                let Some((width, color)) = edge.flatten() else {
                    continue;
                };
                let t = (width as f32 / 6. * self.zoom).clamp(1., 10.);
                let half = (t / 2.).floor();
                let mut r = Rect { color, ..at };
                match n {
                    0 => (r.x, r.w, r.y, r.h) = (at.x - half, at.w + t, at.y - half, t),
                    1 => (r.x, r.w) = (at.x + at.w - half, t),
                    2 => (r.x, r.w, r.y, r.h) = (at.x - half, at.w + t, at.y + at.h - half, t),
                    _ => (r.x, r.w) = (at.x - half, t),
                }
                drawn.push((1, r));
            }
            out.cells.push(Area {
                path: b.path,
                at,
                pars: b.pars,
            });
        }
        // Lines go over the fills of the cells beside them.
        drawn.sort_by_key(|d| d.0);
        out.rects
            .splice(under..under, drawn.into_iter().map(|d| d.1));
        let bottom = ys[table.rows.len()];
        out.tables.push(Area {
            path: path.clone(),
            at: Rect {
                x,
                y: top,
                w: full,
                h: bottom - top,
                color: 0,
            },
            pars: (first, out.pars.len()),
        });
        bottom
    }
}

struct CellBox {
    path: Vec<usize>,
    /// The first row and the last.
    row: (usize, usize),
    x: (f32, f32),
    tall: f32,
    down: u8,
    fill: Option<u32>,
    edges: Edges,
    pars: (usize, usize),
    rects: (usize, usize),
}

fn down(cell: &El) -> Option<u8> {
    Some(match &*cell.val("w:vAlign")? {
        "center" => 1,
        "bottom" => 2,
        _ => 0,
    })
}

/// Where the cells of a table are, and which parts of its style it wants.
struct Shape {
    spans: Vec<Vec<(usize, usize)>>,
    columns: usize,
    /// The first and last row, the first and last column, stripes across and stripes down.
    wants: [bool; 6],
    /// How many rows and columns a stripe has.
    stripe: (usize, usize),
}

impl Shape {
    fn of(table: &Table, said: &[&El], spans: Vec<Vec<(usize, usize)>>, columns: usize) -> Shape {
        let look = table.props.find("w:tblLook");
        let code = look.and_then(|l| l.attr("w:val"));
        let code = code
            .and_then(|c| u32::from_str_radix(&c, 16).ok())
            .unwrap_or(0x04a0);
        let on = |name: &str, bit: u32| match look.and_then(|l| l.attr(name)) {
            Some(v) => matches!(&*v, "1" | "true" | "on"),
            None => code & bit != 0,
        };
        let size = |name: &str| {
            let n = said
                .iter()
                .rev()
                .find_map(|p| p.find(name)?.number("w:val"));
            n.unwrap_or(1).max(1) as usize
        };
        Shape {
            spans,
            columns,
            wants: [
                on("w:firstRow", 0x20),
                on("w:lastRow", 0x40),
                on("w:firstColumn", 0x80),
                on("w:lastColumn", 0x100),
                !on("w:noHBand", 0x200),
                !on("w:noVBand", 0x400),
            ],
            stripe: (size("w:tblStyleRowBandSize"), size("w:tblStyleColBandSize")),
        }
    }

    /// The last row of a cell that goes on downwards.
    fn last(&self, table: &Table, r: usize, a: usize, n: usize) -> usize {
        let mut last = r;
        while let Some(row) = self.spans.get(last + 1) {
            let on = row.iter().position(|s| *s == (a, n));
            let on = on.map(|c| edit::merge(&table.rows[last + 1].cells[c]));
            if on != Some(Merge::On)
                || edit::merge(&table.rows[r].cells[self.at(r, a)]) == Merge::No
            {
                break;
            }
            last += 1;
        }
        last
    }

    fn at(&self, r: usize, a: usize) -> usize {
        self.spans[r].iter().position(|s| s.0 == a).unwrap_or(0)
    }

    /// The parts of the style that apply to a cell, the most general first.
    fn parts(&self, r: usize, a: usize, n: usize) -> Vec<&'static str> {
        let rows = self.spans.len();
        let [top, bottom, left, right, across, down] = self.wants;
        let top = top && r == 0;
        let bottom = bottom && r + 1 == rows && rows > 1;
        let left = left && a == 0;
        let right = right && a + n >= self.columns && self.columns > 1;
        let mut out = Vec::new();
        if down && !left && !right {
            let odd = (a - usize::from(self.wants[2]).min(a)) / self.stripe.1 % 2;
            out.push(["band1Vert", "band2Vert"][odd]);
        }
        if across && !top && !bottom {
            let odd = (r - usize::from(self.wants[0]).min(r)) / self.stripe.0 % 2;
            out.push(["band1Horz", "band2Horz"][odd]);
        }
        let mut on = |yes: bool, name| {
            if yes {
                out.push(name);
            }
        };
        on(left, "firstCol");
        on(right, "lastCol");
        on(top, "firstRow");
        on(bottom, "lastRow");
        on(top && right, "neCell");
        on(top && left, "nwCell");
        on(bottom && right, "seCell");
        on(bottom && left, "swCell");
        out
    }
}

impl Sheet {
    pub fn find(&self, path: &[usize]) -> Option<&ParBox> {
        let at = self
            .pars
            .binary_search_by(|p| p.path.as_slice().cmp(path))
            .ok()?;
        self.pars.get(at)
    }

    /// The paragraph and the place in it that are nearest to a point.
    pub fn hit(&self, x: f32, y: f32) -> Option<(&ParBox, usize)> {
        // The innermost cell is the one with the longest way to it.
        let cells = self.cells.iter().filter(|c| c.at.has(x, y));
        let cell = cells.max_by_key(|c| c.path.len());
        let near = cell.map_or(&self.pars[..], |c| &self.pars[c.pars.0..c.pars.1]);
        let away = |v: f32, a: f32, b: f32| (a - v).max(v - b).max(0.);
        let far = |p: &ParBox| (away(y, p.span.0, p.span.1 - 0.01), away(x, p.x, p.x + p.w));
        let nearer = |a: &&ParBox, b: &&ParBox| {
            let (a, b) = (far(a), far(b));
            a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
        };
        let p = near.iter().min_by(nearer)?;
        let lines = &p.par.lines;
        let line = lines.iter().position(|l| y - p.y < l.y + l.h);
        let line = line.unwrap_or(lines.len() - 1);
        let l = &lines[line];
        let mut at = l.start;
        while at < l.end && p.x + (l.xs[at - l.start] + l.xs[at + 1 - l.start]) / 2. < x {
            at += 1;
        }
        // The end of a wrapped line is the start of the next one; the line that was meant is this one.
        if at == l.end && line + 1 < lines.len() && at > l.start {
            at -= 1;
        }
        Some((p, at))
    }

    /// Where the caret is drawn: left, top and height. `composed` is before what the input method has, or after it.
    pub fn caret(&self, at: &Pos, before: bool) -> Option<(f32, f32, f32)> {
        let p = self.find(&at.path)?;
        let place = match p.par.shown.composing {
            Some(c) if before => c.0,
            Some(c) => c.1,
            None => p.par.shown.place(at.at),
        };
        let l = &p.par.lines[p.par.line_of(place)];
        Some((
            p.x + l.x(place),
            p.y + l.y + l.base - l.ink.0,
            l.ink.0 + l.ink.1,
        ))
    }
}
