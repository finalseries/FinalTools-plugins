//! A PDF as it is seen in a window: its pages one below the other. The process that reads makes what is seen of them, and
//! this side says what that is. What came is seen for its own page only, so whoever goes through a file fast never sees
//! another page than the one that is said to be there.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::time::{Duration, Instant};

use lang::{tr, trf, Text};
use preview_window::body::{
    self, Area, Did, Field, Hand, Lock, Motion, New, Own, Side, NOTCH, OWN,
};
use preview_window::look::Color;
use preview_window::{Painter, Style};
use safe_read::kind::Format;
use safe_read::reason::Reason;
use safe_read::{Answer, Book, Content, Failed};

use crate::crypt;
use crate::held::{Held, Not, Piece};
use crate::part::{asked, unlock, About, Asked, Draw, Lost, Page, Said, PAGES, POINTS};
use crate::place::{How, Part, Place};
use crate::thumbs::{fit, Thumbs};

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

const BUTTONS: [(Text, &str); 6] = [
    (Text::new("缩小（-）", "Zoom Out (-)"), "\u{E71F}"),
    (Text::new("放大（+）", "Zoom In (+)"), "\u{E8A3}"),
    (Text::new("适应宽度（0）", "Fit Width (0)"), "\u{E799}"),
    (Text::new("原始大小（1）", "Actual Size (1)"), "1:1"),
    (Text::new("适应整页（2）", "Fit Page (2)"), "\u{E9A6}"),
    (
        Text::new("转到页（Ctrl+G）", "Go to Page (Ctrl+G)"),
        "\u{E7C3}",
    ),
];
const GO: usize = 5;

const LOCKED: Text = Text::new(
    "这个 PDF 需要密码才能打开，请在下面输入",
    "This PDF needs a password. Enter it below.",
);
/// Where nothing can be written.
const LOCKED_HERE: Text = Text::new(
    "这个 PDF 需要密码才能打开，这里不能输入密码，请打开文件查看",
    "This PDF needs a password, and it can’t be entered here. Open the file to view it.",
);
/// So many characters of a password can be written.
const LETTERS: usize = 127;
const WRONG: Text = Text::new("密码不正确，请重新输入", "Incorrect password. Try again");

const OPENING: Text = Text::new("正在打开…", "Opening…");

/// The list of the pages, and what there is in an entry around the page and below it, all in units.
const SIDE: i32 = 180;
const LIKING: &str = "pdf.thumbs";
const INSIDE: f32 = 6.0;
const LABEL: f32 = 22.0;
/// The window has so much between two entries.
const BETWEEN: f32 = 4.0;
const BROKEN: Text = Text::new(
    "文件损坏，没有可以显示的页",
    "The file is damaged and has no pages to show.",
);

/// Whether that is what this shows.
pub fn is_pdf(content: &Content) -> bool {
    content.format == Some(Format::Pdf)
}

pub fn make(new: &New) -> Box<dyn body::Body> {
    Box::new(made(new))
}

fn made(new: &New) -> Body {
    let kept = new.kept.filter(|_| new.again);
    let mut body = Body::new(new.content, kept.and_then(|kept| kept.downcast_ref()));
    body.beside = new.beside;
    body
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
    /// So many bytes of a password count.
    Locked(usize),
    Broken,
}

/// The line to write a page number in.
struct Asks {
    text: String,
    /// What is wrong with it.
    wrong: Option<Wrong>,
}

/// What is wrong with the number of a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wrong {
    NoNumber,
    /// There are so many.
    Over(usize),
    /// It is not known how many there are, but no more than these are shown.
    OverAll,
}

