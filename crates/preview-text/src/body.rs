//! A text as it is seen in a window.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

use preview_window::body::{
    self, Area, Did, Field, Go, Hand, Letters, Menu, Motion, New, Own, Script, Unit, OWN,
};
use preview_window::look::{Color, Look};
use preview_window::{Cluster, Code, Painter, Rows};
use safe_read::Content;

use crate::character::Characters;
use crate::doc::{Doc, Place, Source, COLOURED};
use crate::encoding::Encoding;
use crate::find::{find, Found};
use crate::job::Job;
use crate::letters::word;
use crate::lex::{Class, Lang, Span};
use crate::line::{Line, Near, Pen, Room, Row};
use crate::page::{On, Page};

/// Of the letters at 100 %, in units.
pub const SIZE: f32 = 14.0;
/// From one row to the next, in sizes of the letters.
pub const HIGH: f32 = 1.4;
/// Around the text.
const EDGE: f32 = 12.0;
const ABOVE: f32 = 6.0;
/// The numbers of the lines are only there if there is so much room beside them, in sizes of the letters.
const LEAST: f32 = 6.0;
/// The person makes it larger or smaller by so much, in percent.
const STEP: f32 = 20.0;
const SMALLEST: f32 = 60.0;
const LARGEST: f32 = 400.0;
/// Rows for one notch of the wheel.
pub const NOTCH: f32 = 3.0;
/// So far a key goes to the side, in sizes of the letters.
const ASIDE: f32 = 4.0;
/// So many characters are drawn at a time.
const DRAWN: usize = 200;
/// So much is read at once. More would keep the window waiting.
const AT_ONCE: usize = 64 << 10;

const LINES: &str = "text.lines";
const WRAP: &str = "text.wrap";

/// The button to choose another encoding with.
pub const ENCODING: usize = 5;
const SEARCH: usize = 6;
const COPY: usize = 7;
/// Beside what is looked for.
const EXACT: usize = OWN;
const BEFORE: usize = OWN + 1;
const NEXT: usize = OWN + 2;
const CLOSE: usize = OWN + 3;

/// No more characters are looked for.
const ASKED: usize = 1_000;
/// While the mouse is held outside, the text moves on this often.
const PULL: Duration = Duration::from_millis(30);
/// So much of a line is said when something is found in it, in bytes.
const SAID: usize = 300;

const READING: &str = "正在读取…";
const NOTHING: &str = "没有文字";
const SEARCHING: &str = "正在搜索…";
const BROKEN: &str = "有部分文字无法用这种编码解读，显示为 \u{FFFD}";
const ONLY_SHOWN: &str = "搜索只涵盖已显示的范围";

/// What the languages have: on what [`preview_window::look::LIGHT`] has behind it, and on that of the dark one.
pub(crate) fn colour(class: Class, is_dark: bool) -> Color {
    let (light, dark) = match class {
        Class::Word => (0x0A5C9E, 0x7AB8FF),
        Class::Text => (0x1D6B2C, 0x8FD08A),
        Class::Note => (0x5E6670, 0xA3ABB5),
        Class::Number => (0x8F4700, 0xF0B072),
        Class::Name => (0x7A3E9D, 0xD2A8FF),
        Class::Gone => (0xB3261E, 0xFF9A94),
    };
    let [_, r, g, b] = u32::to_be_bytes(if is_dark { dark } else { light });
    Color(r, g, b)
}

/// What is found and not selected: what is behind it, the letters, and the edge around it. For who picked the colours there is
/// only the edge.
fn found(look: &Look) -> (Option<Color>, Color, Color) {
    if look.contrast {
        (None, look.text, look.text)
    } else if look.dark {
        (
            Some(Color(0x5C, 0x4A, 0x00)),
            look.text,
            Color(0xE0, 0xC0, 0x60),
        )
    } else {
        (
            Some(Color(0xFF, 0xE0, 0x8A)),
            look.text,
            Color(0x8A, 0x6D, 0x00),
        )
    }
}

/// From where to where the person selected, in bytes of the text: the one end stays when the other is moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Picked {
    anchor: usize,
    caret: usize,
}

impl Picked {
    fn range(self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }
}

/// What can only be done where letters can be measured.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ask {
    /// Select from there on, or up to there.
    From((f32, f32)),
    To((f32, f32)),
    Word((f32, f32)),
    Stretch(Motion),
    /// Have that seen, in the middle if it is not yet.
    See(usize, bool),
    /// Have that at the upper edge, or at the lower one.
    Put(usize, bool),
}

struct Search {
    text: String,
    exact: bool,
    /// Where the person was when they began. What is found first is the next from there.
    from: usize,
    found: Found,
    job: Option<Job<Found>>,
    /// The next thing that comes is to be selected, and then the person already wants to go on, or back.
    is_first: bool,
    wants: Option<bool>,
    says: String,
}

pub struct Body {
    lang: Option<Lang>,
    source: Source,
    coming: bool,
    /// How much of the file there is by now.
    bytes: usize,
    doc: Arc<Doc>,
    job: Option<Job<Doc>>,
    /// There is more by now than the job knows of, or it is to be read in another way.
    is_old: bool,
    /// It was the person who wanted another encoding, so they hear of it.
    is_asked: bool,
    page: RefCell<Page>,
    /// Where it was before it was read again, until so much of it is there.
    wanted: Option<Place>,
    has_lines: bool,
    wraps: bool,
    /// In percent. It is seen at the nearest step.
    zoom: f32,
    /// How high a row is and how many there is room for, as it was drawn last.
    drawn: Cell<(f32, f32)>,
    /// How large all of it was.
    size: Cell<(f32, f32)>,
    /// What was seen of the text.
    seen: RefCell<Range<usize>>,
    picked: Option<Picked>,
    /// How far to the right the person wants to be, whatever row they are in.
    aside: Option<f32>,
    asks: Vec<Ask>,
    /// Where the mouse is while it selects, and when the text moves on because that is outside.
    drag: Option<(f32, f32)>,
    pull: Option<Instant>,
    search: Option<Search>,
}

/// What the next body is told.
struct Kept {
    zoom: f32,
    place: Place,
    left: f32,
    encoding: Option<Encoding>,
    is_raw: bool,
}

/// What a window makes of a text.
pub fn make(new: &New) -> Box<dyn body::Body> {
    Box::new(Body::of(new))
}

/// For what shows a text in another way as well, and has this beside it as the file has it.
impl Body {
    pub fn of(new: &New) -> Body {
        Body::new(new, Encoding::of_system())
    }

    /// The first line that is seen, or is to be.
    pub fn top(&self) -> usize {
        self.wanted.unwrap_or(self.page.borrow().top()).line
    }

    /// Has that line be the first that is seen, as soon as it is there.
    pub fn go_to(&mut self, line: usize) {
        self.wanted = Some(Place { line, at: 0 });
        self.settle();
    }

    pub fn lines(&self) -> usize {
        self.doc.lines()
    }

    /// How large the letters are, in percent.
    pub fn percent(&self) -> f32 {
        (self.zoom / STEP).round() * STEP
    }

    /// The encoding it is read in, as a person is told of it.
    pub fn encoding(&self) -> String {
        let name = self.doc.encoding.map_or("", Encoding::name);
        let guessed = if self.doc.guessed { "（推测）" } else { "" };
        format!("{name}{guessed}")
    }

    /// The one the person chose, if they did.
    pub fn chosen(&self) -> Option<Encoding> {
        self.source.encoding
    }

    /// Whether all of the file is there and read.
    pub fn is_read(&self) -> bool {
        !self.coming && self.job.is_none()
    }

    /// What there is to say if some of it is no text in that encoding.
    pub fn broken(&self) -> Option<&'static str> {
        self.doc.broken.then_some(BROKEN)
    }

    /// What the next body is told. If the person sees the text in the other way, `line` is the first that is seen there; and
    /// `is_raw` if they wanted it as it is.
    pub fn keep_as(&self, line: Option<usize>, is_raw: bool) -> Box<dyn Any> {
        let page = self.page.borrow();
        let place = line.map(|line| Place { line, at: 0 });
        Box::new(Kept {
            zoom: self.zoom,
            place: place.or(self.wanted).unwrap_or(page.top()),
            left: page.left,
            encoding: self.source.encoding,
            is_raw,
        })
    }
}

/// Whether the person wanted the text before this one as it is in its file, and which line of it was the first. None if there was no
/// text.
pub fn was_raw(kept: &dyn Any) -> Option<(bool, usize)> {
    let kept = kept.downcast_ref::<Kept>()?;
    Some((kept.is_raw, kept.place.line))
}

