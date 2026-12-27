//! A picture as it is seen in a window: any part of it at any size.
//!
//! While a large picture moves each dot is only the nearest one there is. Once it stands still it is made clear.
//! Keep at most one expensive, single-piece result across the windows for redraws such as a change of focus.

use std::cell::Cell;
use std::ops::Range;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use preview_window::body::{self, Area, Did, Hand, Motion, Own};
use preview_window::{Painter, Style};
use safe_read::Content;

use crate::copy::{Came, Copier, Copying};
use crate::held::Held;
use crate::zoom::Zoom;

/// So long after the last change it stands still.
const STILL: Duration = Duration::from_millis(100);
/// Fewer dots than this are drawn clear at once.
const FEW: f64 = 4e6;
/// So many bytes are drawn at a time.
const PIECE: usize = 4 << 20;
/// Behind what can be seen through: both can be told from black and from white, three times as light or as dark at least.
pub const BACK: [u8; 2] = [0x5C, 0x94];
/// How large a square of that is, in units.
const SQUARE: f32 = 8.0;

const BUTTONS: [(&str, &str); 5] = [
    ("缩小（-）", "\u{E71F}"),
    ("放大（+）", "\u{E8A3}"),
    ("适应窗口（0）", "\u{E9A6}"),
    ("原始大小（1）", "1:1"),
    ("复制图片（Ctrl+C）", "\u{E8B9}"),
];

pub struct Body {
    /// None if what came is no picture.
    held: Option<Held>,
    /// How many of the parts were looked at.
    parts: usize,
    coming: bool,
    partial: bool,
    snapshot: Rc<Cell<Option<Snapshot>>>,
    /// What the window is like is known only when it is drawn.
    zoom: Cell<Zoom>,
    scale: Cell<f32>,
    /// As it was drawn last, and whether that was only nearly right.
    drawn: Cell<Option<Drawn>>,
    rough: Cell<bool>,
    /// When it changed, until it stands still.
    changed: Cell<Option<Instant>>,
    /// It is to be clear like this.
    clear: Option<Drawn>,
    /// Which size was read aloud last.
    told: Cell<Option<f64>>,
    /// Where the mouse holds it.
    holds: Option<(f32, f32)>,
    copier: Rc<Copier>,
    copying: Option<Copying>,
}

/// Where it is seen and how many rows there are.
type Drawn = (Zoom, u32);

struct Snapshot {
    view: Drawn,
    square: u32,
    dots: Vec<u8>,
}

impl Body {
    pub fn new(content: &Content, copier: Rc<Copier>) -> Body {
        let held = content.parts.first().and_then(Held::new);
        let zoom = Zoom::new(held.as_ref().map_or((1, 1), Held::size));
        let mut body = Body {
            held,
            parts: 1,
            coming: true,
            partial: false,
            snapshot: Rc::default(),
            zoom: Cell::new(zoom),
            scale: Cell::new(1.0),
            drawn: Cell::default(),
            rough: Cell::default(),
            changed: Cell::default(),
            clear: None,
            told: Cell::default(),
            holds: None,
            copier,
            copying: None,
        };
        body.take(content);
        body
    }

    fn take(&mut self, content: &Content) {
        if content.coming || content.partial.is_some() || content.parts.len() != self.parts {
            self.snapshot.take();
        }
        self.partial = content.partial.is_some();
        if let Some(held) = &mut self.held {
            // Whatever does not go on where the last one ended is not shown.
            let rest = content.parts.iter().skip(self.parts);
            rest.take_while(|part| held.add(part)).count();
        }
        self.parts = self.parts.max(content.parts.len());
        self.coming = content.coming;
    }

    /// Has another part or size of it be seen, from dots of the screen.
    fn seen(&mut self, how: impl FnOnce(&mut Zoom) -> bool) -> Did {
        let mut zoom = self.zoom.get();
        // Before it was drawn nobody saw what they did it to.
        if self.drawn.get().is_none() || !how(&mut zoom) {
            return Did::Nothing;
        }
        self.zoom.set(zoom);
        self.snapshot.take();
        Did::Redraw
    }

    fn at(&self, (x, y): (f32, f32)) -> (f64, f64) {
        let scale = self.scale.get();
        ((x * scale).into(), (y * scale).into())
    }

