//! A document on pages. It is laid out as on the screen, where it is one long sheet, and that sheet is cut: between lines,
//! never through one.

use std::cell::LazyCell;
use std::rc::Rc;

use gpui::Window;

use super::breaks::{self, OBJECT};
use super::cut;
use super::edit::Editor;
use super::layout::{Layouter, Line, Page, ParBox, Rect, Sheet};
use super::model::{Block, Within};
use super::xml::El;
use crate::pdf::{Area, Drawn, Thing};

/// A pixel of the sheet in points.
const POINT: f64 = 0.75;
/// A line of a table or a border, at most this high, may lie on the cut itself.
const THIN: f32 = 11.;

/// Less room than this on a page is none.
const LEAST: f32 = 40.;

/// A part of the document with paper of its own.
struct Section {
    /// Where the paragraph is that ends it; nowhere for the last.
    end: Vec<usize>,
    page: Page,
    /// How it begins.
    how: String,
}

fn sections(editor: &Editor) -> Vec<Section> {
    fn each(blocks: &[Rc<Block>], path: &mut Vec<usize>, out: &mut Vec<Section>) {
        for (i, block) in blocks.iter().enumerate() {
            path.push(i);
            match &**block {
                Block::Par(par) => out.extend(par.section().map(|e| section(path.clone(), e))),
                Block::Held(held) => each(&held.blocks, path, out),
                Block::Table(_) | Block::Raw(_) => {}
            }
            path.pop();
        }
    }
    let mut out = Vec::new();
    each(editor.blocks(), &mut Vec::new(), &mut out);
    out.push(section(Vec::new(), editor.page()));
    out
}

fn section(end: Vec<usize>, of: &El) -> Section {
    let mut page = Page::of(of, 1.);
    // Margins that leave no room for a line are made smaller.
    if page.room() < LEAST {
        let fit = page.high * 0.75 / (page.top + page.bottom);
        page.top *= fit;
        page.bottom *= fit;
    }
    let how = of.val("w:type").unwrap_or_default();
    Section { end, page, how }
}

/// A page, and where on the sheet it begins.
struct Cut<'a> {
    at: f32,
    page: &'a Page,
}

/// A line on the sheet.
struct Row {
    top: f32,
    bottom: f32,
    /// Its paragraph stays with the next one.
    keep: bool,
    /// Where its paragraph begins.
    begins: f32,
}

impl Row {
    /// Whether it is on both sides of this height.
    fn over(&self, y: f32) -> bool {
        self.top < y - 0.5 && self.bottom > y + 0.5
    }
}

fn rows(sheet: &Sheet) -> Vec<Row> {
    let of = |p: &ParBox| {
        let (y, keep) = (p.y, p.par.set.keep);
        let begins = y + p.par.lines.first().map_or(0., |l| l.y);
        let row = move |l: &Line| Row {
            top: y + l.y,
            bottom: y + l.y + l.h,
            keep,
            begins,
        };
        p.par.lines.iter().map(row).collect::<Vec<_>>()
    };
    let mut all: Vec<Row> = sheet.pars.iter().flat_map(of).collect();
    all.sort_by(|a, b| a.top.total_cmp(&b.top));
    all
}