impl Body {
    fn new(new: &New, system: Encoding) -> Body {
        let name = new.name.to_string_lossy();
        let extension = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
        let lang = extension.as_deref().and_then(Lang::of);
        let likes = |what| new.likings.get(what) != Some(&0);
        let kept = new.kept.and_then(|kept| kept.downcast_ref::<Kept>());
        let again = kept.filter(|_| new.again);
        let mut page = Page::default();
        page.aside(again.map_or(0.0, |kept| kept.left));
        let mut body = Body {
            lang,
            source: Source {
                parts: Vec::new(),
                is_cut: false,
                encoding: again.and_then(|kept| kept.encoding),
                system,
                lang,
            },
            coming: true,
            bytes: 0,
            doc: Arc::default(),
            job: None,
            is_old: false,
            is_asked: false,
            page: RefCell::new(page),
            wanted: again.map(|kept| kept.place),
            has_lines: likes(LINES),
            wraps: likes(WRAP),
            zoom: kept.map_or(100.0, |kept| kept.zoom),
            drawn: Cell::new((SIZE * HIGH, 1.0)),
            size: Cell::default(),
            seen: RefCell::default(),
            picked: None,
            aside: None,
            asks: Vec::new(),
            drag: None,
            pull: None,
            search: None,
        };
        body.take(new.content);
        body
    }

    fn take(&mut self, content: &Content) {
        let is_more = content.parts.len() != self.source.parts.len();
        let is_cut = content.coming || content.partial.is_some();
        let is_other = is_more || is_cut != self.source.is_cut;
        self.coming = content.coming;
        if is_other {
            self.source.parts.clone_from(&content.parts);
            self.source.is_cut = is_cut;
            self.bytes = content.parts.iter().map(|part| part.len()).sum();
            self.read();
        } else {
            self.settle();
        }
    }

    fn read(&mut self) {
        if self.bytes <= AT_ONCE {
            self.job = None;
            if let Some(doc) = self.source.clone().read(&AtomicBool::new(false)) {
                self.set(doc);
            }
        } else if self.job.is_some() {
            self.is_old = true;
        } else {
            self.is_old = false;
            let source = self.source.clone();
            self.job = Some(Job::new(|stop| source.read(stop)));
        }
    }

    fn set(&mut self, doc: Doc) {
        let before = std::mem::replace(&mut self.doc, Arc::new(doc));
        self.page.get_mut().forget();
        self.settle();
        // More of the same leaves what is selected as it is.
        let doc = &self.doc;
        self.picked = self.picked.filter(|picked| {
            let had = before.text(0..picked.range().end).as_bytes();
            doc.text(0..doc.end()).as_bytes().starts_with(had)
        });
        // What came may belong to the last character that was there: then all of it is selected.
        if let Some(Picked { anchor, caret }) = self.picked {
            let part = self.whole(anchor.min(caret)..anchor.max(caret));
            let (anchor, caret) = if anchor > caret {
                (part.end, part.start)
            } else {
                (part.start, part.end)
            };
            self.picked = Some(Picked { anchor, caret });
        }
        self.asks.clear();
        let from = self.search.as_ref().map(|search| self.snap(search.from));
        if let (Some(search), Some(from)) = (&mut self.search, from) {
            search.from = from;
            self.look_for(false);
        }
    }

    /// Where the character begins that is there, for a place that may be of another text.
    fn snap(&self, at: usize) -> usize {
        if at < self.doc.end() {
            self.doc.unit(Unit::Character, at).start
        } else {
            self.doc.end()
        }
    }

    /// That part with all of each character that is in it. Nothing stays nothing.
    fn whole(&self, part: Range<usize>) -> Range<usize> {
        let start = self.snap(part.start);
        if part.is_empty() {
            return start..start;
        }
        let mut end = self.snap(part.end);
        if end < part.end.min(self.doc.end()) {
            end = self.doc.unit(Unit::Character, end).end;
        }
        start..end
    }

    /// Where the person is in the text: what is selected, or the first that is seen.
    fn here(&self) -> Range<usize> {
        match self.picked {
            Some(picked) => picked.range(),
            None => {
                let top = self.page.borrow().top();
                let at = self.snap(self.doc.offset(top));
                at..at
            }
        }
    }

    fn pick(&mut self, anchor: usize, caret: usize) {
        self.picked = Some(Picked { anchor, caret });
        self.aside = None;
    }

    fn select(&mut self, part: Range<usize>, middle: bool) {
        self.wanted = None;
        // The end first: if there is not room for both, it is the beginning that is seen.
        self.asks.push(Ask::See(part.end, middle));
        self.asks.push(Ask::See(part.start, middle));
        self.pick(part.start, part.end);
    }

    fn all(&mut self) -> Did {
        self.pick(0, self.doc.end());
        self.count();
        Did::Say(match self.doc.end() {
            0 => NOTHING.into(),
            _ if self.is_partly() => "已全选，只包含已显示的部分".into(),
            _ => "已全选".into(),
        })
    }

    /// Whether there is more of the file than is shown.
    fn is_partly(&self) -> bool {
        self.source.is_cut && !self.coming || self.doc.has_long()
    }

    fn copy(&self) -> Did {
        let part = self.picked.map(Picked::range).unwrap_or_default();
        if part.is_empty() {
            return Did::Say("没有选取文字，剪贴板没有改变".into());
        }
        let is_all = part.end == self.doc.end();
        let copied = self.doc.copy(part);
        if copied.text.is_empty() {
            return Did::Say("选取的部分没有显示，剪贴板没有改变".into());
        }
        let mut says = String::from("已复制");
        if copied.cut {
            says.push_str("，太长的行少了没有显示的部分");
        }
        if is_all && self.source.is_cut {
            says.push_str("，只包含文件已显示的部分");
        }
        if copied.nul {
            says.push_str("，空字符（NUL）换成了 \u{FFFD}");
        }
        Did::Copy(copied.text, says)
    }

    // ---- what is looked for ----

    fn open(&mut self) -> Did {
        if self.search.is_none() {
            self.search = Some(Search {
                text: String::new(),
                exact: false,
                from: self.here().start,
                found: Found::default(),
                job: None,
                is_first: false,
                wants: None,
                says: String::new(),
            });
        }
        Did::Field
    }

    /// `is_first`: it is something else than before, so the person is to see where the first one is.
    fn look_for(&mut self, is_first: bool) -> Did {
        let Some(search) = &mut self.search else {
            return Did::Nothing;
        };
        search.is_first |= is_first;
        search.job = None;
        let (doc, text, exact) = (self.doc.clone(), search.text.clone(), search.exact);
        if text.is_empty() || doc.end() <= AT_ONCE {
            let found = find(&doc, &text, exact, &AtomicBool::new(false));
            return self.found(found.unwrap_or_default());
        }
        search.job = Some(Job::new(move |stop| find(&doc, &text, exact, stop)));
        // What was found is not of this.
        (search.found, search.says) = (Found::default(), SEARCHING.into());
        Did::Redraw
    }

    fn found(&mut self, found: Found) -> Did {
        let Some(search) = &mut self.search else {
            return Did::Nothing;
        };
        search.found = found;
        let (is_first, wants) = (std::mem::take(&mut search.is_first), search.wants.take());
        if !is_first {
            self.count();
            return match wants {
                Some(back) => body::Body::find(self, back),
                None => Did::Redraw,
            };
        }
        let (n, from) = (search.found.from(search.from), search.from);
        let first = search.found.get(n).or_else(|| search.found.get(0));
        let is_none = search.text.is_empty();
        match first {
            Some(first) => self.select(first, true),
            None => self.pick(from, from),
        }
        self.count();
        match wants {
            Some(back) => body::Body::find(self, back),
            None if is_none => Did::Redraw,
            None => Did::Aloud(self.told()),
        }
    }

    /// The number of the one that is selected.
    fn now(&self) -> Option<usize> {
        let (search, picked) = (self.search.as_ref()?, self.picked?.range());
        let n = search.found.from(picked.start);
        (search.found.get(n)? == picked).then_some(n)
    }

    /// Writes down what is seen of the result.
    fn count(&mut self) {
        let now = self.now();
        let Some(search) = self.search.as_mut().filter(|search| search.job.is_none()) else {
            return;
        };
        let more = if search.found.more { "+" } else { "" };
        search.says = match (search.found.len(), now) {
            _ if search.text.is_empty() => String::new(),
            (0, _) => "找不到".into(),
            (all, Some(n)) => format!("{} / {all}{more}", n + 1),
            (all, None) => format!("{all}{more} 个"),
        };
    }