/// What there is to say where the password is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Word {
    #[default]
    Nothing,
    /// More was written than these bytes, which is all that counts.
    Long(usize),
    Opening,
    /// None was written.
    Empty,
    Wrong,
    /// Nothing opens it any more, for what [`Body::over`] says.
    Closed,
    Late,
    Memory,
    Broke,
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
    /// The one that was written is not there after all, which is still to be said.
    missing: Option<usize>,
    asks: Option<Asks>,
    /// What is waited for, since when, and when it was looked for last.
    asked: Vec<Draw>,
    asked_at: Option<Instant>,
    looked: Instant,
    /// The list of the pages: what there is of them, how high the highest is, and which of them were asked for.
    thumbs: RefCell<Thumbs>,
    high_thumb: f32,
    asked_thumbs: Vec<Draw>,
    news: u64,
    /// What there is to say where the password is written, and whether it is tried now.
    word: Word,
    tries: bool,
    /// What came of something while nobody asked for that.
    late: Option<Did>,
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
    /// It is seen where nothing can be written.
    beside: bool,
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
            thumbs: RefCell::default(),
            high_thumb: fit(PLAIN).1 as f32,
            asked_thumbs: Vec::new(),
            news: 0,
            word: Word::Nothing,
            tries: false,
            late: None,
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
            beside: false,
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
        let did = self.listen();
        let before = self.late.take().unwrap_or(Did::Nothing);
        self.late = Some(more(before, did)).filter(|did| weight(did) > 2);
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
                let highest = sizes.iter().map(|size| fit(*size).1 as f32);
                let is_first = self.pages.len() == sizes.len();
                let before = if is_first { 1.0 } else { self.high_thumb };
                self.high_thumb = highest.fold(before, f32::max);
                self.place.borrow_mut().add(sizes);
                let has_files = self.about.has_files || about.has_files;
                self.about = About { has_files, ..about };
                self.arrive_or_say();
                self.is_new.set(true);
            }
            Said::Locked { most } => {
                self.shows = Shows::Locked(most as usize);
                // Whoever opens it begins at its beginning.
                self.goal.set(None);
                self.place.take();
            }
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
            self.missing = Some(page);
        }
    }

    fn says_missing(&self, page: usize) -> String {
        let page = number(page + 1);
        // Of a file that was not read to its end nobody knows what else is in there.
        if self.about.is_whole {
            let count = self.pages.len();
            trf!(
                zh: ("没有第 {page} 页，共 {} 页。没有翻页", number(count)),
                en: (
                    "There’s no page {page}. This PDF has {}. The page didn’t change",
                    lang::count(count, "page", "pages")
                ),
            )
        } else {
            trf!(
                "读取已停止，无法确认有没有第 {page} 页。没有翻页",
                "Reading stopped before page {page} was found. The page didn’t change"
            )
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
                self.asked_thumbs.clear();
                self.news += 1;
                self.arrive_or_say();
                did = more(did, Did::Redraw);
                if std::mem::take(&mut self.tries) {
                    did = self.wrong(Word::Closed);
                }
            }
        }
        did
    }

    fn answer(&mut self, answer: Answer) -> Did {
        let said = answer.parts.last().and_then(|p| Said::from_bytes(p));
        let Some(ask) = &answer.ask else {
            return said.map_or(Did::Nothing, |said| self.hear(said));
        };
        let draw = match asked(ask) {
            Some(Asked::Draw(draw)) => draw,
            Some(Asked::Unlock(_)) => return self.tried(answer.failed, said),
            None => return Did::Nothing,
        };
        // The same may have been asked for by both.
        let take = |all: &mut Vec<Draw>| {
            let before = all.len();
            all.retain(|asked| *asked != draw);
            all.len() < before
        };
        let (is_asked, is_thumb) = (take(&mut self.asked), take(&mut self.asked_thumbs));
        // What came before something else was asked for is of use as well.
        let is_asked = is_asked || !is_thumb;
        self.is_new.set(true);
        let page = draw.page as usize;
        if is_thumb {
            self.news += 1;
        }
        let not = match (answer.failed, said) {
            (Some(failed), _) => Not::Failed(failed),
            (None, Some(Said::Lost(lost))) => Not::Lost(lost),
            (None, Some(Said::Drawn(drawn))) => {
                let mut rows = answer.parts;
                rows.pop();
                let thumb = is_thumb.then(|| Piece::new(draw, rows.clone())).flatten();
                if let Some(piece) = Piece::new(draw, rows) {
                    if let Some(thumb) = thumb {
                        self.thumbs.get_mut().add(thumb);
                    }
                    if is_asked {
                        self.held.add(piece, &self.place.borrow());
                    }
                    let is_new = drawn.has_files && !self.about.has_files;
                    self.about.has_files |= drawn.has_files;
                    if drawn.is_unsure && !self.unsure.contains(&page) {
                        self.unsure.push(page);
                    }
                    return if is_new || is_thumb {
                        Did::Redraw
                    } else {
                        Did::Frame
                    };
                }
                Not::Failed(Failed::Broke)
            }
            (None, _) => Not::Failed(Failed::Broke),
        };
        if is_thumb {
            self.thumbs.get_mut().fail(page);
        }
        if is_asked && self.held.fail(&draw, not, &self.place.borrow()) {
            self.news += 1;
            return Did::Redraw;
        }
        if is_thumb {
            Did::Redraw
        } else {
            Did::Nothing
        }
    }

    /// What came of the password that was written.
    fn tried(&mut self, failed: Option<Failed>, said: Option<Said>) -> Did {
        self.tries = false;
        match (failed, said) {
            (None, Some(Said::Wrong)) => self.wrong(Word::Wrong),
            (None, Some(said @ (Said::Pages { .. } | Said::Broken))) => {
                self.shows = Shows::Pages;
                self.word = Word::Nothing;
                self.hear(said);
                if self.shows == Shows::Broken {
                    return Did::Aloud(BROKEN.into());
                }
                Did::Aloud(trf!("已打开。{}", "Opened. {}", self.here()))
            }
            (Some(Failed::Late), _) => self.wrong(Word::Late),
            (Some(Failed::Memory), _) => self.wrong(Word::Memory),
            _ => self.wrong(Word::Broke),
        }
    }

    fn wrong(&mut self, word: Word) -> Did {
        self.word = word;
        Did::Wrong(self.says_word())
    }

    /// What is said where the password is written.
    fn says_word(&self) -> String {
        match self.word {
            Word::Nothing => String::new(),
            Word::Long(most) => trf!(
                "超出 {most} 字节的部分依标准忽略",
                "Anything after {most} bytes is ignored, as the PDF standard says"
            ),
            Word::Opening => OPENING.into(),
            Word::Empty => tr!("请先输入密码", "Enter the password first").into(),
            Word::Wrong => WRONG.into(),
            Word::Closed => self.closed(),
            Word::Late => tr!(
                "没有打开：处理超过 8 秒",
                "Couldn’t open. It took more than 8 seconds"
            )
            .into(),
            Word::Memory => tr!(
                "没有打开：需要的内存超过上限",
                "Couldn’t open. It needs too much memory"
            )
            .into(),
            Word::Broke => tr!(
                "没有打开：处理这个文件时出错",
                "Couldn’t open. Something went wrong with this file"
            )
            .into(),
        }
    }

    /// Why no password opens it any more.
    fn closed(&self) -> String {
        match self.over.flatten() {
            Some(reason) => trf!("没有打开：{}", "Couldn’t open. {}", reason.text()),
            None => tr!(
                "没有打开：文件已更改或已不在原来的位置，请重新加载",
                "Couldn’t open. The file has changed or moved. Reload it"
            )
            .into(),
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
        let is_seen = !self.least && !self.hides() && self.shows == Shows::Pages;
        let mut wants = Vec::new();
        let mut thumbs = Vec::new();
        if is_seen {
            wants = self.held.needs(&place, is_there, &self.asked);
        }
        // Nothing of the list keeps anybody from seeing the page.
        if is_seen && wants.is_empty() {
            let size = |page: usize| match self.pages.get(page) {
                Some(Page::Size(w, h)) => Some((*w, *h)),
                _ => None,
            };
            let size = |page: usize| size(page).filter(|_| self.held.not(page, (1, 1)).is_none());
            thumbs = self.thumbs.borrow().wants(place.current(), size);
            wants = self.held.likes(&place, is_there);
        }
        if (&wants, &thumbs) == (&self.asked, &self.asked_thumbs) {
            return;
        }
        if self.held.is_alone(&wants) {
            self.thumbs.get_mut().clear();
        }
        self.held.make_room(&place, &wants);
        let all = thumbs.iter().chain(&wants);
        book.want(all.map(Draw::ask).collect());
        (self.asked, self.asked_thumbs, self.asked_at) = (wants, thumbs, Some(now));
    }

    fn is_asked(&self) -> bool {
        !self.asked.is_empty() || !self.asked_thumbs.is_empty()
    }

    /// When something else may be asked for.
    fn may_ask(&self) -> Option<Instant> {
        let is_it = self.is_new.get() && self.is_drawn.get() && self.book.is_some();
        // The first time at once, and what comes next when all that was asked for is there.
        let after = self.asked_at.filter(|_| self.is_asked());
        is_it.then(|| after.map_or(self.looked, |at| at + OFTEN))
    }

    fn waits_for_more(&self) -> bool {
        let is_open = self.shows == Shows::Pages && !self.about.is_whole;
        let is_waiting = is_open || self.is_asked() || self.tries;
        self.book.is_some() && self.over.is_none() && is_waiting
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
            wrong: None,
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
                Not::Failed(Failed::Late) => tr!(
                    "这一页处理超过 8 秒，没有显示",
                    "This page took more than 8 seconds, so it isn’t shown."
                )
                .into(),
                Not::Failed(Failed::Memory) => of_lost(Lost::Memory),
                Not::Failed(Failed::Broke) => tr!(
                    "这一页无法处理，没有显示",
                    "This page couldn’t be processed, so it isn’t shown."
                )
                .into(),
            };
            return Some((why, None));
        }
        let over = self.over?;
        let gaps = self.held.gaps(page, &place);
        if gaps.is_empty() {
            return None;
        }
        let why = match over {
            Some(reason) => trf!(
                "没有载入这一页：{}",
                "This page wasn’t loaded. {}",
                reason.text()
            ),
            None => tr!(
                "文件已更改或已不在原来的位置，没有载入这一页",
                "The file has changed or moved, so this page wasn’t loaded."
            )
            .into(),
        };
        Some((why, Some(gaps)))
    }

    /// Which page, of how many, and how large.
    fn here(&self) -> String {
        let place = self.place.borrow();
        let page = number(place.current() + 1);
        let of = match self.count() {
            Some(count) => trf!("第 {page} 页，共 {} 页", "Page {page} of {}", number(count)),
            None => trf!("第 {page} 页", "Page {page}"),
        };
        // Nobody knows how large it is before it was drawn.
        if self.is_drawn.get() {
            trf!("{of}，{}", "{of}, {}", place.percent())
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
                let says = trf!("第 {} 页", "Page {}", number(page + 1));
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
    if weight(&b) > weight(&a) {
        b
    } else {
        a
    }
}

fn weight(did: &Did) -> u8 {
    match did {
        Did::Nothing => 0,
        Did::Frame => 1,
        Did::Redraw => 2,
        _ => 3,
    }
}

fn of_lost(lost: Lost) -> String {
    let points = |n: f64| number(n.ceil().min(1e15) as usize);
    match lost {
        Lost::Damaged => tr!(
            "这一页已损坏，没有显示",
            "This page is damaged, so it isn’t shown."
        )
        .into(),
        Lost::Memory => tr!(
            "这一页需要的内存超过上限，没有显示",
            "This page needs too much memory, so it isn’t shown."
        )
        .into(),
        Lost::Large(w, h) => trf!(
            "这一页太大，没有显示：{} × {} 点，最多 {} 点",
            "This page is too large to show: {} × {} points. The limit is {} points.",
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
        // One language: digits as an input method writes them.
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
    let name = trf!("第 {} 页", "Page {}", number(page + 1));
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
            Shows::Pages if self.hides() => tr!("正在载入…", "Loading…"),
            Shows::Pages => return self.paint(to, area),
            Shows::Locked(_) if self.beside => LOCKED_HERE.s(),
            Shows::Locked(_) => LOCKED.s(),
            Shows::Broken => BROKEN.s(),
        };
        let (x, w) = (area.x + 24.0, (area.w - 48.0).max(1.0));
        let h = to.height(says, Style::Plain, w);
        // The password is written right below it.
        let y = match self.shows {
            Shows::Locked(_) if !self.beside => area.h - h - 14.0,
            _ => (area.h - h) / 2.0,
        };
        let y = area.y + y.max(0.0);
        to.text(says, Style::Plain, Area { x, y, w, h });
    }

    fn says(&self) -> String {
        match self.shows {
            Shows::Locked(_) if self.beside => return LOCKED_HERE.into(),
            Shows::Locked(_) => return LOCKED.into(),
            Shows::Broken => return BROKEN.into(),
            Shows::Pages if self.hides() => {
                return tr!("PDF 文档。正在载入", "PDF document. Loading").into()
            }
            Shows::Pages => {}
        }
        let mut says = trf!("PDF 文档。{}", "PDF document. {}", self.here());
        let page = self.place.borrow().current();
        if let Some(why) = self.why(page) {
            says = safe_read::sentences(&says, &why);
        } else if self.unsure.contains(&page) {
            says = safe_read::sentences(&says, &UNSURE);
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
            let says = self.entry(page);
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
        let own = |(n, (name, sign)): (usize, (Text, _))| {
            let is_fit = n == 2 && how == How::Width || n == 4 && how == How::Whole;
            Own {
                name: format!(
                    "{name}{}",
                    if is_fit {
                        tr!("：使用中", ": On")
                    } else {
                        ""
                    }
                ),
                sign,
                on: is_fit || n == GO && self.asks.is_some(),
            }
        };
        BUTTONS.into_iter().enumerate().map(own).collect()
    }

    fn writes_for(&self, button: usize) -> bool {
        button == GO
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
        let says = match (asks.wrong, self.count()) {
            (Some(Wrong::NoNumber), _) => tr!("请输入数字", "Enter a number").into(),
            (Some(Wrong::Over(count)), _) => {
                trf!("只有 1–{} 页", "Pages 1–{} only", number(count))
            }
            (Some(Wrong::OverAll), _) => {
                trf!("只能输入 1–{}", "Enter 1–{}", number(PAGES))
            }
            (None, Some(count)) => trf!(
                zh: ("共 {} 页", number(count)),
                en: ("{}", lang::count(count, "page", "pages")),
            ),
            (None, None) => String::new(),
        };
        let own = |name: &str, sign| Own {
            name: name.into(),
            sign,
            on: false,
        };
        Some(Field {
            name: tr!("页码", "Page number"),
            sign: "\u{E7C3}",
            text: asks.text.clone(),
            says,
            buttons: vec![
                own(
                    tr!("转到这一页（Enter）", "Go to This Page (Enter)"),
                    "\u{E72A}",
                ),
                own(tr!("取消（Esc）", "Cancel (Esc)"), "\u{E711}"),
            ],
        })
    }

    fn written(&mut self, text: &str) -> Did {
        match &mut self.asks {
            Some(asks) if asks.text != text => {
                (asks.text, asks.wrong) = (text.into(), None);
                Did::Redraw
            }
            _ => Did::Nothing,
        }
    }

    fn side(&self) -> Option<Side> {
        let is_one = self.count().unwrap_or(self.pages.len()) < 2;
        let not = match self.shows {
            Shows::Broken => return None,
            Shows::Locked(_) if self.beside => return None,
            Shows::Locked(_) => Some(tr!(
                "输入密码后才有缩略图",
                "Enter the password to see thumbnails"
            )),
            Shows::Pages if is_one && self.waits_for_more() => {
                Some(tr!("还没有读到其他页", "No other pages have loaded yet"))
            }
            Shows::Pages if is_one => Some(tr!(
                "只有一页，没有缩略图可选",
                "This PDF has only one page, so there are no thumbnails"
            )),
            Shows::Pages => None,
        };
        let is_there = !self.pages.is_empty() && !self.hides();
        Some(Side {
            name: tr!("缩略图", "Thumbnails"),
            liking: LIKING,
            width: SIDE,
            entry: self.high_thumb.ceil() + 2.0 * INSIDE + LABEL + BETWEEN,
            count: self.pages.len(),
            now: is_there.then(|| self.place.borrow().current()),
            news: self.news,
            not: not.map(Into::into),
            calls: false,
        })
    }

    fn entry(&self, n: usize) -> String {
        let page = trf!("第 {} 页", "Page {}", number(n + 1));
        match self.why(n) {
            Some(why) => safe_read::sentences(&page, &why),
            None => page,
        }
    }

    fn draw_entry(&self, to: &Painter, n: usize, area: Area, with: Color) {
        let label = number(n + 1);
        let w = to.width(&label);
        let below = Area {
            x: area.x + ((area.w - w) / 2.0).max(0.0),
            y: area.y + area.h - LABEL - 2.0,
            w,
            h: LABEL,
        };
        to.row(&label, with, below, false);
        let scale = to.scale();
        let page = self.pages.get(n).and_then(size_of).unwrap_or(PLAIN);
        let (wide, high) = fit(page);
        let dots = |n: f64| (n * f64::from(scale)).round().max(1.0) as u32;
        let size = (dots(wide), dots(high));
        let units = |n: u32| n as f32 / scale;
        let corner = (
            ((area.x + (area.w - units(size.0)) / 2.0) * scale).round() as i64,
            ((below.y - INSIDE - units(size.1)) * scale).round() as i64,
        );
        let at = Area {
            x: corner.0 as f32 / scale,
            y: corner.1 as f32 / scale,
            w: units(size.0),
            h: units(size.1),
        };
        let edge = 1.0 / scale;
        let around = Area {
            x: at.x - edge,
            y: at.y - edge,
            w: at.w + 2.0 * edge,
            h: at.h + 2.0 * edge,
        };
        to.fill(around, to.look.quiet);
        let thumbs = self.thumbs.borrow();
        let is_lost = !self.is_page(n) || self.held.not(n, (1, 1)).is_some() || thumbs.is_lost(n);
        let says = match thumbs.of(n) {
            Some(piece) => {
                to.fill(at, PAPER);
                draw(to, piece, corner, size, EVERY);
                return;
            }
            None if is_lost => tr!("无法显示", "Can’t be shown"),
            None if self.over.is_some() => tr!("没有载入", "Not loaded"),
            None => return to.fill(at, PAPER),
        };
        to.fill(at, to.look.back);
        let w = to.width(says);
        let x = at.x + ((at.w - w) / 2.0).max(0.0);
        to.within(at, || {
            to.row(says, to.look.text, Area { x, w, ..at }, false);
        });
    }

    fn aside(&self, seen: Range<usize>, scale: f32) {
        if self.thumbs.borrow_mut().see(seen, scale) {
            self.is_new.set(true);
        }
    }

    fn pick(&mut self, n: usize) -> Did {
        self.go(n, Why::Asked)
    }

    fn lock(&self) -> Option<Lock> {
        matches!(self.shows, Shows::Locked(_)).then(|| Lock {
            name: tr!("密码", "Password"),
            says: self.says_word(),
            most: LETTERS,
            is_busy: self.tries,
        })
    }

    fn writes(&mut self, secret: &str) -> Did {
        let Shows::Locked(most) = self.shows else {
            return Did::Nothing;
        };
        if self.tries {
            return Did::Nothing;
        }
        let word = if crypt::over(secret, most) > 0 {
            Word::Long(most)
        } else {
            Word::Nothing
        };
        if self.word == word {
            return Did::Nothing;
        }
        self.word = word;
        Did::Redraw
    }

    fn unlock(&mut self, secret: &str) -> Did {
        // One after the other, so that it is known which of them was wrong.
        if !matches!(self.shows, Shows::Locked(_)) || self.tries {
            return Did::Nothing;
        }
        if secret.is_empty() {
            return self.wrong(Word::Empty);
        }
        let Some(book) = self.book.as_ref().filter(|_| self.over.is_none()) else {
            return self.wrong(Word::Closed);
        };
        book.want(vec![unlock(secret)]);
        self.tries = true;
        self.word = Word::Opening;
        Did::Redraw
    }

    /// Enter in the line with the number.
    fn find(&mut self, _: bool) -> Did {
        let Some(asks) = &self.asks else {
            return Did::Nothing;
        };
        let count = self.count();
        let (wrong, says) = match (read(&asks.text), count) {
            (None, _) => (
                Wrong::NoNumber,
                tr!(
                    "请输入数字。没有翻页",
                    "Enter a number. The page didn’t change"
                )
                .into(),
            ),
            (Some(n), Some(count)) if n == 0 || n > count => {
                let most = number(count);
                (
                    Wrong::Over(count),
                    trf!(
                        "没有这一页，请输入 1 到 {most}。没有翻页",
                        "Enter a page number from 1 to {most}. The page didn’t change"
                    ),
                )
            }
            (Some(n), None) if n == 0 || n > PAGES => {
                let most = number(PAGES);
                (
                    Wrong::OverAll,
                    trf!(
                        "没有这一页，最多到第 {most} 页。没有翻页",
                        "Enter a page number from 1 to {most}. The page didn’t change"
                    ),
                )
            }
            (Some(n), _) => {
                self.asks = None;
                self.go(n - 1, Why::Asked);
                return Did::Redraw;
            }
        };
        if let Some(asks) = &mut self.asks {
            asks.wrong = Some(wrong);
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
            Some(count) => trf!(
                "第 {} / {} 页",
                "Page {} of {}",
                number(page + 1),
                number(count)
            ),
            None => trf!("第 {} 页", "Page {}", number(page + 1)),
        };
        line = format!("{line} · {}", place.percent());
        if let Some(goal) = self.goal.get().filter(|goal| goal.why == Why::Asked) {
            line = trf!(
                "{line} · 正在找第 {} 页…",
                "{line} · Finding page {}…",
                number(goal.page + 1)
            );
        } else if self.is_long.get() {
            line.push_str(tr!(" · 正在载入…", " · Loading…"));
        } else if self.unsure.contains(&page) {
            line = format!("{line} · {UNSURE}");
        }
        line
    }

    fn language(&mut self) {
        // What came of something and is still to be said.
        self.late = self.late.take().map(|did| match did {
            Did::Wrong(_) => Did::Wrong(self.says_word()),
            _ => Did::Aloud(self.says()),
        });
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
                notes.push(trf!(
                    "只显示了一部分：前 {} 页，共 {total} 页",
                    "Showing only the first {} of {total} pages.",
                    number(there)
                ));
            }
            None if about.is_whole => notes.push(
                tr!(
                    "文件不完整，总页数未知",
                    "The file is incomplete, and the number of pages is unknown."
                )
                .into(),
            ),
            _ if about.is_damaged => {
                notes.push(
                    tr!(
                        "文件不完整，有些内容已损坏或缺少",
                        "The file is incomplete. Some of its content is damaged or missing."
                    )
                    .into(),
                );
            }
            _ => {}
        }
        if self.over.is_some() && !about.is_whole {
            notes.push(tr!("没有读到后面的页", "Later pages weren’t loaded.").into());
        }
        if about.is_dynamic {
            notes.push(
                tr!(
                    "不支持动态表单，显示的是文件里附带的页面",
                    "Dynamic forms aren’t supported. The pages saved in the file are shown."
                )
                .into(),
            );
        }
        if about.has_files {
            notes.push(
                tr!(
                    "含有附件，未打开",
                    "This PDF has attachments. They weren’t opened."
                )
                .into(),
            );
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
        let is_quick = self.is_asked() && self.looked < since + SLOW;
        let look = if is_quick { LOOK } else { SELDOM };
        let look = self.waits_for_more().then(|| self.looked + look);
        let waits = self.waits.get().filter(|_| !self.is_long.get());
        let still = self.changed.map(|at| at + STILL);
        let says = (self.missing.is_some() || self.late.is_some()).then_some(self.looked);
        let waits = waits.map(|at| at + LONG);
        let all = [self.may_ask(), look, waits, still, says];
        all.into_iter().flatten().min()
    }

    fn tick(&mut self, now: Instant) -> Did {
        let mut did = self.late.take().unwrap_or(Did::Nothing);
        did = more(did, self.listen());
        if self.may_ask().is_some_and(|at| now >= at) {
            self.ask(now);
        }
        self.looked = now;
        let waits = self.waits.get().filter(|_| !self.is_long.get());
        if waits.is_some_and(|at| now >= at + LONG) {
            self.is_long.set(true);
            did = more(did, Did::Frame);
        }
        if let Some(page) = self.missing.take() {
            return Did::Say(self.says_missing(page));
        }
        if self.changed.is_some_and(|at| now >= at + STILL) {
            self.changed = None;
            let here = {
                let place = self.place.borrow();
                (place.current(), (place.scale() * 1e4) as u32)
            };
            if self.told.replace(Some(here)) != Some(here) {
                let page = self.place.borrow().current();
                return Did::Aloud(match self.why(page) {
                    Some(why) => safe_read::sentences(&self.here(), &why),
                    None => self.here(),
                });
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

const UNSURE: Text = Text::new("这一页可能不完整", "This page may be incomplete");
/// More room than any window has.
const EVERY: (u32, u32) = (1 << 20, 1 << 20);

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
            beside: false,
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
        assert!(says.contains("第 2 页，共 20 页") && says.ends_with(UNSURE.s()));
        assert!(body.line().ends_with(UNSURE.s()), "{}", body.line());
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
    fn where_nothing_can_be_written_no_password_is_asked_for() {
        let (mut body, _book) = new(&Said::Locked { most: 127 }, None, false);
        assert!(body.side().is_some());
        body.beside = true;
        assert_eq!(body.says(), LOCKED_HERE);
        assert!(body.side().is_none() && body.buttons().is_empty());
        // Of a page only its number is to be written.
        let (body, _book) = twenty();
        let named = |n: usize| body.buttons()[n].name.clone();
        let writes: Vec<_> = (0..body.buttons().len())
            .filter(|n| body.writes_for(*n))
            .map(named)
            .collect();
        assert_eq!(writes, ["转到页（Ctrl+G）"]);
    }

    fn answers(book: &Book, failed: Option<Failed>, said: Option<Said>) {
        let ask = book.wanted().remove(0);
        assert!(matches!(asked(&ask), Some(Asked::Unlock(_))));
        book.put(Answer {
            ask: Some(ask),
            parts: said.iter().map(|s| s.to_bytes().into()).collect(),
            failed,
        });
    }

    #[test]
    fn a_password_is_tried_as_often_as_somebody_likes() {
        let (mut body, book) = new(&Said::Locked { most: 127 }, None, false);
        let says = |body: &Body| body.lock().unwrap().says;
        assert_eq!(body.lock().unwrap().most, 127);
        assert_eq!(body.unlock(""), Did::Wrong("请先输入密码".into()));
        assert_eq!(book.wanted(), []);
        // What was wrong is not said of what is written next.
        assert_eq!(body.writes("a"), Did::Redraw);
        assert_eq!(
            (says(&body), body.writes("ab")),
            (String::new(), Did::Nothing)
        );
        for _ in 0..12 {
            assert_eq!(body.unlock("ab"), Did::Redraw);
            assert_eq!(says(&body), "正在打开…");
            assert!(body.lock().unwrap().is_busy);
            assert_eq!(body.unlock("another"), Did::Nothing);
            assert_eq!(book.wanted(), [unlock("ab")]);
            assert!(body.due().is_some());
            answers(&book, None, Some(Said::Wrong));
            assert_eq!(body.tick(Instant::now()), Did::Wrong(WRONG.into()));
            assert_eq!((says(&body), book.wanted()), (WRONG.into(), Vec::new()));
        }
        body.unlock("ab");
        answers(&book, Some(Failed::Late), None);
        // It is heard of also when the window happens to look for something else first.
        body.more(&content(&Said::Locked { most: 127 }, &book));
        assert!(matches!(body.tick(Instant::now()), Did::Wrong(says) if says.contains("8 秒")));
        // Nothing of the pages is to be had before.
        assert!(body.side().unwrap().not.is_some() && body.notes().is_empty());
        body.unlock("密 码");
        answers(&book, None, Some(pages(0, 20, ALL)));
        let did = body.tick(Instant::now());
        assert_eq!(did, Did::Aloud("已打开。第 1 页，共 20 页，100%".into()));
        assert!(body.lock().is_none() && body.side().unwrap().not.is_none());
        assert_eq!((at(&body), body.unlock("ab")), (1, Did::Nothing));
        pass(&mut body, LOOK);
        assert_eq!(book.wanted().iter().map(page_of).collect::<Vec<_>>(), [1]);

        // And one that opens, but has nothing to be seen.
        let (mut body, book) = new(&Said::Locked { most: 32 }, None, false);
        body.unlock("ab");
        answers(&book, None, Some(Said::Broken));
        assert_eq!(body.tick(Instant::now()), Did::Aloud(BROKEN.into()));
        assert!(body.lock().is_none() && body.side().is_none());
    }

    #[test]
    fn what_does_not_count_of_a_password_is_said_and_no_password_opens_what_is_gone() {
        let (mut body, book) = new(&Said::Locked { most: 127 }, None, false);
        let says = |body: &Body| body.lock().unwrap().says;
        body.writes(&"密".repeat(42));
        assert_eq!(says(&body), "");
        body.writes(&"密".repeat(43));
        assert_eq!(says(&body), "超出 127 字节的部分依标准忽略");
        body.writes("密");
        assert_eq!(says(&body), "");
        body.unlock("密");
        book.end(None);
        let gone = "没有打开：文件已更改或已不在原来的位置，请重新加载";
        assert_eq!(body.tick(Instant::now()), Did::Wrong(gone.into()));
        assert_eq!(body.unlock("密"), Did::Wrong(gone.into()));
        assert!(!body.waits_for_more());
    }

    #[test]
    fn whoever_opens_a_file_again_with_its_password_is_at_its_beginning() {
        let (mut body, _book) = twenty();
        body.go(6, Why::Asked);
        let kept = body.keep().unwrap();
        let (mut again, book) = new(&Said::Locked { most: 127 }, Some(&*kept), true);
        again.unlock("a");
        answers(&book, None, Some(pages(0, 20, ALL)));
        again.tick(Instant::now());
        assert_eq!((at(&again), again.hides()), (1, false));
    }

    #[test]
    fn the_list_has_its_pages_made_once_all_that_is_seen_is_there() {
        let (mut body, book) = twenty();
        let side = body.side().unwrap();
        assert_eq!((side.count, side.now, side.not), (20, Some(0), None));
        body.aside(0..4, 1.0);
        pass(&mut body, LOOK);
        let first = book.wanted();
        assert_eq!(first.iter().map(page_of).collect::<Vec<_>>(), [1]);
        drawn(&book, &first[0], Drawn::default());
        pass(&mut body, OFTEN + LOOK);
        // Those come before the pages that may be seen next.
        let next = book.wanted();
        let of: Vec<_> = next.iter().map(page_of).collect();
        assert_eq!(of, [1, 2, 3, 4, 2, 3]);
        assert_eq!(body.asked_thumbs.len(), 4);
        drawn(&book, &next[0], Drawn::default());
        fails(&book, &next[1], Failed::Broke);
        assert_eq!(body.tick(Instant::now()), Did::Redraw);
        assert_ne!(body.side().unwrap().news, side.news);
        let there = |body: &Body, n| body.thumbs.borrow().of(n).is_some();
        assert!(there(&body, 0) && !there(&body, 1) && body.thumbs.borrow().is_lost(1));
        assert_eq!(body.held.of(1, (1, 1)).len(), 0);
        assert!(
            body.why(1).is_none(),
            "the page itself may be seen all the same"
        );
        // Another page is gone to: nothing of the list is in its way.
        assert_eq!(body.pick(9), Did::Redraw);
        pass(&mut body, OFTEN + LOOK);
        assert_eq!(book.wanted().iter().map(page_of).collect::<Vec<_>>(), [10]);
        assert_eq!((at(&body), body.side().unwrap().now), (10, Some(9)));
        assert_eq!(body.pick(9), Did::Nothing);
        // Closed: nothing is kept or made for it any more.
        body.aside(0..0, 1.0);
        drawn(&book, &book.wanted()[0], Drawn::default());
        pass(&mut body, OFTEN + LOOK);
        assert!(!there(&body, 0) && body.asked_thumbs.is_empty());
    }

    #[test]
    fn why_there_is_no_list_is_said() {
        let not = |body: &Body| body.side().unwrap().not;
        let one = |is_whole| About {
            total: None,
            is_whole,
            ..ALL
        };
        let (body, _book) = new(&pages(0, 1, one(true)), None, false);
        assert_eq!(not(&body).unwrap(), "只有一页，没有缩略图可选");
        let (mut body, book) = new(&pages(0, 1, one(false)), None, false);
        assert_eq!(not(&body).unwrap(), "还没有读到其他页");
        book.put(Answer {
            ask: None,
            parts: vec![pages(1, 1, one(true)).to_bytes().into()],
            failed: None,
        });
        body.tick(Instant::now());
        assert_eq!(not(&body), None);
        // Each entry is as high as the highest page.
        let entry = body.side().unwrap().entry;
        let lost = Lost::Large(1.0, 20_000.0);
        let (mut body, _book) = twenty();
        body.hear(Said::Pages {
            first: 20,
            pages: vec![Page::Lost(lost)],
            about: ALL,
        });
        assert!(body.side().unwrap().entry > entry);
        assert!(body.entry(20).starts_with("第 21 页。这一页太大"));
        assert_eq!(body.entry(3), "第 4 页");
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
        assert!(on(&body)[2] && body.buttons()[2].name.ends_with("使用中"));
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

    /// All that is written of it and around it.
    fn written(body: &Body) -> Vec<String> {
        let mut all = vec![body.says(), body.line()];
        all.extend(body.notes());
        all.extend(body.buttons().into_iter().map(|own| own.name));
        all.extend((0..body.pages.len()).map(|n| body.entry(n)));
        let side = body.side();
        all.extend(
            side.into_iter()
                .flat_map(|side| [side.name.to_string(), side.not.unwrap_or_default()]),
        );
        let field = body.field().into_iter().flat_map(|field| {
            let own = field.buttons.into_iter().map(|own| own.name);
            [field.name.to_string(), field.says].into_iter().chain(own)
        });
        all.extend(field);
        let lock = body.lock().into_iter();
        all.extend(lock.flat_map(|lock| [lock.name.to_string(), lock.says]));
        all
    }

    #[track_caller]
    fn is_english(body: &Body) {
        for text in written(body) {
            assert!(!lang::has_chinese(&text), "{text}");
        }
    }

    #[test]
    fn it_is_in_english_too() {
        lang::with(lang::Lang::En, || {
            let (mut body, _book) = twenty();
            is_english(&body);
            assert!(
                body.line().starts_with("Page 1 of 20 · "),
                "{}",
                body.line()
            );
            assert_eq!(body.typed('G', true), Did::Field);
            assert_eq!(body.field().unwrap().says, "20 pages");
            for (text, says) in [("x", "Enter a number"), ("21", "Pages 1–20 only")] {
                body.written(text);
                let Did::Aloud(aloud) = body.find(false) else {
                    panic!("it is said");
                };
                assert!(!lang::has_chinese(&aloud), "{aloud}");
                assert_eq!(body.field().unwrap().says, says);
                is_english(&body);
            }

            let about = About {
                total: Some(PAGES as u64 + 5),
                has_files: true,
                is_dynamic: true,
                ..ALL
            };
            let (body, _book) = new(&pages(0, 2, about), None, false);
            assert_eq!(body.notes().len(), 3);
            is_english(&body);
            let damaged = About {
                is_damaged: true,
                ..ALL
            };
            is_english(&new(&pages(0, 1, damaged), None, false).0);

            let (mut body, _book) = new(&Said::Locked { most: 3 }, None, false);
            is_english(&body);
            body.writes("long");
            assert!(body.lock().unwrap().says.contains("3 bytes"));
            is_english(&body);
            is_english(&new(&Said::Broken, None, false).0);
            for lost in [Lost::Damaged, Lost::Memory, Lost::Large(1e5, 2e5)] {
                assert!(!lang::has_chinese(&of_lost(lost)));
            }
        });
    }

    #[test]
    fn what_is_wrong_is_still_said_in_another_language() {
        let (mut body, _book) = new(&Said::Locked { most: 3 }, None, false);
        let lock = |body: &Body| body.lock().unwrap().says;
        body.writes("long");
        assert_eq!(lock(&body), "超出 3 字节的部分依标准忽略");
        let english = |body: &mut Body| {
            lang::with(lang::Lang::En, || {
                body.language();
                lock(body)
            })
        };
        let is = "Anything after 3 bytes is ignored, as the PDF standard says";
        assert_eq!(english(&mut body), is);
        assert_eq!(body.writes("long"), Did::Nothing, "it is said already");
        for (word, is) in [
            (Word::Wrong, "password"),
            (Word::Empty, "Enter the password first"),
            (Word::Closed, "Couldn’t open. The file has changed"),
            (Word::Late, "8 seconds"),
            (Word::Memory, "too much memory"),
            (Word::Broke, "Something went wrong"),
        ] {
            let Did::Wrong(chinese) = body.wrong(word) else {
                panic!("{word:?}");
            };
            assert_eq!(lock(&body), chinese);
            body.late = Some(Did::Wrong(chinese));
            let says = english(&mut body);
            assert!(says.contains(is) && !lang::has_chinese(&says), "{says}");
            assert_eq!(body.late, Some(Did::Wrong(says)), "it is not said yet");
        }

        let (mut body, _book) = twenty();
        body.typed('G', true);
        for (text, is) in [("x", "Enter a number"), ("21", "Pages 1–20 only")] {
            body.written(text);
            body.find(false);
            lang::with(lang::Lang::En, || {
                body.language();
                let field = body.field().unwrap();
                assert_eq!((&*field.text, &*field.says), (text, is));
            });
        }
    }

    #[test]
    fn a_number_over_all_that_is_shown_says_what_may_be_written() {
        let none = About {
            total: None,
            is_whole: false,
            ..ALL
        };
        let (mut body, _book) = new(&pages(0, 3, none), None, false);
        lang::with(lang::Lang::En, || {
            body.typed('G', true);
            body.written("10001");
            let most = number(PAGES);
            let is = format!("Enter a page number from 1 to {most}. The page didn’t change");
            assert_eq!(body.find(false), Did::Aloud(is));
            assert_eq!(body.field().unwrap().says, format!("Enter 1–{most}"));
        });
    }
}
