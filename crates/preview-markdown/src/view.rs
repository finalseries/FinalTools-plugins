//! A document as it is seen, and what moves it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use preview_text::body::{HIGH, NOTCH};
use preview_text::listing::{self, Lines};
use preview_window::body::{Area, Hand, Motion};
use preview_window::Painter;

use crate::flow::{Flow, What, NARROWEST, WIDEST};
use crate::page::{On, Page};
use crate::set::{Beside, Inks, Laid, Placed, Press, Room, BAR, PAD};

/// Around the document, in units.
const EDGE: f32 = 16.0;
/// Longer rows are hard to go back from, in letters.
const BROAD: f32 = 60.0;
/// In a table with no more cells and letters, each is measured to know how wide its columns are.
const CELLS: usize = 400;
const LETTERS: usize = 20_000;
/// So far a key goes to the side, in letters.
const ASIDE: f32 = 4.0;
/// The bar that moves something aside is so high, and what is held of it at least so long.
const THIN: f32 = 6.0;
const SHORT: f32 = 24.0;
/// So often it is looked at again whether what is seen is as high as was thought.
const TIMES: usize = 16;

/// Something that may be wider than there is room for: a code by its block, or a table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Of {
    Code(u32),
    Table(u32),
}

/// What is wider than there is room for, where it is seen.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Broad {
    of: Of,
    area: Area,
    /// How wide it is, as far as that is known.
    all: f32,
}

impl Broad {
    fn most(&self) -> f32 {
        (self.all - self.area.w).max(0.0)
    }

    /// The bar below it, and what is held of that.
    fn bar(&self, aside: f32) -> (Area, Area) {
        let bar = Area {
            y: self.area.y + self.area.h - (BAR + THIN) / 2.0,
            h: THIN,
            ..self.area
        };
        let w = (bar.w * self.area.w / self.all.max(1.0)).clamp(SHORT.min(bar.w), bar.w);
        let x = bar.x + (bar.w - w) * aside / self.most().max(1.0);
        (bar, Area { x, w, ..bar })
    }
}

pub(crate) struct View {
    pub flow: Flow,
    page: RefCell<Page<Laid>>,
    lines: RefCell<Lines>,
    /// How far each is moved to the left, in letters.
    asides: RefCell<HashMap<Of, f32>>,
    /// How wide the columns of the tables are that were seen.
    columns: RefCell<HashMap<u32, Rc<[f32]>>>,
    broad: RefCell<Vec<Broad>>,
    /// Which of those was moved last, and how far from the left end of what is held of its bar the mouse is.
    last: Option<Of>,
    held: Option<(Of, f32)>,
    /// How large the letters were, how far a row is, and how much was seen.
    drawn: Cell<(f32, f32, f32)>,
}

fn is_in(area: &Area, (x, y): (f32, f32)) -> bool {
    (area.x..area.x + area.w).contains(&x) && (area.y..area.y + area.h).contains(&y)
}

impl View {
    pub fn new(flow: Flow) -> View {
        View {
            flow,
            page: RefCell::default(),
            lines: RefCell::default(),
            asides: RefCell::default(),
            columns: RefCell::default(),
            broad: RefCell::default(),
            last: None,
            held: None,
            drawn: Cell::new((14.0, 20.0, 1.0)),
        }
    }

    /// Has what is in that line of the file be the first that is seen.
    pub fn go_to(&mut self, line: usize) {
        let (item, part) = self.flow.at_line(line);
        self.page.get_mut().go(item, part);
    }

    /// The line of the file that is the first to be seen.
    pub fn line(&self) -> usize {
        let (item, part) = self.page.borrow().top();
        self.flow.line_at(item, part)
    }

    pub fn moved(&mut self, motion: Motion) {
        let (_, row, high) = self.drawn.get();
        let page = self.page.get_mut();
        match motion {
            Motion::Up => page.by(-row),
            Motion::Down => page.by(row),
            Motion::PageUp => page.by(-(high - row).max(row)),
            Motion::PageDown => page.by((high - row).max(row)),
            Motion::Home => page.start(),
            Motion::End => page.end(),
            Motion::Left => self.aside(None, -ASIDE),
            Motion::Right => self.aside(None, ASIDE),
        }
    }