    /// The same for who does not see it, with the line it is in.
    fn told(&self) -> String {
        let Some(search) = &self.search else {
            return String::new();
        };
        let (all, more) = (search.found.len(), search.found.more);
        let more = if more { "以上" } else { "" };
        let mut says = match self.now().and_then(|n| Some((n, search.found.get(n)?))) {
            _ if search.job.is_some() => SEARCHING.into(),
            _ if all == 0 => format!("找不到“{}”", search.text),
            None => format!("共 {all} 个{more}"),
            Some((n, at)) => {
                let line = self.doc.line_of(at.start);
                let (range, _) = self.doc.line(line);
                // Of a long line, from there on.
                let is_far = at.start - range.start > SAID / 2;
                let from = if is_far { at.start } else { range.start };
                let text = Letters::text(&*self.doc, from..range.end, SAID);
                let (n, line) = (n + 1, line + 1);
                format!("第 {n} 个，共 {all} 个{more}，第 {line} 行：{text}")
            }
        };
        if self.is_partly() {
            says = format!("{says}。{ONLY_SHOWN}");
        }
        says
    }

    /// Does what was asked for.
    fn answer(&mut self, ask: Ask, on: &On, spot: impl Fn((f32, f32)) -> (f32, f32)) {
        let doc = self.doc.clone();
        let page = self.page.get_mut();
        let end = doc.end();
        match ask {
            Ask::From(at) => {
                let at = doc.offset(page.hit(on, spot(at), Near::Edge));
                self.pick(at, at);
            }
            Ask::To(at) => {
                let at = doc.offset(page.hit(on, spot(at), Near::Edge));
                if let Some(picked) = self.picked {
                    self.pick(picked.anchor, at);
                }
            }
            Ask::Word(at) => {
                let place = page.hit(on, spot(at), Near::Under);
                let (line, _) = doc.line(place.line);
                let word = word(doc.text(line.clone()), place.at);
                self.pick(line.start + word.start, line.start + word.end);
            }
            Ask::See(at, middle) => page.reveal(on, doc.place(at.min(end)), middle),
            Ask::Put(at, top) => page.put(on, doc.place(at.min(end)), top),
            Ask::Stretch(motion) => {
                let picked = self.picked.unwrap_or_else(|| {
                    let at = doc.offset(page.top()).min(end);
                    Picked {
                        anchor: at,
                        caret: at,
                    }
                });
                let at = picked.caret;
                let rows = match motion {
                    Motion::Up => -1.0,
                    Motion::Down => 1.0,
                    Motion::PageUp => -(on.rows.floor() - 1.0).max(1.0),
                    Motion::PageDown => (on.rows.floor() - 1.0).max(1.0),
                    _ => 0.0,
                };
                let mut aside = None;
                let to = match motion {
                    Motion::Left if at > 0 => doc.unit(Unit::Character, at - 1).start,
                    Motion::Right if at < end => doc.unit(Unit::Character, at).end,
                    Motion::Left | Motion::Right => at,
                    Motion::Home => 0,
                    Motion::End => end,
                    _ => {
                        let from = doc.place(at);
                        let (to, x) = page.step(on, from, rows as isize, self.aside);
                        aside = Some(x);
                        doc.offset(to)
                    }
                };
                page.reveal(on, doc.place(to), false);
                self.pick(picked.anchor, to);
                self.aside = aside;
            }
        }
    }

    /// Whatever is seen of the text where it is `w` wide and `h` high.
    fn sheet<'a>(&self, to: &'a Painter<'a>, (w, h): (f32, f32)) -> Sheet<'a> {
        let dots = |n: f32| (n * to.scale()).round() / to.scale();
        let size = SIZE * self.percent() / 100.0;
        let high = dots(size * HIGH);
        let ink = Ink { to, size, high };
        let digit = ink.digit();
        // Not another width with every hundred lines that come.
        let digits = self.doc.lines().max(100).ilog10() + 1;
        let numbers = EDGE + digits as f32 * digit * size;
        let left = numbers + EDGE;
        let has_lines = self.has_lines && w - left - EDGE >= LEAST * size;
        let left = if has_lines { dots(left) } else { EDGE };
        let seen = (w - left - EDGE).max(1.0) / size;
        Sheet {
            ink,
            numbers: has_lines.then_some(numbers),
            left,
            room: Room {
                wide: self.wraps.then_some(seen),
                digit,
                seen,
                size: (size, high),
            },
            is_code: self.lang.is_some_and(|lang| lang != Lang::Markdown),
            rows: ((h - 2.0 * ABOVE) / high).max(1.0),
        }
    }

    /// What is behind that part of the text, and the colour of its letters there: what is selected, and what is found.
    fn marks(&self, part: &Range<usize>, look: &Look) -> Vec<Mark> {
        let mut marks = Vec::new();
        let picked = self.picked.map(Picked::range).unwrap_or_default();
        if let Some(search) = &self.search {
            let (back, text, edge) = found(look);
            for one in search
                .found
                .within(part)
                .filter_map(|n| search.found.get(n))
            {
                // What is selected goes over it.
                for at in [
                    one.start..one.end.min(picked.start.max(one.start)),
                    one.start.max(picked.end.min(one.end))..one.end,
                ] {
                    if picked.is_empty() {
                        marks.push(Mark {
                            at: one.clone(),
                            back,
                            text,
                            edge: Some(edge),
                        });
                        break;
                    }
                    if !at.is_empty() {
                        marks.push(Mark {
                            at,
                            back,
                            text,
                            edge: Some(edge),
                        });
                    }
                }
            }
        }
        let at = picked.start.max(part.start)..picked.end.min(part.end);
        if at.start < at.end {
            let n = marks.partition_point(|mark| mark.at.start < at.start);
            let (back, text) = (Some(look.on), look.on_on);
            let edge = None;
            marks.insert(
                n,
                Mark {
                    at,
                    back,
                    text,
                    edge,
                },
            );
        }
        marks
    }

    /// Goes back to where it was, once that is there, or will never be.
    fn settle(&mut self) {
        let is_all = !self.coming && self.job.is_none();
        let is_there = |place: &mut Place| place.line < self.doc.lines() || is_all;
        if let Some(place) = self.wanted.take_if(is_there) {
            self.page.get_mut().go(place);
        }
    }

    /// The lines of what is selected, for who does not see it.
    fn says_picked(&self) -> Option<String> {
        let picked = self.picked?.range();
        let line = self.doc.line_of(picked.start) + 1;
        if picked.is_empty() {
            return Some(format!("位置在第 {line} 行"));
        }
        let last = self.doc.line_of(picked.end - 1) + 1;
        Some(if line == last {
            format!("选取了第 {line} 行的文字")
        } else {
            format!("选取了第 {line} 到 {last} 行")
        })
    }

    fn zoom(&mut self, to: f32) -> Did {
        let before = self.percent();
        self.zoom = to.clamp(SMALLEST, LARGEST);
        if self.percent() == before {
            return Did::Nothing;
        }
        Did::Aloud(format!("{}%", self.percent()))
    }

    /// The person moves it: wherever it was to go before, it does not.
    fn page(&mut self) -> &mut Page {
        self.wanted = None;
        self.page.get_mut()
    }

    fn choose(&self) -> Did {
        let all = Encoding::all(self.source.system);
        let now = self.source.encoding.or(self.doc.encoding);
        Did::Menu(Menu {
            button: ENCODING,
            now: all.iter().position(|e| Some(*e) == now),
            choices: all.iter().map(|e| e.name().into()).collect(),
        })
    }
}

/// What time brings.
impl Body {
    /// The mouse is held outside of what is seen.
    fn pulled(&mut self, now: Instant) -> Did {
        let (Some(at), Some((x, y))) = (self.pull, self.drag) else {
            return Did::Nothing;
        };
        if now < at {
            return Did::Nothing;
        }
        self.pull = Some(now + PULL);
        let ((w, h), (high, _)) = (self.size.get(), self.drawn.get());
        // The further it is, the faster.
        let out = |at: f32, end: f32| if at < 0.0 { at } else { (at - end).max(0.0) };
        let rows = (out(y, h) / high / 2.0).clamp(-5.0, 5.0);
        let page = self.page();
        page.by(rows);
        page.aside((out(x, w) / high).clamp(-5.0, 5.0));
        self.asks.push(Ask::To((x, y)));
        Did::Redraw
    }

    /// The text is read.
    fn came(&mut self, now: Instant) -> Did {
        let Some(doc) = self.job.as_mut().and_then(|job| job.get(now)) else {
            return Did::Nothing;
        };
        self.job = None;
        if self.is_old {
            self.read();
        }
        if let Some(doc) = doc {
            self.set(doc);
        }
        // What was read before they chose is not what they chose.
        if self.job.is_none() && std::mem::take(&mut self.is_asked) {
            return Did::Aloud(self.encoding());
        }
        Did::Redraw
    }

    /// It is looked through.
    fn searched(&mut self, now: Instant) -> Did {
        let Some(search) = &mut self.search else {
            return Did::Nothing;
        };
        match search.job.as_mut().and_then(|job| job.get(now)) {
            Some(found) => {
                search.job = None;
                self.found(found.unwrap_or_default())
            }
            None => Did::Nothing,
        }
    }
}

