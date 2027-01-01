//! One item of a [`Flow`] as it is seen where it has so much room: Windows lays out its letters, and what is around them is
//! put beside them.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::btree_map::{BTreeMap, Entry};
use std::ops::Range;

use preview_text::body::HIGH as CODE_HIGH;
use preview_text::character::{begins_right, write, Sign};
use preview_text::seek::{Mark, Seek};
use preview_window::body::Area;
use preview_window::look::{Color, Look};
use preview_window::{Aligned, Face, Painter, Prose, Set};

use crate::document::{Align, Kind, Leaf};
use crate::flow::{Flow, Item, Mark as In, What, NOTHING, WIDEST};
use crate::link::Goes;
use crate::page::High;
use crate::shots::{self, Shots};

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
/// Around a picture, above and below it and to the next one beside it, in letters.
const GAP: f32 = 0.45;
/// Around one that is selected, in units.
const FRAME: f32 = 3.0;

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
    /// A link that is not opened.
    Blocked,
    Quiet,
}

/// Letters that are laid out.
#[derive(Debug, Default)]
pub(crate) struct Words {
    /// What is seen of them.
    text: String,
    /// Where they are in [`Flow::reading`], and which of them are seen as something else.
    pub at: Range<usize>,
    signs: Vec<Sign>,
    faces: Vec<(Range<usize>, Face)>,
    tints: Vec<(Range<usize>, Tint)>,
    /// Which of them are code, that has something behind it.
    codes: Vec<Range<usize>>,
    /// Where these are, once somebody asked: Windows looks for each of them anew.
    behind: OnceCell<Vec<Area>>,
    /// The same for the links that are not opened: there are dashes under them.
    blocked: OnceCell<Vec<Area>>,
    pub set: Set,
    high: f32,
}

