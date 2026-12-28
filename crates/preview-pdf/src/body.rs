//! A PDF as it is seen in a window: its pages one below the other. The process that reads makes what is seen of them, and
//! this side says what that is. What came is seen for its own page only, so whoever goes through a file fast never sees
//! another page than the one that is said to be there.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::time::{Duration, Instant};

use preview_window::body::{self, Area, Did, Field, Hand, Motion, New, Own, NOTCH, OWN};
use preview_window::look::Color;
use preview_window::{Painter, Style};
use safe_read::kind::Format;
use safe_read::reason::Reason;
use safe_read::{Answer, Book, Content, Failed};

use crate::held::{Held, Not, Piece};
use crate::part::{asked, About, Asked, Draw, Lost, Page, Said, PAGES, POINTS};
use crate::place::{How, Part, Place};

/// An arrow key goes so far, in units.
const LINE: f32 = 48.0;
/// The bar at the right that shows where one is. There is room for it always, so that nothing moves when it comes.
const BAR: f32 = 12.0;
const LEAST_BAR: f32 = 28.0;
/// While somebody goes on and on, something else is asked for only this often.
const OFTEN: Duration = Duration::from_millis(80);
/// So long after the last change it stands still, and it is said where one is.
const STILL: Duration = Duration::from_millis(300);
/// What takes longer than this is said to be on its way.
const LONG: Duration = Duration::from_millis(150);
/// How soon it is looked whether something came: at first, and once it takes this long.
const LOOK: Duration = Duration::from_millis(8);
const SELDOM: Duration = Duration::from_millis(30);
const SLOW: Duration = Duration::from_secs(1);

const PAPER: Color = Color(0xFF, 0xFF, 0xFF);
/// Can be read on it, whatever colours the window has.
const INK: Color = Color(0x55, 0x55, 0x55);
/// How large a page is taken to be of which only that is not known.
const PLAIN: (f64, f64) = (595.0, 842.0);

const BUTTONS: [(&str, &str); 6] = [
    ("缩小（-）", "\u{E71F}"),
    ("放大（+）", "\u{E8A3}"),
    ("适应宽度（0）", "\u{E799}"),
    ("原始大小（1）", "1:1"),
    ("适应整页（2）", "\u{E9A6}"),
    ("转到页（Ctrl+G）", "\u{E7C3}"),
];
const GO: usize = 5;

const LOCKED: &str = "这个 PDF 需要密码才能打开，现在还不能在这里输入密码";
const BROKEN: &str = "文件损坏，没有可以显示的页";

/// Whether that is what this shows.
pub fn is_pdf(content: &Content) -> bool {
    content.format == Some(Format::Pdf)
}

pub fn make(new: &New) -> Box<dyn body::Body> {
    Box::new(made(new))
}

fn made(new: &New) -> Body {
    let kept = new.kept.filter(|_| new.again);
    Body::new(new.content, kept.and_then(|kept| kept.downcast_ref()))
}

/// Where somebody was, for when the same file is read again.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Kept {
    page: usize,
    part: f64,
    how: How,
}