    pub fn by(&mut self, by: f32) {
        self.page.get_mut().by(by);
    }

    /// Whether anything came of it.
    pub fn hand(&mut self, hand: Hand) -> bool {
        let (size, row, _) = self.drawn.get();
        match hand {
            Hand::Wheel { notches, .. } => self.by(-notches * NOTCH * row),
            Hand::Pan(x, y) => {
                self.by(-y);
                if x != 0.0 {
                    self.aside(None, -x / size);
                }
            }
            Hand::Down(x, y) | Hand::Twice(x, y) => {
                let mut all = self.broad.get_mut().iter();
                let under = all.find(|broad| is_in(&broad.area, (x, y))).copied();
                let Some(broad) = under else {
                    return false;
                };
                self.last = Some(broad.of);
                let (bar, held) = broad.bar(self.aside_of(broad.of) * size);
                if y < bar.y - (BAR - THIN) / 2.0 {
                    return false;
                }
                let from = if is_in(&Area { y, h: 1.0, ..held }, (x, y)) {
                    x - held.x
                } else {
                    held.w / 2.0
                };
                self.held = Some((broad.of, from));
                self.hold(x);
            }
            Hand::Move(x, _) if self.held.is_some() => self.hold(x),
            Hand::Up => self.held = None,
            Hand::Move(..) | Hand::Pinch { .. } => return false,
        }
        true
    }

    fn hold(&mut self, x: f32) {
        let size = self.drawn.get().0;
        let Some((of, from)) = self.held else {
            return;
        };
        let broad = self.broad.get_mut().iter().find(|b| b.of == of).copied();
        let Some(broad) = broad else {
            return;
        };
        let (bar, held) = broad.bar(0.0);
        let part = (x - from - bar.x) / (bar.w - held.w).max(1.0);
        let to = part.clamp(0.0, 1.0) * broad.most() / size;
        self.asides.get_mut().insert(of, to);
    }

    fn aside_of(&self, of: Of) -> f32 {
        self.asides.borrow().get(&of).copied().unwrap_or(0.0)
    }

    /// Moves the one that was moved last, or the first that is seen.
    fn aside(&mut self, of: Option<Of>, by: f32) {
        let all = self.broad.borrow();
        let of = of.or(self.last);
        let broad = all.iter().find(|b| Some(b.of) == of).or(all.first());
        let Some(broad) = broad.copied() else {
            return;
        };
        drop(all);
        self.last = Some(broad.of);
        let to = self.aside_of(broad.of) + by;
        self.asides.get_mut().insert(broad.of, to.max(0.0));
    }

    fn columns(&self, to: &Painter, room: Room, table: u32) -> Rc<[f32]> {
        if let Some(columns) = self.columns.borrow().get(&table) {
            return columns.clone();
        }
        let of = &self.flow.tables[table as usize];
        let is_small = of.columns.len() * of.items.len() <= CELLS && of.long <= LETTERS;
        let wide = if is_small {
            let press = Press {
                to,
                flow: &self.flow,
                room,
                seen: 0.0..0.0,
                columns: &|_| Rc::default(),
            };
            press.measure(table)
        } else {
            of.wide.clone()
        };
        // In another size they may be a little wider.
        let wide = wide
            .into_iter()
            .map(|wide| (wide + 0.2).clamp(NARROWEST, WIDEST));
        let columns: Rc<[f32]> = wide.collect();
        self.columns.borrow_mut().insert(table, columns.clone());
        columns
    }