fn is_blocked(flow: &Flow, link: u32) -> bool {
    let link = flow.document.links.get(link as usize);
    link.is_some_and(|link| matches!(link.goes, Goes::Nowhere(_)))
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
        let first = all.partition_point(|span| span.end <= part.start);
        let mut words = Words {
            at: part.start as usize..part.end as usize,
            ..Words::default()
        };
        for (n, span) in all.iter().enumerate().skip(first) {
            let start = n.checked_sub(1).map_or(leaf.text.start, |n| all[n].end);
            if start >= part.end {
                break;
            }
            let from = words.text.len();
            let text = start.max(part.start)..span.end.min(part.end);
            let begins = text.start as usize;
            write(flow.text(&text), begins, &mut words.text, &mut words.signs);
            let here = from..words.text.len();
            if here.is_empty() {
                continue;
            }
            let style = span.style;
            let face = Face {
                is_bold: style.is_bold || how.is_bold,
                is_slanted: style.is_slanted,
                is_struck: style.is_struck,
                is_under: span.link.is_some_and(|link| !is_blocked(flow, link)),
                is_code: style.is_code || style.is_markup || how.is_markup,
            };
            if face != Face::default() {
                words.faces.push((here.clone(), face));
            }
            if style.is_code {
                words.codes.push(here.clone());
            }
            let tint = if let Some(link) = span.link {
                let is_it = is_blocked(flow, link);
                Some(if is_it { Tint::Blocked } else { Tint::Link })
            } else if span.picture.is_some() || style.is_markup {
                Some(Tint::Quiet)
            } else {
                None
            };
            words.tints.extend(tint.map(|tint| (here, tint)));
        }
        words.sign();
        words
    }

    /// What was written out is quiet, whatever it is in.
    fn sign(&mut self) {
        if self.signs.is_empty() {
            return;
        }
        // Several after another are one.
        let mut signs: Vec<Range<usize>> = Vec::new();
        for sign in &self.signs {
            match signs.last_mut().filter(|l| l.end == sign.shown.start) {
                Some(last) => last.end = sign.shown.end,
                None => signs.push(sign.shown.clone()),
            }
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

    /// Where that place of the reading is in what is seen, or the nearest one that is.
    fn shown(&self, at: usize) -> usize {
        let at = at.clamp(self.at.start, self.at.end);
        let n = self.signs.partition_point(|sign| sign.at.end <= at);
        match self.signs.get(n) {
            Some(sign) if sign.at.start < at => sign.shown.start,
            _ => {
                let (from, shown) = self.before(n);
                shown + at - from
            }
        }
    }

    /// The other way round. Within a sign it is the nearer end of that, or where it begins if it is what is `under` a point.
    fn place(&self, shown: usize, under: bool) -> usize {
        let n = self.signs.partition_point(|sign| sign.shown.end <= shown);
        match self.signs.get(n) {
            Some(sign) if sign.shown.start < shown => {
                let is_late = shown - sign.shown.start > sign.shown.len() / 2;
                if is_late && !under {
                    sign.at.end
                } else {
                    sign.at.start
                }
            }
            _ => {
                let (from, before) = self.before(n);
                from + shown - before
            }
        }
    }

    /// Where the sign before the one with that number ends, in the reading and as it is seen.
    fn before(&self, n: usize) -> (usize, usize) {
        let last = n.checked_sub(1).map(|n| &self.signs[n]);
        last.map_or((self.at.start, 0), |sign| (sign.at.end, sign.shown.end))
    }

    fn rows(&self) -> usize {
        self.set.rows.len()
    }

    /// In which row that place of the reading is. Only ask Windows how far to the right if needed.
    fn spot(&self, at: usize, with_x: bool) -> (usize, f32) {
        let shown = self.shown(at);
        let row = self.set.rows.partition_point(|start| *start <= shown);
        let place = |laid: &preview_window::Laid| laid.place(&self.text, shown).0;
        let x = self.set.laid.as_ref().filter(|_| with_x).map_or(0.0, place);
        (row.saturating_sub(1), x)
    }

    /// The place in that row that is nearest to `x`, or where what is `under` it begins. The end of the row is where the next one
    /// begins, unless something ends it.
    pub fn at(&self, row: usize, x: f32, under: bool) -> usize {
        let Some(laid) = &self.set.laid else {
            return self.at.start;
        };
        let row = row.min(self.rows().saturating_sub(1));
        let y = (row as f32 + 0.5) * self.high;
        let start = self.set.rows.get(row).copied().unwrap_or_default();
        let next = self.set.rows.get(row + 1).copied();
        let end = next.map_or(self.text.len(), |next| {
            next - usize::from(self.text[..next].ends_with('\n'))
        });
        let shown = laid
            .at(&self.text, (x, y), under)
            .clamp(start, end.max(start));
        self.place(shown, under)
    }

    /// Where that part of the reading is seen, from where these begin.
    pub fn areas(&self, part: &Range<usize>) -> Vec<Area> {
        let part = self.shown(part.start)..self.shown(part.end);
        let Some(laid) = self.set.laid.as_ref().filter(|_| !part.is_empty()) else {
            return Vec::new();
        };
        let areas = laid.areas(&self.text, &[part]).into_iter();
        areas.map(|piece| piece.area).collect()
    }

    /// Draws them from there on, with what is selected and found in them. Of what is behind them only what is seen.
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
            Tint::Blocked | Tint::Quiet => to.look.quiet,
        };
        let colours: Vec<_> = self
            .tints
            .iter()
            .map(|(r, t)| (r.clone(), colour(t)))
            .collect();
        let marks = press.seek.marks(&self.at, to.look);
        let parts = marks
            .iter()
            .map(|m| self.shown(m.at.start)..self.shown(m.at.end));
        let places = laid.areas(&self.text, &parts.collect::<Vec<_>>());
        let places = places.into_iter().map(|piece| {
            let (from, at) = (piece.area.x + x, piece.area.y + y);
            // In whole dots, or there is a line between two of them.
            let area = Area {
                x: press.dots(from),
                y: at,
                w: press.dots(from + piece.area.w) - press.dots(from),
                h: self.high,
            };
            (&marks[piece.part], area)
        });
        let is_seen = |at: &Area| at.y + at.h > press.seen.start && at.y < press.seen.end;
        let places: Vec<_> = places.filter(|(_, at)| is_seen(at)).collect();
        places.iter().for_each(|(mark, at)| mark.draw(to, *at));
        // Letters that are in that colour anyway are there.
        let differs = |mark: &Mark| !colours.is_empty() || mark.text != to.look.text;
        let places: Vec<_> = places.into_iter().filter(|(m, _)| differs(m)).collect();
        let over: Vec<_> = places.iter().map(|(mark, at)| (*at, mark.text)).collect();
        to.laid(laid, &self.text, (x, y), &colours, &over, |n| {
            let (mark, at) = places[n];
            mark.draw(to, at);
        });
        self.dash(press, laid, (x, y));
    }

    /// Has a line of dashes be under the links that are not opened: they are to look different also to who sees no colours.
    fn dash(&self, press: &Press, laid: &preview_window::Laid, (x, y): (f32, f32)) {
        let of =
            |(range, tint): &(Range<usize>, Tint)| (*tint == Tint::Blocked).then(|| range.clone());
        let blocked = self.blocked.get_or_init(|| {
            let parts: Vec<_> = self.tints.iter().filter_map(of).collect();
            if parts.is_empty() {
                return Vec::new();
            }
            let all = laid.areas(&self.text, &parts).into_iter();
            all.map(|piece| piece.area).collect()
        });
        let first = blocked.partition_point(|area| area.y + area.h + y <= press.seen.start);
        let seen = blocked[first..].iter();
        for area in seen.take_while(|area| area.y + y < press.seen.end) {
            let end = x + area.x + area.w;
            let mut dash = Area {
                x: press.dots(x + area.x),
                y: press.dots(area.y + y + Prose::base(self.high) + 2.0),
                w: 4.0,
                h: 1.0,
            };
            while dash.x < end {
                let w = dash.w.min(end - dash.x);
                press.to.fill(Area { w, ..dash }, press.to.look.quiet);
                dash.x += 7.0;
            }
        }
    }
}