    fn copy(&mut self) -> Did {
        let Some(held) = &self.held else {
            return Did::Nothing;
        };
        if self.coming {
            return Did::Say("图片还没有读完，请稍后再复制".into());
        }
        if self.copying.is_none() {
            self.copying = Some(self.copier.copy(held.clone()));
        }
        Did::Nothing
    }

    fn percent(&self) -> Option<String> {
        self.drawn.get().map(|(zoom, _)| zoom.percent())
    }

    fn paint(
        &self,
        held: &Held,
        area: Area,
        scale: f32,
        mut put: impl FnMut((i32, i32), u32, &[u8]),
    ) {
        let dots = |n: f32| (n * scale).round().max(1.0) as u32;
        let room = (dots(area.w), dots(area.h));
        let mut zoom = self.zoom.get();
        zoom.set_room(room);
        self.zoom.set(zoom);
        self.scale.set(scale);
        let now = (zoom, held.rows());
        if self.drawn.replace(Some(now)) != Some(now) {
            self.changed.set(Some(Instant::now()));
        }
        if self.told.get().is_none() {
            self.told.set(Some(zoom.scale()));
        }

        let (whole, corner) = (zoom.whole(), zoom.corner());
        let mut there = (0..whole.0, 0..whole.1);
        if self.coming {
            // Where nothing is yet there is nothing to be seen, and not something to be seen through.
            there = held.there(whole);
        }
        let columns = seen(there.0, corner.0, room.0);
        let rows = seen(there.1, corner.1, room.1);
        // So many of its own dots are looked at to have it clear.
        let own = held.held();
        let by = |own: u32, whole: u32| (f64::from(own) / f64::from(whole)).max(1.0);
        let each = by(own.0, whole.0) * by(own.1, whole.1);
        let is_few = columns.len() as f64 * rows.len() as f64 * each <= FEW;
        let expensive = !is_few && whole != own;
        let is_clear = !expensive || self.clear == Some(now);
        self.rough.set(!is_clear);
        let previous = self.snapshot.take();
        if columns.is_empty() || rows.is_empty() {
            return;
        }
        let square = dots(SQUARE);
        let most = (PIECE / 4 / columns.len()).max(1);
        // Only the clear pass that needed the still timer, and only if it fits in one piece.
        let keep = expensive
            && is_clear
            && !self.coming
            && !self.partial
            && held.has_all()
            && rows.len() <= PIECE / 4 / columns.len();
        if let Some(saved) = previous.filter(|s| keep && s.view == now && s.square == square) {
            let at = (on(corner.0, columns.start), on(corner.1, rows.start));
            put(at, columns.len() as u32, &saved.dots);
            self.remember(saved);
            return;
        }
        let mut made = vec![0; columns.len() * most.min(rows.len()) * 4];
        for y in rows.clone().step_by(most) {
            let some = y..rows.end.min(y + most as u32);
            let made = &mut made[..columns.len() * some.len() * 4];
            held.draw_shown(whole, (columns.clone(), some), !is_clear, made);
            let at = (on(corner.0, columns.start), on(corner.1, y));
            back(made, columns.len(), (at.0 as u32, at.1 as u32), square);
            put(at, columns.len() as u32, made);
        }
        if keep {
            self.remember(Snapshot {
                view: now,
                square,
                dots: made,
            });
        }
    }

    fn remember(&self, saved: Snapshot) {
        // All the preview windows live on one thread. Only the body owns its dots, so closing it frees them.
        thread_local! {
            static LAST: Cell<Weak<Cell<Option<Snapshot>>>> = const { Cell::new(Weak::new()) };
        }
        if let Some(other) = LAST.replace(Rc::downgrade(&self.snapshot)).upgrade() {
            other.take();
        }
        self.snapshot.set(Some(saved));
    }
}

impl body::Body for Body {
    fn natural(&self) -> Option<(u32, u32)> {
        self.held.as_ref().map(Held::size)
    }

    fn draw(&self, to: &Painter, area: Area) {
        let Some(held) = &self.held else {
            let line = Area {
                y: (area.h / 2.0 - 10.0).max(0.0),
                ..area
            };
            return to.text(NONE, Style::Plain, line);
        };
        self.paint(held, area, to.scale(), |at, width, dots| {
            to.dots(at, width, dots)
        });
    }

