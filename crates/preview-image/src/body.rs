//! A picture as it is seen in a window: any part of it at any size.
//!
//! While a large picture moves each dot is only the nearest one there is. Once it stands still it is made clear.
//! Keep at most one single-piece result across the windows for redraws and small pans of a still picture.

use std::cell::Cell;
use std::ops::Range;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use lang::{tr, trf, Text};
use preview_window::body::{self, Area, Did, Hand, Motion, Own};
use preview_window::{animates, Painter, Style};
use safe_read::{Content, Film};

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
pub const SQUARE: f32 = 8.0;

/// So many pictures are made before they are seen.
const AHEAD: u32 = 2;
/// How soon one that is late is looked for again: at first, and when it is this late.
const LOOK: Duration = Duration::from_millis(4);
const SELDOM: Duration = Duration::from_millis(30);
const LATE: Duration = Duration::from_millis(200);
/// Up to so much later than it is to be, it is made up for by seeing the next ones shorter.
const BEHIND: Duration = Duration::from_millis(500);

const PLAY: (Text, &str) = (Text::new("播放（P）", "Play (P)"), "\u{E768}");
const PAUSE: (Text, &str) = (Text::new("暂停（P）", "Pause (P)"), "\u{E769}");

const BUTTONS: [(Text, &str); 5] = [
    (Text::new("缩小（-）", "Zoom Out (-)"), "\u{E71F}"),
    (Text::new("放大（+）", "Zoom In (+)"), "\u{E8A3}"),
    (Text::new("适应窗口（0）", "Fit to Window (0)"), "\u{E9A6}"),
    (Text::new("原始大小（1）", "Actual Size (1)"), "1:1"),
    (
        Text::new("复制图片（Ctrl+C）", "Copy Image (Ctrl+C)"),
        "\u{E8B9}",
    ),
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
    /// As it was drawn last, and when, if that was only nearly right.
    drawn: Cell<Option<Drawn>>,
    rough: Cell<Option<Instant>>,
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
    /// If it moves.
    play: Option<Play>,
    /// How many pictures were seen before this one.
    number: u32,
    /// Whether things may move by themselves.
    animates: bool,
    least: bool,
}

/// Where it is seen, how many rows there are, and of which picture.
type Drawn = (Zoom, u32, u32);

/// How a film goes on.
struct Play {
    film: Film,
    /// How long the picture that is seen is to be.
    time: Duration,
    runs: Runs,
    /// It is the last one.
    last: bool,
    /// Not all that the file has is seen.
    lost: bool,
    /// Nothing more comes.
    broken: bool,
    /// The next one was to be seen and is not there: since when, and when it was looked for.
    late: Option<(Instant, Instant)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Runs {
    /// It is seen since then.
    On(Instant),
    /// It was seen for so long when the person stopped it.
    Paused(Duration),
    /// Or when its window went where nobody sees it.
    Away(Duration),
    Ended,
}

impl Play {
    fn new(film: Film, now: Instant, runs: bool) -> Play {
        if runs {
            film.want(AHEAD);
        }
        Play {
            time: film.time(),
            film,
            runs: if runs {
                Runs::On(now)
            } else {
                Runs::Paused(Duration::ZERO)
            },
            last: false,
            lost: false,
            broken: false,
            late: None,
        }
    }

    fn is_on(&self) -> bool {
        matches!(self.runs, Runs::On(_) | Runs::Away(_))
    }

    fn seen(&self, now: Instant) -> Duration {
        match self.runs {
            Runs::On(since) => now.saturating_duration_since(since).min(self.time),
            Runs::Paused(seen) | Runs::Away(seen) => seen,
            Runs::Ended => self.time,
        }
    }

    fn go(&mut self, now: Instant) {
        self.film.want(AHEAD);
        let seen = self.seen(now);
        self.runs = Runs::On(now.checked_sub(seen).unwrap_or(now));
        self.late = None;
    }

    /// Whether it goes on now.
    fn turn(&mut self, now: Instant) -> bool {
        if self.is_on() {
            self.runs = Runs::Paused(self.seen(now));
            return false;
        }
        // After the last one comes the first. One that was stopped while it was seen is the last still.
        self.last &= self.runs != Runs::Ended;
        self.go(now);
        true
    }