/// The text of a leaf or a cell, or a part of that, with the pictures that are in it: one thing under another.
#[derive(Debug, Default)]
pub(crate) struct Stack {
    pub at: Range<usize>,
    pieces: Vec<Piece>,
    /// Pictures that are not seen yet: where they are in what is read, and how much room there is for them in dots.
    waits: Vec<(u32, usize, u32)>,
    /// How much room it takes.
    pub high: f32,
    pub wide: f32,
}

#[derive(Debug)]
struct Piece {
    x: f32,
    /// Where its first row begins, which may have several pictures beside each other, and how many rows are before that.
    y: f32,
    row: usize,
    what: Thing,
}

#[derive(Debug)]
enum Thing {
    Words(Words),
    Picture(Frame),
}

/// A picture that is seen.
#[derive(Clone, Debug)]
struct Frame {
    at: Range<usize>,
    picture: u32,
    /// How much room there is for it, and how large it is, in dots.
    room: u32,
    size: (u32, u32),
    /// The same in units, and how much of its row is above it.
    wide: f32,
    high: f32,
    over: f32,
    /// Of its row.
    all: f32,
}

/// Where a place of the reading is in a [`Stack`]: in which row, where that begins and how high it is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Within {
    pub row: usize,
    pub x: f32,
    pub y: f32,
    pub high: f32,
}

impl Piece {
    fn at(&self) -> &Range<usize> {
        match &self.what {
            Thing::Words(words) => &words.at,
            Thing::Picture(frame) => &frame.at,
        }
    }

    fn rows(&self) -> usize {
        match &self.what {
            Thing::Words(words) => words.rows(),
            Thing::Picture(_) => 1,
        }
    }

    fn high(&self) -> f32 {
        match &self.what {
            Thing::Words(words) => words.all(),
            Thing::Picture(frame) => frame.all,
        }
    }

    fn area(&self, frame: &Frame) -> Area {
        Area {
            x: self.x,
            y: self.y + frame.over,
            w: frame.wide,
            h: frame.high,
        }
    }
}