    fn says(&self) -> String {
        let Some(held) = &self.held else {
            return NONE.into();
        };
        let ((w, h), format) = (held.size(), held.sheet.format.name());
        let says = format!("图片。宽 {w}、高 {h} 像素。{format}");
        match self.percent() {
            Some(percent) => format!("{says}。比例 {percent}"),
            None => says,
        }
    }

    fn line(&self) -> String {
        let Some(held) = &self.held else {
            return String::new();
        };
        let ((w, h), format) = (held.size(), held.sheet.format.name());
        let says = format!("{w} × {h} · {format}");
        match self.percent() {
            Some(percent) => format!("{says} · {percent}"),
            None => says,
        }
    }

    fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        let Some(held) = &self.held else {
            return notes;
        };
        let sheet = &held.sheet;
        if held.is_less() {
            notes.push("图片太大，显示的是缩小版，细节已简化".into());
        }
        if sheet.moves {
            notes.push("没有播放动画，显示的是第一张".into());
        }
        if sheet.count > 1 {
            notes.push(format!(
                "文件里共 {} 张图片，这是第 {} 张",
                sheet.count, sheet.which
            ));
        }
        notes
    }

    fn more(&mut self, content: &Content) {
        self.take(content);
    }

    fn moved(&mut self, motion: Motion) -> Did {
        let (x, y) = match motion {
            Motion::Up => (0, -1),
            Motion::Down => (0, 1),
            Motion::Left => (-1, 0),
            Motion::Right => (1, 0),
            _ => return Did::Nothing,
        };
        self.seen(|zoom| zoom.go(x, y))
    }

    fn hand(&mut self, hand: Hand) -> Did {
        match hand {
            Hand::Down(x, y) => {
                self.holds = Some((x, y));
                Did::Nothing
            }
            Hand::Move(x, y) => {
                let Some(from) = self.holds.replace((x, y)) else {
                    return Did::Nothing;
                };
                let by = self.at((x - from.0, y - from.1));
                self.seen(|zoom| zoom.drag(by))
            }
            Hand::Up => {
                self.holds = None;
                Did::Nothing
            }
            Hand::Pan(x, y) => {
                let by = self.at((x, y));
                self.seen(|zoom| zoom.drag(by))
            }
            Hand::Twice(x, y) => {
                let at = self.at((x, y));
                self.seen(|zoom| zoom.turn(at))
            }
            Hand::Wheel { at, notches, .. } => {
                let at = self.at(at);
                self.seen(|zoom| zoom.step(notches.into(), Some(at)))
            }
            Hand::Pinch { at, times } => {
                let at = self.at(at);
                self.seen(|zoom| zoom.by(times.into(), at))
            }
        }
    }

    fn typed(&mut self, key: char, ctrl: bool) -> Did {
        match key {
            '-' => self.press(0),
            '+' => self.press(1),
            '0' => self.press(2),
            '1' => self.press(3),
            'C' if ctrl => self.press(4),
            _ => Did::Nothing,
        }
    }

    fn buttons(&self) -> Vec<Own> {
        if self.held.is_none() {
            return Vec::new();
        }
        let own = |(name, sign): (&str, _)| Own {
            name: name.into(),
            sign,
            on: false,
        };
        BUTTONS.map(own).into()
    }

    fn press(&mut self, button: usize) -> Did {
        match button {
            0 => self.seen(|zoom| zoom.step(-1.0, None)),
            1 => self.seen(|zoom| zoom.step(1.0, None)),
            2 => self.seen(|zoom| {
                let was = *zoom;
                zoom.fit();
                *zoom != was
            }),
            3 => self.seen(|zoom| zoom.set(1.0, None)),
            4 => self.copy(),
            _ => Did::Nothing,
        }
    }

    fn due(&self) -> Option<Instant> {
        let still = self.changed.get().map(|at| at + STILL);
        let copied = self.copying.as_ref().map(Copying::due);
        still.into_iter().chain(copied).min()
    }

    fn tick(&mut self, now: Instant) -> Did {
        if let Some(came) = self.copying.as_mut().and_then(|c| c.came(now)) {
            self.copying = None;
            return Did::Say(match came {
                Came::Whole => "已复制图片".into(),
                Came::Smaller(w, h) => format!("已复制图片，缩小为 {w} × {h} 像素"),
                Came::Busy => "没有复制成功：剪贴板正被其他程序使用".into(),
                Came::Failed => "没有复制成功".into(),
            });
        }
        if self.changed.get().is_none_or(|at| now < at + STILL) {
            return Did::Nothing;
        }
        self.changed.set(None);
        self.clear = self.drawn.get();
        let scale = self.zoom.get().scale();
        if self.told.replace(Some(scale)) != Some(scale) {
            return Did::Aloud(self.percent().unwrap_or_default());
        }
        if self.rough.get() {
            Did::Redraw
        } else {
            Did::Nothing
        }
    }
}