    fn least(&mut self, is: bool, now: Instant) {
        match self.runs {
            Runs::On(_) if is => self.runs = Runs::Away(self.seen(now)),
            Runs::Away(_) if !is => self.go(now),
            _ => {}
        }
    }

    fn due(&self) -> Option<Instant> {
        let Runs::On(since) = self.runs else {
            return None;
        };
        let due = since + self.time;
        Some(match self.late {
            Some((since, looked)) if looked >= since + LATE => looked + SELDOM,
            Some((_, looked)) => looked + LOOK,
            None => due,
        })
    }

    /// The picture that is to be seen by now, if it is another one.
    fn next(&mut self, now: Instant, like: &Held) -> Option<Held> {
        let mut seen = None;
        while let Runs::On(since) = self.runs {
            if now < since + self.time {
                break;
            }
            if self.last {
                self.runs = Runs::Ended;
                break;
            }
            let Some(frame) = self.film.next() else {
                if self.film.is_over() {
                    (self.runs, self.broken) = (Runs::Ended, true);
                    break;
                }
                self.film.want(AHEAD);
                let since = self.late.map_or(now, |(since, _)| since);
                self.late = Some((since, now));
                break;
            };
            self.late = None;
            self.film.want(AHEAD);
            let to = since + self.time;
            // Whoever was away for long, as the whole computer may be, does not see all of it at once.
            self.runs = Runs::On(if now > to + BEHIND { now } else { to });
            (self.time, self.last, self.lost) = (frame.time, frame.last, frame.lost);
            if frame.parts.is_empty() {
                continue;
            }
            let mut held = Held::new(&frame.parts[0]);
            if let Some(held) = &mut held {
                let rest = frame.parts[1..].iter();
                rest.take_while(|part| held.add(part)).count();
            }
            // One that is of another file, or not whole, is none.
            match held.filter(|h| h.has_all() && h.sheet == like.sheet) {
                Some(held) => seen = Some(held),
                None => {
                    self.film.end();
                    (self.runs, self.broken) = (Runs::Ended, true);
                }
            }
        }
        seen
    }

    fn says(&self) -> &'static str {
        match self.runs {
            Runs::On(_) | Runs::Away(_) => tr!("正在播放", "Playing"),
            Runs::Paused(_) => tr!("已暂停", "Paused"),
            Runs::Ended => tr!("播放结束", "Finished playing"),
        }
    }
}

struct Snapshot {
    view: Drawn,
    square: u32,
    dots: Vec<u8>,
}

impl Snapshot {
    /// Move the overlap in place. The picture is opaque and fills the room.
    fn pan(&mut self, held: &Held, now: Drawn, columns: Range<u32>, rows: Range<u32>) -> bool {
        let (old, count, number) = self.view;
        let (zoom, ..) = now;
        if !old.same_size(zoom) || (count, number) != (now.1, now.2) {
            return false;
        }
        let (w, h) = (columns.len(), rows.len());
        let (x, y) = zoom.corner();
        let (left, top) = old.corner();
        let (dx, dy) = (x.abs_diff(left) as usize, y.abs_diff(top) as usize);
        if dx > w / 3 || dy > h / 3 {
            return false;
        }

        // Copy from the first overlapping dot through the last. The extra dots between rows
        // are all in the vertical strip that will be replaced below.
        let (to_x, from_x) = if x > left { (dx, 0) } else { (0, dx) };
        let (to_y, from_y) = if y > top { (dy, 0) } else { (0, dy) };
        let from = (from_y * w + from_x) * 4;
        let to = (to_y * w + to_x) * 4;
        let bytes = ((h - dy) * w - dx) * 4;
        self.dots.copy_within(from..from + bytes, to);

        let whole = zoom.whole();
        if dy > 0 {
            let start = if y > top { 0 } else { h - dy };
            let first = rows.start + start as u32;
            let band = &mut self.dots[start * w * 4..(start + dy) * w * 4];
            held.draw_shown(
                whole,
                (columns.clone(), first..first + dy as u32),
                false,
                band,
            );
        }
        if dx > 0 {
            let start = if x > left { 0 } else { w - dx };
            let first = columns.start + start as u32;
            let across = first..first + dx as u32;
            let down = rows.start + to_y as u32..rows.end - from_y as u32;
            let mut strip = vec![0; dx * down.len() * 4];
            held.draw_shown(whole, (across, down), false, &mut strip);
            let into = self.dots.chunks_exact_mut(w * 4).skip(to_y);
            for (row, part) in into.zip(strip.chunks_exact(dx * 4)) {
                row[start * 4..(start + dx) * 4].copy_from_slice(part);
            }
        }
        self.view = now;
        true
    }
}