impl Mark {
    fn draw(&self, to: &Painter, at: Area) {
        if let Some(back) = self.back {
            to.fill(at, back);
        }
        let Some(edge) = self.edge else {
            return;
        };
        let (right, below) = (at.x + at.w - 1.0, at.y + at.h - 1.0);
        for side in [
            Area { h: 1.0, ..at },
            Area {
                h: 1.0,
                y: below,
                ..at
            },
            Area { w: 1.0, ..at },
            Area {
                w: 1.0,
                x: right,
                ..at
            },
        ] {
            to.fill(side, edge);
        }
    }
}

/// A part of the text that is seen otherwise than the rest.
struct Mark {
    at: Range<usize>,
    back: Option<Color>,
    text: Color,
    edge: Option<Color>,
}

/// How a text is laid out in the room there is.
struct Sheet<'a> {
    ink: Ink<'a>,
    /// Where the numbers of the lines end, if there are any.
    numbers: Option<f32>,
    /// Where the text begins.
    left: f32,
    room: Room,
    is_code: bool,
    rows: f32,
}

impl Sheet<'_> {
    fn on<'a>(&'a self, doc: &'a Doc) -> On<'a> {
        On {
            doc,
            pen: &self.ink,
            room: self.room,
            is_code: self.is_code,
            rows: self.rows,
        }
    }
}

/// Windows measures, in units of the letters' size.
pub(crate) struct Ink<'a> {
    pub to: &'a Painter<'a>,
    pub size: f32,
    pub high: f32,
}

impl Ink<'_> {
    /// How wide a digit is.
    pub fn digit(&self) -> f32 {
        self.clusters("0").first().map_or(0.5, |c| c.wide)
    }

    pub fn code<'t>(&self, text: &'t str) -> Code<'t> {
        Code {
            text,
            size: self.size,
            high: self.high,
            room: 0.0,
            wraps: false,
            tab: self.size,
            from_right: false,
        }
    }

    /// Of these cells of a line, those that are in the window.
    pub fn cells(
        &self,
        line: &Line,
        cells: &Range<usize>,
        at: (f32, f32),
        end: f32,
        look: &Paint,
        over: &[(Range<usize>, Color)],
    ) {
        let mut x = 0.0;
        let mut n = cells.start;
        while n < cells.end && at.0 + x * self.size < end {
            let (first, from) = (n, x);
            let mut is_tab = false;
            while n < cells.end && n - first < DRAWN && !is_tab {
                is_tab = line.is_tab(n);
                x += line.width(n, x);
                n += 1;
            }
            // What is further to the left is not seen.
            if at.0 + x * self.size <= 0.0 {
                continue;
            }
            let shown = first..n - usize::from(is_tab);
            let range = line.places(&shown);
            if !range.is_empty() {
                let colours = look.colours(line, shown, over);
                let at = (at.0 + from * self.size, at.1);
                self.to.code(&self.code(&line.shown[range]), at, &colours);
            }
        }
    }
}

impl Pen for Ink<'_> {
    fn clusters(&self, text: &str) -> Vec<Cluster> {
        let mut clusters = self.to.clusters(&self.code(text));
        for one in &mut clusters {
            one.wide /= self.size;
        }
        clusters
    }

    fn lay(&self, code: &Code) -> Rows {
        let mut rows = self.to.lay(&Code {
            size: self.size,
            high: self.high,
            room: code.room * self.size,
            tab: code.tab * self.size,
            ..*code
        });
        rows.wide /= self.size;
        rows
    }
}

/// What the text is drawn with.
pub(crate) struct Paint<'a> {
    pub doc: &'a Doc,
    pub look: &'a Look,
}

impl Paint<'_> {
    /// From the first of the cells on.
    pub fn colours(
        &self,
        line: &Line,
        cells: Range<usize>,
        over: &[(Range<usize>, Color)],
    ) -> Vec<(Range<usize>, Color)> {
        let spans: &[Span] = if self.look.contrast {
            &[]
        } else {
            self.doc.spans(&line.range)
        };
        let from = line.places(&cells).start;
        let dark = self.look.dark;
        let of = |class| colour(class, dark);
        let mut colours = line.colours(cells, spans, of, self.look.quiet, over);
        for (range, _) in &mut colours {
            *range = range.start - from..range.end - from;
        }
        colours
    }
}

impl body::Body for Body {
    fn draw(&self, to: &Painter, area: Area) {
        let look = to.look;
        let dots = |n: f32| (n * to.scale()).round() / to.scale();
        let sheet = self.sheet(to, (area.w, area.h));
        let (on, ink, left) = (sheet.on(&self.doc), &sheet.ink, sheet.left);
        let (digit, (size, high)) = (sheet.room.digit, sheet.room.size);
        self.drawn.set((high, on.rows));
        self.size.set((area.w, area.h));
        let mut page = self.page.borrow_mut();
        page.settle(&on);
        let seen = std::mem::take(&mut page.seen);
        let x = left - page.left * size;
        let paint = Paint {
            doc: &self.doc,
            look,
        };
        let mut shown: Option<Range<usize>> = None;
        let mut over = Vec::with_capacity(seen.len());
        // What is behind the letters is there before all of them.
        for row in &seen {
            let y = area.y + ABOVE + dots(row.y * high);
            let line = page.line(&on, row.line);
            let part = line.of_row(&row.row);
            let start = line.range.start;
            let part = start + part.start..start + part.end;
            let marks = self.marks(&part, look);
            // In whole dots, or there is a line between two of them.
            let whole = |from: f32, wide: f32| Area {
                x: dots(from),
                y,
                w: dots(from + wide) - dots(from),
                h: high,
            };
            let within: Vec<_> = marks
                .iter()
                .map(|mark| mark.at.start.max(start) - start..mark.at.end - start)
                .collect();
            let mut places = Vec::new();
            for (n, from, wide) in line.areas(&row.row, &within) {
                let at = whole(x + from * size, wide * size);
                if at.x < area.w && at.x + at.w > 0.0 {
                    marks[n].draw(to, at);
                    places.push((n, at));
                }
            }
            // The end of a line has no width, but it can be selected.
            if let (Row::Cells(cells), Some(picked)) = (&row.row, self.picked) {
                let (picked, end) = (picked.range(), line.range.end);
                if part.end == end && picked.start <= end && end < picked.end {
                    let is_last = cells.end == line.cells.len();
                    let from = x + line.x_of(&row.row, line.range.len()) * size;
                    if is_last {
                        to.fill(whole(from, digit * size), look.on);
                    }
                }
            }
            over.push((marks, places));
            shown = Some(shown.map_or(part.start, |all| all.start)..part.end);
        }
        let mut last = None;
        for (n, row) in seen.iter().enumerate() {
            let y = area.y + ABOVE + dots(row.y * high);
            let line = page.line(&on, row.line);
            let is_first = last.replace(row.line) != Some(row.line);
            match &row.row {
                Row::Cells(cells) => {
                    let over = over[n].0.iter();
                    let over: Vec<_> = over.map(|mark| (mark.at.clone(), mark.text)).collect();
                    ink.cells(line, cells, (x, y), area.w, &paint, &over);
                }
                Row::Of(of) => {
                    // All of it is drawn with the first of its rows that is seen.
                    if let Some(laid) = line.laid.as_ref().filter(|_| is_first) {
                        let same = seen[n..].iter().take_while(|next| next.line == row.line);
                        let colours = paint.colours(line, 0..line.cells.len(), &[]);
                        // Letters that are in that colour anyway are there.
                        let differs = |mark: &Mark| !colours.is_empty() || mark.text != look.text;
                        let (marks, areas): (Vec<_>, Vec<_>) = over[n..n + same.count()]
                            .iter()
                            .flat_map(|(marks, at)| at.iter().map(|(n, at)| (&marks[*n], *at)))
                            .filter(|(mark, _)| differs(mark))
                            .map(|(mark, at)| ((mark, at), (at, mark.text)))
                            .unzip();
                        let at = (x, y - *of as f32 * high);
                        to.laid(laid, &line.shown, at, &colours, &areas, |n| {
                            let (mark, at) = marks[n];
                            mark.draw(to, at);
                        });
                    }
                }
                Row::Left(_) => {
                    let says = line.says(&row.row);
                    let all = [(0..says.len(), look.quiet)];
                    to.code(&ink.code(&says), (left, y), &all);
                }
            }
        }
        if let Some(numbers) = sheet.numbers {
            if page.left > 0.0 {
                // The text goes on under them.
                to.fill(Area { w: left, ..area }, look.back);
            }
            for row in seen.iter().filter(|row| row.n == 0) {
                let number = (row.line + 1).to_string();
                let x = numbers - number.len() as f32 * digit * size;
                let y = area.y + ABOVE + dots(row.y * high);
                let all = [(0..number.len(), look.quiet)];
                to.code(&ink.code(&number), (x, y), &all);
            }
        }
        page.seen = seen;
        *self.seen.borrow_mut() = shown.unwrap_or_default();
    }

