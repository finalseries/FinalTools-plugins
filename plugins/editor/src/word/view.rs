//! Drawing a Word document, and turning keys, the mouse and the input method into changes of it.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    canvas, div, fill, outline, point, px, rgb, size, App, BorderStyle, Bounds, ClipboardEntry,
    ClipboardItem, ContentMask, Context, CursorStyle, ElementInputHandler, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, Image, ImageFormat, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Point, RenderImage, ScrollDelta, ScrollEvent,
    TextAlign, UTF16Selection, Window,
};

use super::cut::Pos;
use super::edit::{Clip, Editor, Here};
use super::layout::{Area, Composing, Layouter, Rect, Sheet};
use crate::plain::Changed;
use crate::theme;

/// Around the sheet.
const EDGE: f32 = 16.;
/// The corners of a picture that is chosen, which are taken to resize it.
const CORNER: f32 = 9.;

/// What the mouse does while it is held.
#[derive(Clone, Debug, PartialEq)]
enum Drag {
    No,
    Select,
    /// The bar, and how far below its top it was taken.
    Bar(f32),
    /// A picture by a corner: its place, its size, and which way it grows.
    Picture {
        at: Pos,
        from: (f32, f32),
        size: (f32, f32),
        way: (f32, f32),
        now: f32,
    },
}

/// The revision, what an input method is composing and where, and the zoom.
type Laid = (u64, Option<(Pos, String)>, u32);

pub struct WordView {
    focus: FocusHandle,
    pub editor: Editor,
    pub locked: bool,
    layouter: Layouter,
    sheet: Sheet,
    /// What the sheet was laid out from.
    laid: Option<Laid>,
    zoom: f32,
    scroll: (f32, f32),
    /// Whether it was moved sideways by hand. Else the middle of a sheet that is too wide is shown.
    slid: bool,
    bounds: Bounds<Pixels>,
    follow: bool,
    composing: String,
    drag: Drag,
    /// The x the caret keeps while it moves up and down.
    goal: Option<f32>,
    pictures: HashMap<String, Option<Arc<RenderImage>>>,
    clip: Option<(Clip, Sign)>,
    /// What is looked for, and where it is.
    pub finding: String,
    hits: Hits,
    /// Where the buttons of the table were when it was drawn last.
    corner: Option<(f32, f32)>,
}

type Hits = Option<(u64, String, HashMap<Vec<usize>, Vec<(usize, usize)>>)>;

/// How a copy is known again on the clipboard.
enum Sign {
    Name(String),
    /// A picture alone, which other programs get as one, and the number the clipboard had then: another program may have
    /// copied the same picture since.
    Picture(Vec<u8>, u32),
}

impl Sign {
    fn on(&self, item: &ClipboardItem) -> bool {
        item.entries().iter().any(|e| match (self, e) {
            (Sign::Name(name), ClipboardEntry::String(s)) => s.metadata.as_ref() == Some(name),
            // What the clipboard gives back may have a few bytes more.
            (Sign::Picture(bytes, number), ClipboardEntry::Image(i)) => {
                *number == copies() && i.bytes().starts_with(bytes)
            }
            _ => false,
        })
    }
}

/// How often something was copied, by any program.
fn copies() -> u32 {
    // Safe: it only asks for a number.
    #[cfg(windows)]
    return unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() };
    #[cfg(not(windows))]
    return 0;
}

#[cfg(test)]
#[test]
fn the_same_picture_of_another_program_is_another_copy() {
    let bytes = b"picture".to_vec();
    let image = Image::from_bytes(gpui::ImageFormat::Png, bytes.clone());
    let item = ClipboardItem::new_image(&image);
    let now = copies();
    assert!(Sign::Picture(bytes.clone(), now).on(&item));
    assert!(!Sign::Picture(bytes, now.wrapping_sub(1)).on(&item));
}

/// A name no other copy has, of this program or of one before it.
fn name() -> String {
    static COPIES: AtomicU64 = AtomicU64::new(0);
    let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let time = time.map_or(0, |t| t.as_nanos());
    let n = COPIES.fetch_add(1, Ordering::Relaxed);
    format!("editor-word {} {time} {n}", std::process::id())
}

/// The caret went elsewhere: the buttons may have to show something else.
pub struct Moved;
pub(crate) struct PartFailed;

impl EventEmitter<Changed> for WordView {}
impl EventEmitter<Moved> for WordView {}
impl EventEmitter<PartFailed> for WordView {}

/// Reads a picture that is in a document or was copied.
pub fn format(name: &str) -> Option<ImageFormat> {
    Some(
        match name.rsplit('.').next()?.to_ascii_lowercase().as_str() {
            "png" => ImageFormat::Png,
            "jpg" | "jpeg" => ImageFormat::Jpeg,
            "gif" => ImageFormat::Gif,
            "bmp" => ImageFormat::Bmp,
            "webp" => ImageFormat::Webp,
            "tif" | "tiff" => ImageFormat::Tiff,
            _ => return None,
        },
    )
}