/// A page that is to be gone to as soon as it is known.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Goal {
    page: usize,
    why: Why,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Why {
    /// It was written. If there is none, nothing is gone to.
    Asked,
    /// It is the last one, whichever that turns out to be.
    Last,
    /// One was there before it was read again, so far down. Nothing else is seen before that.
    Was(f64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shows {
    Pages,
    Locked,
    Broken,
}

/// The line to write a page number in.
struct Asks {
    text: String,
    /// What is wrong with it.
    says: Option<String>,
}

pub struct Body {
    book: Option<Book>,
    shows: Shows,
    /// What the window is like is known only when it is drawn.
    place: RefCell<Place>,
    pages: Vec<Page>,
    about: About,
    held: Held,
    /// Those that could not be read whole, though they are seen.
    unsure: Vec<usize>,
    /// Nothing more comes, and why.
    over: Option<Option<Reason>>,
    goal: Cell<Option<Goal>>,
    /// The one that was written is not there after all: what is still to be said of that.
    missing: Option<String>,
    asks: Option<Asks>,
    /// What is waited for, since when, and when it was looked for last.
    asked: Vec<Draw>,
    asked_at: Option<Instant>,
    looked: Instant,
    /// Something else may be wanted now.
    is_new: Cell<bool>,
    is_drawn: Cell<bool>,
    /// Not all that is seen is clear since then, and whether that was said.
    waits: Cell<Option<Instant>>,
    is_long: Cell<bool>,
    changed: Option<Instant>,
    /// Which page and which size was read aloud last.
    told: Cell<Option<(usize, u32)>>,
    /// Where the mouse holds it, or how far below its upper end the bar.
    holds: Option<(f32, f32)>,
    bar: Option<f32>,
    /// How high the content is, in units.
    high: Cell<f32>,
    least: bool,
}

impl Body {
    fn new(content: &Content, kept: Option<&Kept>) -> Body {
        let mut body = Body {
            book: None,
            shows: Shows::Pages,
            place: RefCell::default(),
            pages: Vec::new(),
            about: About::default(),
            held: Held::default(),
            unsure: Vec::new(),
            over: None,
            goal: Cell::default(),
            missing: None,
            asks: None,
            asked: Vec::new(),
            asked_at: None,
            looked: Instant::now(),
            is_new: Cell::new(true),
            is_drawn: Cell::new(false),
            waits: Cell::default(),
            is_long: Cell::new(false),
            changed: None,
            told: Cell::default(),
            holds: None,
            bar: None,
            high: Cell::new(1.0),
            least: false,
        };
        if let Some(kept) = kept {
            let (page, why) = (kept.page, Why::Was(kept.part));
            body.goal.set(Some(Goal { page, why }));
            body.place.borrow_mut().restore(kept.how, page, 0.0);
        }
        if let Some(said) = content.parts.last().and_then(|p| Said::from_bytes(p)) {
            body.hear(said);
        }
        body.take(content);
        body
    }

    fn take(&mut self, content: &Content) {
        if self.book.is_none() {
            self.book.clone_from(&content.book);
            self.is_new.set(true);
        }
        // Whatever is over is seen at the next look.
        self.looked = Instant::now();
        self.listen();
    }

    /// What is said of the file as such.
    fn hear(&mut self, said: Said) -> Did {
        match said {
            Said::Pages {
                first,
                pages,
                about,
            } => {
                let known = (self.pages.len()).saturating_sub(first as usize);
                let mut last = self.pages.iter().rev().find_map(size_of);
                let new: Vec<_> = pages.into_iter().skip(known).collect();
                // Of one that has no size it is that of the one before, or of the first one there is.
                last = last.or_else(|| new.iter().find_map(size_of));
                let sizes: Vec<_> = new
                    .iter()
                    .map(|page| {
                        last = size_of(page).or(last);
                        last.unwrap_or(PLAIN)
                    })
                    .collect();
                self.pages.extend(new);
                self.place.borrow_mut().add(sizes);
                let has_files = self.about.has_files || about.has_files;
                self.about = About { has_files, ..about };
                self.arrive_or_say();
                self.is_new.set(true);
            }
            Said::Locked { .. } => self.shows = Shows::Locked,
            Said::Broken => self.shows = Shows::Broken,
            Said::Wrong | Said::Drawn(_) | Said::Lost(_) => return Did::Nothing,
        }
        Did::Redraw
    }

    /// Goes to the page that is to be gone to, if it is known by now or never will be. That one, if it was asked for and there
    /// is none.
    fn arrive(&self) -> Option<usize> {
        let goal = self.goal.get()?;
        let is_all = self.about.is_whole || self.over.is_some();
        let mut place = self.place.borrow_mut();
        let is_there = goal.page < place.count();
        // How far down it is seen is not to be told before it is known how large it is.
        if !(is_there || is_all) || place.count() == 0 || !self.is_drawn.get() {
            return None;
        }
        self.goal.set(None);
        match goal.why {
            Why::Was(part) if is_there => {
                let how = place.how();
                place.restore(how, goal.page, part);
            }
            Why::Asked if !is_there => return Some(goal.page),
            _ => drop(place.go(goal.page)),
        }
        None
    }

    fn arrive_or_say(&mut self) {
        if let Some(page) = self.arrive() {
            let page = number(page + 1);
            // Of a file that was not read to its end nobody knows what else is in there.
            self.missing = Some(if self.about.is_whole {
                let count = number(self.pages.len());
                format!("没有第 {page} 页，共 {count} 页。没有翻页")
            } else {
                format!("读取已停止，无法确认有没有第 {page} 页。没有翻页")
            });
        }
    }

    /// What came since, and what became of it.
    fn listen(&mut self) -> Did {
        let Some(book) = self.book.clone() else {
            return Did::Nothing;
        };
        let mut did = Did::Nothing;
        while let Some(answer) = book.next() {
            did = more(did, self.answer(answer));
        }
        if self.over.is_none() {
            self.over = book.is_over();
            if self.over.is_some() {
                self.asked.clear();
                self.arrive_or_say();
                did = Did::Redraw;
            }
        }
        did
    }

    fn answer(&mut self, answer: Answer) -> Did {
        let said = answer.parts.last().and_then(|p| Said::from_bytes(p));
        let Some(ask) = &answer.ask else {
            return said.map_or(Did::Nothing, |said| self.hear(said));
        };
        let Some(Asked::Draw(draw)) = asked(ask) else {
            return Did::Nothing;
        };
        self.asked.retain(|asked| *asked != draw);
        self.is_new.set(true);
        let page = draw.page as usize;
        let not = match (answer.failed, said) {
            (Some(failed), _) => Not::Failed(failed),
            (None, Some(Said::Lost(lost))) => Not::Lost(lost),
            (None, Some(Said::Drawn(drawn))) => {
                let mut rows = answer.parts;
                rows.pop();
                if let Some(piece) = Piece::new(draw, rows) {
                    self.held.add(piece, &self.place.borrow());
                    let is_new = drawn.has_files && !self.about.has_files;
                    self.about.has_files |= drawn.has_files;
                    if drawn.is_unsure && !self.unsure.contains(&page) {
                        self.unsure.push(page);
                    }
                    return if is_new { Did::Redraw } else { Did::Frame };
                }
                Not::Failed(Failed::Broke)
            }
            (None, _) => Not::Failed(Failed::Broke),
        };
        if self.held.fail(&draw, not, &self.place.borrow()) {
            Did::Redraw
        } else {
            Did::Nothing
        }
    }

    /// Says what is wanted now, if that is something else.
    fn ask(&mut self, now: Instant) {
        self.is_new.set(false);
        let Some(book) = self.book.as_ref().filter(|_| self.over.is_none()) else {
            return;
        };
        let place = self.place.borrow();
        let is_there = |page: usize| self.is_page(page);
        let wants = if self.least || self.hides() {
            Vec::new()
        } else {
            self.held.wants(&place, is_there, &self.asked)
        };
        if wants == self.asked {
            return;
        }
        self.held.make_room(&place, &wants);
        book.want(wants.iter().map(Draw::ask).collect());
        (self.asked, self.asked_at) = (wants, Some(now));
    }

    /// When something else may be asked for.
    fn may_ask(&self) -> Option<Instant> {
        let is_it = self.is_new.get() && self.is_drawn.get() && self.book.is_some();
        // The first time at once, and what comes next when all that was asked for is there.
        let after = self.asked_at.filter(|_| !self.asked.is_empty());
        is_it.then(|| after.map_or(self.looked, |at| at + OFTEN))
    }

    fn waits_for_more(&self) -> bool {
        let is_open = self.shows == Shows::Pages && !self.about.is_whole;
        self.book.is_some() && self.over.is_none() && (is_open || !self.asked.is_empty())
    }

    /// As long as the page one was at is not known, no other is seen in its place.
    fn hides(&self) -> bool {
        matches!(self.goal.get(), Some(goal) if matches!(goal.why, Why::Was(_)))
    }

    fn is_page(&self, page: usize) -> bool {
        matches!(self.pages.get(page), Some(Page::Size(..)))
    }

    /// Has another part or size of it be seen.
    fn seen(&mut self, how: impl FnOnce(&mut Place) -> bool) -> Did {
        // Before it was drawn nobody saw what they did it to.
        if self.shows != Shows::Pages || !self.is_drawn.get() || self.hides() {
            return Did::Nothing;
        }
        let had = self.goal.take().is_some();
        if !how(self.place.get_mut()) && !had {
            return Did::Nothing;
        }
        self.is_new.set(true);
        self.changed = Some(Instant::now());
        Did::Redraw
    }

    /// Goes there now, or once it is known. Whether there is such a page at all.
    fn go(&mut self, page: usize, why: Why) -> Did {
        let is_last = self.over.is_some() && why != Why::Asked;
        if page < self.pages.len() || self.about.is_whole || is_last {
            return self.seen(|place| place.go(page));
        }
        if self.shows != Shows::Pages || !self.is_drawn.get() {
            return Did::Nothing;
        }
        self.goal.set(Some(Goal { page, why }));
        if self.over.is_some() {
            self.arrive_or_say();
        }
        Did::Redraw
    }

    /// How many pages there are to go to, as far as that is known.
    fn count(&self) -> Option<usize> {
        if self.about.is_whole {
            return Some(self.pages.len());
        }
        let total = usize::try_from(self.about.total?).unwrap_or(PAGES);
        Some(total.min(PAGES).max(self.pages.len()))
    }

    fn open(&mut self) -> Did {
        if self.shows != Shows::Pages || self.pages.is_empty() {
            return Did::Nothing;
        }
        self.asks.get_or_insert_with(|| Asks {
            text: (self.place.borrow().current() + 1).to_string(),
            says: None,
        });
        Did::Field
    }

    /// Why that page is not there, if it will not be.
    fn why(&self, page: usize) -> Option<String> {
        self.lacks(page).map(|(why, _)| why)
    }

    /// That, and which parts of what is seen of it are missing. None: the page as a whole.
    fn lacks(&self, page: usize) -> Option<(String, Option<Vec<Part>>)> {
        if let Some(Page::Lost(lost)) = self.pages.get(page) {
            return Some((of_lost(*lost), None));
        }
        let place = self.place.borrow();
        let size = place.size(page);
        if let Some(not) = self.held.not(page, size) {
            let why = match not {
                Not::Lost(lost) => of_lost(lost),
                Not::Failed(Failed::Late) => "这一页处理超过 8 秒，没有显示".into(),
                Not::Failed(Failed::Memory) => of_lost(Lost::Memory),
                Not::Failed(Failed::Broke) => "这一页无法处理，没有显示".into(),
            };
            return Some((why, None));
        }
        let over = self.over?;
        let gaps = self.held.gaps(page, &place);
        if gaps.is_empty() {
            return None;
        }
        let why = match over {
            Some(reason) => format!("没有载入这一页：{}", reason.text()),
            None => "文件已更改或已不在原来的位置，没有载入这一页".into(),
        };
        Some((why, Some(gaps)))
    }

    /// Which page, of how many, and how large.
    fn here(&self) -> String {
        let place = self.place.borrow();
        let page = number(place.current() + 1);
        let of = match self.count() {
            Some(count) => format!("第 {page} 页，共 {} 页", number(count)),
            None => format!("第 {page} 页"),
        };
        // Nobody knows how large it is before it was drawn.
        if self.is_drawn.get() {
            format!("{of}，{}", place.percent())
        } else {
            of
        }
    }

    /// It is drawn now, with that much room.
    fn stand(&self, room: (u32, u32), unit: f64) {
        let is_first = !self.is_drawn.replace(true);
        if self.place.borrow_mut().set_room(room, unit) || is_first {
            self.is_new.set(true);
        }
        self.arrive();
    }

    fn paint(&self, to: &Painter, area: Area) {
        let (scale, look) = (to.scale(), to.look);
        let room = room(to, area);
        let place = self.place.borrow();
        let units = |(x, y): (i64, i64), (w, h): (u32, u32)| Area {
            x: x as f32 / scale,
            y: y as f32 / scale,
            w: w as f32 / scale,
            h: h as f32 / scale,
        };
        let mut is_clear = true;
        for page in place.seen() {
            let (corner, size) = (place.corner(page), place.size(page));
            let Some(part) = place.part(page) else {
                continue;
            };
            let at = (
                corner.0 + i64::from(part.at.0),
                corner.1 + i64::from(part.at.1),
            );
            let inside = units(at, part.area);
            // One dot beside it on each side, for where a page ends is to be seen on any ground.
            let edge = units((at.0 - 1, at.1 - 1), (part.area.0 + 2, part.area.1 + 2));
            to.fill(edge, look.quiet);
            let lacks = self.lacks(page);
            if let Some((why, None)) = &lacks {
                to.fill(inside, look.back);
                to.within(inside, || missing(to, inside, page, why));
                continue;
            }
            to.fill(inside, PAPER);
            let there = self.held.of(page, size);
            for piece in &there {
                draw(to, piece, corner, size, room);
            }
            if let Some((why, Some(gaps))) = lacks {
                // Of what was there once the rest does not come any more.
                for (n, gap) in gaps.into_iter().enumerate() {
                    let at = (
                        corner.0 + i64::from(gap.at.0),
                        corner.1 + i64::from(gap.at.1),
                    );
                    let gap = units(at, gap.area);
                    to.fill(gap, look.back);
                    if n == 0 {
                        to.within(gap, || missing(to, gap, page, &why));
                    }
                }
                continue;
            }
            if self.held.is_clear(page, &place) {
                continue;
            }
            is_clear = false;
            if there.is_empty() && self.is_long.get() {
                let says = format!("第 {} 页", number(page + 1));
                let w = to.width(&says);
                let x = inside.x + ((inside.w - w) / 2.0).max(0.0);
                to.within(inside, || {
                    to.row(&says, INK, Area { x, w, ..inside }, false)
                });
            }
        }
        if is_clear || self.over.is_some() {
            self.waits.set(None);
            self.is_long.set(false);
        } else if self.waits.get().is_none() {
            self.waits.set(Some(Instant::now()));
        }
        let strip = Area {
            x: area.x + area.w - BAR,
            w: BAR,
            ..area
        };
        to.fill(strip, look.back);
        if let Some((from, high)) = thumb(&place, area.h) {
            let bar = Area {
                x: strip.x + 3.0,
                y: area.y + from,
                w: BAR - 6.0,
                h: high,
            };
            to.fill(bar, look.quiet);
        }
    }

    fn drag(&mut self, y: f32) -> Did {
        let high = self.high.get();
        let Some((held, (_, bar))) = self.bar.zip(thumb(&self.place.borrow(), high)) else {
            return Did::Nothing;
        };
        let part = (y - held) / (high - bar).max(1.0);
        self.seen(|place| place.go_part(part.into()))
    }

    /// In dots, from units.
    fn dots(&self, (x, y): (f32, f32)) -> (f64, f64) {
        let unit = self.place.borrow().unit();
        (f64::from(x) * unit, f64::from(y) * unit)
    }

    fn by(&mut self, x: f32, y: f32) -> Did {
        let (x, y) = self.dots((x, y));
        self.seen(|place| place.by(x, y))
    }

    fn step(&mut self, steps: f32, at: Option<(f32, f32)>) -> Did {
        let at = at.map(|at| self.dots(at));
        self.seen(|place| place.step(steps.into(), at))
    }
}

fn size_of(page: &Page) -> Option<(f64, f64)> {
    match *page {
        Page::Size(w, h) | Page::Lost(Lost::Large(w, h)) => Some((w, h)),
        Page::Lost(_) => None,
    }
}

/// What is more to be done of the two.
fn more(a: Did, b: Did) -> Did {
    match (a, b) {
        (Did::Nothing, b) => b,
        (Did::Frame, Did::Redraw) => Did::Redraw,
        (a, _) => a,
    }
}

fn of_lost(lost: Lost) -> String {
    let points = |n: f64| number(n.ceil().min(1e15) as usize);
    match lost {
        Lost::Damaged => "这一页已损坏，没有显示".into(),
        Lost::Memory => "这一页需要的内存超过上限，没有显示".into(),
        Lost::Large(w, h) => format!(
            "这一页太大，没有显示：{} × {} 点，最多 {} 点",
            points(w),
            points(h),
            points(POINTS)
        ),
    }
}

/// 12,345
fn number(n: usize) -> String {
    let digits = n.to_string();
    let mut all = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            all.push(',');
        }
        all.push(digit);
    }
    all
}