    fn says(&self) -> String {
        let (line, lines) = (self.page.borrow().top().line + 1, self.doc.lines());
        let is_coming = self.coming || self.job.is_some();
        let mut says = match lines {
            0 if is_coming => return READING.into(),
            0 => return NOTHING.into(),
            _ => format!("第 {} 行起，共 {lines} 行", line.min(lines)),
        };
        if is_coming {
            says.push_str("，还在读取");
        }
        if let Some(picked) = self.says_picked() {
            says = format!("{says}。{picked}");
        }
        if let Some(search) = self
            .search
            .as_ref()
            .filter(|search| !search.text.is_empty())
        {
            says = format!("{says}。搜索“{}”：{}", search.text, search.says);
        }
        format!("{says}。编码 {}。{}%", self.encoding(), self.percent())
    }

    fn script(&self) -> Option<Script> {
        // Until there is something, it is only a message.
        (self.doc.lines() > 0).then(|| Script {
            letters: self.doc.clone(),
            picked: self.here(),
            seen: self.seen.borrow().clone(),
        })
    }

    fn go(&mut self, part: Range<usize>, how: Go) -> Did {
        // It may have been said of the text before.
        let part = self.whole(part);
        self.wanted = None;
        match how {
            Go::Select => self.select(part, false),
            Go::Top => self.asks.push(Ask::Put(part.start, true)),
            Go::Bottom => {
                // Where it ends the next line may begin.
                let last = part.end.saturating_sub(1).max(part.start);
                self.asks.push(Ask::Put(self.snap(last), false));
            }
        }
        self.count();
        Did::Redraw
    }

    fn at(&self, to: &Painter, (x, y): (f32, f32)) -> Option<usize> {
        let sheet = self.sheet(to, self.size.get());
        let (size, high) = sheet.room.size;
        let spot = ((x - sheet.left) / size, (y - ABOVE) / high);
        let mut page = self.page.borrow_mut();
        let place = page.hit(&sheet.on(&self.doc), spot, Near::Edge);
        Some(self.doc.offset(place))
    }

    fn places(&self, to: &Painter, part: Range<usize>) -> Vec<Area> {
        let sheet = self.sheet(to, self.size.get());
        let (size, high) = sheet.room.size;
        let areas = self
            .page
            .borrow_mut()
            .areas(&sheet.on(&self.doc), &part)
            .into_iter();
        let areas = areas.map(|(x, y, wide)| {
            // What is moved under the numbers is not seen.
            let from = (sheet.left + x * size).max(sheet.left);
            let end = sheet.left + (x + wide) * size;
            Area {
                x: from,
                y: ABOVE + y * high,
                w: (end - from).max(0.0),
                h: high,
            }
        });
        areas.collect()
    }

    fn measure(&mut self, to: &Painter) {
        let size = self.size.get();
        // It was not seen yet.
        if self.asks.is_empty() || size.0 <= 0.0 {
            return;
        }
        let doc = self.doc.clone();
        let sheet = self.sheet(to, size);
        let on = sheet.on(&doc);
        let spot = |(x, y)| {
            let (size, high) = sheet.room.size;
            ((x - sheet.left) / size, (y - ABOVE) / high)
        };
        self.page.get_mut().settle(&on);
        for ask in std::mem::take(&mut self.asks) {
            self.answer(ask, &on, spot);
            self.page.get_mut().settle(&on);
        }
        self.count();
    }

    fn stretch(&mut self, motion: Motion) -> Did {
        self.wanted = None;
        self.asks.push(Ask::Stretch(motion));
        Did::Redraw
    }

    fn field(&self) -> Option<Field> {
        let search = self.search.as_ref()?;
        let own = |name: &str, sign, on| Own {
            name: name.into(),
            sign,
            on,
        };
        let exact = if search.exact { "开" } else { "关" };
        Some(Field {
            name: "搜索文字",
            sign: "\u{E721}",
            text: search.text.clone(),
            says: search.says.clone(),
            buttons: vec![
                own(&format!("区分大小写：{exact}"), "Aa", search.exact),
                own("上一个（Shift+F3）", "\u{E70E}", false),
                own("下一个（F3）", "\u{E70D}", false),
                own("关闭搜索（Esc）", "\u{E711}", false),
            ],
        })
    }

    fn written(&mut self, text: &str) -> Did {
        let Some(search) = &mut self.search else {
            return Did::Nothing;
        };
        let line = text.split(['\r', '\n']).next().unwrap_or_default();
        let mut rest = Characters(line);
        rest.by_ref().take(ASKED).for_each(drop);
        let is_over = !rest.0.is_empty();
        let line = &line[..line.len() - rest.0.len()];
        let did = if search.text == line {
            Did::Nothing
        } else {
            search.text = line.into();
            search.wants = None;
            self.look_for(true)
        };
        if is_over {
            return Did::Say("搜索文字最多 1,000 个字符，后面的没有采用".into());
        }
        did
    }

    fn find(&mut self, back: bool) -> Did {
        let here = self.here();
        let Some(search) = self
            .search
            .as_mut()
            .filter(|search| !search.text.is_empty())
        else {
            return self.open();
        };
        if search.job.is_some() {
            search.wants = Some(back);
            return Did::Nothing;
        }
        let found = &search.found;
        let Some(last) = found.len().checked_sub(1) else {
            return Did::Aloud(self.told());
        };
        let next = if back {
            // The last one that ends before it.
            let long = search.text.len();
            let count = (here.start + 1)
                .checked_sub(long)
                .map_or(0, |at| found.from(at));
            count.checked_sub(1)
        } else {
            Some(found.from(here.end)).filter(|n| *n <= last)
        };
        let n = next.unwrap_or(if back { last } else { 0 });
        if let Some(at) = found.get(n) {
            self.select(at, true);
        }
        self.count();
        match (next, back) {
            (Some(_), _) => Did::Aloud(self.told()),
            (None, false) => Did::Say(format!("已到结尾，从开头继续。{}", self.told())),
            (None, true) => Did::Say(format!("已到开头，从结尾继续。{}", self.told())),
        }
    }

    fn layer(&self) -> bool {
        self.search.is_some()
    }

    fn close_layer(&mut self) {
        // It was only selected to be seen.
        if self.now().is_some() {
            let at = self.here().start;
            self.pick(at, at);
        }
        self.search = None;
    }

    fn more(&mut self, content: &Content) {
        self.take(content);
    }

    fn moved(&mut self, motion: Motion) -> Did {
        let page = (self.drawn.get().1.floor() - 1.0).max(1.0);
        match motion {
            Motion::Left | Motion::Right if self.wraps => return Did::Nothing,
            Motion::Left => self.page().aside(-ASIDE),
            Motion::Right => self.page().aside(ASIDE),
            Motion::Up => self.page().by(-1.0),
            Motion::Down => self.page().by(1.0),
            Motion::PageUp => self.page().by(-page),
            Motion::PageDown => self.page().by(page),
            Motion::Home => self.page().start(),
            Motion::End => self.page().end(),
        }
        Did::Redraw
    }

    fn hand(&mut self, hand: Hand) -> Did {
        let (high, _) = self.drawn.get();
        match hand {
            Hand::Wheel {
                notches,
                ctrl: true,
                ..
            } => self.zoom(self.zoom + notches * STEP),
            Hand::Pinch { times, .. } => self.zoom(self.zoom * times),
            Hand::Wheel { notches, .. } => {
                self.page().by(-notches * NOTCH);
                Did::Redraw
            }
            Hand::Down(x, y) => {
                self.drag = Some((x, y));
                self.asks.push(Ask::From((x, y)));
                Did::Redraw
            }
            Hand::Move(x, y) if self.drag.is_some() => {
                self.drag = Some((x, y));
                let (w, h) = self.size.get();
                let is_out = !(0.0..h).contains(&y) || !self.wraps && !(0.0..w).contains(&x);
                self.pull = match self.pull {
                    _ if !is_out => None,
                    None => Some(Instant::now() + PULL),
                    pull => pull,
                };
                self.asks.push(Ask::To((x, y)));
                Did::Redraw
            }
            Hand::Up => {
                (self.drag, self.pull) = (None, None);
                Did::Nothing
            }
            Hand::Twice(x, y) => {
                self.asks.push(Ask::Word((x, y)));
                Did::Redraw
            }
            Hand::Pan(x, y) => {
                let size = SIZE * self.percent() / 100.0;
                let page = self.page();
                page.by(-y / high);
                page.aside(-x / size);
                Did::Redraw
            }
            Hand::Move(..) => Did::Nothing,
        }
    }

    fn scrolled(&mut self, by: f32) -> Did {
        let (high, _) = self.drawn.get();
        self.page().by(by / high);
        Did::Redraw
    }

