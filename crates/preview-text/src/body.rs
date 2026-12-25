//! A text as it is seen in a window.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use preview_window::body::{self, Area, Did, Hand, Menu, Motion, New, Own};
use preview_window::look::{Color, Look};
use preview_window::{Cluster, Code, Painter, Rows};
use safe_read::Content;

use crate::doc::{Doc, Source, COLOURED};
use crate::encoding::Encoding;
use crate::lex::{Class, Lang, Span};
use crate::line::{Line, Pen, Room, Row};
use crate::page::{On, Page, Place};

/// Of the letters at 100 %, in units.
const SIZE: f32 = 14.0;
/// From one row to the next, in sizes of the letters.
const HIGH: f32 = 1.4;
/// Around the text.
const EDGE: f32 = 12.0;
const ABOVE: f32 = 6.0;
/// The numbers of the lines are only there if there is so much room beside them, in sizes of the letters.
const LEAST: f32 = 6.0;
/// The person makes it larger or smaller by so much, in percent.
const STEP: f32 = 20.0;
const SMALLEST: f32 = 60.0;
const LARGEST: f32 = 400.0;
/// For one notch of the wheel.
const NOTCH: f32 = 3.0;
/// So far a key goes to the side, in sizes of the letters.
const ASIDE: f32 = 4.0;
/// So many characters are drawn at a time.
const DRAWN: usize = 200;
/// So much is read at once. More would keep the window waiting.
const AT_ONCE: usize = 64 << 10;
const SOON: Duration = Duration::from_millis(15);

const LINES: &str = "text.lines";
const WRAP: &str = "text.wrap";

const ENCODING: usize = 5;

const READING: &str = "正在读取…";
const NOTHING: &str = "没有文字";