/// Where the document itself says that a page begins, and whether that page has an odd or an even number. And where each
/// section begins, the first of which does at the top.
fn turns(sections: &[Section], sheet: &Sheet) -> (Vec<(f32, Option<usize>)>, Vec<f32>) {
    let mut out = Vec::new();
    let mut starts = vec![f32::MIN];
    for p in &sheet.pars {
        let lines = &p.par.lines;
        if p.par.set.page_before && p.path.len() == 1 {
            out.push((p.y + lines.first().map_or(0., |l| l.y), None));
        }
        for &turn in &p.par.shown.turns {
            let Some(at) = lines.iter().position(|l| l.start >= turn) else {
                continue;
            };
            let l = &lines[at];
            // The end of a paragraph that has nothing after the break stays with it.
            let empty = at + 1 == lines.len() && l.start == l.end;
            out.push((p.y + l.y + if empty { l.h } else { 0. }, None));
        }
        let [before, next, ..] = &sections[starts.len() - 1..] else {
            continue;
        };
        if p.path == before.end {
            starts.push(p.y + p.par.h);
            let size = |s: &Section| (s.page.wide, s.page.high);
            let number = match &*next.how {
                // One page has one size.
                "continuous" if size(before) == size(next) => continue,
                "oddPage" => Some(1),
                "evenPage" => Some(0),
                _ => None,
            };
            out.push((p.y + p.par.h, number));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    (out, starts)
}

/// Where each page begins on the sheet. An empty page begins where the one after it does. A page is of the section that is
/// at its beginning.
fn cuts<'a>(sections: &'a [Section], sheet: &Sheet, rows: &[Row]) -> Vec<Cut<'a>> {
    let (turns, starts) = turns(sections, sheet);
    let cut = |at: f32| {
        let nth = starts.partition_point(|s| *s <= at + 0.5) - 1;
        let page = &sections[nth].page;
        Cut { at, page }
    };
    let last = rows.iter().map(|r| r.bottom).fold(0., f32::max);
    let mut from = sections[0].page.top;
    let mut out = vec![cut(from)];
    loop {
        let end = from + cut(from).page.room();
        // What begins above it is on a page already.
        let first = rows.partition_point(|r| r.top < from - 0.5);
        // The lines of cells beside each other end at different heights: those that do not fit go on, from where the
        // first of them begins, and the ones beside it that do fit stay ([`ends`]).
        // One that is higher than a page and begins with it stays there: it cannot be helped.
        let mut over = rows[first..].iter().filter(|r| r.bottom > end + 0.5);
        let next = over.find(|r| r.top > from + 0.5);
        let mut at = next.map_or(f32::INFINITY, |r| r.top);
        if at.is_finite() {
            // A heading does not stand alone at the end of a page. What would stay together for more than a page is cut
            // as anything else.
            let mut back = at;
            loop {
                let above = rows[first..].partition_point(|r| r.top < back - 0.5);
                match rows[first..first + above].last().filter(|r| r.keep) {
                    Some(r) if r.begins > from + 0.5 => back = r.begins,
                    Some(_) => break,
                    None => {
                        let turn = turns.iter().find(|t| t.0 > back + 0.5);
                        let end = turn.map_or(f32::INFINITY, |t| t.0);
                        let below = &rows[first + above..];
                        if together(below, end) - back < cut(back).page.room() + 0.5 {
                            at = back;
                        }
                        break;
                    }
                }
            }
            // The edge of the cells the lines are in goes with them.
            let edges = sheet.cells.iter().map(|c| c.at.y);
            let above = edges.filter(|y| *y > at - 12. && *y < at && *y > from + 0.5);
            let edge = above.fold(at, f32::min);
            if !rows[first..].iter().any(|r| r.over(edge)) {
                at = edge;
            }
        }
        let turn = turns.iter().find(|t| t.0 > from + 0.5 && t.0 < last - 0.5);
        if let Some(turn) = turn {
            at = at.min(turn.0);
        }
        if at.is_infinite() {
            return out;
        }
        let number = turns.iter().filter(|t| (t.0 - at).abs() < 0.5);
        let number = number.filter_map(|t| t.1).next_back();
        if number.is_some_and(|n| (out.len() + 1) % 2 != n) {
            out.push(cut(at));
        }
        out.push(cut(at));
        from = at;
    }
}

/// How far down goes what is to be on one page with the first of these: to the first line of what stays with nothing, or
/// where a page ends anyway.
fn together(rows: &[Row], end: f32) -> f32 {
    let mut out = 0f32;
    for r in rows.iter().take_while(|r| r.top < end - 0.5) {
        out = out.max(r.bottom);
        if !r.keep {
            break;
        }
    }
    out
}