    fn typed(&mut self, key: char, ctrl: bool) -> Did {
        match key {
            'A' if ctrl => self.all(),
            'C' if ctrl => self.copy(),
            'F' if ctrl => self.open(),
            '+' => self.zoom(self.percent() + STEP),
            '-' => self.zoom(self.percent() - STEP),
            '0' => self.zoom(100.0),
            _ => Did::Nothing,
        }
    }

    fn buttons(&self) -> Vec<Own> {
        let state = |what, on| format!("{what}：{}", if on { "开" } else { "关" });
        let (lines, wraps) = (state("行号", self.has_lines), state("自动换行", self.wraps));
        [
            (lines.as_str(), "\u{E8FD}", self.has_lines),
            (&wraps, "\u{E751}", self.wraps),
            ("缩小（-）", "\u{E71F}", false),
            ("放大（+）", "\u{E8A3}", false),
            ("原始大小（0）", "1:1", false),
            ("编码", "\u{E8C1}", false),
            ("搜索（Ctrl+F）", "\u{E721}", self.search.is_some()),
            ("复制（Ctrl+C）", "\u{E8C8}", false),
        ]
        .map(|(name, sign, on)| Own {
            name: name.into(),
            sign,
            on,
        })
        .into()
    }

    fn press(&mut self, button: usize) -> Did {
        match button {
            0 => {
                self.has_lines = !self.has_lines;
                Did::Like(LINES.into(), self.has_lines.into())
            }
            1 => {
                self.wraps = !self.wraps;
                Did::Like(WRAP.into(), self.wraps.into())
            }
            2 => self.typed('-', false),
            3 => self.typed('+', false),
            4 => self.typed('0', false),
            ENCODING => self.choose(),
            SEARCH => self.open(),
            COPY => self.copy(),
            EXACT => {
                if let Some(search) = &mut self.search {
                    search.exact = !search.exact;
                }
                self.look_for(true)
            }
            BEFORE => body::Body::find(self, true),
            NEXT => body::Body::find(self, false),
            CLOSE => {
                self.close_layer();
                Did::Redraw
            }
            _ => Did::Nothing,
        }
    }

    fn chose(&mut self, choice: usize) -> Did {
        let all = Encoding::all(self.source.system);
        let Some(encoding) = all.get(choice) else {
            return Did::Nothing;
        };
        self.source.encoding = Some(*encoding);
        self.read();
        if self.job.is_some() {
            self.is_asked = true;
            return Did::Nothing;
        }
        Did::Aloud(self.encoding())
    }

    fn line(&self) -> String {
        let (line, lines) = (self.page.borrow().top().line + 1, self.doc.lines());
        match lines {
            0 if self.coming || self.job.is_some() => return READING.into(),
            0 => return NOTHING.into(),
            _ => {}
        }
        let line = line.min(lines);
        let encoding = self.encoding();
        format!("第 {line} / {lines} 行 · {encoding} · {}%", self.percent())
    }

    fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        notes.extend(self.broken().map(String::from));
        if self.lang.is_some() && self.bytes > COLOURED {
            notes.push("文件太大，没有上色".into());
        }
        if let Some(search) = &self.search {
            if self.is_partly() {
                notes.push(ONLY_SHOWN.into());
            }
            if search.found.more {
                notes.push("找到的超过 100,000 个，只标出前面这些".into());
            }
        }
        notes
    }

    fn due(&self) -> Option<Instant> {
        let search = self.search.as_ref().and_then(|search| search.job.as_ref());
        let jobs = [
            self.job.as_ref().map(|job| job.due),
            search.map(|job| job.due),
        ];
        jobs.into_iter().chain([self.pull]).flatten().min()
    }

    fn tick(&mut self, now: Instant) -> Did {
        let all = [self.pulled(now), self.came(now), self.searched(now)];
        // One of them may be said.
        let says = |did: &Did| matches!(did, Did::Say(_) | Did::Aloud(_));
        let seen = all.iter().any(|did| *did != Did::Nothing);
        let said = all.into_iter().rev().find(says);
        said.unwrap_or(if seen { Did::Redraw } else { Did::Nothing })
    }

    fn keep(&self) -> Option<Box<dyn Any>> {
        Some(self.keep_as(None, false))
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use preview_window::body::Body as _;
    use preview_window::desk::Likings;
    use preview_window::look::{contrast, DARK, LIGHT};

    use super::*;

    fn content(parts: &[&[u8]], coming: bool) -> Content {
        Content {
            parts: parts.iter().map(|part| Arc::from(*part)).collect(),
            coming,
            ..Content::default()
        }
    }

    fn body(name: &str, content: &Content, kept: Option<&dyn Any>, again: bool) -> Body {
        let new = New {
            content,
            name: OsStr::new(name),
            likings: &Likings::default(),
            kept,
            again,
        };
        Body::new(&new, Encoding::BIG5)
    }

    fn finish(body: &mut Body) -> Did {
        let by = Instant::now() + Duration::from_secs(20);
        let mut did = Did::Nothing;
        while body.due().is_some() {
            assert!(Instant::now() < by);
            std::thread::sleep(Duration::from_millis(1));
            did = body.tick(Instant::now());
        }
        did
    }

    fn partial(shown: u64, total: u64) -> Option<safe_read::Partial> {
        Some(safe_read::Partial {
            shown,
            total: Some(total),
            unit: safe_read::Unit::Bytes,
            why: None,
        })
    }

    /// As in a window where a letter is 7 units wide and a row 20 high.
    fn measured(body: &mut Body, rows: f32) {
        let pen = crate::line::tests::Ruler::default();
        let doc = body.doc.clone();
        let on = On {
            doc: &doc,
            pen: &pen,
            room: crate::line::tests::room(body.wraps.then_some(10.0)),
            is_code: true,
            rows,
        };
        body.page.get_mut().settle(&on);
        for ask in std::mem::take(&mut body.asks) {
            body.answer(ask, &on, |(x, y)| (x / 14.0, y / 20.0));
            body.page.get_mut().settle(&on);
        }
        body.count();
    }

    fn picked(body: &Body) -> &str {
        body.doc
            .text(body.picked.map(Picked::range).unwrap_or_default())
    }

    fn looks_for(body: &mut Body, what: &str) -> Did {
        assert_eq!(body.typed('F', true), Did::Field);
        let mut did = body.written(what);
        if body.due().is_some() {
            did = finish(body);
        }
        measured(body, 10.0);
        did
    }

    fn found_says(body: &Body) -> String {
        body.field().unwrap().says
    }

    #[test]
    fn the_mouse_selects() {
        let mut body = body(
            "a.txt",
            &content(&[b"let some_name = 1;\r\nab\tcd\n"], false),
            None,
            false,
        );
        body.hand(Hand::Down(4.0 * 7.0, 5.0));
        body.hand(Hand::Move(8.0 * 7.0 + 3.0, 5.0));
        body.hand(Hand::Move(1.0 * 7.0, 25.0));
        measured(&mut body, 5.0);
        assert_eq!(picked(&body), "some_name = 1;\r\na");
        assert!(body.says().contains("选取了第 1 到 2 行"));
        // And back over where it began.
        body.hand(Hand::Move(1.0, 5.0));
        measured(&mut body, 5.0);
        assert_eq!(picked(&body), "let ");
        body.hand(Hand::Up);
        assert_eq!(body.hand(Hand::Move(99.0, 5.0)), Did::Nothing);
        body.hand(Hand::Twice(12.9 * 7.0, 5.0));
        measured(&mut body, 5.0);
        assert_eq!(picked(&body), "some_name");
        body.hand(Hand::Down(0.0, 5.0));
        measured(&mut body, 5.0);
        assert_eq!(picked(&body), "");
        assert!(body.says().contains("位置在第 1 行"));
    }

    #[test]
    fn it_moves_on_while_the_mouse_is_held_outside() {
        let mut body = body(
            "a.txt",
            &content(&["a\n".repeat(99).as_bytes()], false),
            None,
            false,
        );
        body.size.set((200.0, 100.0));
        measured(&mut body, 5.0);
        body.hand(Hand::Down(0.0, 5.0));
        body.hand(Hand::Move(0.0, 50.0));
        assert_eq!(body.due(), None);
        body.hand(Hand::Move(0.0, 160.0));
        for _ in 0..20 {
            let due = body.due().unwrap();
            assert_eq!(body.tick(due), Did::Redraw);
            measured(&mut body, 5.0);
        }
        assert!(body.page.borrow().top().line > 20);
        assert!(picked(&body).len() > 40);
        body.hand(Hand::Up);
        assert_eq!(body.due(), None);
    }

    #[test]
    fn keys_select_from_where_the_person_is() {
        let text = "ab\u{65}\u{301}\n".to_string() + &"line\n".repeat(50);
        let mut body = body("a.txt", &content(&[text.as_bytes()], false), None, false);
        let mut go = |motions: &[Motion]| {
            for motion in motions {
                body.stretch(*motion);
            }
            measured(&mut body, 5.0);
            picked(&body).to_string()
        };
        use Motion::*;
        assert_eq!(go(&[Right, Right, Right]), "abe\u{301}");
        assert_eq!(go(&[Right]), "abe\u{301}\n");
        assert_eq!(go(&[Left, Left]), "ab");
        assert_eq!(go(&[Down, Down]), "abe\u{301}\nline\nli");
        assert_eq!(go(&[Up, Up, Left, Left, Left]), "");
        assert_eq!(go(&[PageDown]), "abe\u{301}\nline\nline\nline\n");
        assert_eq!(go(&[End]).len(), text.len());
        assert_eq!(go(&[Home]), "");
        // From the first that is seen, if there is nothing else.
        body.picked = None;
        body.page().by(1.0);
        measured(&mut body, 5.0);
        body.stretch(Down);
        measured(&mut body, 5.0);
        assert_eq!(picked(&body), "line\n");
    }

    #[test]
    fn what_is_selected_is_copied_as_it_is() {
        let text = "a\tb\r\n\u{202E}👨‍👩‍👧\n";
        let mut one = body("a.txt", &content(&[text.as_bytes()], false), None, false);
        let nothing = Did::Say("没有选取文字，剪贴板没有改变".into());
        assert_eq!(one.press(COPY), nothing);
        assert_eq!(one.typed('C', false), Did::Nothing);
        one.typed('A', true);
        assert_eq!(
            one.typed('C', true),
            Did::Copy(text.into(), "已复制".into())
        );
        let mut partly = content(&[b"some words of a text\0and more"], false);
        partly.partial = partial(29, 99);
        let mut one = body("a.txt", &partly, None, false);
        assert_eq!(
            one.typed('A', true),
            Did::Say("已全选，只包含已显示的部分".into())
        );
        let Did::Copy(text, says) = one.press(COPY) else {
            panic!("a copy");
        };
        assert_eq!(text, "some words of a text\u{FFFD}and more");
        assert!(says.contains("只包含文件已显示的部分") && says.contains("NUL"));
        let long = "a".repeat(crate::doc::LONGEST + 1);
        let mut one = body("a.txt", &content(&[long.as_bytes()], false), None, false);
        one.typed('A', true);
        let Did::Copy(text, says) = one.typed('C', true) else {
            panic!("a copy");
        };
        assert_eq!(text.len(), crate::doc::LONGEST);
        assert!(says.contains("太长的行"));
    }

    #[test]
    fn it_is_searched_and_gone_through() {
        let text = "x\nFoo foo\n.*\nfOo\n";
        let mut body = body("a.txt", &content(&[text.as_bytes()], false), None, false);
        let did = looks_for(&mut body, "foo");
        assert_eq!(did, Did::Aloud("第 1 个，共 3 个，第 2 行：Foo foo".into()));
        assert_eq!((found_says(&body), picked(&body)), ("1 / 3".into(), "Foo"));
        body::Body::find(&mut body, false);
        body::Body::find(&mut body, false);
        assert_eq!((found_says(&body), picked(&body)), ("3 / 3".into(), "fOo"));
        let did = body.press(NEXT);
        assert!(
            matches!(&did, Did::Say(says) if says.starts_with("已到结尾，从开头继续。第 1 个")),
            "{did:?}"
        );
        let did = body.press(BEFORE);
        assert!(
            matches!(&did, Did::Say(says) if says.starts_with("已到开头，从结尾继续。第 3 个")),
            "{did:?}"
        );
        assert!(body.says().contains("搜索“foo”：3 / 3"));
        // It goes on from where it began, not from what was found last.
        body.written("fo");
        assert_eq!(found_says(&body), "1 / 3");
        body.press(EXACT);
        assert_eq!((found_says(&body), picked(&body)), ("1 / 1".into(), "fo"));
        assert!(body.field().unwrap().buttons[0].on);
        body.written(".*");
        assert_eq!(found_says(&body), "1 / 1");
        assert_eq!(body.written("o."), Did::Aloud("找不到“o.”".into()));
        assert_eq!(found_says(&body), "找不到");
        body.written("");
        assert_eq!(found_says(&body), "");
        // Another selection is somewhere between two of them.
        body.press(EXACT);
        body.written("foo");
        body.go(6..7, Go::Select);
        assert_eq!(found_says(&body), "3 个");
        body.press(NEXT);
        assert_eq!(found_says(&body), "3 / 3");
        assert!(body.layer());
        body.close_layer();
        assert!(!body.layer() && body.field().is_none());
        assert_eq!(
            body.picked,
            Some(Picked {
                anchor: 13,
                caret: 13
            })
        );
        // F3 opens it, and what was looked for is not kept.
        assert_eq!(body::Body::find(&mut body, false), Did::Field);
        assert_eq!(body.field().unwrap().text, "");
    }

    #[test]
    fn what_is_looked_for_is_one_line_of_1_000_characters() {
        let mut body = body(
            "a.txt",
            &content(&["é".repeat(1_001).as_bytes()], false),
            None,
            false,
        );
        looks_for(&mut body, "é\r\nb");
        assert_eq!(
            (body.field().unwrap().text.as_str(), found_says(&body)),
            ("é", "1 / 1001".into())
        );
        let did = body.written(&"é".repeat(1_001));
        assert!(matches!(did, Did::Say(says) if says.contains("1,000")));
        assert_eq!(body.field().unwrap().text, "é".repeat(1_000));
        assert_eq!(found_says(&body), "1 / 1");
        // What it is given back changes nothing.
        assert_eq!(body.written(&"é".repeat(1_000)), Did::Nothing);
    }

    #[test]
    fn a_large_text_is_searched_beside() {
        let text = "ab\n".repeat(crate::find::MOST + 1);
        let mut body = body("a.txt", &content(&[text.as_bytes()], false), None, false);
        finish(&mut body);
        body.typed('F', true);
        body.written("a");
        // Enter before anything is found, and another letter.
        assert_eq!(body::Body::find(&mut body, false), Did::Nothing);
        let did = finish(&mut body);
        assert!(
            matches!(&did, Did::Aloud(says) if says.starts_with("第 2 个，共 100000 个以上")),
            "{did:?}"
        );
        assert_eq!(found_says(&body), "2 / 100000+");
        assert!(body.notes().iter().any(|note| note.contains("100,000")));
        body.written("ab");
        body.written("abc");
        assert_eq!(finish(&mut body), Did::Aloud("找不到“abc”".into()));
        body.written("a");
        body.close_layer();
        assert_eq!(
            (body.due(), body.tick(Instant::now())),
            (None, Did::Nothing)
        );
    }

    #[test]
    fn what_is_selected_stays_while_more_comes() {
        let mut all = content(&[b"foo bar\n"], true);
        let mut body = body("a.txt", &all, None, false);
        looks_for(&mut body, "bar");
        assert_eq!(found_says(&body), "1 / 1");
        all.parts.push(Arc::from(&b"bar\n"[..]));
        body.more(&all);
        assert_eq!((found_says(&body), picked(&body)), ("1 / 2".into(), "bar"));
        assert!(body.notes().is_empty(), "the rest is still to come");
        all.coming = false;
        all.partial = partial(12, 99);
        body.more(&all);
        assert_eq!(body.notes(), [ONLY_SHOWN]);
        assert!(body.told().ends_with(ONLY_SHOWN));
        // In another encoding it is another text.
        body.chose(1);
        assert_eq!((found_says(&body), body.picked), ("找不到".into(), None));
    }

    #[test]
    fn a_character_that_goes_on_is_selected_as_a_whole() {
        for (first, next, whole) in [("abe", "\u{301}f\n", "e\u{301}"), ("ab\r", "\nf\n", "\r\n")] {
            let mut all = content(&[first.as_bytes()], true);
            let mut empty = body("a.txt", &all, None, false);
            empty.pick(3, 3);
            let mut body = body("a.txt", &all, None, false);
            body.pick(2, 3);
            all.parts.push(Arc::from(next.as_bytes()));
            body.more(&all);
            assert_eq!(picked(&body), whole);
            empty.more(&all);
            assert_eq!(empty.picked.map(|at| (at.anchor, at.caret)), Some((2, 2)));
            // Nothing stays nothing, and a part of it is all of it.
            body.go(3..3, Go::Select);
            assert_eq!(body.picked.map(|at| (at.anchor, at.caret)), Some((2, 2)));
            body.go(2..3, Go::Select);
            assert_eq!(picked(&body), whole);
            body.pick(3, 2);
            body.more(&content(&[first.as_bytes(), next.as_bytes()], false));
            assert_eq!(picked(&body), whole);
        }
    }

    #[test]
    fn what_was_found_before_is_not_of_what_is_looked_for_now() {
        let text = "ab\n".repeat(AT_ONCE);
        let mut body = body("a.txt", &content(&[text.as_bytes()], false), None, false);
        finish(&mut body);
        looks_for(&mut body, "a");
        assert_eq!(found_says(&body), "1 / 65536");
        body.written("zz");
        assert_eq!(
            (found_says(&body).as_str(), body.told().as_str()),
            (SEARCHING, SEARCHING)
        );
        measured(&mut body, 5.0);
        assert_eq!(found_says(&body), SEARCHING);
        assert!(body
            .marks(&(0..9), &LIGHT)
            .iter()
            .all(|mark| mark.edge.is_none()));
        finish(&mut body);
        assert_eq!(found_says(&body), "找不到");
        body.written("b");
        finish(&mut body);
        body.typed('A', true);
        assert_eq!(found_says(&body), "65536 个");
    }

    /// Whatever the person does right after another encoding was chosen, no place of the text before is used.
    #[test]
    fn places_of_another_text_are_nowhere_in_this_one() {
        let text = b"ab \xA4\xA4\xA4\xE5 \xA4\xE5\r\n".repeat(AT_ONCE / 8);
        let mut body = body("a.txt", &content(&[&text], false), None, false);
        finish(&mut body);
        body.stretch(Motion::End);
        looks_for(&mut body, "文");
        body.press(BEFORE);
        for encoding in [4, 0, 1, 3] {
            body.chose(encoding);
            while body.job.is_some() {
                std::thread::sleep(Duration::from_millis(1));
                body.tick(Instant::now());
            }
            // It is not looked through yet.
            body::Body::find(&mut body, true);
            body.typed('C', true);
            body.go(1_001..2_003, Go::Select);
            body.typed('C', true);
            finish(&mut body);
            measured(&mut body, 5.0);
            body.stretch(Motion::Right);
            measured(&mut body, 5.0);
            body.typed('C', true);
            body.says();
            body.told();
        }
        assert_eq!(found_says(&body), "16384 个");
    }

    #[test]
    fn what_is_marked_does_not_overlap() {
        let mut body = body("a.txt", &content(&[b"abcabcabc"], false), None, false);
        looks_for(&mut body, "abc");
        let marks = |body: &Body, look| -> Vec<_> {
            let marks = body.marks(&(0..9), look).into_iter();
            marks.map(|mark| (mark.at, mark.back)).collect()
        };
        let (on, back) = (Some(LIGHT.on), found(&LIGHT).0);
        assert_eq!(
            marks(&body, &LIGHT),
            [(0..3, on), (3..6, back), (6..9, back)]
        );
        body.go(4..8, Go::Select);
        let all = [(0..3, back), (3..4, back), (4..8, on), (8..9, back)];
        assert_eq!(marks(&body, &LIGHT), all);
        body.go(5..5, Go::Select);
        assert_eq!(marks(&body, &LIGHT).len(), 3);
        for look in [LIGHT, DARK] {
            let (back, text, edge) = found(&look);
            assert!(contrast(back.unwrap(), text) >= 4.5);
            assert!(contrast(look.on, look.on_on) >= 4.5);
            assert!(contrast(edge, look.back) >= 3.0);
        }
    }

    #[test]
    fn every_colour_can_be_read() {
        let all = [
            Class::Word,
            Class::Text,
            Class::Note,
            Class::Number,
            Class::Name,
            Class::Gone,
        ];
        for class in all {
            for look in [LIGHT, DARK] {
                let is = contrast(colour(class, look.dark), look.back);
                assert!(is >= 4.5, "{class:?} {is:.2}");
            }
        }
    }

    #[test]
    fn it_goes_from_60_to_400_in_steps() {
        let mut body = body("a.txt", &content(&[b"a"], false), None, false);
        assert_eq!(body.typed('+', false), Did::Aloud("120%".into()));
        assert_eq!(body.typed('0', true), Did::Aloud("100%".into()));
        assert_eq!(body.typed('0', true), Did::Nothing);
        for (key, times, end) in [('+', 15, "400%"), ('-', 17, "60%")] {
            for n in 1..=times {
                let did = body.typed(key, false);
                assert!(n < times || did == Did::Aloud(end.into()), "{did:?}");
            }
            assert_eq!(body.typed(key, false), Did::Nothing);
        }
        let at = (0.0, 0.0);
        let wheel = |notches| Hand::Wheel {
            at,
            notches,
            ctrl: true,
        };
        assert_eq!(body.hand(wheel(1.0)), Did::Aloud("80%".into()));
        // A touchpad says it in small pieces.
        let mut said = Vec::new();
        for _ in 0..20 {
            said.push(body.hand(wheel(0.1)));
        }
        said.retain(|did| *did != Did::Nothing);
        assert_eq!(said, ["100%", "120%"].map(|p| Did::Aloud(p.into())));
        let times = 2.0;
        assert_eq!(
            body.hand(Hand::Pinch { at, times }),
            Did::Aloud("240%".into())
        );
    }

    #[test]
    fn what_is_kept_is_for_the_same_file() {
        let text = "line\n".repeat(2_000);
        let text = content(&[text.as_bytes()], false);
        let mut one = body("a.rs", &text, None, false);
        one.typed('+', false);
        one.chose(3);
        assert_eq!(one.encoding(), "Big5");
        one.wanted = Some(Place { line: 1_500, at: 0 });
        let kept = one.keep().unwrap();
        let again = body("a.rs", &text, Some(&*kept), true);
        assert_eq!((again.encoding(), again.percent()), ("Big5".into(), 120.0));
        assert_eq!(again.wanted, None, "it is there");
        // The first part of it does not have the line yet.
        let first = content(&[b"line\n"], true);
        let mut slow = body("a.rs", &first, Some(&*kept), true);
        assert_eq!(slow.wanted.map(|p| p.line), Some(1_500));
        slow.more(&content(&[b"line\n"], false));
        assert_eq!(slow.wanted, None, "it never will be");
        let other = body("b.rs", &text, Some(&*kept), false);
        assert_eq!((other.encoding(), other.percent()), ("UTF-8".into(), 120.0));
        assert_eq!(other.wanted, None);
    }

    #[test]
    fn a_large_text_is_read_beside_and_the_last_wish_counts() {
        let part = b"\xA4\xA4\xA4\xE5\r\n".repeat(20_000);
        let mut all = content(&[&part[..60_000]], true);
        let mut body = body("a.txt", &all, None, false);
        assert_eq!((body.due(), body.doc.lines()), (None, 10_000));
        all.parts.push(Arc::from(&part[60_000..]));
        body.more(&all);
        all.coming = false;
        body.more(&all);
        body.chose(0);
        body.chose(4);
        assert_eq!(finish(&mut body), Did::Aloud("GB18030".into()));
        assert_eq!((body.doc.lines(), body.doc.broken), (20_000, false));
        body.chose(0);
        finish(&mut body);
        assert_eq!(body.notes().len(), 1);
        assert_eq!(body.line(), "第 1 / 20000 行 · UTF-8 · 100%");
    }

    #[test]
    fn what_is_too_large_to_be_coloured_is_said_to_be() {
        let mut text = b"1 ".repeat(COLOURED / 2);
        let notes = |name: &str, text: &[u8]| {
            let mut body = body(name, &content(&[text], false), None, false);
            finish(&mut body);
            (body.notes().len(), body.doc.spans(&(0..9)).len())
        };
        assert_eq!(notes("a.JSON", &text), (0, 5));
        text.push(b' ');
        assert_eq!(notes("a.json", &text), (1, 0));
        assert_eq!(notes("a.txt", &text), (0, 0));
    }

    #[test]
    fn nothing_is_not_counted() {
        let none = body("a.txt", &content(&[], true), None, false);
        assert_eq!((none.says(), none.line()), (READING.into(), READING.into()));
        let none = body("a.txt", &content(&[b"\xFE\xFF"], false), None, false);
        assert_eq!((none.says(), none.line()), (NOTHING.into(), NOTHING.into()));
        let one = body("a.txt", &content(&[b"a"], true), None, false);
        assert!(one.says().starts_with("第 1 行起，共 1 行，还在读取。"));
    }

    #[test]
    fn the_person_is_asked_which_encoding() {
        let mut body = body("a.txt", &content(&[b"a"], false), None, false);
        let Did::Menu(menu) = body.press(ENCODING) else {
            panic!("a menu");
        };
        assert_eq!((menu.now, menu.choices.len()), (Some(0), 8));
        assert_eq!(body.buttons()[menu.button].name, "编码");
        assert_eq!(body.chose(99), Did::Nothing);
        assert_eq!(body.press(1), Did::Like(WRAP.into(), 0));
        assert!(!body.buttons()[1].on);
    }
}