impl Stack {
    /// How many rows there are above each other.
    pub fn rows(&self) -> usize {
        self.pieces.last().map_or(0, |last| last.row + last.rows())
    }

    /// Whether a picture is to come where that is in what is read.
    pub fn waits_at(&self, flow: &Flow, at: usize) -> bool {
        self.waits.iter().any(|(n, _, _)| {
            let said = flow.pictures.get(*n as usize);
            said.is_some_and(|said| (said.at.start as usize..said.at.end as usize).contains(&at))
        })
    }

    /// What each row begins with in what is read, and how far down that is.
    fn starts(&self) -> Vec<(u32, f32)> {
        let mut all: Vec<(u32, f32)> = Vec::new();
        let mut add = |at: usize, y: f32| {
            // What is written out may take several rows, and is one letter.
            if all.last().is_none_or(|(last, _)| (*last as usize) < at) {
                all.push((at as u32, y));
            }
        };
        let mut row = None;
        for piece in &self.pieces {
            let begins = row.replace(piece.row) != Some(piece.row);
            match &piece.what {
                Thing::Words(words) => {
                    for (n, shown) in words.set.rows.iter().enumerate() {
                        add(words.place(*shown, true), piece.y + n as f32 * words.high);
                    }
                }
                Thing::Picture(frame) if begins => add(frame.at.start, piece.y),
                Thing::Picture(_) => {}
            }
        }
        all
    }

    /// The row that is so far down, or the nearest one.
    pub fn row_at(&self, y: f32) -> usize {
        let after = self.pieces.partition_point(|piece| piece.y <= y);
        let Some(piece) = self.pieces.get(after.saturating_sub(1)) else {
            return 0;
        };
        let more = match &piece.what {
            Thing::Words(words) => ((y - piece.y) / words.high).max(0.0) as usize,
            Thing::Picture(_) => 0,
        };
        piece.row + more.min(piece.rows().saturating_sub(1))
    }

    /// The place in that row that is nearest to `x`, or where what is `under` it begins ([`Words::at`]).
    pub fn at(&self, row: usize, x: f32, under: bool) -> usize {
        let row = row.min(self.rows().saturating_sub(1));
        let after = self.pieces.partition_point(|piece| piece.row <= row);
        let Some(last) = self.pieces.get(after.saturating_sub(1)) else {
            return self.at.start;
        };
        let piece = match &last.what {
            Thing::Words(words) => return words.at(row - last.row, x - last.x, under),
            Thing::Picture(_) => {
                let beside = self.pieces[..after].iter().rev();
                let mut beside = beside.take_while(|piece| piece.row == last.row);
                beside.find(|piece| piece.x <= x)
            }
        };
        let first = self.pieces.partition_point(|piece| piece.row < last.row);
        let piece = piece.unwrap_or(&self.pieces[first]);
        let (at, w) = match &piece.what {
            Thing::Picture(frame) => (&frame.at, frame.wide),
            Thing::Words(words) => (&words.at, 0.0),
        };
        if under || x < piece.x + w / 2.0 {
            at.start
        } else {
            at.end
        }
    }

    pub fn spot(&self, at: usize) -> Within {
        self.locate(at, true)
    }

    fn locate(&self, at: usize, with_x: bool) -> Within {
        let after = self.pieces.partition_point(|piece| piece.at().start <= at);
        let Some(piece) = self.pieces.get(after.saturating_sub(1)) else {
            return Within::default();
        };
        match &piece.what {
            Thing::Words(words) => {
                let (row, x) = words.spot(at, with_x);
                Within {
                    row: piece.row + row,
                    x: piece.x + x,
                    y: piece.y + row as f32 * words.high,
                    high: words.high,
                }
            }
            Thing::Picture(frame) => Within {
                row: piece.row,
                x: piece.x + if at >= frame.at.end { frame.wide } else { 0.0 },
                y: piece.y,
                high: frame.all,
            },
        }
    }