/// Where each page ends on the sheet: a line that begins above the next page is all on this one, and the colour behind it
/// goes as far, but not below what a page has room for. On the last there may be the edge of a table after its last line.
fn ends(rows: &[Row], cuts: &[Cut]) -> Vec<f32> {
    let most = |cut: &Cut| cut.at + cut.page.room();
    let next = cuts[1..].iter().map(|c| c.at).chain([f32::MAX]);
    let mut out: Vec<f32> = next
        .zip(cuts)
        .map(|(next, cut)| next.min(most(cut)))
        .collect();
    for r in rows {
        let n = on(cuts, r.top);
        out[n] = out[n].max(r.bottom.min(most(&cuts[n])));
    }
    if let Some(last) = out.last_mut() {
        *last += THIN;
    }
    out
}

/// Which page a line is on that begins here.
fn on(cuts: &[Cut], y: f32) -> usize {
    cuts.partition_point(|c| c.at <= y + 0.5).max(1) - 1
}

/// Lays the document out and cuts it into pages.
pub fn pages(editor: &Editor, window: &Window) -> Drawn {
    let sections = sections(editor);
    let mut layouter = Layouter::paper(sections.iter().map(|s| s.page.clone()).collect());
    let sheet = layouter.document(editor, None, window);
    let rows = rows(&sheet);
    let cuts = cuts(&sections, &sheet, &rows);
    let size = |c: &Cut| {
        (
            f64::from(c.page.wide) * POINT,
            f64::from(c.page.high) * POINT,
        )
    };
    let mut out = Drawn {
        sizes: cuts.iter().map(size).collect(),
        pages: cuts.iter().map(|_| Vec::new()).collect(),
        pictures: Vec::new(),
    };
    let targets = LazyCell::new(|| editor.targets());
    let ends = ends(&rows, &cuts);
    let on = |y: f32| on(&cuts, y);
    let down = |n: usize| cuts[n].page.top - cuts[n].at;
    let area = |x: f32, y: f32, w: f32, h: f32| {
        let [x, y, w, h] = [x, y, w, h].map(|n| f64::from(n) * POINT);
        Area::new(x, y, x + w, y + h)
    };
    for r in &sheet.rects {
        parts(r, &cuts, &ends, &mut |n, y, h| {
            let area = area(r.x, y + down(n), r.w, h);
            let color = r.color;
            out.pages[n].push(Thing::Fill { area, color });
        });
    }
    let mut rels: Vec<String> = Vec::new();
    for p in &sheet.pars {
        let shown = &p.par.shown;
        let wide = breaks::wide(&shown.chars);
        for l in &p.par.lines {
            let top = p.y + l.y;
            let n = on(top);
            let top = top + down(n);
            let things = &mut out.pages[n];
            for &(from, to, color) in &l.backs {
                let area = area(p.x + from, top, to - from, l.h);
                things.push(Thing::Fill { area, color });
            }
            for shot in &l.shots {
                let nth = rels.iter().position(|r| *r == shot.rel);
                let nth = nth.unwrap_or_else(|| {
                    // One that is not in the file is none that can be drawn either.
                    let bytes = editor.media(&shot.rel).map(|m| m.1.to_vec());
                    out.pictures.push(bytes.unwrap_or_default());
                    rels.push(shot.rel.clone());
                    rels.len() - 1
                });
                let area = area(p.x + shot.x, top + l.base - shot.h, shot.w, shot.h);
                things.push(Thing::Picture { area, nth });
            }
            let mut i = l.start;
            while i < l.end {
                let look = &shown.looks[i];
                let same =
                    |k: &usize| wide[*k] == wide[i] && std::rc::Rc::ptr_eq(&shown.looks[*k], look);
                let end = (i..l.end).take_while(same).last().unwrap_or(i) + 1;
                let letter = |k: usize| (shown.chars[k], f64::from(p.x + l.x(k)) * POINT);
                let drawn = |c: &(char, f64)| !matches!(c.0, '\t' | '\n' | OBJECT);
                let letters: Vec<_> = (i..end).map(letter).filter(drawn).collect();
                let size = layouter.size(look);
                let shift = match look.shift {
                    0 => 0.,
                    1 => -size * 0.5,
                    _ => size * 0.2,
                };
                let name = if wide[i] { &look.east } else { &look.latin };
                if !letters.is_empty() {
                    things.push(Thing::Words {
                        base: f64::from(top + l.base + shift) * POINT,
                        size: f64::from(size) * POINT,
                        font: (name.clone(), look.bold, look.italic),
                        color: look.color.unwrap_or(0),
                        letters,
                    });
                }
                i = end;
            }
            for bar in &l.bars {
                // Words without a colour are black on paper.
                let ink = bar.color == super::layout::INK;
                let color = if ink { 0 } else { bar.color };
                let area = area(p.x + bar.x, top + bar.y, bar.w, bar.h);
                things.push(Thing::Fill { area, color });
            }
        }
        for (from, to, address) in links(editor, p, |id| targets.get(id)) {
            for l in &p.par.lines {
                let (a, b) = (from.max(l.start), to.min(l.end));
                if a < b {
                    let n = on(p.y + l.y);
                    let y = p.y + l.y + down(n);
                    let area = area(p.x + l.x(a), y, l.x(b) - l.x(a), l.h);
                    let to = address.clone();
                    out.pages[n].push(Thing::Link { area, to });
                }
            }
        }
    }
    out
}