    /// Draws it with letters of that size, and has what is to be seen of it found first.
    pub fn draw(&self, to: &Painter, area: Area, size: f32) {
        let dots = |n: f32| (n * to.scale()).round() / to.scale();
        let wide = (area.w - 2.0 * EDGE).min(BROAD * size).max(1.0);
        let left = area.x + dots((area.w - wide) / 2.0);
        let room = Room { size, wide };
        let press = Press {
            to,
            flow: &self.flow,
            room,
            seen: area.y..area.y + area.h,
            columns: &|table| self.columns(to, room, table),
        };
        let last = self.flow.items.len().saturating_sub(1);
        let lay = |n: usize| {
            let (mut high, mut laid) = press.lay(n);
            // There is some room at both ends.
            if n == 0 {
                laid.above += EDGE;
                high.all += EDGE;
                high.rows.iter_mut().skip(1).for_each(|(_, y)| *y += EDGE);
            }
            if n == last {
                high.all += EDGE;
            }
            (high, laid)
        };
        let mut page = self.page.borrow_mut();
        let on = On {
            count: self.flow.items.len(),
            high: area.h,
            size,
            wide,
            lay: &lay,
        };
        let is_end = page.goes_to_end();
        page.settle(&on);
        // How high some of it is is only known now that it is to be seen, and that may have others seen in its place.
        for _ in 0..TIMES {
            let mut is_higher = false;
            for (n, _) in page.seen.clone() {
                let more = page
                    .laid(n)
                    .map_or(0.0, |(_, laid)| self.more(&press, n, laid));
                if more > 0.0 {
                    page.grow(n, more);
                    is_higher = true;
                }
            }
            if !is_higher {
                break;
            }
            if is_end {
                page.end();
            }
            page.settle(&on);
        }
        self.drawn.set((size, dots(size * HIGH), area.h));
        self.lines.borrow_mut().begin();
        self.bring_back(&press, &page);
        let mut all = self.broad.borrow_mut();
        all.clear();
        for (n, y) in &page.seen {
            if let Some((high, laid)) = page.laid(*n) {
                let end = if *n == last { EDGE } else { 0.0 };
                let y = area.y + dots(*y);
                self.item(&press, *n, laid, (left, y), high.all - end, &mut all);
            }
        }
        all.retain(|broad| broad.all > broad.area.w + 0.5);
        let mut asides = self.asides.borrow_mut();
        for broad in all.iter_mut() {
            // It may go on below what is seen, and the bar is there then.
            let under = area.y + area.h;
            broad.area.h = broad.area.h.min(under - broad.area.y);
            let aside = asides.entry(broad.of).or_default();
            *aside = aside.min(broad.most() / size);
            let (bar, held) = broad.bar(*aside * size);
            to.fill(bar, Inks::of(to.look).edge);
            to.fill(held, to.look.quiet);
        }
    }

    /// How much higher that one has to be than was thought.
    fn more(&self, press: &Press, n: usize, laid: &Laid) -> f32 {
        let (Placed::Row(cells), What::Row { table, .. }) = (&laid.what, self.flow.items[n].what)
        else {
            return 0.0;
        };
        let wide = cells.edges.last().copied().unwrap_or(0.0);
        let aside = self.moved_by(Of::Table(table), press.room.size, Some(wide - laid.wide));
        press.see(n, cells, aside, laid.wide)
    }

    /// A code that has more room by now, or whose long lines are not seen any more, may be moved further than there is
    /// anything of it.
    fn bring_back(&self, press: &Press, page: &Page<Laid>) {
        let size = press.room.size;
        let mut all: HashMap<Of, (f32, f32)> = HashMap::new();
        for (n, _) in &page.seen {
            let (Some((_, laid)), item) = (page.laid(*n), &self.flow.items[*n]) else {
                continue;
            };
            let Placed::Code { high, .. } = laid.what else {
                continue;
            };
            let of = Of::Code(item.block);
            // One that was not moved is not too far, and is measured when it is drawn.
            if self.aside_of(of) <= 0.0 {
                continue;
            }
            let look = self.look_of(of, size, high, laid.wide);
            let lines = item.from as usize..item.to as usize;
            let mut kept = self.lines.borrow_mut();
            let wide = kept.wide(press.to, &self.flow.code, lines, look);
            let most = all.entry(of).or_default();
            *most = (most.0.max(wide), look.room);
        }
        let mut asides = self.asides.borrow_mut();
        for (of, (wide, room)) in all {
            if let Some(aside) = asides.get_mut(&of) {
                *aside = aside.min((wide - room).max(0.0) / size);
            }
        }
    }

    fn look_of(&self, of: Of, size: f32, high: f32, wide: f32) -> listing::Look {
        listing::Look {
            size,
            high,
            left: self.moved_by(of, size, None),
            room: (wide - 2.0 * PAD * size).max(1.0),
        }
    }

