//! A document on pages. It is laid out as on the screen, where it is one long sheet, and that sheet is cut: between lines,
//! never through one.

use gpui::Window;

use super::breaks::{self, OBJECT};
use super::cut;
use super::edit::Editor;
use super::layout::{Layouter, Line, ParBox, Rect, Sheet};
use super::model::Within;
use super::xml::El;
use crate::pdf::{Area, Drawn, Thing};

/// A pixel of the sheet in points.
const POINT: f64 = 0.75;
/// A line of a table or a border, at most this high, may lie on the cut itself.
const THIN: f32 = 11.;

/// Less room than this on a page is none.
const LEAST: f32 = 40.;

/// The paper and the margins above and below, in pixels.
struct Page {
    size: (f32, f32),
    top: f32,
    room: f32,
}

impl Page {
    fn of(page: &El) -> Page {
        let of = |part: &str, name: &str, other: i32| {
            let n = page.find(part).and_then(|e| e.number(name));
            n.unwrap_or(other).clamp(-31680, 31680).abs() as f32 / 15.
        };
        let wide = of("w:pgSz", "w:w", 11906).max(60.);
        let high = of("w:pgSz", "w:h", 16838).max(60.);
        let (top, bottom) = (
            of("w:pgMar", "w:top", 1440),
            of("w:pgMar", "w:bottom", 1440),
        );
        // Margins that leave no room for a line are made smaller.
        let fit = match high - top - bottom < LEAST {
            true => high * 0.75 / (top + bottom),
            false => 1.,
        };
        Page {
            size: (wide, high),
            top: top * fit,
            room: high - (top + bottom) * fit,
        }
    }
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

/// Where the document itself says that a page begins, and whether that page has an odd or an even number.
fn turns(editor: &Editor, sheet: &Sheet) -> Vec<(f32, Option<usize>)> {
    let mut out = Vec::new();
    // Each section says how it begins, at its own end.
    let of = |p: &ParBox| cut::par(editor.blocks(), &p.path)?.section().cloned();
    let mut sections: Vec<El> = sheet.pars.iter().filter_map(of).collect();
    sections.push(editor.page().clone());
    let mut nth = 0;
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
        if of(p).is_some() {
            nth += 1;
            let how = sections[nth].val("w:type");
            let number = match how.as_deref() {
                Some("continuous") => continue,
                Some("oddPage") => Some(1),
                Some("evenPage") => Some(0),
                _ => None,
            };
            out.push((p.y + p.par.h, number));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// Where each page begins on the sheet. An empty page begins where the one after it does.
fn cuts(sheet: &Sheet, rows: &[Row], page: &Page, turns: &[(f32, Option<usize>)]) -> Vec<f32> {
    let last = rows.iter().map(|r| r.bottom).fold(0., f32::max);
    let mut out = vec![page.top];
    let mut from = page.top;
    loop {
        let end = from + page.room;
        // What begins above it is on a page already.
        let first = rows.partition_point(|r| r.top < from - 0.5);
        // The lines of cells beside each other end at different heights: those that do not fit go on, from where the
        // first of them begins, and the ones beside it that do fit stay ([`ends`]).
        let over = || rows[first..].iter().filter(|r| r.bottom > end + 0.5);
        let next = over().map(|r| r.top).filter(|top| *top > from + 0.5);
        let mut cut = next.fold(f32::INFINITY, f32::min);
        if cut.is_infinite() && over().next().is_some() {
            // Higher than a page: it cannot be helped.
            cut = end;
        }
        if cut.is_finite() {
            // A heading does not stand alone at the end of a page.
            for _ in 0..4 {
                let near = rows[first..].iter().take_while(|r| r.top < cut - 0.5);
                match near.last().filter(|r| r.keep && r.begins > from + 0.5) {
                    Some(r) => cut = r.begins,
                    None => break,
                }
            }
            // The edge of the cells the lines are in goes with them.
            let edges = sheet.cells.iter().map(|c| c.at.y);
            let above = edges.filter(|y| *y > cut - 12. && *y < cut && *y > from + 0.5);
            let edge = above.fold(cut, f32::min);
            if !rows[first..].iter().any(|r| r.over(edge)) {
                cut = edge;
            }
        }
        let turn = turns.iter().find(|t| t.0 > from + 0.5 && t.0 < last - 0.5);
        if let Some(turn) = turn {
            cut = cut.min(turn.0);
        }
        if cut.is_infinite() {
            return out;
        }
        let number = turns.iter().filter(|t| (t.0 - cut).abs() < 0.5);
        let number = number.filter_map(|t| t.1).next_back();
        if number.is_some_and(|n| (out.len() + 1) % 2 != n) {
            out.push(cut);
        }
        out.push(cut);
        from = cut;
    }
}

/// Where each page ends on the sheet: a line that begins above the next page is all on this one, and the colour behind it
/// goes as far, but not below what a page has room for. On the last there may be the edge of a table after its last line.
fn ends(rows: &[Row], page: &Page, cuts: &[f32]) -> Vec<f32> {
    let next = cuts[1..].iter().copied().chain([f32::MAX]);
    let mut out: Vec<f32> = next
        .zip(cuts)
        .map(|(next, from)| next.min(from + page.room))
        .collect();
    for r in rows {
        let n = on(cuts, r.top);
        out[n] = out[n].max(r.bottom.min(cuts[n] + page.room));
    }
    if let Some(last) = out.last_mut() {
        *last += THIN;
    }
    out
}

/// Which page a line is on that begins here.
fn on(cuts: &[f32], y: f32) -> usize {
    cuts.partition_point(|c| *c <= y + 0.5).max(1) - 1
}

/// Lays the document out and cuts it into pages.
pub fn pages(editor: &Editor, window: &Window) -> Drawn {
    let page = Page::of(editor.page());
    let mut layouter = Layouter::paper(page.room * 0.96);
    let sheet = layouter.document(editor, None, window);
    let rows = rows(&sheet);
    let cuts = cuts(&sheet, &rows, &page, &turns(editor, &sheet));
    let mut out = Drawn {
        size: (
            f64::from(page.size.0) * POINT,
            f64::from(page.size.1) * POINT,
        ),
        pages: cuts.iter().map(|_| Vec::new()).collect(),
        pictures: Vec::new(),
    };
    let ends = ends(&rows, &page, &cuts);
    let on = |y: f32| on(&cuts, y);
    let down = |n: usize| page.top - cuts[n];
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
                let nth = rels.iter().position(|r| *r == shot.rel).or_else(|| {
                    out.pictures.push(editor.media(&shot.rel)?.1.to_vec());
                    rels.push(shot.rel.clone());
                    Some(rels.len() - 1)
                });
                if let Some(nth) = nth {
                    let area = area(p.x + shot.x, top + l.base - shot.h, shot.w, shot.h);
                    things.push(Thing::Picture { area, nth });
                }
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
        for (from, to, address) in links(editor, p) {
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
fn parts(r: &Rect, cuts: &[f32], ends: &[f32], see: &mut impl FnMut(usize, f32, f32)) {
    for (n, from) in cuts.iter().enumerate() {
        // Above the first line and below the last there is no other page.
        let from = if n == 0 { f32::MIN } else { *from };
        let next = cuts.get(n + 1).copied().unwrap_or(f32::MAX);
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
fn links(editor: &Editor, p: &ParBox) -> Vec<(usize, usize, String)> {
    let Some(par) = cut::par(editor.blocks(), &p.path) else {
        return Vec::new();
    };
    let mut out: Vec<(usize, usize, String)> = Vec::new();
    let mut off = 0;
    for item in &par.items {
        let (from, to) = (off, off + item.what.len());
        off = to;
        let rel = item.within.iter().find_map(|w| match &w.kind {
            Within::Link { rel, .. } => rel.as_ref(),
            _ => None,
        });
        let Some(address) = rel.filter(|_| to > from).and_then(|r| editor.address(r)) else {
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
