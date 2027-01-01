//! A document as it is seen, and what moves it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lang::Text;
use preview_image::body::SQUARE;
use preview_text::body::{HIGH, NOTCH};
use preview_text::job::Job;
use preview_text::listing::{self, Lines};
use preview_text::seek::{Over, Picked, Seek};
use preview_window::body::{
    brief_address, Address, Area, Did, Go, Hand, Held, Motion, Remark, Script, Unit,
};
use preview_window::Painter;
use safe_read::{Answer, Ask};

use crate::document::Block;
use crate::document::Document;
use crate::document::Link;
use crate::flow::{Flow, Item, Source, What, NARROWEST, WIDEST};
use crate::link::{says_another, Goes, Web};
use crate::outline::Structure;
use crate::page::{On, Page};
use crate::set::{Beside, Inks, Laid, Placed, Press, Room, Stack, BAR, PAD};
use crate::shot::Why;
use crate::shots::{Need, Shots};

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
/// What is to be seen of a row that is moved aside is so far from its edges, in letters.
const BESIDE: f32 = 1.5;
/// Above a row that is put at the upper edge, in units.
const OVER: f32 = 8.0;
/// While the mouse is held outside, it moves on this often.
const PULL: Duration = Duration::from_millis(30);
/// So often it is looked at again whether what is seen is as high as was thought.
const TIMES: usize = 16;
/// What is known of the pictures is put into the text no more often: several come one after another.
const OFTEN: Duration = Duration::from_millis(60);
/// No more of what a link is written as is looked at for whose address that is.
const TEXT: usize = 4_096;

const NOWHERE: Text = Text::new("找不到对应的标题", "No matching heading was found");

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

/// What can only be done where letters can be measured.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Wish {
    /// Select from there on, or up to there.
    From((f32, f32)),
    To((f32, f32)),
    Word((f32, f32)),
    Stretch(Motion),
    /// Have that place seen, in the middle if it is not yet.
    See(usize, bool),
    /// Have that at the upper edge, or at the lower one.
    Put(usize, bool),
    /// Have it seen as far as it only has to be moved to the side.
    Aside(usize),
}

/// A link as it is met by who goes through the document: all of its runs that come one after another.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stop {
    /// Of what is read.
    at: Range<usize>,
    /// Of [`Document::links`].
    link: u32,
}

/// All of them, in order. What is known of the pictures changes where they are, but not which there are.
fn stops(flow: &Flow) -> Vec<Stop> {
    let mut all: Vec<Stop> = Vec::new();
    for block in &flow.document.blocks {
        let Block::Leaf(leaf) = block else {
            continue;
        };
        let (mut start, mut before) = (leaf.text.start as usize, None);
        let spans = leaf.spans.start as usize..leaf.spans.end as usize;
        for span in &flow.document.spans[spans] {
            let end = span.end as usize;
            match (span.link, all.last_mut()) {
                (Some(link), Some(last)) if before == Some(link) => last.at.end = end,
                (Some(link), _) => all.push(Stop {
                    at: start..end,
                    link,
                }),
                (None, _) => {}
            }
            (start, before) = (end, span.link);
        }
    }
    all
}

/// Where a place of the text is in its item.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Spot {
    item: usize,
    /// Of those that are above each other there.
    row: usize,
    /// How far to the right of where the document begins, as if nothing was moved aside.
    x: f32,
    /// How far down in the item its row begins, and how high that is.
    y: f32,
    high: f32,
}

/// A document that is ready to be seen.
pub(crate) struct Ready {
    /// None if nothing of it is ever going to be otherwise.
    source: Option<Arc<Source>>,
    shots: Shots,
    flow: Flow,
}

impl Ready {
    /// None if it is not wanted any more.
    pub fn new(document: Document, stop: &AtomicBool) -> Option<Ready> {
        let mut shots = Shots::new(&document);
        let source = Source::new(document, stop)?;
        let flow = Flow::new(&source, &shots.says(), stop)?;
        shots.is_news();
        let source = (!flow.pictures.is_empty()).then(|| Arc::new(source));
        Some(Ready {
            source,
            shots,
            flow,
        })
    }
}

pub(crate) struct View {
    pub flow: Arc<Flow>,
    source: Option<Arc<Source>>,
    shots: Shots,
    /// It is made anew for what is known of its pictures by now, or is to be from then on.
    job: Option<Job<Flow>>,
    renews: Option<Instant>,
    /// Not before then once more.
    next_renewal: Instant,
    outline: Arc<Structure>,
    stops: Vec<Stop>,
    /// The keys are at this one of them.
    at_stop: Option<usize>,
    pub seek: Seek,
    wishes: Vec<Wish>,
    /// Where the mouse is while it selects, and when it moves on because that is outside.
    drag: Option<(f32, f32)>,
    pub pull: Option<Instant>,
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
    /// Where it was drawn, and how far to the right the document begins there.
    area: Cell<(Area, f32)>,
}

/// Where the sign of something to do is.
fn to_do((x, y): (f32, f32), size: f32) -> Area {
    let side = size * 1.1;
    Area {
        x,
        y: y + size * 0.3,
        w: side,
        h: side,
    }
}

fn is_in(area: &Area, (x, y): (f32, f32)) -> bool {
    (area.x..area.x + area.w).contains(&x) && (area.y..area.y + area.h).contains(&y)
}

/// Whether something is seen that is there in an area of that size. If it is, how far down, and if not, how far away.
fn far(across: Range<f32>, down: Range<f32>, (wide, high): (f32, f32)) -> (bool, f32) {
    let away = |at: &Range<f32>, room: f32| (-at.end).max(at.start - room);
    let (aside, off) = (away(&across, wide), away(&down, high));
    if aside < 0.0 && off < 0.0 {
        (true, down.start)
    } else {
        (false, aside.max(off))
    }
}