/// The number that is written there, also with the digits an input method makes.
fn read(text: &str) -> Option<usize> {
    let plain = |c: char| match c {
        '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32),
        _ => Some(c),
    };
    let text: String = text.trim().chars().filter_map(plain).collect();
    let is_number = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    // One that is too long for any number is over all there are.
    is_number.then(|| text.parse().unwrap_or(usize::MAX))
}

/// How many dots the pages have there.
fn room(to: &Painter, area: Area) -> (u32, u32) {
    let wide = ((area.w - BAR) * to.scale()).floor().max(1.0) as u32;
    (wide, (area.h * to.scale()).round().max(1.0) as u32)
}

/// The part of the bar that stands for what is seen: from where, and how high.
fn thumb(place: &Place, high: f32) -> Option<(f32, f32)> {
    let (from, part) = place.bar()?;
    let bar = (high * part as f32).max(LEAST_BAR).min(high);
    Some((from as f32 * (high - bar), bar))
}

/// In place of a page: which one, and why it is not there.
fn missing(to: &Painter, at: Area, page: usize, why: &str) {
    let w = (at.w - 24.0).max(1.0);
    let name = format!("第 {} 页", number(page + 1));
    let (first, then) = (
        to.height(&name, Style::Plain, w),
        to.height(why, Style::Plain, w),
    );
    let (x, y) = (
        at.x + 12.0,
        at.y + ((at.h - first - then - 4.0) / 2.0).max(4.0),
    );
    to.text(&name, Style::Quiet, Area { x, y, w, h: first });
    let y = y + first + 4.0;
    to.text(why, Style::Plain, Area { x, y, w, h: then });
}