/// What the languages have: on what [`preview_window::look::LIGHT`] has behind it, and on that of the dark one.
fn colour(class: Class, is_dark: bool) -> Color {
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

pub struct Body {
    lang: Option<Lang>,
    source: Source,
    coming: bool,
    /// How much of the file there is by now.
    bytes: usize,
    doc: Arc<Doc>,
    job: Option<Job>,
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
    rows: RefCell<Vec<(String, Area)>>,
}

/// What the next body is told.
struct Kept {
    zoom: f32,
    place: Place,
    left: f32,
    encoding: Option<Encoding>,
}

/// Reads the text beside this thread.
struct Job {
    stop: Arc<AtomicBool>,
    done: Receiver<Doc>,
    due: Instant,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Job {
    fn new(source: Source) -> Job {
        let stop = Arc::new(AtomicBool::new(false));
        let (give, done) = channel();
        let stopped = stop.clone();
        std::thread::spawn(move || {
            if let Some(doc) = source.read(&stopped) {
                let _ = give.send(doc);
            }
        });
        Job {
            stop,
            done,
            due: Instant::now() + SOON,
        }
    }
}

/// What a window makes of a text.
pub fn make(new: &New) -> Box<dyn body::Body> {
    Box::new(Body::new(new, Encoding::of_system()))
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
            rows: RefCell::default(),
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
            self.job = Some(Job::new(self.source.clone()));
        }
    }

    fn set(&mut self, doc: Doc) {
        self.doc = Arc::new(doc);
        self.page.get_mut().forget();
        self.settle();
    }

    /// Goes back to where it was, once that is there, or will never be.
    fn settle(&mut self) {
        let is_all = !self.coming && self.job.is_none();
        let is_there = |place: &mut Place| place.line < self.doc.lines() || is_all;
        if let Some(place) = self.wanted.take_if(is_there) {
            self.page.get_mut().go(place);
        }
    }

    fn percent(&self) -> f32 {
        (self.zoom / STEP).round() * STEP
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

    fn encoding(&self) -> String {
        let name = self.doc.encoding.map_or("", Encoding::name);
        let guessed = if self.doc.guessed { "（推测）" } else { "" };
        format!("{name}{guessed}")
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

/// Windows measures, in units of the letters' size.
struct Ink<'a> {
    to: &'a Painter<'a>,
    size: f32,
    high: f32,
}

impl Ink<'_> {
    fn code<'t>(&self, text: &'t str) -> Code<'t> {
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
    fn cells(&self, line: &Line, cells: &Range<usize>, at: (f32, f32), end: f32, look: &Paint) {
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
                let colours = look.colours(line, shown);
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
struct Paint<'a> {
    doc: &'a Doc,
    look: &'a Look,
}

impl Paint<'_> {
    /// From the first of the cells on.
    fn colours(&self, line: &Line, cells: Range<usize>) -> Vec<(Range<usize>, Color)> {
        let spans: &[Span] = if self.look.contrast {
            &[]
        } else {
            self.doc.spans(&line.range)
        };
        let from = line.places(&cells).start;
        let dark = self.look.dark;
        let of = |class| colour(class, dark);
        let mut colours = line.colours(cells, spans, of, self.look.quiet);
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
        let size = SIZE * self.percent() / 100.0;
        let high = dots(size * HIGH);
        let ink = Ink { to, size, high };
        let digit = ink.clusters("0").first().map_or(0.5, |c| c.wide);
        // Not another width with every hundred lines that come.
        let digits = self.doc.lines().max(100).ilog10() + 1;
        let numbers = EDGE + digits as f32 * digit * size;
        let left = numbers + EDGE;
        let has_lines = self.has_lines && area.w - left - EDGE >= LEAST * size;
        let left = if has_lines { dots(left) } else { EDGE };
        let room = (area.w - left - EDGE).max(1.0) / size;
        let on = On {
            doc: &self.doc,
            pen: &ink,
            room: Room {
                wide: self.wraps.then_some(room),
                digit,
                seen: room,
                size: (size, high),
            },
            is_code: self.lang.is_some_and(|lang| lang != Lang::Markdown),
            rows: ((area.h - 2.0 * ABOVE) / high).max(1.0),
        };
        self.drawn.set((high, on.rows));
        let mut page = self.page.borrow_mut();
        page.settle(&on);
        let seen = std::mem::take(&mut page.seen);
        let x = left - page.left * size;
        let paint = Paint {
            doc: &self.doc,
            look,
        };
        let mut rows = Vec::with_capacity(seen.len());
        let mut last = None;
        for row in &seen {
            let y = area.y + ABOVE + dots(row.y * high);
            let line = page.line(&on, row.line);
            let is_first = last.replace(row.line) != Some(row.line);
            match &row.row {
                Row::Cells(cells) => ink.cells(line, cells, (x, y), area.w, &paint),
                Row::Of(n) => {
                    // All of it is drawn with the first of its rows that is seen.
                    if let Some(laid) = line.laid.as_ref().filter(|_| is_first) {
                        let colours = paint.colours(line, 0..line.cells.len());
                        let at = (x, y - *n as f32 * high);
                        to.laid(laid, &line.shown, at, &colours);
                    }
                }
                Row::Left(_) => {
                    let says = line.says(&row.row);
                    let all = [(0..says.len(), look.quiet)];
                    to.code(&ink.code(&says), (left, y), &all);
                }
            }
            let place = Area {
                x: left,
                y,
                w: (area.w - left).max(0.0),
                h: high,
            };
            rows.push((line.says(&row.row), place));
        }
        if has_lines {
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
        *self.rows.borrow_mut() = rows;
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
        format!("{says}。编码 {}。{}%", self.encoding(), self.percent())
    }

    fn rows(&self) -> Vec<(String, Area)> {
        self.rows.borrow().clone()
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
            Hand::Pan(x, y) => {
                let size = SIZE * self.percent() / 100.0;
                let page = self.page();
                page.by(-y / high);
                page.aside(-x / size);
                Did::Redraw
            }
            _ => Did::Nothing,
        }
    }

    fn scrolled(&mut self, by: f32) -> Did {
        let (high, _) = self.drawn.get();
        self.page().by(by / high);
        Did::Redraw
    }

    fn typed(&mut self, key: char, _ctrl: bool) -> Did {
        match key {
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
        if self.doc.broken {
            notes.push("有部分文字无法用这种编码解读，显示为 \u{FFFD}".into());
        }
        if self.lang.is_some() && self.bytes > COLOURED {
            notes.push("文件太大，没有上色".into());
        }
        notes
    }

    fn due(&self) -> Option<Instant> {
        self.job.as_ref().map(|job| job.due)
    }

    fn tick(&mut self, now: Instant) -> Did {
        let Some(job) = &mut self.job else {
            return Did::Nothing;
        };
        let doc = match job.done.try_recv() {
            Err(TryRecvError::Empty) => {
                job.due = now + SOON;
                return Did::Nothing;
            }
            Ok(doc) => Some(doc),
            Err(TryRecvError::Disconnected) => None,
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

    fn keep(&self) -> Option<Box<dyn Any>> {
        let page = self.page.borrow();
        Some(Box::new(Kept {
            zoom: self.zoom,
            place: self.wanted.unwrap_or(page.top()),
            left: page.left,
            encoding: self.source.encoding,
        }))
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