impl View {
    pub fn new(ready: Ready) -> View {
        let flow = Arc::new(ready.flow);
        View {
            outline: Arc::new(Structure::new(flow.clone())),
            seek: Seek::of(&flow.reading),
            stops: stops(&flow),
            at_stop: None,
            source: ready.source,
            shots: ready.shots,
            job: None,
            renews: None,
            next_renewal: Instant::now(),
            wishes: Vec::new(),
            drag: None,
            pull: None,
            flow,
            page: RefCell::default(),
            lines: RefCell::default(),
            asides: RefCell::default(),
            columns: RefCell::default(),
            broad: RefCell::default(),
            last: None,
            held: None,
            drawn: Cell::new((14.0, 20.0, 1.0)),
            area: Cell::default(),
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
                self.at_stop = None;
                let mut all = self.broad.get_mut().iter();
                let under = all.find(|broad| is_in(&broad.area, (x, y))).copied();
                self.last = under.map_or(self.last, |broad| Some(broad.of));
                let bar = under.map(|broad| (broad, broad.bar(self.aside_of(broad.of) * size)));
                let is_on = |bar: &Area| y >= bar.y - (BAR - THIN) / 2.0;
                let Some((broad, (_, held))) = bar.filter(|(_, (bar, _))| is_on(bar)) else {
                    if matches!(hand, Hand::Twice(..)) {
                        self.wishes.push(Wish::Word((x, y)));
                    } else {
                        self.drag = Some((x, y));
                        self.wishes.push(Wish::From((x, y)));
                    }
                    return true;
                };
                let from = if is_in(&Area { y, h: 1.0, ..held }, (x, y)) {
                    x - held.x
                } else {
                    held.w / 2.0
                };
                self.held = Some((broad.of, from));
                self.hold(x);
            }
            Hand::Move(x, _) if self.held.is_some() => self.hold(x),
            Hand::Move(x, y) if self.drag.is_some() => {
                self.drag = Some((x, y));
                let (area, _) = self.area.get();
                self.pull = match self.pull {
                    _ if (0.0..area.h).contains(&y) => None,
                    None => Some(Instant::now() + PULL),
                    pull => pull,
                };
                self.wishes.push(Wish::To((x, y)));
            }
            Hand::Up => (self.held, self.drag, self.pull) = (None, None, None),
            Hand::Move(..) | Hand::Pinch { .. } => return false,
        }
        true
    }

    /// The mouse is held outside of what is seen: it goes on there. Whether it did.
    pub fn pulled(&mut self, now: Instant) -> bool {
        let (Some(_), Some((x, y))) = (self.pull.filter(|at| *at <= now), self.drag) else {
            return false;
        };
        self.pull = Some(now + PULL);
        let (_, row, high) = self.drawn.get();
        // The further it is, the faster.
        let out = if y < 0.0 { y } else { (y - high).max(0.0) };
        self.by((out / 2.0).clamp(-5.0 * row, 5.0 * row));
        self.wishes.push(Wish::To((x, y)));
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
                seek: &self.seek,
                shots: &self.shots,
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

    /// Finds what is to be seen of it where there is so much room, with letters of that size, and does something with it.
    fn settled<T>(
        &self,
        to: &Painter,
        area: Area,
        size: f32,
        what: impl FnOnce(&Press, &On<Laid>, &mut Page<Laid>) -> T,
    ) -> T {
        let dots = |n: f32| (n * to.scale()).round() / to.scale();
        let wide = (area.w - 2.0 * EDGE).min(BROAD * size).max(1.0);
        let left = area.x + dots((area.w - wide) / 2.0);
        self.area.set((area, left));
        let room = Room { size, wide };
        let press = Press {
            to,
            flow: &self.flow,
            seek: &self.seek,
            shots: &self.shots,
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
        what(&press, &on, &mut page)
    }

    /// Draws it with letters of that size, and has what is to be seen of it found first.
    pub fn draw(&self, to: &Painter, area: Area, size: f32) {
        self.settled(to, area, size, |press, _, page| {
            self.draw_page(press, page, area);
        });
    }

    fn draw_page(&self, press: &Press, page: &Page<Laid>, area: Area) {
        let (to, size, left) = (press.to, press.room.size, self.area.get().1);
        let last = self.flow.items.len().saturating_sub(1);
        self.lines.borrow_mut().begin();
        self.bring_back(press, page);
        let mut all = self.broad.borrow_mut();
        all.clear();
        for (n, y) in &page.seen {
            if let Some((high, laid)) = page.laid(*n) {
                let end = if *n == last { EDGE } else { 0.0 };
                let y = area.y + press.dots(*y);
                self.item(press, *n, laid, (left, y), high.all - end, &mut all);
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
        drop(asides);
        self.saw(press, page, area.h);
    }

    /// Says which pictures are seen, from the top on, and which are near that, the nearest first.
    fn saw(&self, press: &Press, page: &Page<Laid>, high: f32) {
        if self.shots.is_empty() {
            return;
        }
        let mut all = Vec::new();
        for (n, y) in page.all() {
            let Some((_, laid)) = page.laid(n) else {
                continue;
            };
            let scale = press.to.scale();
            let mut add = |stack: &Stack, x: f32, y: f32| {
                stack.needs(scale, |picture, wide, across, down| {
                    let across = x + across.start..x + across.end;
                    let down = y + down.start..y + down.end;
                    let (is_seen, far) = far(across, down, (laid.wide, high));
                    let need = Need {
                        picture,
                        wide,
                        is_seen,
                    };
                    all.push((!is_seen, far, need));
                });
            };
            let y = y + laid.above;
            match &laid.what {
                Placed::Text(stack) => add(stack, 0.0, y),
                Placed::Row(cells) => {
                    let aside = match self.flow.items[n].what {
                        What::Row { table, .. } => {
                            self.moved_by(Of::Table(table), press.room.size, None)
                        }
                        _ => 0.0,
                    };
                    cells.each(press.room.size, |_, stack, (x, over)| {
                        add(stack, x - aside, y + over);
                    });
                }
                _ => {}
            }
        }
        // What is far away, though it is laid out, may be so for being in one paragraph with what is seen.
        all.retain(|(_, far, need)| need.is_seen || *far <= high);
        all.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let needs = all.into_iter().map(|(_, _, need)| need).collect();
        let square = (SQUARE * press.to.scale()).round() as u32;
        self.shots.saw(needs, square, Instant::now());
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
                Beside::ToDo { x, is_done, at } => {
                    let sign = if *is_done { "\u{E73A}" } else { "\u{E739}" };
                    let area = to_do((left + x, over), size);
                    let marks = press.seek.marks(at, to.look);
                    let mark = marks.last();
                    if let Some(mark) = mark {
                        mark.draw(to, area);
                    }
                    let with = mark.map_or(to.look.text, |mark| mark.text);
                    to.large_sign(sign, with, area);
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
            Placed::Text(stack) => {
                stack.draw(press, (x, over));
                // The end of a line has no width, but it can be selected.
                let end = stack.at.end;
                let picked = press.seek.picked().map(Picked::range);
                let is_end = self.flow.leaf(item).is_some_and(|l| l.text.end == item.to);
                if is_end && picked.is_some_and(|picked| picked.contains(&end)) {
                    let spot = stack.spot(end);
                    let area = Area {
                        x: x + spot.x,
                        y: over + spot.y,
                        w: size * 0.4,
                        h: spot.high,
                    };
                    to.fill(area, to.look.on);
                }
            }
            Placed::Rule => {
                let (y, h) = (over + press.dots(high / 2.0), press.thin());
                to.fill(Area { y, h, ..area }, inks.edge);
            }
            Placed::Code { above, high: row } => {
                self.code(
                    press,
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
        press: &Press,
        block: u32,
        (from, end): (u32, u32),
        area: Area,
        (above, high, size): (f32, f32, f32),
        all: &mut Vec<Broad>,
    ) {
        let to = press.to;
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
            let over = Over {
                seek: press.seek,
                from: self.shift(block),
            };
            wide = kept.draw(to, &self.flow.code, lines, at, look, Some(over));
        });
        Self::wide(all, of, area, wide + 2.0 * pad);
    }
}

/// Where what is read of it is seen, and the other way round.
impl View {
    fn shift(&self, block: u32) -> usize {
        self.flow.shifts.get(&block).copied().unwrap_or_default()
    }

    /// The last place that is in that item.
    fn end(&self, n: usize) -> usize {
        let next = self.flow.items.get(n + 1);
        next.map_or(self.flow.reading.text().len(), |next| next.at as usize - 1)
    }

    /// The first character that is seen.
    pub fn first(&self) -> usize {
        self.first_of(&self.page.borrow())
    }

    fn first_of(&self, page: &Page<Laid>) -> usize {
        let (n, row) = page.first();
        let Some(item) = self.flow.items.get(n) else {
            return 0;
        };
        match (page.laid(n).map(|(_, laid)| &laid.what), item.what) {
            (_, What::Text) if row > item.from => row as usize,
            (_, What::Code) if row > item.from => {
                let line = row as usize;
                self.flow.code.range(line..line).start + self.shift(item.block)
            }
            _ => item.at as usize,
        }
    }

    /// The place that is nearest to that point, or where what is `under` it begins. It is of what was drawn last, unless
    /// `press` can lay out more.
    fn hit(
        &self,
        page: &Page<Laid>,
        (x, y): (f32, f32),
        under: bool,
        press: Option<&Press>,
    ) -> usize {
        let (area, left) = self.area.get();
        let y = y - area.y;
        let mut seen = page.seen.iter().rev();
        let Some((n, top)) = seen.find(|(_, top)| *top <= y).or(page.seen.first()) else {
            return 0;
        };
        let Some((_, laid)) = page.laid(*n) else {
            return 0;
        };
        self.within(*n, laid, (x - left, y - top), under, press)
    }

    /// The same in an item, from where that begins.
    fn within(
        &self,
        n: usize,
        laid: &Laid,
        (x, y): (f32, f32),
        under: bool,
        press: Option<&Press>,
    ) -> usize {
        let (item, size) = (&self.flow.items[n], self.drawn.get().0);
        let down = y - laid.above;
        if x < laid.x && down >= 0.0 && down < size * HIGH {
            // Beside it are its marks.
            for beside in &laid.beside {
                match beside {
                    Beside::Mark { x: from, words } if x < from + words.set.wide => {
                        return words.at(0, x - from, under);
                    }
                    Beside::ToDo { x: from, at, .. } if x < from + size => return at.start,
                    _ => {}
                }
            }
        }
        let x = x - laid.x;
        match &laid.what {
            Placed::Text(stack) => stack.at(stack.row_at(down), x, under),
            // It has no line of the listing.
            Placed::Code { .. } if item.from == item.to => self.end(n),
            Placed::Code { above, high } => {
                let look = self.look_of(Of::Code(item.block), size, *high, laid.wide);
                let line = self.line_at(item, down - above, *high);
                let mut lines = self.lines.borrow_mut();
                if let Some(press) = press {
                    lines.wide(press.to, &self.flow.code, line..line + 1, look);
                }
                let x = x - PAD * size + look.left;
                let at = lines.at(line, x, size, under);
                let start = self.flow.code.range(line..line).start;
                at.unwrap_or(start) + self.shift(item.block)
            }
            Placed::Row(cells) => {
                let What::Row { table, .. } = item.what else {
                    return item.at as usize;
                };
                let x = x + self.moved_by(Of::Table(table), size, None);
                let column = cells.column(x);
                if let Some(press) = press {
                    press.column(n, cells, column);
                }
                let at = cells.of(column, size, |stack, (from, over)| {
                    stack.at(stack.row_at(down - over), x - from, under)
                });
                at.unwrap_or_else(|| {
                    // That cell ended before this part of the row did.
                    let cell = self.flow.cells(item).nth(column);
                    cell.map_or(item.at, |(_, leaf)| leaf.text.end) as usize
                })
            }
            Placed::Rule => item.at as usize,
            Placed::Empty => self.end(n),
        }
    }

    /// The line of a code that is so far down in it.
    fn line_at(&self, item: &Item, down: f32, high: f32) -> usize {
        let mut y = 0.0;
        let mut lines = item.from as usize..item.to as usize;
        let last = lines.end.saturating_sub(1).max(lines.start);
        lines
            .find(|line| {
                y += self.flow.code.rows(*line) as f32 * high;
                down < y
            })
            .unwrap_or(last)
    }

    /// Where that place is, for which more may be laid out.
    fn spot(&self, press: &Press, on: &On<Laid>, page: &mut Page<Laid>, at: usize) -> Spot {
        let n = self.flow.item_at(at);
        let size = press.room.size;
        let mut spot = Spot {
            item: n,
            row: 0,
            x: 0.0,
            y: 0.0,
            high: self.drawn.get().1,
        };
        let Some(item) = self.flow.items.get(n) else {
            return spot;
        };
        let (_, laid) = page.get(on, n);
        spot.y = laid.above;
        match &laid.what {
            Placed::Text(stack) => {
                let within = stack.spot(at);
                (spot.row, spot.high) = (within.row, within.high);
                spot.x = laid.x + within.x;
                spot.y += within.y;
            }
            Placed::Code { above, high } if item.to > item.from => {
                let look = self.look_of(Of::Code(item.block), size, *high, laid.wide);
                let at = at.saturating_sub(self.shift(item.block));
                let lines = item.from as usize..item.to as usize;
                let line = self.flow.code.line_of(at).clamp(lines.start, lines.end - 1);
                let mut kept = self.lines.borrow_mut();
                kept.reach(press.to, &self.flow.code, at, look);
                let rows = |to: usize| {
                    (lines.start..to)
                        .map(|n| self.flow.code.rows(n))
                        .sum::<usize>()
                };
                (spot.row, spot.high) = (line - lines.start, *high);
                let x = kept.x_of(line, at, size).unwrap_or_default();
                spot.x = laid.x + PAD * size + x;
                spot.y += above + rows(line) as f32 * high;
            }
            Placed::Row(cells) => {
                let first = item.from;
                let cell = self.flow.cell_at(item, at);
                let column = cell.map_or(0, |(block, _)| (block - first) as usize);
                press.column(n, cells, column);
                cells.of(column, size, |stack, (x, over)| {
                    let within = stack.spot(at);
                    (spot.row, spot.high) = (within.row, within.high);
                    spot.x = laid.x + x + within.x;
                    spot.y += over + within.y;
                });
            }
            _ => {}
        }
        spot
    }

    /// The place that is a row further down or up, and as far to the right as `x`. The same if there is none.
    fn step(
        &self,
        press: &Press,
        on: &On<Laid>,
        page: &mut Page<Laid>,
        from: usize,
        down: bool,
        x: f32,
    ) -> usize {
        if self.flow.items.is_empty() {
            return from;
        }
        let is_further = |to: usize| if down { to > from } else { to < from };
        let spot = self.spot(press, on, page, from);
        let (mut n, mut row) = (spot.item, Some(spot.row));
        loop {
            // The next one in the same item, or the first or last one in another.
            let rows = self.rows(press, on, page, n, x);
            row = match row {
                Some(row) if down => Some(row + 1).filter(|row| *row < rows),
                Some(row) => row.checked_sub(1),
                None if down => Some(0),
                None => Some(rows - 1),
            };
            let Some(row) = row else {
                n = if down { n + 1 } else { n.wrapping_sub(1) };
                match self.flow.items.get(n) {
                    Some(_) => continue,
                    None => return from,
                }
            };
            let to = self.in_row(press, on, page, (n, row), x);
            if let Some(to) = to.filter(|to| is_further(*to)) {
                return to;
            }
        }
    }

    /// How many rows there are above each other in an item, `x` far to the right.
    fn rows(&self, press: &Press, on: &On<Laid>, page: &mut Page<Laid>, n: usize, x: f32) -> usize {
        let item = &self.flow.items[n];
        let (_, laid) = page.get(on, n);
        let rows = match &laid.what {
            Placed::Text(stack) => stack.rows(),
            Placed::Code { .. } => (item.to - item.from) as usize,
            Placed::Row(cells) => {
                let column = cells.column(x - laid.x);
                press.column(n, cells, column);
                let rows = cells.of(column, press.room.size, |stack, _| stack.rows());
                rows.unwrap_or(1)
            }
            Placed::Rule | Placed::Empty => 1,
        };
        rows.max(1)
    }

    /// The place in that row of an item, which is not where the next row begins. None in the part of a row of a table where the
    /// cell there has ended already.
    fn in_row(
        &self,
        press: &Press,
        on: &On<Laid>,
        page: &mut Page<Laid>,
        (n, row): (usize, usize),
        x: f32,
    ) -> Option<usize> {
        let (item, size) = (&self.flow.items[n], press.room.size);
        let (_, laid) = page.get(on, n);
        let of = |stack: &Stack, x: f32| {
            let at = stack.at(row, x, false);
            let is_next = row + 1 < stack.rows() && stack.spot(at).row > row;
            if is_next && at > stack.at.start {
                self.flow
                    .reading
                    .letters()
                    .unit(Unit::Character, at - 1)
                    .start
            } else {
                at
            }
        };
        match &laid.what {
            Placed::Text(stack) => Some(of(stack, x - laid.x)),
            Placed::Code { high, .. } if item.to > item.from => {
                let line = item.from as usize + row;
                let look = self.look_of(Of::Code(item.block), size, *high, laid.wide);
                let x = x - laid.x - PAD * size;
                // As far as it is to be measured for that.
                let look = listing::Look {
                    left: look.left.max(x),
                    ..look
                };
                let mut lines = self.lines.borrow_mut();
                lines.wide(press.to, &self.flow.code, line..line + 1, look);
                let start = self.flow.code.range(line..line).start;
                Some(lines.at(line, x, size, false).unwrap_or(start) + self.shift(item.block))
            }
            Placed::Row(cells) => {
                let column = cells.column(x - laid.x);
                cells.of(column, size, |stack, (from, _)| {
                    of(stack, x - laid.x - from)
                })
            }
            _ => Some(self.end(n)),
        }
    }

    /// Where that part of what is read is seen: of each row what is in it.
    pub fn areas(&self, part: &Range<usize>) -> Vec<Area> {
        let page = self.page.borrow();
        let ((area, left), size) = (self.area.get(), self.drawn.get().0);
        let lines = self.lines.borrow();
        let mut all = Vec::new();
        for (n, y) in &page.seen {
            let (Some((_, laid)), item) = (page.laid(*n), &self.flow.items[*n]) else {
                continue;
            };
            let (x, y) = (left + laid.x, area.y + y + laid.above);
            let mut put = |areas: Vec<Area>, (x, y): (f32, f32), within: Range<f32>| {
                all.extend(areas.into_iter().filter_map(|at| {
                    // What is moved out of the table is not seen.
                    let from = (x + at.x).max(within.start);
                    let to = (x + at.x + at.w).min(within.end);
                    (to > from).then_some(Area {
                        x: from,
                        y: y + at.y,
                        w: to - from,
                        h: at.h,
                    })
                }));
            };
            let anywhere = f32::MIN..f32::MAX;
            let is_in_part = |at: &Range<usize>| at.start < part.end && at.end > part.start;
            let mut signs = Vec::new();
            for beside in &laid.beside {
                match beside {
                    Beside::Mark { x, words } if is_in_part(&words.at) => {
                        put(words.areas(part), (left + x, y), anywhere.clone());
                    }
                    Beside::ToDo { x, at, .. } if at.start < part.end && part.start < at.end => {
                        signs.push(to_do((left + x, y), size));
                    }
                    _ => {}
                }
            }
            match &laid.what {
                Placed::Text(stack) => put(stack.areas(part), (x, y), anywhere),
                Placed::Row(cells) => {
                    let What::Row { table, .. } = item.what else {
                        continue;
                    };
                    let aside = self.moved_by(Of::Table(table), size, None);
                    cells.each(size, |_, stack, (from, over)| {
                        let at = (x + from - aside, y + over);
                        put(stack.areas(part), at, x..x + laid.wide);
                    });
                }
                Placed::Code { above, high } => {
                    let shift = self.shift(item.block);
                    let part = part.start.saturating_sub(shift)..part.end.saturating_sub(shift);
                    let look = self.look_of(Of::Code(item.block), size, *high, laid.wide);
                    let (from, end) = (x + PAD * size, x + PAD * size + look.room);
                    let mut y = y + above;
                    for line in item.from as usize..item.to as usize {
                        for (more, w) in lines.areas(line, &part, size) {
                            let start = (from + more - look.left).max(from);
                            let w = (from + more - look.left + w).min(end) - start;
                            if w > 0.0 {
                                all.push(Area {
                                    x: start,
                                    y,
                                    w,
                                    h: *high,
                                });
                            }
                        }
                        y += self.flow.code.rows(line) as f32 * high;
                    }
                }
                Placed::Rule | Placed::Empty => {}
            }
            all.extend(signs);
        }
        all.retain(|at| at.y + at.h > area.y && at.y < area.y + area.h);
        all
    }

    pub fn at(&self, point: (f32, f32)) -> usize {
        self.hit(&self.page.borrow(), point, false, None)
    }

    /// Where what is seen begins and ends. What is moved out to the left or the right in its first and its last row is not.
    fn ends(&self) -> Option<(usize, usize)> {
        let page = self.page.borrow();
        let ((area, left), size) = (self.area.get(), self.drawn.get().0);
        let edges = |n: usize| {
            let (item, (_, laid)) = (&self.flow.items[n], page.laid(n)?);
            let (more, aside) = match (&laid.what, item.what) {
                (Placed::Code { high, .. }, _) => {
                    let look = self.look_of(Of::Code(item.block), size, *high, laid.wide);
                    (PAD * size, look.left)
                }
                (_, What::Row { table, .. }) => (0.0, self.moved_by(Of::Table(table), size, None)),
                _ => (0.0, 0.0),
            };
            let from = left + laid.x + more;
            Some((from, from + laid.wide - 2.0 * more, aside))
        };
        let (from, _, aside) = edges(page.seen.first()?.0)?;
        let first = if aside > 0.0 {
            self.hit(&page, (from, area.y), true, None)
        } else {
            self.first_of(&page)
        };
        let (_, end, _) = edges(page.seen.last()?.0)?;
        let last = self.hit(&page, (end, area.y + area.h - 1.0), false, None);
        Some((first, last))
    }

    /// What is read of it, as it is now.
    pub fn script(&self) -> Script {
        let first = self.first();
        let (from, last) = self.ends().unwrap_or((first, first));
        Script {
            letters: self.flow.reading.letters(),
            outline: Some(self.outline.clone()),
            picked: self.seek.here(first),
            link: self.at_stop.map(|n| self.stops[n].at.clone()),
            seen: from..last.max(from),
        }
    }
}

/// Its links, for who has the mouse there or goes through them with keys.
impl View {
    fn link(&self, stop: usize) -> &Link {
        &self.flow.document.links[self.stops[stop].link as usize]
    }

    /// The one that is there. The nearest one is not always under the mouse.
    fn stop_at(&self, (x, y): (f32, f32)) -> Option<usize> {
        let at = self.hit(&self.page.borrow(), (x, y), true, None);
        let n = self.stops.partition_point(|stop| stop.at.end <= at);
        let part = &self.stops.get(n).filter(|stop| stop.at.start <= at)?.at;
        let is_there = self.areas(part).iter().any(|area| is_in(area, (x, y)));
        is_there.then_some(n)
    }

    /// Where it leads.
    pub fn leads(&self, point: (f32, f32)) -> Option<String> {
        self.stop_at(point).map(|n| brief_address(&self.link(n).to))
    }

    pub fn held(&self) -> Option<Held> {
        let n = self.at_stop?;
        let at = self.stops[n].at.clone();
        Some(Held {
            areas: self.areas(&at),
            at,
            to: brief_address(&self.link(n).to),
        })
    }

    fn stand(&mut self, stop: usize) {
        let at = &self.stops[stop].at;
        let last = self.seek.snap(at.end.saturating_sub(1).max(at.start));
        // All of it if there is room for that, or else its beginning.
        let sees = [Wish::See(last, false), Wish::See(at.start, false)];
        self.wishes.extend(sees);
        self.at_stop = Some(stop);
    }

    /// From one to the next, or the one before. The first time that is from where the person is. False if there is none any more.
    pub fn tab(&mut self, back: bool, enters: bool) -> bool {
        let is_seen = |stop: &Stop| !stop.at.is_empty();
        let from = match self.at_stop {
            _ if enters && back => self.stops.len(),
            _ if enters => {
                self.at_stop = None;
                return false;
            }
            Some(n) if back => n,
            Some(n) => n + 1,
            None => {
                let (first, last) = self.ends().unwrap_or_default();
                let caret = self.seek.picked().map(|picked| picked.caret);
                let place = caret.filter(|at| (first..=last).contains(at));
                let place = place.unwrap_or(first);
                self.stops.partition_point(|stop| stop.at.start < place)
            }
        };
        let found = if back {
            self.stops[..from].iter().rposition(is_seen)
        } else {
            let next = self.stops[from..].iter().position(is_seen);
            next.map(|n| from + n)
        };
        match found {
            Some(n) => self.stand(n),
            None => self.at_stop = None,
        }
        found.is_some()
    }

    /// The person wants to go where the link under the mouse leads. None if there is none.
    pub fn click(&mut self, point: (f32, f32)) -> Option<Did> {
        let n = self.stop_at(point)?;
        Some(self.follow(n))
    }

    /// The same for the one the keys are at.
    pub fn enter(&mut self) -> Option<Did> {
        self.at_stop.map(|n| self.follow(n))
    }

    /// And for the one that a screen reader means by this part of the text. It may only have the keys be there.
    pub fn go_link(&mut self, part: &Range<usize>, follows: bool) -> Did {
        let n = self.stops.partition_point(|stop| stop.at.end <= part.start);
        if self.stops.get(n).is_none_or(|stop| stop.at != *part) {
            return Did::Nothing;
        }
        if follows {
            return self.follow(n);
        }
        self.stand(n);
        Did::Redraw
    }

    /// In the document that is done at once. Of all others the person is told first where they lead.
    fn follow(&mut self, stop: usize) -> Did {
        // To be there again once that was seen.
        self.at_stop = Some(stop);
        let link = self.link(stop);
        let mut says = Vec::new();
        let mut not = None;
        match &link.goes {
            Goes::Here(name) => {
                let Some(block) = self.flow.heading(name) else {
                    return Did::Say(NOWHERE.into());
                };
                self.at_stop = None;
                self.jump_to(block);
                return Did::Redraw;
            }
            Goes::Web(web) => {
                let at = self.stops[stop].at.clone();
                let text = self.flow.reading.letters().text(at, TEXT);
                says = warnings(web, &text);
            }
            Goes::Mail => {}
            Goes::Nowhere(why) => not = Some(why.text()),
        }
        Did::Ask(Address {
            to: link.to.clone(),
            says,
            is_mail: link.goes == Goes::Mail,
            not,
        })
    }
}

/// Whose address it is, and what may have somebody take it for another's.
fn warnings(web: &Web, text: &str) -> Vec<Remark> {
    let mut says = vec![Remark::Host(web.host.clone())];
    if web.has_login {
        says.push(Remark::Login(web.host.clone()));
    }
    if web.is_foreign {
        says.push(Remark::Foreign);
    }
    if says_another(text, web) {
        says.push(Remark::Another);
    }
    says
}

/// What is selected, and what is to be seen for that.
impl View {
    /// Does something with what is selected or looked for, and has seen what comes of it.
    pub fn seek(&mut self, what: impl FnOnce(&mut Seek, usize) -> Did) -> Did {
        let first = self.first();
        let did = what(&mut self.seek, first);
        let sees = self.seek.sees().into_iter();
        self.wishes
            .extend(sees.map(|(at, middle)| Wish::See(at, middle)));
        did
    }

    pub fn stretch(&mut self, motion: Motion) {
        self.wishes.push(Wish::Stretch(motion));
    }

    /// The person goes to that place, which is to be at the upper edge, and goes on from there.
    fn jump(&mut self, to: usize) {
        self.seek.pick(to, to);
        self.wishes.push(Wish::Put(to, true));
    }

    /// The same for the heading that is that block.
    pub fn jump_to(&mut self, block: usize) {
        if let Some(Block::Leaf(leaf)) = self.flow.document.blocks.get(block) {
            self.jump(leaf.text.start as usize);
        }
    }

    pub fn go(&mut self, part: Range<usize>, how: Go) {
        let part = self.seek.whole(part);
        match how {
            Go::Select => {
                self.seek(|seek, _| {
                    seek.select(part, false);
                    Did::Redraw
                });
            }
            // Those are for links ([`View::go_link`]).
            Go::Focus | Go::Follow => {}
            Go::Top | Go::Bottom => {
                // Where it ends the next line may begin.
                let last = part.end.saturating_sub(1).max(part.start);
                let last = self.seek.snap(last);
                let is_top = how == Go::Top;
                let to = if is_top { part.start } else { last };
                // All of it if there is room for that, or else its beginning.
                let all = [Wish::Aside(last), Wish::Aside(part.start)];
                self.wishes.push(Wish::Put(to, is_top));
                self.wishes.extend(all);
            }
        }
        self.seek.count();
    }

    /// Does what can only be done where letters are measured.
    pub fn measure(&mut self, to: &Painter, size: f32) {
        let (area, _) = self.area.get();
        // It was not seen yet.
        if self.wishes.is_empty() || area.w <= 0.0 {
            return;
        }
        for wish in std::mem::take(&mut self.wishes) {
            let picked = self.settled(to, area, size, |press, on, page| {
                self.answer(wish, press, on, page)
            });
            if let Some((picked, x)) = picked {
                self.seek.pick(picked.anchor, picked.caret);
                self.seek.aside = x;
            }
        }
        self.seek.count();
    }

    /// What is selected after that, and how far to the right the person wants to be.
    fn answer(
        &self,
        wish: Wish,
        press: &Press,
        on: &On<Laid>,
        page: &mut Page<Laid>,
    ) -> Option<(Picked, Option<f32>)> {
        let picked = |anchor, caret| Some((Picked { anchor, caret }, None));
        let end = self.flow.reading.text().len();
        match wish {
            Wish::From(point) => {
                let at = self.seek.snap(self.hit(page, point, false, Some(press)));
                picked(at, at)
            }
            Wish::To(point) => {
                let at = self.seek.snap(self.hit(page, point, false, Some(press)));
                picked(self.seek.picked()?.anchor, at)
            }
            Wish::Word(point) => {
                let at = self.hit(page, point, true, Some(press));
                let word = match self.flow.picture_at(at + 1) {
                    Some(said) if said.shown.is_some() => {
                        said.at.start as usize..said.at.end as usize
                    }
                    _ => self.seek.word(at),
                };
                picked(word.start, word.end)
            }
            Wish::See(at, middle) => {
                self.reveal(press, on, page, at.min(end), middle);
                None
            }
            Wish::Put(at, top) => {
                let spot = self.spot(press, on, page, at.min(end));
                page.go(spot.item, 0.0);
                page.by(if top {
                    spot.y - OVER
                } else {
                    spot.y + spot.high - on.high
                });
                self.reveal_aside(press, on, page, spot);
                None
            }
            Wish::Aside(at) => {
                let spot = self.spot(press, on, page, at.min(end));
                self.reveal_aside(press, on, page, spot);
                None
            }
            Wish::Stretch(motion) => {
                let first = self.first_of(page);
                let now = self.seek.picked().unwrap_or(Picked {
                    anchor: first,
                    caret: first,
                });
                let letters = self.flow.reading.letters();
                let (at, mut aside) = (now.caret, None);
                let to = match motion {
                    Motion::Left if at > 0 => letters.unit(Unit::Character, at - 1).start,
                    Motion::Right if at < end => letters.unit(Unit::Character, at).end,
                    Motion::Left | Motion::Right => at,
                    Motion::Home => 0,
                    Motion::End => end,
                    Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown => {
                        let is_down = matches!(motion, Motion::Down | Motion::PageDown);
                        let is_page = matches!(motion, Motion::PageUp | Motion::PageDown);
                        let rows = (on.high / self.drawn.get().1) as usize;
                        let count = if is_page {
                            rows.saturating_sub(1).max(1)
                        } else {
                            1
                        };
                        let own = self.seek.aside;
                        let x = own.unwrap_or_else(|| self.spot(press, on, page, at).x);
                        aside = Some(x);
                        let step = |at, _| self.step(press, on, page, at, is_down, x);
                        (0..count).fold(at, step)
                    }
                };
                let mut to = self.seek.snap(to);
                // There is no place in the middle of a picture.
                let hidden = self.flow.hidden();
                if let Some(over) = hidden.iter().find(|at| at.start < to && to < at.end) {
                    to = if to > at { over.end } else { over.start };
                }
                self.reveal(press, on, page, to, false);
                let anchor = now.anchor;
                Some((Picked { anchor, caret: to }, aside))
            }
        }
    }

    /// Has the row with that place in it be seen, in the middle if it is not yet, or else as near as it is.
    fn reveal(&self, press: &Press, on: &On<Laid>, page: &mut Page<Laid>, at: usize, middle: bool) {
        let spot = self.spot(press, on, page, at);
        let top = page.seen.iter().find(|(n, _)| *n == spot.item);
        let y = top.map(|(_, top)| top + spot.y);
        let is_seen = y.is_some_and(|y| y >= -0.5 && y + spot.high <= on.high + 0.5);
        if !is_seen {
            let is_above = y.map_or(page.first().0 >= spot.item, |y| y < 0.0);
            let above = if middle {
                (on.high - spot.high) / 2.0
            } else if is_above {
                0.0
            } else {
                on.high - spot.high
            };
            page.go(spot.item, 0.0);
            page.by(spot.y - above.max(0.0));
        }
        self.reveal_aside(press, on, page, spot);
    }

    /// The same for what is wider than there is room for.
    fn reveal_aside(&self, press: &Press, on: &On<Laid>, page: &mut Page<Laid>, spot: Spot) {
        let Some(item) = self.flow.items.get(spot.item) else {
            return;
        };
        let size = press.room.size;
        let (_, laid) = page.get(on, spot.item);
        let (of, from, room) = match (&laid.what, item.what) {
            (Placed::Code { .. }, _) => {
                let pad = PAD * size;
                (Of::Code(item.block), laid.x + pad, laid.wide - 2.0 * pad)
            }
            (Placed::Row(_), What::Row { table, .. }) => (Of::Table(table), laid.x, laid.wide),
            _ => return,
        };
        let (x, beside) = ((spot.x - from) / size, BESIDE.min(room / size / 2.0));
        let mut asides = self.asides.borrow_mut();
        let aside = asides.entry(of).or_default();
        let most = (x - beside).max(0.0);
        let least = (x + beside - room / size).max(0.0);
        *aside = aside.clamp(least.min(most), most);
    }
}

/// What becomes of its pictures.
impl View {
    /// What is wanted of them now, if that is something else than before.
    pub fn wants(&mut self, now: Instant) -> Option<Vec<Ask>> {
        self.shots.wants(now)
    }

    /// Something came. Whether anything is seen otherwise for it.
    pub fn hear(&mut self, answer: Answer, now: Instant) -> bool {
        let is_other = self.shots.hear(answer, now);
        if is_other {
            // It may be as large as nobody thought.
            self.page.get_mut().renew(|item, row| (item, row));
            self.columns_anew();
        }
        self.look_anew(now);
        is_other
    }

    /// The person reads another language from now on: what is written of the pictures is part of the text.
    pub fn language(&mut self) {
        self.seek.reword();
        if !self.flow.pictures.is_empty() {
            (self.job, self.renews) = (None, Some(Instant::now()));
        }
    }

    /// Nothing of them comes any more.
    pub fn no_more(&mut self, why: Why, now: Instant) {
        self.shots.end(why, now);
        self.look_anew(now);
    }

    pub fn is_over(&self) -> bool {
        self.shots.is_empty() || self.shots.is_over()
    }

    /// Whether something of them is still to come.
    pub fn waits(&self) -> bool {
        self.shots.waits()
    }

    /// The columns with pictures in them may be wider by now.
    fn columns_anew(&mut self) {
        let tables = &self.flow.tables;
        let has = |table: u32| tables.get(table as usize).is_some_and(|t| t.has_pictures);
        self.columns.get_mut().retain(|table, _| !has(*table));
    }

    fn look_anew(&mut self, now: Instant) {
        if self.shots.is_news() {
            self.renews.get_or_insert(now.max(self.next_renewal));
        }
    }

    /// When the next thing is to be done for them.
    pub fn due(&self) -> Option<Instant> {
        let job = self.job.as_ref().map(|job| job.due);
        let all = [
            job,
            self.renews.filter(|_| self.job.is_none()),
            self.shots.due(),
        ];
        all.into_iter().flatten().min()
    }

    /// Has what is known of the pictures be read where they are. Whether anything is seen otherwise.
    pub fn tick(&mut self, now: Instant) -> bool {
        self.look_anew(now);
        let is_time = self.renews.is_some_and(|at| at <= now);
        if let Some(source) = self
            .source
            .clone()
            .filter(|_| is_time && self.job.is_none())
        {
            let says = self.shots.says();
            self.renews = None;
            self.job = Some(Job::new(move |stop| Flow::new(&source, &says, stop)));
        }
        let Some(done) = self.job.as_mut().and_then(|job| job.get(now)) else {
            return false;
        };
        self.job = None;
        if let Some(flow) = done {
            self.renew(flow);
        }
        // What is known since then is put there together with what comes until then.
        self.next_renewal = now + OFTEN;
        self.renews = self.renews.map(|_| self.next_renewal);
        true
    }

    /// The same document, of whose pictures something else is known. What is seen, selected and looked for stays.
    fn renew(&mut self, mut flow: Flow) {
        let old = self.flow.clone();
        let is_same = old.reading.text() == flow.reading.text();
        if is_same {
            // Whoever is somewhere in it, such as a screen reader, still is.
            flow.reading = old.reading.clone();
        }
        let there = |at: usize| old.there(&flow, at);
        self.seek.renew(&flow.reading, flow.hidden(), there);
        for wish in &mut self.wishes {
            if let Wish::See(at, _) | Wish::Put(at, _) | Wish::Aside(at) = wish {
                *at = there(*at);
            }
        }
        let page = self.page.get_mut();
        page.hold(|laid, row| match &laid.what {
            Placed::Text(stack) => !stack.waits_at(&old, row as usize),
            Placed::Row(cells) => !cells.waits(),
            _ => true,
        });
        page.renew(|n, row| {
            let Some(item) = old.items.get(n) else {
                return (n, row);
            };
            if item.what == What::Text {
                let at = if row > item.from { row } else { item.from };
                let at = there(at as usize);
                let row = if row > item.from { at as u32 } else { 0 };
                return (flow.item_at(at), row);
            }
            // It may have other parts, but it is the same block.
            let first = |items: &[Item]| items.partition_point(|i| i.block < item.block);
            let (from, to) = (first(&old.items), first(&flow.items));
            let end = flow.items.partition_point(|i| i.block <= item.block);
            ((to + n - from).min(end.saturating_sub(1)), row)
        });
        self.flow = Arc::new(flow);
        self.outline = Arc::new(Structure::new(self.flow.clone()));
        self.stops = stops(&self.flow);
        self.columns_anew();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_out_to_the_side_is_not_seen() {
        for (across, down, is) in [
            (0.0..100.0, 20.0..50.0, (true, 20.0)),
            (0.0..100.0, -20.0..5.0, (true, -20.0)),
            (0.0..100.0, -20.0..0.0, (false, 0.0)),
            (0.0..100.0, 330.0..400.0, (false, 30.0)),
            // In a wide table: before what is seen of it, and after that.
            (-150.0..-50.0, 20.0..50.0, (false, 50.0)),
            (-150.0..1.0, 20.0..50.0, (true, 20.0)),
            (199.0..300.0, 20.0..50.0, (true, 20.0)),
            (240.0..300.0, 20.0..50.0, (false, 40.0)),
            (240.0..300.0, 390.0..400.0, (false, 90.0)),
        ] {
            assert_eq!(
                far(across.clone(), down.clone(), (200.0, 300.0)),
                is,
                "{across:?} {down:?}"
            );
        }
    }

    #[test]
    fn what_to_look_out_for_is_said_in_english_too() {
        let web = Web {
            host: "xn--a.example".into(),
            is_foreign: true,
            has_login: true,
        };
        lang::with(lang::Lang::En, || {
            let says = warnings(&web, "https://b.example");
            let says: Vec<_> = says.iter().map(Remark::text).collect();
            assert_eq!(says[0], "Domain: xn--a.example");
            assert_eq!(says.len(), 4);
            assert!(!lang::has_chinese(&says.concat()), "{says:?}");
        });
    }
}