/// What of a piece is seen, when the page is this large and has its corner there.
fn draw(to: &Painter, piece: &Piece, corner: (i64, i64), size: (u32, u32), room: (u32, u32)) {
    let of = &piece.draw;
    let by = |now: u32, was: u32| f64::from(now) / f64::from(was);
    let by = (by(size.0, of.size.0), by(size.1, of.size.1));
    let to_dots = |n: u32, by: f64| (f64::from(n) * by).round() as i64;
    // The dots it has from `from` on, as many as `length`, of which only those in the room are of use.
    let seen = |corner: i64, by: f64, from: u32, length: u32, room: u32| -> Range<u32> {
        let own = |at: i64| (at as f64 / by - f64::from(from)).clamp(0.0, length.into());
        let first = own(-corner).floor() as u32;
        first..own(i64::from(room) - corner).ceil() as u32
    };
    let columns = seen(corner.0, by.0, of.at.0, of.area.0, room.0);
    let x = to_dots(of.at.0 + columns.start, by.0);
    let w = to_dots(of.at.0 + columns.end, by.0) - x;
    let mut row = of.at.1;
    for dots in &piece.rows {
        let count = (dots.len() / 4 / of.area.0 as usize) as u32;
        let rows = seen(corner.1, by.1, row, count, room.1);
        let y = to_dots(row + rows.start, by.1);
        let h = to_dots(row + rows.end, by.1) - y;
        row += count;
        if w > 0 && h > 0 {
            let at = ((corner.0 + x) as i32, (corner.1 + y) as i32);
            to.part(
                at,
                (w as u32, h as u32),
                of.area.0,
                (columns.clone(), rows),
                dots,
            );
        }
    }
}

impl body::Body for Body {
    fn draw(&self, to: &Painter, area: Area) {
        self.high.set(area.h);
        self.stand(room(to, area), to.scale().into());
        let says = match self.shows {
            Shows::Pages if self.hides() => "正在载入…",
            Shows::Pages => return self.paint(to, area),
            Shows::Locked => LOCKED,
            Shows::Broken => BROKEN,
        };
        let (x, w) = (area.x + 24.0, (area.w - 48.0).max(1.0));
        let h = to.height(says, Style::Plain, w);
        let y = area.y + ((area.h - h) / 2.0).max(0.0);
        to.text(says, Style::Plain, Area { x, y, w, h });
    }

    fn says(&self) -> String {
        match self.shows {
            Shows::Locked => return LOCKED.into(),
            Shows::Broken => return BROKEN.into(),
            Shows::Pages if self.hides() => return "PDF 文档。正在载入".into(),
            Shows::Pages => {}
        }
        let mut says = format!("PDF 文档。{}", self.here());
        let page = self.place.borrow().current();
        if let Some(why) = self.why(page) {
            says = format!("{says}。{why}");
        } else if self.unsure.contains(&page) {
            says = format!("{says}。{UNSURE}");
        }
        says
    }

    fn rows(&self) -> Vec<(String, Area)> {
        if self.shows != Shows::Pages || !self.is_drawn.get() || self.hides() {
            return Vec::new();
        }
        let place = self.place.borrow();
        let unit = place.unit() as f32;
        let row = |page: usize| {
            let (part, corner) = (place.part(page)?, place.corner(page));
            let mut says = format!("第 {} 页", number(page + 1));
            if let Some(why) = self.why(page) {
                says = format!("{says}。{why}");
            }
            let at = Area {
                x: (corner.0 + i64::from(part.at.0)) as f32 / unit,
                y: (corner.1 + i64::from(part.at.1)) as f32 / unit,
                w: part.area.0 as f32 / unit,
                h: part.area.1 as f32 / unit,
            };
            Some((says, at))
        };
        place.seen().filter_map(row).collect()
    }

    fn more(&mut self, content: &Content) {
        self.take(content);
    }

    fn moved(&mut self, motion: Motion) -> Did {
        match motion {
            Motion::Up => self.by(0.0, -LINE),
            Motion::Down => self.by(0.0, LINE),
            Motion::Left => self.by(-LINE, 0.0),
            Motion::Right => self.by(LINE, 0.0),
            Motion::PageUp => self.seen(Place::before),
            Motion::PageDown => self.seen(Place::next),
            Motion::Home => self.go(0, Why::Asked),
            Motion::End => {
                let last = self.count().unwrap_or(PAGES).max(1) - 1;
                self.go(last, Why::Last)
            }
        }
    }