    /// Puts down that so much of something wide is seen there.
    fn wide(all: &mut Vec<Broad>, of: Of, area: Area, wide: f32) {
        match all.last_mut().filter(|last| last.of == of) {
            Some(last) => {
                last.area.h = area.y + area.h - last.area.y;
                last.all = last.all.max(wide);
            }
            None => all.push(Broad {
                of,
                area,
                all: wide,
            }),
        }
    }

    /// How far to the left it is, no further than there is something of it.
    fn moved_by(&self, of: Of, size: f32, most: Option<f32>) -> f32 {
        let aside = self.aside_of(of) * size;
        most.map_or(aside, |most| aside.min(most.max(0.0)))
    }

    fn item(
        &self,
        press: &Press,
        n: usize,
        laid: &Laid,
        (left, y): (f32, f32),
        high: f32,
        all: &mut Vec<Broad>,
    ) {
        let (to, size) = (press.to, press.room.size);
        let inks = Inks::of(to.look);
        let (x, over) = (left + laid.x, y + laid.above);
        let high = high - laid.above;
        for beside in &laid.beside {
            match beside {
                Beside::Quote { x, is_first } => {
                    let from = if *is_first { over } else { y };
                    let line = Area {
                        x: left + x + 1.0,
                        y: from,
                        w: 3.0,
                        h: over + high - from,
                    };
                    to.fill(line, to.look.quiet);
                }
                Beside::Mark { x, words } => words.draw(press, (left + x, over)),
                Beside::ToDo { x, is_done } => {
                    let sign = if *is_done { "\u{E73A}" } else { "\u{E739}" };
                    let side = size * 1.1;
                    let at = Area {
                        x: left + x,
                        y: over + size * 0.3,
                        w: side,
                        h: side,
                    };
                    to.large_sign(sign, to.look.text, at);
                }
            }
        }
        let area = Area {
            x,
            y: over,
            w: laid.wide,
            h: high,
        };
        let item = &self.flow.items[n];
        match &laid.what {
            Placed::Text(words) => words.draw(press, (x, over)),
            Placed::Rule => {
                let (y, h) = (over + press.dots(high / 2.0), press.thin());
                to.fill(Area { y, h, ..area }, inks.edge);
            }
            Placed::Code { above, high: row } => {
                self.code(
                    to,
                    item.block,
                    (item.from, item.to),
                    area,
                    (*above, *row, size),
                    all,
                );
            }
            Placed::Row(cells) => {
                let What::Row { table, .. } = item.what else {
                    return;
                };
                let of = Of::Table(table);
                let wide = cells.edges.last().copied().unwrap_or(0.0);
                let aside = self.moved_by(of, size, Some(wide - area.w));
                let bar = if cells.is_last { press.dots(BAR) } else { 0.0 };
                let row = high - bar;
                to.within(area, || {
                    press.draw_cells(n, cells, (x, over), row, aside, area.w);
                });
                Self::wide(all, of, area, wide);
            }
            Placed::Empty => {}
        }
    }

    fn code(
        &self,
        to: &Painter,
        block: u32,
        (from, end): (u32, u32),
        area: Area,
        (above, high, size): (f32, f32, f32),
        all: &mut Vec<Broad>,
    ) {
        let inks = Inks::of(to.look);
        to.fill(area, inks.code);
        let lines = self.flow.codes.get(&block).cloned().unwrap_or_default();
        if to.look.contrast {
            let across = |y: f32| Area { y, h: 1.0, ..area };
            let down = |x: f32| Area { x, w: 1.0, ..area };
            to.fill(down(area.x), inks.edge);
            to.fill(down(area.x + area.w - 1.0), inks.edge);
            if from == lines.start {
                to.fill(across(area.y), inks.edge);
            }
            if end == lines.end {
                to.fill(across(area.y + area.h - 1.0), inks.edge);
            }
        }
        let pad = PAD * size;
        let of = Of::Code(block);
        let look = self.look_of(of, size, high, area.w);
        let inside = Area {
            x: area.x + pad,
            w: look.room,
            ..area
        };
        let mut wide = 0.0;
        to.within(inside, || {
            let at = (inside.x, area.y + above);
            let lines = from as usize..end as usize;
            let mut kept = self.lines.borrow_mut();
            wide = kept.draw(to, &self.flow.code, lines, at, look, None);
        });
        Self::wide(all, of, area, wide + 2.0 * pad);
    }
}