impl WordView {
    pub fn new(editor: Editor, cx: &mut Context<Self>) -> WordView {
        WordView {
            focus: cx.focus_handle(),
            editor,
            locked: false,
            layouter: Layouter::default(),
            sheet: Sheet::default(),
            laid: None,
            zoom: 1.,
            scroll: (0., 0.),
            slid: false,
            corner: None,
            bounds: Bounds::default(),
            follow: false,
            composing: String::new(),
            drag: Drag::No,
            goal: None,
            pictures: HashMap::new(),
            clip: None,
            finding: String::new(),
            hits: None,
        }
    }

    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.scroll.0 *= zoom / self.zoom;
        self.scroll.1 *= zoom / self.zoom;
        self.zoom = zoom;
        cx.notify();
    }

    pub fn composing(&self) -> bool {
        !self.composing.is_empty()
    }

    pub fn here(&self) -> Here {
        self.editor.here()
    }

    /// Runs a change of the document.
    pub fn edit<T>(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Editor) -> T,
    ) -> Option<T> {
        if self.locked {
            return None;
        }
        let before = self.editor.revision();
        let out = change(&mut self.editor);
        if std::mem::take(&mut self.editor.part_failed) {
            cx.emit(PartFailed);
        }
        if self.editor.revision() != before {
            cx.emit(Changed);
        }
        self.moved(cx);
        Some(out)
    }

    pub fn back(&mut self, redo: bool, cx: &mut Context<Self>) {
        self.edit(cx, |e| e.back(redo));
    }

    fn moved(&mut self, cx: &mut Context<Self>) {
        self.follow = true;
        self.goal = None;
        cx.emit(Moved);
        cx.notify();
    }

    fn go(&mut self, to: Pos, extend: bool, cx: &mut Context<Self>) {
        self.editor.go(to, extend);
        self.moved(cx);
    }

    // ---- what is on the sheet ----

    /// Lays it out again: a few words on it are of the interface.
    pub fn reword(&mut self, cx: &mut Context<Self>) {
        self.layouter.reset(self.zoom);
        self.laid = None;
        cx.notify();
    }

    fn lay(&mut self, window: &Window) {
        let state = (
            self.editor.revision(),
            self.composing()
                .then(|| (self.editor.selection().0, self.composing.clone())),
            self.zoom.to_bits(),
        );
        if self.laid.as_ref() == Some(&state) {
            return;
        }
        if self.layouter.zoom != self.zoom {
            self.layouter.reset(self.zoom);
        }
        let composing = self.composing().then(|| Composing {
            at: self.editor.selection().0,
            text: self.composing.clone(),
            look: self.editor.typed_look().1,
        });
        self.sheet = self
            .layouter
            .document(&self.editor, composing.as_ref(), window);
        self.laid = Some(state);
    }

    /// The corner of the sheet in the window.
    fn origin(&self) -> (f32, f32) {
        let b = self.bounds;
        let room = f32::from(b.size.width) - self.sheet.w;
        let left = if room > 2. * EDGE {
            (room / 2.).floor()
        } else {
            EDGE - self.scroll.0.floor()
        };
        (
            f32::from(b.left()) + left,
            f32::from(b.top()) + EDGE - self.scroll.1.floor(),
        )
    }

    fn high(&self) -> f32 {
        f32::from(self.bounds.size.height)
    }

    fn clamp(&mut self) {
        let room = self.sheet.w + 2. * EDGE - f32::from(self.bounds.size.width);
        if !self.slid {
            self.scroll.0 = room / 2.;
        }
        self.scroll.0 = self.scroll.0.clamp(0., room.max(0.));
        let below = self.sheet.h + 2. * EDGE - self.high();
        self.scroll.1 = self.scroll.1.clamp(0., below.max(0.));
    }

    /// Brings the caret onto the screen.
    fn reveal(&mut self) {
        let Some((x, y, h)) = self.sheet.caret(&self.editor.caret, false) else {
            return;
        };
        let (top, high) = (y + EDGE, self.high());
        // Under a table's own buttons there is still something to see.
        if top < self.scroll.1 + 24. {
            self.scroll.1 = top - 24.;
        } else if top + h > self.scroll.1 + high - 24. {
            self.scroll.1 = top + h + 24. - high;
        }
        let (left, wide) = (x + EDGE, f32::from(self.bounds.size.width));
        if left < self.scroll.0 + 16. {
            (self.scroll.0, self.slid) = (left - 40., true);
        } else if left > self.scroll.0 + wide - 24. {
            (self.scroll.0, self.slid) = (left + 40. - wide, true);
        }
    }

    /// The bar at the right: its top and its height.
    fn bar(&self) -> Option<(f32, f32)> {
        let (all, high) = (self.sheet.h + 2. * EDGE, self.high());
        (all > high + 1.).then(|| {
            let len = (high * high / all).max(32.).min(high);
            ((high - len) * self.scroll.1 / (all - high), len)
        })
    }

    fn at(&self, p: Point<Pixels>) -> Option<Pos> {
        let (x, y) = self.origin();
        let (p, at) = self.sheet.hit(f32::from(p.x) - x, f32::from(p.y) - y)?;
        Some(Pos::new(&p.path, p.par.shown.offset(at)))
    }

    /// The picture that is chosen, and where it is on the sheet.
    fn chosen(&self) -> Option<(Pos, Rect)> {
        let (a, b) = self.editor.selection();
        if a.path != b.path || b.at != a.at + 1 {
            return None;
        }
        self.editor.picture_at(&a)?;
        let p = self.sheet.find(&a.path)?;
        let shots = p
            .par
            .lines
            .iter()
            .flat_map(|l| l.shots.iter().map(move |s| (l, s)));
        let of = |s: &super::layout::Shot| p.par.shown.offset(s.at + 1) == b.at;
        let (l, s) = shots.into_iter().find(|(_, s)| of(s))?;
        let at = Rect {
            x: p.x + s.x,
            y: p.y + l.y + l.base - s.h,
            w: s.w,
            h: s.h,
            color: 0,
        };
        Some((a, at))
    }

    fn picture_under(&self, p: Point<Pixels>) -> Option<Pos> {
        let (x, y) = self.origin();
        let (x, y) = (f32::from(p.x) - x, f32::from(p.y) - y);
        for b in self
            .sheet
            .pars
            .iter()
            .filter(|b| y >= b.span.0 && y < b.span.1)
        {
            for l in &b.par.lines {
                for s in &l.shots {
                    let top = b.y + l.y + l.base - s.h;
                    if x >= b.x + s.x && x < b.x + s.x + s.w && y >= top && y < top + s.h {
                        return Some(Pos::new(&b.path, b.par.shown.offset(s.at + 1) - 1));
                    }
                }
            }
        }
        None
    }

    /// The table the caret is in.
    fn table(&self) -> Option<&Area> {
        let path = &self.editor.caret.path;
        let around = |t: &&Area| path.len() > t.path.len() && path.starts_with(&t.path);
        self.sheet
            .tables
            .iter()
            .filter(around)
            .max_by_key(|t| t.path.len())
    }

    // ---- moving ----

    fn sideways(&mut self, on: bool, word: bool, extend: bool, cx: &mut Context<Self>) {
        // A cell that is one with the one above is not on the sheet.
        for _ in 0..200 {
            let before = self.editor.caret.clone();
            self.editor.sideways(on, word, extend);
            if self.editor.caret == before || self.sheet.find(&self.editor.caret.path).is_some() {
                break;
            }
        }
        self.moved(cx);
    }

    fn vertical(&mut self, by: f32, extend: bool, cx: &mut Context<Self>) {
        let caret = &self.editor.caret;
        let (Some((x, ..)), Some(p)) =
            (self.sheet.caret(caret, false), self.sheet.find(&caret.path))
        else {
            return;
        };
        let x = self.goal.unwrap_or(x);
        let line = p.par.line_of(p.par.shown.place(caret.at));
        let l = &p.par.lines[line];
        let y = if by.abs() > 1. {
            p.y + l.y + l.h / 2. + by
        } else if by > 0. {
            match p.par.lines.get(line + 1) {
                Some(next) => p.y + next.y + next.h / 2.,
                None => p.span.1 + 1.,
            }
        } else if line > 0 {
            let l = &p.par.lines[line - 1];
            p.y + l.y + l.h / 2.
        } else {
            p.span.0 - 1.
        };
        let end = Pos::new(&caret.path, usize::MAX);
        let to = match self.sheet.hit(x, y) {
            Some((q, at)) => {
                let to = Pos::new(&q.path, q.par.shown.offset(at));
                // Between two rows the nearest text may be the one it comes from.
                if to == *caret {
                    self.beside(by > 0.)
                } else {
                    Some(to)
                }
            }
            None => Some(end),
        };
        if let Some(to) = to {
            self.go(to, extend, cx);
        }
        self.goal = Some(x);
    }

    /// The beginning of the next paragraph, or the end of the one before.
    fn beside(&self, on: bool) -> Option<Pos> {
        let path = &self.editor.caret.path;
        let at = self.sheet.pars.iter().position(|p| p.path == *path)?;
        let next = if on {
            at.checked_add(1)
        } else {
            at.checked_sub(1)
        };
        let p = self.sheet.pars.get(next?)?;
        let len = if on {
            0
        } else {
            self.editor.par(&p.path)?.len()
        };
        Some(Pos::new(&p.path, len))
    }

    /// Home and End: of the line as it is shown.
    fn row_end(&mut self, end: bool, extend: bool, cx: &mut Context<Self>) {
        let caret = &self.editor.caret;
        let Some(p) = self.sheet.find(&caret.path) else {
            return;
        };
        let shown = &p.par.shown;
        let n = p.par.line_of(shown.place(caret.at));
        let l = &p.par.lines[n];
        let last = n + 1 == p.par.lines.len();
        let place = match end {
            false => l.start,
            true if last => l.end,
            true => l.end.saturating_sub(1).max(l.start),
        };
        let at = if !end && n == 0 {
            0
        } else {
            shown.offset(place)
        };
        self.go(Pos::new(&caret.path.clone(), at), extend, cx);
    }

    // ---- copying ----

    pub fn copy(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(clip) = self.editor.copy() else {
            return false;
        };
        let picture = clip
            .text
            .is_empty()
            .then(|| {
                let (at, _) = self.chosen()?;
                let (name, bytes) = self.editor.media(&self.editor.picture_at(&at)?.rel)?;
                Some(Image::from_bytes(format(&name)?, bytes.to_vec()))
            })
            .flatten();
        let (item, sign) = match picture {
            Some(image) => (
                ClipboardItem::new_image(&image),
                Sign::Picture(image.bytes, 0),
            ),
            None => {
                let (text, name) = (clip.text.replace('\n', "\r\n"), name());
                let item = ClipboardItem::new_string_with_metadata(text, name.clone());
                (item, Sign::Name(name))
            }
        };
        cx.write_to_clipboard(item);
        let sign = match sign {
            Sign::Picture(bytes, _) => Sign::Picture(bytes, copies()),
            sign => sign,
        };
        self.clip = Some((clip, sign));
        true
    }

    /// Puts in what was copied. `plain` leaves its look behind.
    pub fn paste(&mut self, plain: bool, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        let own = self.clip.as_ref().filter(|c| !plain && c.1.on(&item));
        if let Some((clip, _)) = own {
            let clip = clip.clone();
            self.edit(cx, |e| e.paste(&clip));
            return;
        }
        let Some(text) = item.text().filter(|t| !t.is_empty()) else {
            let image = item.into_entries().find_map(|e| match e {
                ClipboardEntry::Image(image) => Some(image),
                _ => None,
            });
            if let Some(image) = image {
                self.insert_picture(image.bytes(), cx);
            }
            return;
        };
        self.edit(cx, |e| e.insert(&text));
    }

    /// Puts a picture in at the size it has, or as wide as the text. False when it is none.
    pub fn insert_picture(&mut self, bytes: &[u8], cx: &mut Context<Self>) -> bool {
        let Some((bytes, end, (w, h))) = crate::photo::ready(bytes) else {
            return false;
        };
        let room = self.room() as f32 / 15.;
        let fit = (room / w as f32).min(1.);
        let emu = |n: u32| (n as f32 * fit * 9525.) as i64;
        self.edit(cx, |e| e.picture(&bytes, end, (emu(w), emu(h))))
            .unwrap_or(false)
    }

    /// How wide the text is, in twentieths of a point.
    pub fn room(&self) -> i32 {
        let page = self.editor.page();
        let of = |part: &str, name: &str, other| {
            let e = page.find(part);
            e.and_then(|e| e.number(name)).unwrap_or(other)
        };
        let margins = of("w:pgMar", "w:left", 1800) + of("w:pgMar", "w:right", 1800);
        (of("w:pgSz", "w:w", 11906) - margins).clamp(600, 31680)
    }

    // ---- finding ----

    pub fn find(&mut self, on: bool, cx: &mut Context<Self>) -> Option<(usize, usize)> {
        let hit = self.editor.find(&self.finding.clone(), on);
        self.moved(cx);
        hit
    }

    /// Which of all places that are looked for is selected, and how many there are.
    pub fn nth(&self) -> Option<(usize, usize)> {
        let all = self.editor.find_all(&self.finding);
        let (a, b) = self.editor.selection();
        let here = |f: &(Vec<usize>, usize, usize)| {
            (&f.0, f.1, &f.0, f.2) == (&a.path, a.at, &b.path, b.at)
        };
        Some((all.iter().position(here)? + 1, all.len()))
    }

    fn look_for(&mut self) {
        let revision = self.editor.revision();
        if self.finding.is_empty() {
            self.hits = None;
            return;
        }
        let same = |h: &(u64, String, _)| h.0 == revision && h.1 == self.finding;
        if self.hits.as_ref().is_some_and(same) {
            return;
        }
        let mut all: HashMap<Vec<usize>, Vec<(usize, usize)>> = HashMap::new();
        for (path, a, b) in self.editor.find_all(&self.finding) {
            all.entry(path).or_default().push((a, b));
        }
        self.hits = Some((revision, self.finding.clone(), all));
    }

    // ---- keys and the mouse ----

    fn key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let (ctrl, shift) = (k.modifiers.control, k.modifiers.shift);
        if k.modifiers.platform || self.composing() {
            return;
        }
        let page = self.high() * 0.9;
        if k.modifiers.alt {
            let heading = k.key.parse::<u8>().ok().filter(|n| ctrl && *n < 7);
            let Some(n) = heading else {
                return;
            };
            self.edit(cx, |e| e.heading(super::edit::Heading::of(n)));
            return cx.stop_propagation();
        }
        match (ctrl, k.key.as_str()) {
            (_, "left") => self.sideways(false, ctrl, shift, cx),
            (_, "right") => self.sideways(true, ctrl, shift, cx),
            (false, "up") => self.vertical(-1., shift, cx),
            (false, "down") => self.vertical(1., shift, cx),
            (false, "pageup") => self.vertical(-page, shift, cx),
            (false, "pagedown") => self.vertical(page, shift, cx),
            (false, "home") => self.row_end(false, shift, cx),
            (false, "end") => self.row_end(true, shift, cx),
            (true, "home") => {
                self.editor.edge(false, shift);
                self.moved(cx);
            }
            (true, "end") => {
                self.editor.edge(true, shift);
                self.moved(cx);
            }
            (_, "backspace") => drop(self.edit(cx, |e| e.delete(false, ctrl))),
            (_, "delete") => drop(self.edit(cx, |e| e.delete(true, ctrl))),
            (true, "enter") => drop(self.edit(cx, Editor::page_break)),
            (false, "enter") if shift => drop(self.edit(cx, Editor::line_break)),
            (false, "enter") => drop(self.edit(cx, Editor::enter)),
            (false, "tab") => self.tab(shift, cx),
            (true, "a") => {
                self.editor.select_all();
                cx.emit(Moved);
                cx.notify();
            }
            (true, "c") => drop(self.copy(cx)),
            (true, "x") => {
                if !self.locked && self.copy(cx) {
                    self.edit(cx, |e| e.delete(true, false));
                }
            }
            (true, "v") => self.paste(shift, cx),
            (true, "z") => self.back(shift, cx),
            (true, "y") => self.back(true, cx),
            (true, "b") => drop(self.edit(cx, Editor::bold)),
            (true, "i") => drop(self.edit(cx, Editor::italic)),
            (true, "u") => drop(self.edit(cx, Editor::underline)),
            (true, "l") => self.align(super::styles::Align::Left, cx),
            (true, "e") => self.align(super::styles::Align::Center, cx),
            (true, "r") => self.align(super::styles::Align::Right, cx),
            (true, "j") => self.align(super::styles::Align::Justify, cx),
            (true, "space") => drop(self.edit(cx, Editor::plain)),
            (true, "." | ">") if shift => self.grow(1, cx),
            (true, "," | "<") if shift => self.grow(-1, cx),
            (true, "]") => self.grow(1, cx),
            (true, "[") => self.grow(-1, cx),
            (false, "escape") if self.editor.selected() => {
                let caret = self.editor.caret.clone();
                self.go(caret, false, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn align(&mut self, align: super::styles::Align, cx: &mut Context<Self>) {
        self.edit(cx, |e| e.align(align));
    }

    /// Makes what is selected one step larger or smaller.
    pub fn grow(&mut self, by: i32, cx: &mut Context<Self>) {
        let now = self.here().look.size;
        let all = SIZES.iter().map(|s| s.1);
        let next = if by > 0 {
            all.filter(|s| *s > now).min()
        } else {
            all.filter(|s| *s < now).max()
        };
        if let Some(size) = next {
            self.edit(cx, |e| e.size(size));
        }
    }

    fn tab(&mut self, back: bool, cx: &mut Context<Self>) {
        if self.table().is_some() {
            self.edit(cx, |e| e.next_cell(!back));
            return;
        }
        let whole = self.editor.spans().len() > 1;
        let begins = self.editor.selection().0.at == 0 && self.editor.in_list();
        self.edit(cx, |e| {
            if whole || begins || back {
                e.indent(!back);
            } else {
                e.insert("\t");
            }
        });
    }

    fn corners(at: Rect) -> [(f32, f32, (f32, f32)); 4] {
        let (r, b) = (at.x + at.w, at.y + at.h);
        [
            (at.x, at.y, (-1., -1.)),
            (r, at.y, (1., -1.)),
            (at.x, b, (-1., 1.)),
            (r, b, (1., 1.)),
        ]
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let (x, y) = (f32::from(e.position.x), f32::from(e.position.y));
        if let Some((top, len)) = self.bar() {
            let own = y - f32::from(self.bounds.top());
            if x > f32::from(self.bounds.right()) - 14. {
                let on = own >= top && own < top + len;
                self.drag = Drag::Bar(if on { own - top } else { len / 2. });
                return self.pull(own, cx);
            }
        }
        let (ox, oy) = self.origin();
        if let Some((pos, at)) = self.chosen().filter(|_| !self.locked) {
            let near =
                |c: &(f32, f32, _)| (c.0 + ox - x).abs() < CORNER && (c.1 + oy - y).abs() < CORNER;
            if let Some(c) = Self::corners(at).into_iter().find(near) {
                self.drag = Drag::Picture {
                    at: pos,
                    from: (x, y),
                    size: (at.w, at.h),
                    way: c.2,
                    now: 1.,
                };
                return;
            }
        }
        if let Some(at) = self.picture_under(e.position) {
            let end = Pos::new(&at.path, at.at + 1);
            self.editor.go(at, false);
            self.editor.go(end, true);
            self.moved(cx);
            self.follow = false;
            return;
        }
        let Some(to) = self.at(e.position) else {
            return;
        };
        match e.click_count {
            2 => self.editor.select_word(to),
            3 => self.editor.select_par(to),
            _ => {
                self.editor.go(to, e.modifiers.shift);
                self.drag = Drag::Select;
            }
        }
        self.moved(cx);
        self.follow = false;
    }

    /// Moves the bar so that it is under the mouse.
    fn pull(&mut self, y: f32, cx: &mut Context<Self>) {
        let (Drag::Bar(within), Some((_, len))) = (&self.drag, self.bar()) else {
            return;
        };
        let all = self.sheet.h + 2. * EDGE - self.high();
        self.scroll.1 = (y - within) / (self.high() - len).max(1.) * all;
        self.clamp();
        cx.notify();
    }

    fn mouse_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.drag == Drag::No {
            return;
        }
        if e.pressed_button != Some(MouseButton::Left) {
            return self.mouse_up(cx);
        }
        let (x, y) = (f32::from(e.position.x), f32::from(e.position.y));
        match &mut self.drag {
            Drag::Bar(_) => {
                let y = y - f32::from(self.bounds.top());
                self.pull(y, cx);
            }
            Drag::Picture {
                from,
                size,
                way,
                now,
                ..
            } => {
                // Along the side it was moved more; the other one goes with it.
                let (dx, dy) = ((x - from.0) * way.0 / size.0, (y - from.1) * way.1 / size.1);
                let by = if dx.abs() > dy.abs() { dx } else { dy };
                *now = (1. + by).max(12. / size.0.min(size.1).max(1.)).min(20.);
                cx.notify();
            }
            _ => {
                if let Some(to) = self.at(e.position) {
                    let (top, bottom) = (
                        f32::from(self.bounds.top()),
                        f32::from(self.bounds.bottom()),
                    );
                    // Beyond an edge the text comes along.
                    let beyond = (y - bottom).max(0.) + (y - top).min(0.);
                    if beyond != 0. {
                        self.scroll.1 += beyond.clamp(-60., 60.);
                        self.clamp();
                    }
                    if self.editor.caret != to || beyond != 0. {
                        self.editor.go(to, true);
                        self.moved(cx);
                        self.follow = false;
                    }
                }
            }
        }
    }

    fn mouse_up(&mut self, cx: &mut Context<Self>) {
        if let Drag::Picture { at, size, now, .. } = std::mem::replace(&mut self.drag, Drag::No) {
            if (now - 1.).abs() > 0.005 {
                let emu = |n: f32| (n * now / self.zoom * 9525.) as i64;
                let size = (emu(size.0), emu(size.1));
                self.edit(cx, |e| e.resize(&at, size));
                self.follow = false;
            }
            cx.notify();
        }
    }

    fn wheel(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        if e.modifiers.control {
            return;
        }
        let (mut x, mut y) = match e.delta {
            ScrollDelta::Pixels(p) => (f32::from(p.x), f32::from(p.y)),
            ScrollDelta::Lines(l) => (l.x * 40., l.y * 40.),
        };
        if e.modifiers.shift && x == 0. {
            (x, y) = (y, 0.);
        }
        self.scroll.0 -= x;
        self.slid |= x != 0.;
        self.scroll.1 -= y;
        self.clamp();
        cx.notify();
    }

    // ---- drawing ----

    fn picture(&mut self, rel: &str, cx: &App) -> Option<Arc<RenderImage>> {
        let editor = &self.editor;
        let read = || {
            let (name, bytes) = editor.media(rel)?;
            let image = Image::from_bytes(format(&name)?, bytes.to_vec());
            image.to_image_data(cx.svg_renderer()).ok()
        };
        self.pictures.entry(rel.into()).or_insert_with(read).clone()
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.bounds = bounds;
        self.lay(window);
        self.clamp();
        if std::mem::take(&mut self.follow) {
            self.reveal();
            self.clamp();
        }
        self.look_for();
        let high = self.high();
        let (ox, oy) = self.origin();
        let rect = |x: f32, y: f32, w: f32, h: f32| {
            Bounds::new(point(px(ox + x), px(oy + y)), size(px(w), px(h)))
        };
        let tall = self.sheet.h.max(high - 2. * EDGE);
        let paper = rect(0., 0., self.sheet.w, tall);
        window.paint_quad(fill(paper, theme::sheet()));
        window.paint_quad(outline(paper, theme::line(), BorderStyle::Solid));
        let (top, bottom) = (
            -oy + f32::from(bounds.top()),
            -oy + f32::from(bounds.bottom()),
        );
        let on = |y: f32, h: f32| y < bottom && y + h > top;
        // The cells of the table that is worked on are seen also when it has no lines.
        if let Some(table) = self.table() {
            let faint = gpui::rgb(0xd5dae1);
            let own =
                |c: &&Area| c.path.len() == table.path.len() + 2 && c.path.starts_with(&table.path);
            for c in self
                .sheet
                .cells
                .iter()
                .filter(own)
                .filter(|c| on(c.at.y, c.at.h))
            {
                let Rect { x, y, w, h, .. } = c.at;
                let lines = [
                    (x, y, w, 1.),
                    (x, y + h, w, 1.),
                    (x, y, 1., h),
                    (x + w, y, 1., h),
                ];
                for (x, y, w, h) in lines {
                    window.paint_quad(fill(rect(x, y, w, h), faint));
                }
            }
        }
        for r in self.sheet.rects.iter().filter(|r| on(r.y, r.h)) {
            window.paint_quad(fill(rect(r.x, r.y, r.w, r.h), rgb(r.color)));
        }

        let spans = self.editor.spans();
        let many = spans.len() > 1;
        let spans: HashMap<Vec<usize>, (usize, usize)> =
            spans.into_iter().map(|(p, a, b)| (p, (a, b))).collect();
        let hits = self.hits.as_ref().map(|h| &h.2);
        let mut shots = Vec::new();
        let mut marks = Vec::new();
        for p in self.sheet.pars.iter().filter(|p| on(p.y, p.par.h)) {
            let place = |&range| p.par.shown.place_range(range);
            let chosen = spans
                .get(&p.path)
                .filter(|s| s.0 < s.1 || many && self.editor.selected());
            let chosen = chosen.map(place);
            let hits = hits.and_then(|h| h.get(&p.path));
            marks.clear();
            for l in p.par.lines.iter().filter(|l| on(p.y + l.y, l.h)) {
                let y = p.y + l.y;
                for &(a, b, color) in &l.backs {
                    window.paint_quad(fill(rect(p.x + a, y, b - a, l.h), rgb(color)));
                }
                let mut mark = |a: usize, b: usize, least: f32, color| {
                    if a <= l.end && b >= l.start && (a < b || least > 0.) {
                        let (a, b) = (l.x(a), l.x(b));
                        let wide = (b - a).max(least);
                        window.paint_quad(fill(rect(p.x + a, y, wide, l.h), color));
                    }
                };
                // Only the first visible line needs to place the paragraph's hits.
                if let Some(hits) = hits.filter(|_| marks.is_empty()) {
                    marks.extend(hits.iter().map(place));
                }
                for &(a, b) in &marks {
                    mark(a, b, 0., theme::marked());
                }
                if let Some((a, b)) = chosen {
                    let color = if hits.is_some() {
                        theme::hit()
                    } else {
                        theme::selection()
                    };
                    mark(a, b, if many { 5. } else { 0. }, color);
                }
                for s in &l.shots {
                    shots.push((s.rel.clone(), rect(p.x + s.x, y + l.base - s.h, s.w, s.h)));
                }
                for f in &l.pieces {
                    let at = point(
                        px(ox + p.x + f.x),
                        px(oy + y + l.base + f.dy) - f.line.ascent,
                    );
                    let tall = f.line.ascent + f.line.descent;
                    let _ = f.line.paint(at, tall, TextAlign::Left, None, window, cx);
                }
                for b in &l.bars {
                    window.paint_quad(fill(rect(p.x + b.x, y + b.y, b.w, b.h), rgb(b.color)));
                }
            }
        }
        let mut seen = HashSet::new();
        for (rel, at) in shots {
            match self.picture(&rel, cx) {
                Some(image) => {
                    let _ = window.paint_image(at, at, Default::default(), image, 0, false);
                }
                None => {
                    window.paint_quad(fill(at, rgb(0xeceef1)));
                    window.paint_quad(outline(at, rgb(0xc4c9d0), BorderStyle::Solid));
                }
            }
            seen.insert(rel);
        }
        // Pictures that are not on the screen are read again when they are.
        self.pictures.retain(|rel, image| {
            let keep = seen.contains(rel);
            if let (false, Some(image)) = (keep, image) {
                let _ = window.drop_image(image.clone());
            }
            keep
        });

        if let Some((_, at)) = self.chosen() {
            let mut at = at;
            if let Drag::Picture { size, way, now, .. } = &self.drag {
                let (w, h) = (size.0 * now, size.1 * now);
                at.x += if way.0 < 0. { at.w - w } else { 0. };
                at.y += if way.1 < 0. { at.h - h } else { 0. };
                (at.w, at.h) = (w, h);
            }
            let blue = theme::button();
            window.paint_quad(outline(
                rect(at.x, at.y, at.w, at.h),
                blue,
                BorderStyle::Solid,
            ));
            if !self.locked {
                for (x, y, _) in Self::corners(at) {
                    let dot = rect(x - CORNER / 2., y - CORNER / 2., CORNER, CORNER);
                    window.paint_quad(fill(dot, rgb(0xffffff)).corner_radii(px(2.)));
                    window.paint_quad(outline(dot, blue, BorderStyle::Solid).corner_radii(px(2.)));
                }
            }
        } else if self.focus.is_focused(window) {
            if let Some((x, y, h)) = self.sheet.caret(&self.editor.caret, false) {
                window.paint_quad(fill(rect(x - 0.75, y, 1.5, h), rgb(0x111111)));
            }
        }
        let corner = self.table_corner();
        if corner != self.corner {
            // The buttons are drawn before the sheet is laid out.
            self.corner = corner;
            let me = cx.entity();
            cx.defer(move |cx| me.update(cx, |_, cx| cx.emit(Moved)));
        }
        if let Some((y, len)) = self.bar() {
            let at = point(bounds.right() - px(9.), bounds.top() + px(y));
            let bar = Bounds::new(at, size(px(6.), px(len)));
            window.paint_quad(fill(bar, theme::faint().opacity(0.4)).corner_radii(px(3.)));
        }
    }

    /// Shows what the input method composes. The document itself changes when it is done.
    fn compose(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.locked || self.composing == text {
            return;
        }
        self.composing = text.into();
        self.follow = true;
        cx.notify();
    }

    pub fn wide(&self) -> f32 {
        self.bounds.size.width.into()
    }

    /// Where the buttons of the table go that the caret is in.
    pub fn table_corner(&self) -> Option<(f32, f32)> {
        if self.locked || self.laid.is_none() {
            return None;
        }
        let t = self.table()?;
        let (ox, oy) = self.origin();
        let (left, top) = (f32::from(self.bounds.left()), f32::from(self.bounds.top()));
        let (x, y) = (ox + t.at.x - left, oy + t.at.y - top);
        let below = y + t.at.h;
        (below > 40. && y < self.high()).then_some((x.max(8.), y - 38.))
    }

    #[cfg(test)]
    pub fn sheet(&self) -> &Sheet {
        &self.sheet
    }
}

/// The sizes Chinese documents name, and the usual ones in points; in half points.
// One language: names that only Chinese has. In English a size is shown in points.
pub const SIZES: &[(&str, u32)] = &[
    ("初号", 84),
    ("小初", 72),
    ("一号", 52),
    ("小一", 48),
    ("二号", 44),
    ("小二", 36),
    ("三号", 32),
    ("小三", 30),
    ("四号", 28),
    ("小四", 24),
    ("五号", 21),
    ("小五", 18),
    ("六号", 15),
    ("8", 16),
    ("10", 20),
    ("11", 22),
    ("20", 40),
    ("28", 56),
    ("48", 96),
    ("72", 144),
];

impl Focusable for WordView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EntityInputHandler for WordView {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        (!self.locked).then_some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.composing()
            .then(|| 0..self.composing.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.compose("", cx);
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.compose("", cx);
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        if !text.is_empty() {
            self.edit(cx, |e| {
                // `1. ` and `- ` at the beginning of a paragraph are the first of a list.
                if text != " " || !e.begin_list() {
                    e.insert(&text);
                }
            });
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.compose(text, cx);
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        // The input method may ask before the text is drawn with what it has.
        self.lay(window);
        let start = self.editor.selection().0;
        let (x, y, h) = self.sheet.caret(&start, true)?;
        let (ox, oy) = self.origin();
        // The list of candidates is put half way down: twice the height is the bottom of the line.
        let at = point(px(ox + x), px(oy + y));
        Some(Bounds::new(at, size(px(1.), px(h * 2.))))
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Render for WordView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let me = cx.entity();
        let page = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let focus = me.read(cx).focus.clone();
                window.handle_input(&focus, ElementInputHandler::new(bounds, me.clone()), cx);
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    me.update(cx, |v, cx| v.paint(bounds, window, cx));
                });
            },
        );
        div()
            .size_full()
            .bg(theme::canvas())
            .track_focus(&self.focus)
            .key_context("word")
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(|v, _, _, cx| v.mouse_up(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|v, _, _, cx| v.mouse_up(cx)))
            .on_scroll(cx.listener(Self::wheel))
            .child(page.size_full())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::word::pack;
    use gpui::{Entity, TestAppContext, VisualTestContext};
    use std::rc::Rc;

    fn open(cx: &mut TestAppContext) -> (Entity<WordView>, &mut VisualTestContext) {
        let editor = Editor::open(Rc::from(pack::new())).unwrap();
        cx.add_window_view(|_, cx| WordView::new(editor, cx))
    }

    #[gpui::test]
    fn typing_with_an_input_method(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        cx.run_until_parked();
        view.update_in(cx, |v, window, cx| {
            v.replace_and_mark_text_in_range(None, "ni hao", None, window, cx);
            let bounds = v.bounds;
            assert!(v.bounds_for_range(0..0, bounds, window, cx).is_some());
            assert_eq!(v.editor.text().trim(), "");
            v.replace_text_in_range(None, "你好", window, cx);
            assert_eq!(v.editor.text().trim(), "你好");
        });
    }

    #[gpui::test]
    fn a_table_is_laid_out_and_walked_through(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        view.update_in(cx, |v, _, cx| {
            let room = v.room();
            v.edit(cx, |e| e.insert_table(2, 3, room));
            v.edit(cx, |e| e.insert("一二三"));
        });
        cx.run_until_parked();
        view.update_in(cx, |v, _, cx| {
            assert_eq!((v.sheet.tables.len(), v.sheet.cells.len()), (1, 6));
            assert!(v.table_corner().is_some());
            let first = v.editor.caret.path.clone();
            v.vertical(1., false, cx);
            let second = v.editor.caret.path.clone();
            assert_eq!(second[1], first[1] + 1, "down goes to the row below");
            assert_eq!(second[2], first[2]);
            v.vertical(-1., false, cx);
            assert_eq!(v.editor.caret.path, first);
            v.tab(false, cx);
            assert_eq!(v.editor.caret.path[2], first[2] + 1);
            // Every place that is shown leads back to itself.
            for p in &v.sheet.pars {
                for at in 0..=v.editor.par(&p.path).unwrap().len() {
                    assert_eq!(p.par.shown.offset(p.par.shown.place(at)), at);
                }
            }
        });
    }

    #[gpui::test]
    fn real_files_are_laid_out(cx: &mut TestAppContext) {
        let Some(folder) = std::env::var_os("FT_DOCX") else {
            return;
        };
        for file in std::fs::read_dir(folder).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_none_or(|e| e != "docx") {
                continue;
            }
            let editor = Editor::open(std::fs::read(&path).unwrap().into()).unwrap();
            let (view, cx) = cx.add_window_view(|_, cx| WordView::new(editor, cx));
            let start = std::time::Instant::now();
            cx.run_until_parked();
            let first = start.elapsed();
            view.update_in(cx, |v, window, cx| {
                let start = std::time::Instant::now();
                v.edit(cx, |e| e.insert("字"));
                v.lay(window);
                let again = start.elapsed();
                let name = path.file_name().unwrap().to_string_lossy();
                println!(
                    "{name}: {} pars, {} tables, {first:?}, {again:?}",
                    v.sheet.pars.len(),
                    v.sheet.tables.len()
                );
                for w in v.sheet.pars.windows(2) {
                    assert!(w[0].path < w[1].path, "{:?} {:?}", w[0].path, w[1].path);
                }
                for p in &v.sheet.pars {
                    assert!(p.y.is_finite() && p.par.h.is_finite() && p.x.is_finite());
                }
            });
        }
    }
}