    fn hand(&mut self, hand: Hand) -> Did {
        match hand {
            Hand::Down(x, y) => {
                let wide = f64::from(self.place.borrow().room().0);
                let is_beside = self.dots((x, 0.0)).0 >= wide;
                let thumb = thumb(&self.place.borrow(), self.high.get());
                if let Some((from, bar)) = thumb.filter(|_| is_beside) {
                    let at = y - from;
                    // Beside it, its middle goes there.
                    let is_on = (0.0..bar).contains(&at);
                    self.bar = Some(if is_on { at } else { bar / 2.0 });
                    return self.drag(y);
                }
                self.holds = Some((x, y));
                Did::Nothing
            }
            Hand::Move(_, y) if self.bar.is_some() => self.drag(y),
            Hand::Move(x, y) => match self.holds.replace((x, y)) {
                Some(from) => self.by(from.0 - x, from.1 - y),
                None => {
                    self.holds = None;
                    Did::Nothing
                }
            },
            Hand::Up => {
                (self.holds, self.bar) = (None, None);
                Did::Nothing
            }
            Hand::Twice(..) => Did::Nothing,
            Hand::Pan(x, y) => self.by(-x, -y),
            Hand::Wheel {
                at,
                notches,
                ctrl: true,
            } => self.step(notches, Some(at)),
            Hand::Wheel { notches, .. } => self.by(0.0, -notches * NOTCH),
            Hand::Pinch { at, times } => {
                let at = self.dots(at);
                self.seen(|place| place.times(times.into(), at))
            }
        }
    }

    fn typed(&mut self, key: char, ctrl: bool) -> Did {
        match key {
            '-' => self.press(0),
            '+' => self.press(1),
            '0' => self.press(2),
            '1' => self.press(3),
            '2' => self.press(4),
            'G' if ctrl => self.press(GO),
            _ => Did::Nothing,
        }
    }

    fn buttons(&self) -> Vec<Own> {
        if self.shows != Shows::Pages {
            return Vec::new();
        }
        let how = self.place.borrow().how();
        let own = |(n, (name, sign)): (usize, (&str, _))| Own {
            name: name.into(),
            sign,
            on: match n {
                2 => how == How::Width,
                4 => how == How::Whole,
                GO => self.asks.is_some(),
                _ => false,
            },
        };
        BUTTONS.into_iter().enumerate().map(own).collect()
    }

    fn press(&mut self, button: usize) -> Did {
        match button {
            0 => self.step(-1.0, None),
            1 => self.step(1.0, None),
            2 => self.seen(|place| place.fit(How::Width)),
            3 => self.seen(|place| place.set(1.0, None)),
            4 => self.seen(|place| place.fit(How::Whole)),
            GO => self.open(),
            OWN => self.find(false),
            n if n == OWN + 1 => {
                self.close_layer();
                Did::Redraw
            }
            _ => Did::Nothing,
        }
    }

    fn field(&self) -> Option<Field> {
        let asks = self.asks.as_ref()?;
        let says = asks.says.clone().unwrap_or_else(|| match self.count() {
            Some(count) => format!("共 {} 页", number(count)),
            None => String::new(),
        });
        let own = |name: &str, sign| Own {
            name: name.into(),
            sign,
            on: false,
        };
        Some(Field {
            name: "页码",
            sign: "\u{E7C3}",
            text: asks.text.clone(),
            says,
            buttons: vec![
                own("转到这一页（Enter）", "\u{E72A}"),
                own("取消（Esc）", "\u{E711}"),
            ],
        })
    }

    fn written(&mut self, text: &str) -> Did {
        match &mut self.asks {
            Some(asks) if asks.text != text => {
                (asks.text, asks.says) = (text.into(), None);
                Did::Redraw
            }
            _ => Did::Nothing,
        }
    }

    /// Enter in the line with the number.
    fn find(&mut self, _: bool) -> Did {
        let Some(asks) = &self.asks else {
            return Did::Nothing;
        };
        let count = self.count();
        let (short, says) = match (read(&asks.text), count) {
            (None, _) => ("请输入数字".into(), "请输入数字。没有翻页".into()),
            (Some(n), Some(count)) if n == 0 || n > count => {
                let count = number(count);
                (
                    format!("只有 1–{count} 页"),
                    format!("没有这一页，请输入 1 到 {count}。没有翻页"),
                )
            }
            (Some(n), None) if n == 0 || n > PAGES => {
                let most = number(PAGES);
                (
                    "没有这一页".into(),
                    format!("没有这一页，最多到第 {most} 页。没有翻页"),
                )
            }
            (Some(n), _) => {
                self.asks = None;
                self.go(n - 1, Why::Asked);
                return Did::Redraw;
            }
        };
        if let Some(asks) = &mut self.asks {
            asks.says = Some(short);
        }
        Did::Aloud(says)
    }

    fn line(&self) -> String {
        if self.shows != Shows::Pages || !self.is_drawn.get() || self.hides() {
            return String::new();
        }
        let place = self.place.borrow();
        let page = place.current();
        let mut line = match self.count() {
            Some(count) => format!("第 {} / {} 页", number(page + 1), number(count)),
            None => format!("第 {} 页", number(page + 1)),
        };
        line = format!("{line} · {}", place.percent());
        if let Some(goal) = self.goal.get().filter(|goal| goal.why == Why::Asked) {
            line = format!("{line} · 正在找第 {} 页…", number(goal.page + 1));
        } else if self.is_long.get() {
            line.push_str(" · 正在载入…");
        } else if self.unsure.contains(&page) {
            line = format!("{line} · {UNSURE}");
        }
        line
    }

    fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        if self.shows != Shows::Pages {
            return notes;
        }
        let (about, there) = (&self.about, self.pages.len());
        match about.total {
            Some(total) if about.is_whole && total > PAGES as u64 => {
                let total = number(usize::try_from(total).unwrap_or(usize::MAX));
                notes.push(format!(
                    "只显示了一部分：前 {} 页，共 {total} 页",
                    number(there)
                ));
            }
            None if about.is_whole => notes.push("文件不完整，总页数未知".into()),
            _ if about.is_damaged => {
                notes.push("文件不完整，有些内容已损坏或缺少".into());
            }
            _ => {}
        }
        if self.over.is_some() && !about.is_whole {
            notes.push("没有读到后面的页".into());
        }
        if about.is_dynamic {
            notes.push("不支持动态表单，显示的是文件里附带的页面".into());
        }
        if about.has_files {
            notes.push("含有附件，未打开".into());
        }
        notes
    }

    fn scrolled(&mut self, by: f32) -> Did {
        self.by(0.0, by)
    }

    fn layer(&self) -> bool {
        self.asks.is_some()
    }

    fn close_layer(&mut self) {
        self.asks = None;
    }

    fn due(&self) -> Option<Instant> {
        if self.least {
            return None;
        }
        let since = self.asked_at.unwrap_or(self.looked);
        let is_quick = !self.asked.is_empty() && self.looked < since + SLOW;
        let look = if is_quick { LOOK } else { SELDOM };
        let look = self.waits_for_more().then(|| self.looked + look);
        let waits = self.waits.get().filter(|_| !self.is_long.get());
        let still = self.changed.map(|at| at + STILL);
        let says = self.missing.as_ref().map(|_| self.looked);
        let waits = waits.map(|at| at + LONG);
        let all = [self.may_ask(), look, waits, still, says];
        all.into_iter().flatten().min()
    }

    fn tick(&mut self, now: Instant) -> Did {
        let mut did = self.listen();
        if self.may_ask().is_some_and(|at| now >= at) {
            self.ask(now);
        }
        self.looked = now;
        let waits = self.waits.get().filter(|_| !self.is_long.get());
        if waits.is_some_and(|at| now >= at + LONG) {
            self.is_long.set(true);
            did = more(did, Did::Frame);
        }
        if let Some(says) = self.missing.take() {
            return Did::Say(says);
        }
        if self.changed.is_some_and(|at| now >= at + STILL) {
            self.changed = None;
            let here = {
                let place = self.place.borrow();
                (place.current(), (place.scale() * 1e4) as u32)
            };
            if self.told.replace(Some(here)) != Some(here) {
                let page = self.place.borrow().current();
                let why = self.why(page).map(|why| format!("。{why}"));
                return Did::Aloud(self.here() + &why.unwrap_or_default());
            }
        }
        did
    }

    fn least(&mut self, is: bool) {
        self.least = is;
        self.is_new.set(true);
        if is {
            // Nobody sees it, so nobody waits for it.
            self.ask(Instant::now());
            self.is_new.set(true);
        }
    }

    fn keep(&self) -> Option<Box<dyn Any>> {
        if self.shows != Shows::Pages || !self.is_drawn.get() {
            return None;
        }
        let place = self.place.borrow();
        let (mut page, mut part) = place.now();
        if let Some(goal) = self.goal.get() {
            let part_of = |why| if let Why::Was(part) = why { part } else { 0.0 };
            (page, part) = (goal.page, part_of(goal.why));
        }
        let how = place.how();
        Some(Box::new(Kept { page, part, how }))
    }
}