    /// Where that part of the reading is seen, from where this begins.
    pub fn areas(&self, part: &Range<usize>) -> Vec<Area> {
        let mut all = Vec::new();
        for piece in &self.pieces {
            let at = piece.at();
            if at.start >= part.end || at.end <= part.start {
                continue;
            }
            match &piece.what {
                Thing::Words(words) => {
                    all.extend(words.areas(part).into_iter().map(|area| Area {
                        x: piece.x + area.x,
                        y: piece.y + area.y,
                        ..area
                    }));
                }
                Thing::Picture(frame) => all.push(piece.area(frame)),
            }
        }
        all
    }

    /// The pictures there are to be: how much room there is for each, from where to where it is, and the same down.
    pub fn needs(&self, scale: f32, mut each: impl FnMut(u32, u32, Range<f32>, Range<f32>)) {
        for piece in &self.pieces {
            if let Thing::Picture(frame) = &piece.what {
                let y = piece.y + frame.over;
                let x = piece.x..piece.x + frame.wide;
                each(frame.picture, frame.room, x, y..y + frame.high);
            }
        }
        for (picture, at, room) in &self.waits {
            // It may take the whole width, so only the row matters.
            let spot = self.locate(*at, false);
            let x = 0.0..*room as f32 / scale;
            each(*picture, *room, x, spot.y..spot.y + spot.high);
        }
    }