impl Body {
    /// `animates`: what moves does so without being asked to.
    pub fn new(content: &Content, copier: Rc<Copier>, animates: bool) -> Body {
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
            play: None,
            number: 0,
            animates,
            least: false,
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
        let is_whole = self.held.as_ref().is_some_and(Held::has_all);
        if let (None, Some(film), true) = (&self.play, &content.film, is_whole) {
            self.snapshot.take();
            let mut play = Play::new(film.clone(), Instant::now(), self.animates);
            if self.least {
                play.least(true, Instant::now());
            }
            self.play = Some(play);
        }
    }

    /// The button that has it go on or stop, if there is one.
    fn turn(&mut self) -> Did {
        let Some(play) = self.play.as_mut().filter(|p| !p.broken) else {
            return Did::Nothing;
        };
        play.turn(Instant::now());
        Did::Aloud(play.says().into())
    }

    /// Has another part or size of it be seen, from dots of the screen.
    fn seen(&mut self, how: impl FnOnce(&mut Zoom) -> bool) -> Did {
        let mut zoom = self.zoom.get();
        // Before it was drawn nobody saw what they did it to.
        if self.drawn.get().is_none() || !how(&mut zoom) {
            return Did::Nothing;
        }
        if !self.zoom.replace(zoom).same_size(zoom) {
            self.snapshot.take();
        }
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
            return Did::Say(
                tr!(
                    "图片还没有读完，请稍后再复制",
                    "The image is still loading. Copy it when it’s done"
                )
                .into(),
            );
        }
        if self.copying.is_none() {
            self.copying = Some(self.copier.copy(held.clone()));
        }
        Did::Nothing
    }

    fn percent(&self) -> Option<String> {
        self.drawn.get().map(|(zoom, ..)| zoom.percent())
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
        let now = (zoom, held.rows(), self.number);
        let before = self.drawn.replace(Some(now));
        if before.map(|b| (b.0, b.1)) != Some((now.0, now.1)) {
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
        self.rough.set((!is_clear).then(Instant::now));
        let previous = self.snapshot.take();
        if columns.is_empty() || rows.is_empty() {
            return;
        }
        let square = dots(SQUARE);
        let most = (PIECE / 4 / columns.len()).max(1);
        // A film can arrive after its first picture. Never keep it, even while paused.
        let complete = is_clear
            && !held.sheet.moves
            && self.play.is_none()
            && !self.coming
            && !self.partial
            && held.has_all()
            && rows.len() <= PIECE / 4 / columns.len();
        // Plain copies are cheap. The checkerboard stays fixed when the picture moves.
        let pan = complete
            && !expensive
            && whole != own
            && zoom.scale() < 2.0
            && whole.0 > room.0
            && whole.1 > room.1
            && !held.is_less()
            && !held.is_clear();
        let keep = (complete && expensive) || pan;
        if let Some(mut saved) = previous.filter(|s| keep && s.square == square) {
            if saved.view == now || (pan && saved.pan(held, now, columns.clone(), rows.clone())) {
                let at = (on(corner.0, columns.start), on(corner.1, rows.start));
                put(at, columns.len() as u32, &saved.dots);
                self.remember(saved);
                return;
            }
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
            return to.text(&NONE, Style::Plain, line);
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
        let mut says = trf!(
            "图片。宽 {w}、高 {h} 像素。{format}",
            "Image. {w} pixels wide, {h} pixels high. {format}"
        );
        if let Some(play) = &self.play {
            says = trf!("{says}。动图，{}", "{says}. Animated, {}", play.says());
        }
        match self.percent() {
            Some(percent) => trf!("{says}。比例 {percent}", "{says}. Zoom {percent}"),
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
            notes.push(
                tr!(
                    "图片太大，显示的是缩小版，细节已简化",
                    "This image is very large, so a smaller version with less detail is shown."
                )
                .into(),
            );
        }
        let is_cut = |p: &Play| p.lost || p.broken;
        if self.play.as_ref().is_some_and(is_cut) {
            notes.push(
                tr!(
                    "动画不完整，后面的画面已损坏或无法读取",
                    "The animation is incomplete. Later frames are damaged or couldn’t be read."
                )
                .into(),
            );
        }
        if sheet.moves && !self.coming && self.play.is_none() {
            notes.push(
                tr!(
                    "没有播放动画，显示的是第一张",
                    "The animation isn’t playing. This is the first frame."
                )
                .into(),
            );
        }
        if sheet.count > 1 {
            notes.push(trf!(
                zh: (
                    "文件里共 {} 张图片，这是第 {} 张",
                    sheet.count,
                    sheet.which
                ),
                en: (
                    "Image {} of {} in this file",
                    lang::grouped(&sheet.which.to_string()),
                    lang::grouped(&sheet.count.to_string())
                ),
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
            'P' if !ctrl => self.turn(),
            _ => Did::Nothing,
        }
    }

    fn buttons(&self) -> Vec<Own> {
        if self.held.is_none() {
            return Vec::new();
        }
        let own = |(name, sign): (Text, _)| Own {
            name: name.into(),
            sign,
            on: false,
        };
        let play = self.play.as_ref().filter(|p| !p.broken);
        let play = play.map(|p| if p.is_on() { PAUSE } else { PLAY });
        BUTTONS.into_iter().chain(play).map(own).collect()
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
            5 => self.turn(),
            _ => Did::Nothing,
        }
    }

    fn due(&self) -> Option<Instant> {
        let still = self.changed.get().map(|at| at + STILL);
        let copied = self.copying.as_ref().map(Copying::due);
        let rough = self.rough.get().map(|at| at + STILL);
        let next = self.play.as_ref().and_then(Play::due);
        let all = [still, copied, rough, next];
        all.into_iter().flatten().min()
    }

    fn tick(&mut self, now: Instant) -> Did {
        if let Some(came) = self.copying.as_mut().and_then(|c| c.came(now)) {
            self.copying = None;
            return Did::Say(match came {
                Came::Whole => tr!("已复制图片", "Image copied").into(),
                Came::Smaller(w, h) => trf!(
                    "已复制图片，缩小为 {w} × {h} 像素",
                    "Image copied at a smaller size, {w} × {h} pixels"
                ),
                Came::Busy => tr!(
                    "没有复制成功：剪贴板正被其他程序使用",
                    "Couldn’t copy. Another app is using the clipboard"
                )
                .into(),
                Came::Failed => tr!("没有复制成功", "Couldn’t copy the image").into(),
            });
        }
        let mut did = Did::Nothing;
        if let (Some(play), Some(held)) = (&mut self.play, &mut self.held) {
            let was = (play.is_on(), play.lost, play.broken);
            if let Some(next) = play.next(now, held) {
                *held = next;
                self.number = self.number.wrapping_add(1);
                did = Did::Frame;
            }
            if was.0 != play.is_on() {
                return Did::Aloud(play.says().into());
            }
            if was != (play.is_on(), play.lost, play.broken) {
                return Did::Redraw;
            }
        }
        let is_still = |at: &Cell<Option<Instant>>| at.get().is_some_and(|at| now >= at + STILL);
        if is_still(&self.changed) {
            self.changed.set(None);
            let scale = self.zoom.get().scale();
            if self.told.replace(Some(scale)) != Some(scale) {
                self.clear = self.drawn.get();
                self.rough.set(None);
                return Did::Aloud(self.percent().unwrap_or_default());
            }
        }
        // The next picture is another one again.
        if did == Did::Nothing && is_still(&self.rough) {
            self.clear = self.drawn.get();
            self.rough.set(None);
            did = Did::Redraw;
        }
        did
    }

    fn least(&mut self, is: bool) {
        self.least = is;
        if let Some(play) = &mut self.play {
            play.least(is, Instant::now());
        }
    }
}

const NONE: Text = Text::new("无法显示这张图片", "This image can’t be shown");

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
pub(crate) fn back(dots: &mut [u8], width: usize, at: (u32, u32), square: u32) {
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
    move |content| Box::new(Body::new(content, copier.clone(), animates()))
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
        Body::new(content, Rc::new(copier), true)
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

    fn pattern(turn: u32, seed: u8, clear: bool) -> Content {
        let size = (211, 173);
        let sheet = Sheet {
            size,
            held: size,
            turn: Turn::of(turn),
            ..sheet()
        };
        let len = size.0 as usize * size.1 as usize * crate::part::bytes_of(clear);
        let dots: Vec<_> = (0..len)
            .map(|i| (i as u8).wrapping_mul(71) ^ seed)
            .collect();
        Content {
            parts: vec![whole(&sheet, 0, clear, &dots).into()],
            ..Content::default()
        }
    }

    fn enlarged(content: &Content) -> Body {
        let mut b = body(content);
        paint(&b, 63, 1.0);
        b.press(3);
        b.press(1);
        paint(&b, 63, 1.0);
        b
    }

    /// A second draw without the snapshot must give exactly the same bytes.
    fn check_pan(b: &Body, side: u32, scale: f32) -> Vec<u8> {
        let moved = paint(b, side, scale);
        let saved = b.snapshot.take().unwrap();
        assert_eq!(saved.dots.capacity(), moved.len());
        assert_eq!(saved.view, b.drawn.get().unwrap());
        assert_eq!(saved.dots, moved);
        assert_eq!(moved, paint(b, side, scale));
        moved
    }

    #[test]
    fn moving_the_snapshot_matches_drawing_from_scratch() {
        for turn in 1..=8 {
            let mut b = enlarged(&pattern(turn, 7, false));
            for (x, y) in [
                (0.25, -0.5),
                (-3., 5.),
                (7., -4.),
                (-2., -3.),
                (21., 21.),
                (-22., 0.),
                (0., 9.),
                (800., -800.),
                (-1., 1.),
                (-800., 800.),
                (1., -1.),
            ] {
                b.hand(Hand::Pan(x, y));
                check_pan(&b, 63, 1.0);
            }
            b.hand(Hand::Down(1., 2.));
            b.hand(Hand::Move(5., 1.));
            b.hand(Hand::Move(8., 0.));
            b.hand(Hand::Up);
            let before = b.snapshot.take().unwrap();
            let buffer = before.dots.as_ptr();
            b.snapshot.set(Some(before));
            paint(&b, 63, 1.0);
            let after = b.snapshot.take().unwrap();
            assert_eq!(buffer, after.dots.as_ptr());
            assert_eq!(after.dots, paint(&b, 63, 1.0));
            check_pan(&b, 67, 1.5);
            b.press(1);
            assert!(b.snapshot.take().is_none());
            check_pan(&b, 67, 1.5);
            b.press(3);
            paint(&b, 67, 1.5);
            assert!(b.snapshot.take().is_none());
        }
    }

    #[test]
    fn panning_another_window_evicts_the_first_without_mixing_pictures() {
        let mut a = enlarged(&pattern(1, 3, false));
        a.hand(Hand::Pan(-5., 3.));
        let mut b = enlarged(&pattern(1, 232, false));
        assert!(a.snapshot.take().is_none());
        b.hand(Hand::Pan(-5., 3.));
        let second = check_pan(&b, 63, 1.0);
        let first = check_pan(&a, 63, 1.0);
        assert_ne!(first, second);
        assert!(b.snapshot.take().is_none());
        assert_eq!(second, check_pan(&b, 63, 1.0));
        assert!(a.snapshot.take().is_none());
        let last = Rc::downgrade(&b.snapshot);
        drop(b);
        assert!(last.upgrade().is_none());
    }

    #[test]
    fn incomplete_and_transparent_pictures_do_not_slide() {
        let mut content = pattern(1, 3, false);
        let mut b = enlarged(&content);
        content.coming = true;
        b.more(&content);
        assert!(b.snapshot.take().is_none());
        b.hand(Hand::Pan(1., -1.));
        paint(&b, 63, 1.0);
        assert!(b.snapshot.take().is_none());
        content.coming = false;
        content.partial = Some(safe_read::Partial {
            shown: 1,
            total: None,
            unit: safe_read::Unit::Things,
            why: None,
        });
        b.more(&content);
        paint(&b, 63, 1.0);
        assert!(b.snapshot.take().is_none());

        let mut retry = enlarged(&pattern(1, 3, true));
        assert!(retry.snapshot.take().is_none());
        retry.hand(Hand::Pan(1., -1.));
        paint(&retry, 63, 1.0);
        assert!(retry.snapshot.take().is_none());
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
        assert!(a.rough.get().is_some() && a.snapshot.take().is_none());
        assert_eq!(a.tick(Instant::now() + STILL), Did::Redraw);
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
        b.tick(Instant::now() + STILL);
        assert_eq!(paint(&b, 64, 1.0), clear);
        assert!(a.snapshot.take().is_none());
        paint(&b, 1025, 1.0);
        b.tick(Instant::now() + STILL);
        paint(&b, 1025, 1.0);
        assert!(b.snapshot.take().is_none());
        paint(&b, 64, 1.0);
        b.tick(Instant::now() + STILL);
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
    fn a_film_never_reuses_a_still_picture() {
        let size = (2048, 2048);
        for moves in [true, false] {
            let sheet = Sheet {
                size,
                held: size,
                moves,
                ..sheet()
            };
            let mut content = Content {
                parts: vec![part(&sheet, 0, size.1)],
                ..Content::default()
            };
            let mut b = body(&content);
            paint(&b, 64, 1.0);
            assert_eq!(b.tick(Instant::now() + STILL), Did::Redraw);
            let first = paint(&b, 64, 1.0);
            let saved = b.snapshot.take();
            assert_eq!(saved.is_none(), moves);
            b.snapshot.set(saved);

            // The film is attached without adding a strip or changing the view.
            let film = Film::by_hand(40 * MS, |_| {});
            content.film = Some(film.clone());
            b.more(&content);
            assert!(b.snapshot.take().is_none());
            assert_eq!(paint(&b, 64, 1.0), first);
            assert!(b.snapshot.take().is_none());
            let dots = vec![200; 2048 * 2048 * 3];
            assert!(film.add(safe_read::Frame {
                parts: vec![whole(&sheet, 0, false, &dots).into()],
                time: Duration::from_secs(10),
                last: true,
                lost: false,
            }));
            let due = b.due().unwrap();
            assert_eq!(b.tick(due - MS), Did::Nothing);
            assert_eq!(b.tick(due), Did::Frame);
            let second = paint(&b, 64, 1.0);
            assert_ne!(first, second);
            assert!(b.rough.get().is_some());
            b.press(5);
            assert_eq!(b.tick(Instant::now() + STILL), Did::Redraw);
            assert_eq!(paint(&b, 64, 1.0), second);
            assert!(b.snapshot.take().is_none());
        }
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

    const MS: Duration = Duration::from_millis(1);

    fn film() -> Film {
        Film::by_hand(40 * MS, |_| {})
    }

    fn one() -> Held {
        Held::new(&part(&sheet(), 0, 30)).unwrap()
    }

    fn frame(ms: u32) -> safe_read::Frame {
        safe_read::Frame {
            parts: vec![part(&sheet(), 0, 20), part(&sheet(), 20, 10)],
            time: ms * MS,
            last: false,
            lost: false,
        }
    }

    /// Plays until `end`, looked at when it wants to be and `late` after that: when each was seen.
    fn plays(
        play: &mut Play,
        film: &Film,
        from: Instant,
        end: Duration,
        late: Duration,
    ) -> Vec<Duration> {
        let mut seen = Vec::new();
        while let Some(due) = play.due() {
            let now = due + late;
            if now > from + end {
                break;
            }
            while film.add(frame(33)) {}
            if play.next(now, &one()).is_some() {
                seen.push(now - from);
            }
        }
        seen
    }

    #[test]
    fn a_minute_takes_a_minute_though_each_look_is_late() {
        let (film, now) = (film(), Instant::now());
        let mut play = Play::new(film.clone(), now, true);
        let seen = plays(&mut play, &film, now, 60_000 * MS, 7 * MS);
        assert_eq!(seen.len(), 1 + (60_000 - 47) / 33);
        assert_eq!(seen[0], 47 * MS);
        assert_eq!(seen[1_000], (47 + 33_000) * MS);
        // As late as the next one after that: it is not seen at all, and the time is as it was.
        let mut play = Play::new(film.clone(), now, true);
        while film.next().is_some() {}
        play.film.want(AHEAD);
        while film.add(frame(33)) {}
        assert!(play.next(now + 80 * MS, &one()).is_some());
        assert_eq!(play.due(), Some(now + (40 + 33 + 33) * MS));
        // The computer slept.
        while film.add(frame(33)) {}
        assert!(play.next(now + 60_000 * MS, &one()).is_some());
        assert_eq!(play.due(), Some(now + (60_000 + 33) * MS));
    }

    #[test]
    fn what_stops_goes_on_from_there() {
        let (film, now) = (film(), Instant::now());
        let mut play = Play::new(film.clone(), now, true);
        while film.add(frame(33)) {}
        assert!(!play.turn(now + 30 * MS));
        assert_eq!((play.due(), play.says()), (None, "已暂停"));
        assert!(play.next(now + 900 * MS, &one()).is_none());
        // In the taskbar and back again it is no different.
        play.least(true, now + 1_000 * MS);
        play.least(false, now + 1_100 * MS);
        assert_eq!(play.due(), None);
        assert!(play.turn(now + 2_000 * MS));
        assert_eq!(play.due(), Some(now + 2_010 * MS));
        play.least(true, now + 2_005 * MS);
        assert_eq!((play.due(), play.says()), (None, "正在播放"));
        play.least(false, now + 5_000 * MS);
        assert_eq!(play.due(), Some(now + 5_005 * MS));
        // If nothing is to move by itself, nothing is made for it either.
        let film = self::film();
        let mut play = Play::new(film.clone(), now, false);
        assert_eq!((play.due(), film.add(frame(33))), (None, false));
        assert!(play.turn(now) && film.add(frame(33)));
        assert_eq!(play.due(), Some(now + 40 * MS));
    }

    #[test]
    fn after_the_last_one_it_stays_until_it_is_begun_again() {
        let (film, now) = (film(), Instant::now());
        for is_empty in [false, true] {
            let mut play = Play::new(film.clone(), now, true);
            let mut last = safe_read::Frame {
                last: true,
                ..frame(33)
            };
            let mut ends = 40 + 33;
            if is_empty {
                // Whatever is behind it is damaged.
                (last.parts, last.time, last.lost) = (Vec::new(), Duration::ZERO, true);
                ends = 40;
            }
            assert!(film.add(last) && film.add(frame(33)));
            assert_eq!(play.next(now + 40 * MS, &one()).is_some(), !is_empty);
            assert_eq!(play.lost, is_empty);
            assert!(play.next(now + ends * MS, &one()).is_none());
            assert_eq!((play.due(), play.says()), (None, "播放结束"));
            // The first one is there already.
            assert!(play.turn(now + 9_000 * MS));
            assert_eq!(play.due(), Some(now + 9_000 * MS));
            assert!(play.next(now + 9_000 * MS, &one()).is_some() && play.is_on());
            while film.add(frame(1)) {}
            while film.next().is_some() {}
        }
    }

    #[test]
    fn the_last_one_is_the_last_also_after_it_was_stopped() {
        let (film, now) = (film(), Instant::now());
        let mut play = Play::new(film.clone(), now, true);
        let last = safe_read::Frame {
            last: true,
            ..frame(33)
        };
        assert!(film.add(last) && film.add(frame(33)));
        assert!(play.next(now + 40 * MS, &one()).is_some());
        assert!(!play.turn(now + 50 * MS) && play.turn(now + 900 * MS));
        assert_eq!(play.due(), Some(now + 923 * MS));
        assert!(play.next(now + 923 * MS, &one()).is_none());
        assert_eq!((play.due(), play.says()), (None, "播放结束"));
    }

    #[test]
    fn one_that_is_late_is_looked_for_and_one_that_never_comes_is_said() {
        let (film, now) = (film(), Instant::now());
        let mut play = Play::new(film.clone(), now, true);
        assert!(play.next(now + 40 * MS, &one()).is_none());
        assert_eq!(play.due(), Some(now + 44 * MS));
        assert!(play.next(now + 300 * MS, &one()).is_none());
        assert_eq!(play.due(), Some(now + 330 * MS));
        assert!(film.add(frame(33)));
        assert!(play.next(now + 330 * MS, &one()).is_some());
        film.end();
        assert!(play.next(now + 400 * MS, &one()).is_none());
        assert!(play.broken && !play.is_on() && play.due().is_none());

        // One that is not whole, or no picture of this file.
        let other = Sheet {
            size: (41, 30),
            ..sheet()
        };
        for parts in [
            vec![part(&sheet(), 0, 20)],
            vec![part(&other, 0, 30)],
            vec![vec![1, 2].into()],
        ] {
            let film = self::film();
            let mut play = Play::new(film.clone(), now, true);
            film.add(safe_read::Frame { parts, ..frame(33) });
            assert!(play.next(now + 40 * MS, &one()).is_none());
            assert!(play.broken && film.is_over());
        }
    }

    #[test]
    fn a_film_has_a_button_and_says_what_it_does() {
        let moves = Sheet {
            moves: true,
            count: 1,
            ..sheet()
        };
        let mut content = Content {
            parts: vec![part(&moves, 0, 30)],
            coming: true,
            ..Content::default()
        };
        let mut body = body(&content);
        assert!(body.notes().is_empty(), "nobody knows yet");
        content.coming = false;
        body.more(&content);
        assert_eq!(body.notes(), ["没有播放动画，显示的是第一张"]);
        assert_eq!(
            (body.buttons().len(), body.typed('P', false)),
            (5, Did::Nothing)
        );

        let film = film();
        content.film = Some(film.clone());
        body.more(&content);
        assert!(body.notes().is_empty());
        let button = |body: &Body| body.buttons()[5].name.clone();
        assert_eq!(button(&body), "暂停（P）");
        assert!(body.says().ends_with("动图，正在播放"));
        assert_eq!(body.typed('P', true), Did::Nothing);
        assert_eq!(body.typed('P', false), Did::Aloud("已暂停".into()));
        assert_eq!((button(&body).as_str(), body.due()), ("播放（P）", None));
        assert_eq!(body.press(5), Did::Aloud("正在播放".into()));
        // One picture takes the place of the other, and that is no news.
        let whole = || safe_read::Frame {
            parts: vec![part(&moves, 0, 30)],
            ..frame(33)
        };
        assert!(film.add(whole()));
        let due = body.due().unwrap();
        assert_eq!((body.tick(due), body.number), (Did::Frame, 1));
        film.end();
        let due = body.due().unwrap();
        assert_eq!(body.tick(due), Did::Aloud("播放结束".into()));
        assert_eq!(body.buttons().len(), 5);
        assert_eq!(body.notes(), ["动画不完整，后面的画面已损坏或无法读取"]);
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

    /// All that is written of it and around it.
    fn written(body: &Body) -> Vec<String> {
        let mut all = vec![body.says(), body.line()];
        all.extend(body.notes());
        all.extend(body.buttons().into_iter().map(|own| own.name));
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
        let sheet = Sheet {
            moves: true,
            ..sheet()
        };
        let content = Content {
            parts: vec![part(&sheet, 0, 30)],
            ..Content::default()
        };
        lang::with(lang::Lang::En, || {
            let mut one = body(&content);
            paint(&one, 64, 1.0);
            is_english(&one);
            assert!(one
                .says()
                .starts_with("Image. 30 pixels wide, 40 pixels high. TIFF. Zoom "));
            assert!(one.notes().contains(&"Image 1 of 3 in this file".into()));
            let plays = Film::by_hand(Duration::from_millis(40), |_| {});
            one.more(&Content {
                film: Some(plays),
                ..content.clone()
            });
            is_english(&one);
            assert!(one.says().contains(". Animated, Playing. "));
            is_english(&body(&Content::default()));
        });
    }
}