const NONE: &str = "无法显示这张图片";

/// What of `there` is seen in a room this wide, when the first of all is at `corner`.
fn seen(there: Range<u32>, corner: i32, room: u32) -> Range<u32> {
    let inside = |n: i64| n.clamp(there.start.into(), there.end.into()) as u32;
    let from = -i64::from(corner);
    inside(from)..inside(from + i64::from(room))
}

/// Where that one is.
fn on(corner: i32, n: u32) -> i32 {
    (i64::from(corner) + i64::from(n)) as i32
}

/// Puts what is behind it behind what can be seen through. That is the window's and does not move.
fn back(dots: &mut [u8], width: usize, at: (u32, u32), square: u32) {
    let rows = dots.as_chunks_mut::<4>().0.chunks_exact_mut(width);
    for (y, row) in (at.1..).zip(rows) {
        for (x, dot) in (at.0..).zip(row) {
            let seen = u32::from(dot[3]);
            if seen == 255 {
                continue;
            }
            let back = BACK[((x / square + y / square) & 1) as usize];
            for part in &mut dot[..3] {
                let sum = u32::from(*part) * seen + u32::from(back) * (255 - seen);
                *part = ((sum + 127) / 255) as u8;
            }
            dot[3] = 255;
        }
    }
}

/// What a window makes of a picture, with what copies it.
pub fn make(copier: Copier) -> impl Fn(&Content) -> Box<dyn body::Body> {
    let copier = Rc::new(copier);
    move |content| Box::new(Body::new(content, copier.clone()))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::part::{whole, Sheet};
    use crate::turn::Turn;
    use preview_window::body::Body as _;
    use safe_read::kind::Format;

    fn part(sheet: &Sheet, y: u32, rows: u32) -> Arc<[u8]> {
        let dots = vec![7; (sheet.held.0 * rows * 3) as usize];
        whole(sheet, y, false, &dots).into()
    }

    fn sheet() -> Sheet {
        Sheet {
            size: (40, 30),
            held: (40, 30),
            turn: Turn::of(6),
            format: Format::Tiff,
            count: 3,
            which: 1,
            moves: false,
        }
    }

    fn body(content: &Content) -> Body {
        let copier = Copier::new("none".into(), "--copy");
        Body::new(content, Rc::new(copier))
    }

    fn paint(body: &Body, side: u32, scale: f32) -> Vec<u8> {
        let size = side as f32 / scale;
        let area = Area {
            w: size,
            h: size,
            ..Area::default()
        };
        let mut pixels = Vec::new();
        body.paint(body.held.as_ref().unwrap(), area, scale, |_, _, dots| {
            pixels.extend_from_slice(dots);
        });
        pixels
    }

    #[test]
    fn only_one_window_keeps_a_complete_clear_picture() {
        let size = (2048, 2048);
        let sheet = Sheet {
            size,
            held: size,
            ..sheet()
        };
        let mut content = Content {
            parts: vec![whole(&sheet, 0, true, &vec![0; 2048 * 1024 * 4]).into()],
            coming: true,
            ..Content::default()
        };
        let mut a = body(&content);
        paint(&a, 64, 1.0);
        content.parts.push(part(&sheet, 1024, 1024));
        a.more(&content);
        paint(&a, 64, 1.0);
        assert!(a.rough.get() && a.snapshot.take().is_none());
        assert_eq!(a.tick(a.due().unwrap()), Did::Redraw);
        let clear = paint(&a, 64, 1.0);
        assert!(a.snapshot.take().is_none());
        content.coming = false;
        a.more(&content);
        assert_eq!(paint(&a, 64, 1.0), clear);
        let saved = a.snapshot.take().unwrap();
        assert_eq!(saved.dots.capacity(), 64 * 64 * 4);
        a.snapshot.set(Some(saved));
        assert_eq!(a.hand(Hand::Down(3.0, 4.0)), Did::Nothing);
        assert_eq!(paint(&a, 64, 1.0), clear);
        assert_ne!(paint(&a, 64, 1.5), clear);

        let mut b = body(&content);
        paint(&b, 64, 1.0);
        b.tick(b.due().unwrap());
        assert_eq!(paint(&b, 64, 1.0), clear);
        assert!(a.snapshot.take().is_none());
        paint(&b, 1025, 1.0);
        b.tick(b.due().unwrap());
        paint(&b, 1025, 1.0);
        assert!(b.snapshot.take().is_none());
        paint(&b, 64, 1.0);
        b.tick(b.due().unwrap());
        assert_eq!(paint(&b, 64, 1.0), clear);
        let last = Rc::downgrade(&b.snapshot);
        drop(b);
        assert!(last.upgrade().is_none());

        content.partial = Some(safe_read::Partial {
            shown: 1,
            total: None,
            unit: safe_read::Unit::Things,
            why: None,
        });
        a.more(&content);
        assert_eq!(paint(&a, 64, 1.0), clear);
        assert!(a.snapshot.take().is_none());
    }

    #[test]
    fn it_takes_what_goes_on_and_nothing_else() {
        let sheet = sheet();
        let other = Sheet { count: 4, ..sheet };
        let mut content = Content {
            parts: vec![part(&sheet, 0, 10)],
            coming: true,
            ..Content::default()
        };
        let mut body = body(&content);
        assert_eq!(body.natural(), Some((30, 40)));
        content.parts.push(part(&sheet, 10, 5));
        body.more(&content);
        assert_eq!(body.held.as_ref().unwrap().rows(), 15);
        assert!(matches!(body.copy(), Did::Say(_)), "not all of it is there");
        content.parts.push(part(&other, 15, 5));
        content.parts.push(part(&sheet, 15, 5));
        content.coming = false;
        body.more(&content);
        assert_eq!(body.held.as_ref().unwrap().rows(), 15);
        assert_eq!(body.line(), "30 × 40 · TIFF");
        assert_eq!(body.notes(), ["文件里共 3 张图片，这是第 1 张"]);
        // Before it is drawn nobody can have done anything with it.
        assert_eq!(body.typed('+', false), Did::Nothing);
        assert_eq!(body.due(), None);
    }

    #[test]
    fn what_is_no_picture_is_said_to_be_none() {
        let content = Content {
            parts: vec![vec![1, 2, 3].into()],
            ..Content::default()
        };
        let mut body = body(&content);
        assert_eq!((body.natural(), body.says()), (None, NONE.into()));
        assert!(body.buttons().is_empty() && body.line().is_empty());
        assert_eq!(body.press(4), Did::Nothing);
    }

    #[test]
    fn only_what_is_there_and_in_the_window_is_drawn() {
        assert_eq!(seen(0..100, 20, 200), 0..100);
        assert_eq!(seen(0..100, -20, 50), 20..70);
        assert_eq!(seen(80..100, -20, 50), 80..80);
        assert_eq!(seen(60..100, -20, 50), 60..70);
        assert_eq!(on(-20, 60), 40);
    }

    #[test]
    fn what_is_behind_can_be_told_from_black_and_white() {
        let light = |c: u8| {
            let c = f64::from(c) / 255.0;
            ((c + 0.055) / 1.055).powf(2.4) + 0.05
        };
        for c in BACK {
            assert!(light(c) / 0.05 >= 3.0 && 1.05 / light(c) >= 3.0, "{c}");
        }
        let mut dots = [9, 9, 9, 255, 0, 0, 0, 0, 200, 0, 0, 128, 0, 0, 0, 0];
        back(&mut dots, 2, (7, 0), 8);
        let [a, b] = BACK;
        assert_eq!(dots[..8], [9, 9, 9, 255, b, b, b, 255]);
        let half = |c: u32| ((c * 128 + u32::from(a) * 127 + 127) / 255) as u8;
        assert_eq!(dots[8..], [half(200), half(0), half(0), 255, b, b, b, 255]);
    }
}