const UNSURE: &str = "这一页可能不完整";

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use preview_window::body::Body as _;
    use preview_window::desk::Likings;
    use safe_read::Ask;

    use crate::part::Drawn;

    use super::*;

    const ALL: About = About {
        total: Some(20),
        is_whole: true,
        is_damaged: false,
        has_files: false,
        is_dynamic: false,
    };

    fn pages(first: u32, count: usize, about: About) -> Said {
        let pages = vec![Page::Size(600.0, 800.0); count];
        Said::Pages {
            first,
            pages,
            about,
        }
    }

    fn content(said: &Said, book: &Book) -> Content {
        Content {
            parts: vec![said.to_bytes().into()],
            format: Some(Format::Pdf),
            book: Some(book.clone()),
            ..Content::default()
        }
    }

    fn new(said: &Said, kept: Option<&dyn Any>, again: bool) -> (Body, Book) {
        let book = Book::by_hand(|| {});
        let content = content(said, &book);
        assert!(is_pdf(&content));
        let body = made(&New {
            content: &content,
            name: OsStr::new("a.pdf"),
            likings: &Likings::default(),
            kept,
            again,
        });
        see(&body);
        (body, book)
    }

    /// As if it was drawn, with room for 800 by 600 dots.
    fn see(body: &Body) {
        body.stand((800, 600), 1.0);
    }

    fn twenty() -> (Body, Book) {
        new(&pages(0, 20, ALL), None, false)
    }

    fn at(body: &Body) -> usize {
        body.place.borrow().current() + 1
    }

    /// Time goes by until nothing is left to do but to wait for what was asked for. What was said aloud meanwhile.
    fn pass(body: &mut Body, time: Duration) -> Vec<String> {
        let to = Instant::now() + time;
        let mut said = Vec::new();
        let mut now = Instant::now();
        while now <= to {
            if let Did::Aloud(says) = body.tick(now) {
                said.push(says);
            }
            now += Duration::from_millis(10);
        }
        said
    }

    fn drawn(book: &Book, ask: &Ask, drawn: Drawn) {
        let Some(Asked::Draw(draw)) = asked(ask) else {
            panic!("{ask:?}");
        };
        let dots = vec![0xFF; (draw.area.0 * draw.area.1 * 4) as usize];
        book.put(Answer {
            ask: Some(ask.clone()),
            parts: vec![dots.into(), Said::Drawn(drawn).to_bytes().into()],
            failed: None,
        });
    }

    fn fails(book: &Book, ask: &Ask, failed: Failed) {
        book.put(Answer {
            ask: Some(ask.clone()),
            parts: Vec::new(),
            failed: Some(failed),
        });
    }

    fn page_of(ask: &Ask) -> u32 {
        match asked(ask) {
            Some(Asked::Draw(draw)) => draw.page + 1,
            _ => panic!("{ask:?}"),
        }
    }

    #[test]
    fn a_page_number_that_is_written_is_gone_to_and_no_other_one() {
        let (mut body, _book) = twenty();
        assert_eq!(body.line(), "第 1 / 20 页 · 100%");
        assert!(body.field().is_none() && !body.layer());
        for (text, page) in [("20", 20), ("1", 1), (" ７ ", 7), ("007", 7), ("20", 20)] {
            assert_eq!(body.typed('G', true), Did::Field);
            assert_eq!(body.field().unwrap().text, at(&body).to_string());
            assert_eq!(body.written(text), Did::Redraw);
            assert_eq!(body.press(OWN), Did::Redraw);
            assert!(body.field().is_none(), "it is done with it");
            assert_eq!(at(&body), page, "{text}");
        }
        body.press(GO);
        for text in [
            "0",
            "21",
            "99999999999999999999999",
            "",
            "x",
            "-1",
            "1.5",
            "二",
        ] {
            body.written(text);
            let Did::Aloud(says) = body.find(false) else {
                panic!("{text}");
            };
            assert!(says.ends_with("没有翻页"), "{says}");
            let field = body.field().unwrap();
            assert_eq!((field.text.as_str(), at(&body)), (text, 20));
            let is_number = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
            let words = if is_number {
                "只有 1–20 页"
            } else {
                "请输入数字"
            };
            assert_eq!(field.says, words);
        }
        // What was wrong is not said of what is written next.
        body.written("3");
        assert_eq!(body.field().unwrap().says, "共 20 页");
        assert!(body.layer());
        body.close_layer();
        assert_eq!((body.layer(), at(&body)), (false, 20));
        assert_eq!(body.typed('G', false), Did::Nothing);
    }

    #[test]
    fn a_page_that_is_not_known_yet_is_gone_to_once_it_is() {
        let more = About {
            total: Some(20),
            is_whole: false,
            ..ALL
        };
        let (mut body, book) = new(&pages(0, 3, more), None, false);
        assert_eq!(body.line(), "第 1 / 20 页 · 100%");
        body.press(GO);
        body.written("9");
        body.find(false);
        assert_eq!(at(&body), 1);
        assert_eq!(body.line(), "第 1 / 20 页 · 100% · 正在找第 9 页…");
        let hear = |said: Said| {
            book.put(Answer {
                ask: None,
                parts: vec![said.to_bytes().into()],
                failed: None,
            });
        };
        hear(pages(3, 3, more));
        pass(&mut body, LOOK);
        assert_eq!(at(&body), 1);
        // Two of them are known by now.
        hear(pages(4, 8, more));
        pass(&mut body, LOOK);
        assert_eq!((at(&body), body.pages.len()), (9, 12));
        // Who goes elsewhere meanwhile does not want it any more.
        assert_eq!(body.moved(Motion::End), Did::Redraw);
        body.moved(Motion::PageUp);
        hear(pages(12, 8, ALL));
        pass(&mut body, LOOK);
        assert_eq!(at(&body), 8);
        // And without a total it is the last one there turns out to be.
        let none = About {
            total: None,
            is_whole: false,
            ..ALL
        };
        let (mut body, book) = new(&pages(0, 3, none), None, false);
        assert_eq!(body.line(), "第 1 页 · 100%");
        body.press(GO);
        assert_eq!(body.field().unwrap().says, "");
        body.written("5001");
        assert!(matches!(body.find(false), Did::Aloud(_)));
        body.written("4000");
        body.find(false);
        book.put(Answer {
            ask: None,
            parts: vec![pages(
                3,
                2,
                About {
                    is_whole: true,
                    ..none
                },
            )
            .to_bytes()
            .into()],
            failed: None,
        });
        assert_eq!(body.line(), "第 1 页 · 100% · 正在找第 4,000 页…");
        let did = body.tick(Instant::now());
        assert_eq!(did, Did::Say("没有第 4,000 页，共 5 页。没有翻页".into()));
        assert_eq!((at(&body), body.goal.get()), (1, None));
        assert_eq!(body.notes(), ["文件不完整，总页数未知"]);
        // Whether there is one is not to be told when the file was not read to its end.
        for (total, line, count) in [
            (None, "第 1 页 · 100%", None),
            (Some(20), "第 1 / 20 页 · 100%", Some(20)),
        ] {
            let some = About { total, ..none };
            let (mut body, book) = new(&pages(0, 3, some), None, false);
            body.press(GO);
            body.written("12");
            body.find(false);
            book.end(None);
            let says = "读取已停止，无法确认有没有第 12 页。没有翻页";
            assert_eq!(body.tick(Instant::now()), Did::Say(says.into()));
            assert_eq!((at(&body), body.goal.get()), (1, None));
            assert_eq!((body.line().as_str(), body.count()), (line, count));
            assert_eq!(body.notes(), ["没有读到后面的页"]);
            // Nor is it when that is asked later.
            body.press(GO);
            body.written("12");
            body.find(false);
            assert_eq!(body.tick(Instant::now()), Did::Say(says.into()));
            assert_eq!(at(&body), 1);
        }
        // The last one is another matter.
        let (mut body, book) = new(&pages(0, 3, none), None, false);
        body.moved(Motion::End);
        book.end(None);
        pass(&mut body, LOOK);
        assert_eq!(at(&body), 3);
    }

    #[test]
    fn a_file_that_is_read_again_is_where_it_was_or_at_its_last_page() {
        let (mut body, _book) = twenty();
        body.go(6, Why::Asked);
        body.press(1);
        body.by(0.0, 100.0);
        let kept = body.keep().unwrap();
        let place = |body: &Body| {
            let place = body.place.borrow();
            (place.now().0, (place.now().1 * 100.0).round(), place.how())
        };
        let was = place(&body);
        let some = About {
            is_whole: false,
            ..ALL
        };
        // It is there from the first, and how large the window is is not.
        let (again, _book) = new(&pages(0, 20, ALL), Some(&*kept), true);
        assert_eq!(place(&again), was);
        // Nothing else is seen until that page is known.
        let (mut again, book) = new(&pages(0, 3, some), Some(&*kept), true);
        assert!(again.hides() && again.line().is_empty() && again.rows().is_empty());
        assert_eq!(again.moved(Motion::PageDown), Did::Nothing);
        pass(&mut again, Duration::from_millis(200));
        assert_eq!(book.wanted(), []);
        book.put(Answer {
            ask: None,
            parts: vec![pages(3, 17, ALL).to_bytes().into()],
            failed: None,
        });
        pass(&mut again, LOOK);
        assert_eq!(place(&again), was);
        // It is shorter by now.
        let about = About {
            total: Some(4),
            ..ALL
        };
        let (again, _book) = new(&pages(0, 4, about), Some(&*kept), true);
        assert_eq!((at(&again), again.place.borrow().how()), (4, was.2));
        // And another one is seen from the beginning.
        let (other, _book) = new(&pages(0, 20, ALL), Some(&*kept), false);
        assert_eq!((at(&other), other.place.borrow().how()), (1, How::Width));
    }

    #[test]
    fn a_page_that_does_not_come_says_so_and_all_others_do() {
        let (mut body, book) = twenty();
        pass(&mut body, LOOK);
        let first = book.wanted();
        assert_eq!(first.iter().map(page_of).collect::<Vec<_>>(), [1]);
        fails(&book, &first[0], Failed::Late);
        pass(&mut body, OFTEN + LOOK);
        let late = "这一页处理超过 8 秒，没有显示";
        assert!(body.says().ends_with(late), "{}", body.says());
        assert_eq!(body.rows()[0].0, format!("第 1 页。{late}"));
        // It is not asked for again, and those after it are.
        let next = book.wanted();
        assert_eq!(next.iter().map(page_of).collect::<Vec<_>>(), [2, 3]);
        let unsure = Drawn {
            is_unsure: true,
            has_files: true,
        };
        next.iter().for_each(|ask| drawn(&book, ask, unsure));
        pass(&mut body, OFTEN + LOOK);
        assert_eq!(body.notes(), ["含有附件，未打开"]);
        body.moved(Motion::PageDown);
        let says = body.says();
        assert!(says.contains("第 2 页，共 20 页") && says.ends_with(UNSURE));
        assert!(body.line().ends_with(UNSURE), "{}", body.line());
        body.moved(Motion::PageUp);
        pass(&mut body, OFTEN + LOOK);
        assert!(!book.wanted().iter().any(|ask| page_of(ask) == 1));
        // One of them breaks what reads it.
        body.go(9, Why::Asked);
        pass(&mut body, OFTEN + LOOK);
        fails(&book, &book.wanted()[0], Failed::Broke);
        pass(&mut body, OFTEN + LOOK);
        assert!(body.says().ends_with("这一页无法处理，没有显示"));
    }

    #[test]
    fn what_was_seen_stays_when_the_file_is_gone_and_what_was_not_says_why() {
        for (over, why) in [
            (None, "文件已更改或已不在原来的位置，没有载入这一页"),
            (
                Some(Reason::TimedOut),
                "没有载入这一页：读取超时，已停止读取",
            ),
        ] {
            let (mut body, book) = twenty();
            pass(&mut body, LOOK);
            drawn(&book, &book.wanted()[0], Drawn::default());
            book.end(over);
            pass(&mut body, OFTEN + LOOK);
            let size = body.place.borrow().size(0);
            assert_eq!(body.held.of(0, size).len(), 1);
            assert!(body.why(0).is_none());
            assert!(!body.waits_for_more());
            assert_eq!(body.moved(Motion::PageDown), Did::Redraw);
            let says = body.why(1).unwrap();
            assert!(says == why || over.is_some() && says.starts_with("没有载入这一页："));
            assert_eq!(at(&body), 2);
        }
    }

    #[test]
    fn what_did_not_come_of_a_page_says_why_though_the_rest_of_it_is_seen() {
        let (mut body, book) = twenty();
        body.place.borrow_mut().set(8.0, None);
        body.go(0, Why::Asked);
        pass(&mut body, LOOK);
        drawn(&book, &book.wanted()[0], Drawn::default());
        pass(&mut body, LOOK);
        book.end(None);
        pass(&mut body, OFTEN + LOOK);
        assert!(body.why(0).is_none());
        body.by(0.0, 3_000.0);
        assert_eq!(at(&body), 1);
        assert!(body.why(0).unwrap().contains("没有载入这一页"));
        assert!(body.says().contains("没有载入这一页"));
    }

    #[test]
    fn what_is_drawn_first_is_asked_for_at_once() {
        let book = Book::by_hand(|| {});
        let mut body = Body::new(&content(&pages(0, 20, ALL), &book), None);
        assert_eq!(body.moved(Motion::PageDown), Did::Nothing);
        body.stand((800, 600), 1.0);
        assert!(body.may_ask().is_some() && body.due().is_some());
        body.tick(Instant::now());
        assert_eq!(book.wanted().len(), 1);
        assert_eq!(body.moved(Motion::PageDown), Did::Redraw);
    }

    #[test]
    fn who_goes_on_and_on_has_only_what_is_seen_now_asked_for_and_hears_of_the_last() {
        let (mut body, book) = twenty();
        let mut said = pass(&mut body, LOOK);
        for _ in 0..12 {
            assert_eq!(body.moved(Motion::PageDown), Did::Redraw);
            // As fast as a key that is held down.
            said.extend(pass(&mut body, Duration::from_millis(1)));
        }
        assert_eq!(said, Vec::<String>::new());
        assert_eq!(at(&body), 13);
        assert_eq!(book.wanted().iter().map(page_of).collect::<Vec<_>>(), [1]);
        said = pass(&mut body, STILL + LOOK);
        assert_eq!(said, ["第 13 页，共 20 页，100%"]);
        assert_eq!(book.wanted().iter().map(page_of).collect::<Vec<_>>(), [13]);
        // It is as it was, so there is nothing to say.
        body.by(0.0, 1.0);
        body.by(0.0, -1.0);
        assert_eq!(pass(&mut body, STILL + LOOK), Vec::<String>::new());
        // Nobody sees it.
        body.least(true);
        assert_eq!((book.wanted(), body.due()), (Vec::new(), None));
        body.least(false);
        pass(&mut body, LOOK + OFTEN);
        assert_eq!(book.wanted().len(), 1);
    }

    #[test]
    fn what_there_is_to_know_of_the_file_is_said() {
        let note = |about: About, count: usize| new(&pages(0, count, about), None, false).0.notes();
        assert_eq!(note(ALL, 20), Vec::<String>::new());
        let large = About {
            total: Some(12_345),
            ..ALL
        };
        assert_eq!(
            note(large, PAGES),
            ["只显示了一部分：前 5,000 页，共 12,345 页"]
        );
        let form = About {
            is_dynamic: true,
            is_damaged: true,
            ..ALL
        };
        assert_eq!(
            note(form, 20),
            [
                "文件不完整，有些内容已损坏或缺少",
                "不支持动态表单，显示的是文件里附带的页面"
            ]
        );
        for (said, says) in [(Said::Locked { most: 127 }, LOCKED), (Said::Broken, BROKEN)] {
            let (mut body, _book) = new(&said, None, false);
            assert_eq!(body.says(), says);
            assert!(body.buttons().is_empty() && body.notes().is_empty());
            assert_eq!(body.typed('G', true), Did::Nothing);
            assert_eq!(body.moved(Motion::PageDown), Did::Nothing);
            assert!(body.line().is_empty() && body.keep().is_none());
        }
    }

    #[test]
    fn the_keys_and_the_wheel_do_what_their_buttons_do() {
        let (mut body, _book) = twenty();
        let how = |body: &Body| body.place.borrow().percent();
        let on = |body: &Body| -> Vec<bool> { body.buttons().iter().map(|b| b.on).collect() };
        assert_eq!(on(&body), [false, false, true, false, false, false]);
        assert_eq!(body.typed('+', false), Did::Redraw);
        assert_eq!(how(&body), "125%");
        let wheel = |notches| Hand::Wheel {
            at: (0.0, 0.0),
            notches,
            ctrl: true,
        };
        body.hand(wheel(-2.0));
        assert_eq!(how(&body), "80%");
        body.typed('2', true);
        assert_eq!(on(&body), [false, false, false, false, true, false]);
        body.typed('1', false);
        assert_eq!(how(&body), "100%");
        body.typed('0', false);
        assert!(on(&body)[2]);
        // The wheel by itself goes on, and what is held goes with the hand.
        let top = |body: &Body| body.place.borrow().corner(0).1;
        let before = top(&body);
        body.hand(Hand::Wheel {
            at: (0.0, 0.0),
            notches: -1.0,
            ctrl: false,
        });
        let after = top(&body);
        assert!(after < before);
        body.hand(Hand::Down(100.0, 300.0));
        body.hand(Hand::Move(100.0, 320.0));
        assert_eq!(top(&body), after + 20);
        body.hand(Hand::Up);
        assert_eq!(body.hand(Hand::Move(100.0, 400.0)), Did::Nothing);
        // The bar at the right goes to the end when it is let go of at the lower end.
        body.high.set(600.0);
        body.hand(Hand::Down(806.0, 2.0));
        body.hand(Hand::Move(806.0, 5_000.0));
        assert_eq!(at(&body), 20);
    }
}