/// The parts of a colour that are on pages: which one, from where on the sheet, and how high.
fn parts(r: &Rect, cuts: &[Cut], ends: &[f32], see: &mut impl FnMut(usize, f32, f32)) {
    for (n, cut) in cuts.iter().enumerate() {
        // Above the first line and below the last there is no other page.
        let from = if n == 0 { f32::MIN } else { cut.at };
        let next = cuts.get(n + 1).map_or(f32::MAX, |c| c.at);
        if from == next {
            // An empty page.
            continue;
        }
        let to = ends[n];
        if r.h <= THIN && r.w > r.h {
            let middle = r.y + r.h / 2.;
            // On the cut itself it is the edge of both pages.
            if middle > from - 1.5 && middle < to + 1.5 {
                see(n, r.y, r.h);
            }
            continue;
        }
        let (a, b) = (r.y.max(from), (r.y + r.h).min(to));
        if b > a && r.y < next {
            see(n, a, b - a);
        }
    }
}

/// The links of a paragraph to places outside: from where to where in what is shown, and their address.
fn links(
    editor: &Editor,
    p: &ParBox,
    address: impl Fn(&str) -> Option<String>,
) -> Vec<(usize, usize, String)> {
    let Some(par) = cut::par(editor.blocks(), &p.path) else {
        return Vec::new();
    };
    let mut out: Vec<(usize, usize, String)> = Vec::new();
    let mut off = 0;
    for item in &par.items {
        let (from, to) = (off, off + item.what.len());
        off = to;
        let rel = item.within.iter().find_map(|w| match &w.kind {
            Within::Link { rel, .. } => rel.as_deref(),
            _ => None,
        });
        let Some(address) = rel.filter(|_| to > from).and_then(&address) else {
            continue;
        };
        let low = address.to_ascii_lowercase();
        let known = ["http://", "https://", "mailto:"];
        if !known.iter().any(|k| low.starts_with(k)) {
            continue;
        }
        let shown = &p.par.shown;
        // A place is after the character before it, and this is the one before its first.
        let from = shown.place(from + 1).saturating_sub(1);
        out.push((from, shown.place(to), address));
    }
    out
}