    pub fn draw(&self, press: &Press, (x, y): (f32, f32)) {
        for piece in &self.pieces {
            let top = y + piece.y;
            if top + piece.high() <= press.seen.start || top >= press.seen.end {
                continue;
            }
            match &piece.what {
                Thing::Words(words) => words.draw(press, (x + piece.x, top)),
                Thing::Picture(frame) => {
                    let area = piece.area(frame);
                    press.picture(frame, (x + area.x, y + area.y));
                }
            }
        }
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
        words: Box<Words>,
    },
    /// It is a sign, and `at` that place of [`Flow::reading`].
    ToDo {
        x: f32,
        is_done: bool,
        at: Range<usize>,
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
    Text(Stack),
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
    laid: RefCell<BTreeMap<usize, Stack>>,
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

    /// Whether a picture is to come in one that is laid out.
    pub fn waits(&self) -> bool {
        self.laid
            .borrow()
            .values()
            .any(|stack| !stack.waits.is_empty())
    }

    /// The one that is so far from where the first begins.
    pub fn column(&self, x: f32) -> usize {
        let after = self.edges.partition_point(|edge| *edge <= x);
        after
            .saturating_sub(1)
            .min(self.edges.len().saturating_sub(2))
    }

    /// Those that are laid out, each with how far its letters are from there, and down.
    pub fn each(&self, size: f32, mut what: impl FnMut(usize, &Stack, (f32, f32))) {
        for (column, words) in &*self.laid.borrow() {
            let x = self.edges[*column] + BESIDE * size;
            what(*column, words, (x, self.over));
        }
    }

    /// One that is laid out.
    pub fn of<T>(
        &self,
        column: usize,
        size: f32,
        what: impl FnOnce(&Stack, (f32, f32)) -> T,
    ) -> Option<T> {
        let laid = self.laid.borrow();
        let x = self.edges.get(column)? + BESIDE * size;
        Some(what(laid.get(&column)?, (x, self.over)))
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
    /// What is selected and looked for in it.
    pub seek: &'a Seek,
    /// Its pictures.
    pub shots: &'a Shots,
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
                In::Quote => 1.2,
                In::Dot(_) | In::ToDo(_) => 1.6,
                In::Number(_, list) => {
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
                In::Quote => beside.push(Beside::Quote { x: from, is_first }),
                _ if !is_first => {}
                In::ToDo(is_done) => beside.push(Beside::ToDo {
                    x: from,
                    is_done,
                    at: nest.text.start as usize..nest.text.end as usize,
                }),
                In::Dot(_) | In::Number(..) => {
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
                        text: flow.text(&nest.text).into(),
                        at: nest.text.start as usize..nest.text.end as usize,
                        ..Words::default()
                    };
                    let words = words.lay(self.to, flow, false, how);
                    let x = from + (more - 0.4 * size - words.set.wide).max(0.0);
                    let words = Box::new(words);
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
                let stack = self.text(leaf, item.from..item.to, wide);
                let starts = stack.starts().into_iter();
                rows.extend(starts.map(|(at, y)| (at, above + y)));
                let high = stack.high;
                (Placed::Text(stack), high)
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

    fn text(&self, leaf: &Leaf, part: Range<u32>, wide: f32) -> Stack {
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
        self.stack(leaf, &part, from_right, how)
    }

    /// That part of a leaf, with the pictures that are seen in it between what is written.
    fn stack(&self, leaf: &Leaf, part: &Range<u32>, from_right: bool, how: How) -> Stack {
        let flow = self.flow;
        let mut stack = Stack {
            at: part.start as usize..part.end as usize,
            ..Stack::default()
        };
        let lay = |part: &Range<u32>| {
            Words::of(flow, leaf, part, how).lay(self.to, flow, from_right, how)
        };
        // Each that is there, and what is written before it.
        let mut from = part.start;
        let mut is_first = true;
        let mut row: Vec<(f32, Frame)> = Vec::new();
        let scale = self.to.scale();
        let room = how.room.unwrap_or(WIDEST * self.room.size);
        let dots = ((room * scale + 0.01) as u32).max(1);
        let gap = self.dots(GAP * self.room.size);
        let spans = &flow.document.spans[leaf.spans.start as usize..leaf.spans.end as usize];
        let first = spans.partition_point(|span| span.end <= part.start);
        // With the one that goes on after this part.
        let last = spans.partition_point(|span| span.end < part.end) + 1;
        let spans = &spans[first..last.clamp(first, spans.len())];
        for n in spans.iter().filter_map(|span| span.picture) {
            let Some(said) = flow.pictures.get(n as usize) else {
                continue;
            };
            if said.at.start >= part.end {
                break;
            }
            // One that began before this part was seen there.
            let begins = said.at.start >= part.start;
            let size = said.shown.as_ref().and(self.shots.size(n, dots));
            let Some(size) = size else {
                if begins && self.shots.may_come(n) {
                    stack.waits.push((n, said.at.start as usize, dots));
                }
                continue;
            };
            let is_written = self.written(from..said.at.start.max(from), !is_first, true);
            from = said.at.end.min(part.end).max(from);
            is_first = false;
            if let Some(before) = is_written {
                stack.pictures(&mut row, (room, gap), from_right, how.aligned);
                stack.words(lay(&before), gap);
            }
            if !begins {
                continue;
            }
            let (wide, high) = (size.0 as f32 / scale, size.1 as f32 / scale);
            let taken = row.last().map_or(0.0, |(x, last)| x + last.wide + gap);
            let x = if taken + wide > room + 0.01 {
                stack.pictures(&mut row, (room, gap), from_right, how.aligned);
                0.0
            } else {
                taken
            };
            row.push((
                x,
                Frame {
                    at: said.at.start as usize..said.at.end as usize,
                    picture: n,
                    room: dots,
                    size,
                    wide,
                    high,
                    over: 0.0,
                    all: high,
                },
            ));
            if let Some(note) = said.shown.clone().filter(|note| !note.is_empty()) {
                stack.pictures(&mut row, (room, gap), from_right, how.aligned);
                stack.words(lay(&note), 0.0);
            }
        }
        if is_first {
            stack.words(lay(part), 0.0);
            return stack;
        }
        stack.pictures(&mut row, (room, gap), from_right, how.aligned);
        if let Some(rest) = self.written(from..part.end, true, false) {
            stack.words(lay(&rest), gap);
        }
        stack
    }

    /// What is to be laid out of that part of the reading, beside a picture that is before it or after it. None if there is
    /// nothing to be seen of it.
    fn written(&self, part: Range<u32>, after: bool, before: bool) -> Option<Range<u32>> {
        let text = self.flow.text(&part);
        let mut start = part.start;
        let mut end = part.end;
        if after {
            start += (text.len() - text.trim_start().len()) as u32;
        }
        if before {
            end -= (text.len() - text.trim_end().len()) as u32;
        }
        (start < end).then_some(start..end)
    }

    /// Draws a picture, or where it is going to be.
    fn picture(&self, frame: &Frame, (x, y): (f32, f32)) {
        let (to, scale) = (self.to, self.to.scale());
        let (left, top) = ((x * scale).round() as i32, (y * scale).round() as i32);
        let area = Area {
            x: left as f32 / scale,
            y: top as f32 / scale,
            w: frame.wide,
            h: frame.high,
        };
        let inks = Inks::of(to.look);
        let around = |thick: f32, with: Color| {
            let thick = self.dots(thick).max(self.thin());
            let (w, h) = (thick.min(area.w), thick.min(area.h));
            let (right, under) = (area.x + area.w - w, area.y + area.h - h);
            to.fill(Area { h, ..area }, with);
            to.fill(
                Area {
                    y: under,
                    h,
                    ..area
                },
                with,
            );
            to.fill(Area { w, ..area }, with);
            to.fill(
                Area {
                    x: right,
                    w,
                    ..area
                },
                with,
            );
        };
        match self.shots.get(frame.picture, frame.room) {
            Some(shot) => {
                // It was made for another width if that is not there yet.
                let by = f64::from(frame.size.1) / f64::from(shot.size.1);
                let down = |row: u32| (f64::from(row) * by).round() as i32;
                for (from, rows, dots) in shots::rows(shot) {
                    let (from, end) = (down(from), down(from + rows));
                    let on = |n: i32| (top + n) as f32 / scale;
                    if end <= from || on(end) <= self.seen.start || on(from) >= self.seen.end {
                        continue;
                    }
                    let size = (frame.size.0, (end - from) as u32);
                    let all = (0..shot.size.0, 0..rows);
                    to.part((left, top + from), size, shot.size.0, all, dots);
                }
            }
            None => {
                to.fill(area, inks.code);
                around(0.0, inks.edge);
            }
        }
        if !self.seek.marks(&frame.at, to.look).is_empty() {
            around(FRAME, to.look.on);
        }
    }

    /// As much of it as tells which way it goes.
    fn first(&self, leaf: &Leaf) -> &str {
        let text = self.flow.text(&leaf.text);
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
    ) -> Stack {
        let how = self.how(room, align, is_head);
        let from_right = begins_right(self.first(leaf));
        self.stack(leaf, part, from_right, how)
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
                *wide = wide.max(words.wide / self.room.size);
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
                high = high.max(words.high);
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
        let high = laid.values().map(|stack| stack.high).fold(0.0, f32::max);
        let more = (high - cells.high.get()).max(0.0);
        cells.high.set(cells.high.get() + more);
        more
    }

    /// Lays out the cell in that column if it is not yet, for whoever wants to know what is where in it.
    pub fn column(&self, n: usize, cells: &Cells, column: usize) {
        let item = &self.flow.items[n];
        let What::Row { table, part } = item.what else {
            return;
        };
        if cells.laid.borrow().contains_key(&column) {
            return;
        }
        let Some((block, leaf)) = self.flow.cells(item).nth(column) else {
            return;
        };
        if let Some(range) = self.flow.part(block, leaf, part) {
            let wide = cells.edges[column + 1] - cells.edges[column];
            let room = wide - 2.0 * BESIDE * self.room.size;
            let align = self.flow.tables[table as usize].columns[column];
            let words = self.cell(leaf, &range, Some(room), align, cells.is_head);
            cells.laid.borrow_mut().insert(column, words);
            // It is not kept if it is not seen.
            cells.seen_at.set(None);
        }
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

impl Stack {
    fn words(&mut self, words: Words, gap: f32) {
        let y = match self.pieces.last() {
            Some(_) => self.high + gap,
            None => 0.0,
        };
        self.high = y + words.all();
        self.wide = self.wide.max(words.set.wide);
        self.pieces.push(Piece {
            x: 0.0,
            y,
            row: self.rows(),
            what: Thing::Words(words),
        });
    }

    /// Puts these pictures beside each other below what there is.
    fn pictures(
        &mut self,
        row: &mut Vec<(f32, Frame)>,
        (room, gap): (f32, f32),
        from_right: bool,
        aligned: Aligned,
    ) {
        let Some((x, last)) = row.last() else {
            return;
        };
        let (wide, high) = (x + last.wide, row.iter().map(|(_, f)| f.high));
        let high = high.fold(0.0, f32::max);
        let more = (room - wide).max(0.0);
        let left = match aligned {
            Aligned::Middle => more / 2.0,
            Aligned::Right => more,
            Aligned::Start if from_right => more,
            Aligned::Start | Aligned::Left => 0.0,
        };
        let y = match self.pieces.last() {
            Some(_) => self.high + gap,
            None => 0.0,
        };
        let number = self.rows();
        for (x, frame) in row.drain(..) {
            self.pieces.push(Piece {
                x: left + x,
                y,
                row: number,
                what: Thing::Picture(Frame {
                    over: high - frame.high,
                    all: high,
                    ..frame
                }),
            });
        }
        self.high = y + high;
        self.wide = self.wide.max(wide);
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
        let words = words("a ![b *c*](d.png)![](e.png) f");
        assert_eq!(words.text, "a [图片：b c][图片] f");
        let quiet: Vec<_> = words
            .tints
            .iter()
            .map(|(at, _)| &words.text[at.clone()])
            .collect();
        assert_eq!(quiet, ["[图片：b c]", "[图片]"]);
    }

    #[test]
    fn waiting_pictures_use_their_text_row_and_the_whole_width() {
        let flow = flow("שלום\u{200B}![一](a.png) ![二](b.png)");
        let leaf = flow.leaf(&flow.items[0]).unwrap();
        let mut words = Words::of(&flow, leaf, &leaf.text, how());
        words.high = 20.0;
        // The sign is written out before the first picture. Both pictures begin new rows.
        words.set.rows = vec![
            0,
            words.text.find("[图片").unwrap(),
            words.text.rfind('[').unwrap(),
        ];
        let mut stack = Stack::default();
        stack.words(words, 0.0);
        for (n, picture) in flow.pictures.iter().enumerate() {
            stack.waits.push((n as u32, picture.at.start as usize, 180));
        }
        let mut needs = Vec::new();
        stack.needs(1.5, |n, room, x, y| needs.push((n, room, x, y)));
        assert_eq!(
            needs,
            [
                (0, 180, 0.0..120.0, 20.0..40.0),
                (1, 180, 0.0..120.0, 40.0..60.0)
            ]
        );
    }

    #[test]
    fn what_is_seen_is_found_in_what_is_read() {
        let text = "x\n\na\u{202E}\u{200B}b [c\u{200B}](http://e) d";
        let flow = flow(text);
        let leaf = flow.leaf(&flow.items[1]).unwrap();
        let words = Words::of(&flow, leaf, &leaf.text, how());
        let read = flow.reading.text();
        assert_eq!(words.text, "a[U+202E][U+200B]b c[U+200B] d");
        for (at, c) in read.char_indices().filter(|(at, _)| *at >= words.at.start) {
            let shown = words.shown(at);
            assert_eq!(words.place(shown, false), at);
            let is = if c.is_ascii() { c } else { '[' };
            assert!(words.text[shown..].starts_with(is), "{at}");
        }
        assert_eq!(words.shown(read.len()), words.text.len());
        assert_eq!(words.place(words.text.len(), false), read.len());
        assert_eq!((words.shown(0), words.shown(999)), (0, words.text.len()));
        // Within what is written out it is the one end of it, or the other.
        let (sign, after) = (words.at.start + 1, words.at.start + 4);
        assert_eq!(
            [2, 3, 7, 8].map(|n| words.place(n, false)),
            [sign, sign, after, after]
        );
        assert_eq!([2, 3, 7, 8].map(|n| words.place(n, true)), [sign; 4]);
        assert_eq!(words.shown(sign + 1), 1);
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
