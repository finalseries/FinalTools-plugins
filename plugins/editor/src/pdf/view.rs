//! A PDF on the screen: what the mouse and the keys do with it. How it is drawn is in [`super::sheet`].

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    canvas, div, px, App, Bounds, ClipboardEntry, ClipboardItem, ContentMask, Context, CursorStyle,
    Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, Pixels, RenderImage, ScrollDelta, ScrollEvent, Task, Window,
};
use hayro::kurbo::{Point, Rect, Size};

use lang::{trf, Spoken};
use lopdf::ObjectId;
use serde_json::{json, Value};

use super::fonts::Style;
use super::notes::{Kind, Look, Note, LINE, PAD};
use super::paper::Paper;
use super::press::Press;
use super::read::{Index, Text};
use super::sheet::Shots;
use super::words::{Piece, Plan};
use crate::mail::Mail;
use crate::photo;
use crate::plain::{Changed, Look as Face, PlainView};
use crate::theme;
use crate::word::Moved;

/// What the mouse is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    /// Reading: choosing text and what lies on the page.
    #[default]
    Look,
    Mark,
    /// New words.
    Write,
    /// The words the page has.
    Retype,
    /// Puts down the picture that is held.
    Stick,
}

/// Something to say in the line below.
pub struct Told {
    pub what: Spoken,
    pub alarm: bool,
}

/// A text could not be changed. [`PdfView::cover`] does what can be done instead.
pub struct Refused(pub Spoken);

/// What is typed on a page is another text now, which is not in the document yet.
pub struct Typed;

/// What was looked for: which one it is and how many there are.
pub struct Found(pub Option<(usize, usize)>);

impl EventEmitter<Changed> for PdfView {}
impl EventEmitter<Moved> for PdfView {}
impl EventEmitter<Told> for PdfView {}
impl EventEmitter<Refused> for PdfView {}
impl EventEmitter<Typed> for PdfView {}
impl EventEmitter<Found> for PdfView {}

/// A page and a letter of it.
pub(super) type Spot = (usize, usize);

pub(super) enum Drag {
    No,
    Select,
    Bar(f32),
    /// A note from one point to another.
    Move(Point, Point),
    /// A corner of a note, and where it is now.
    Size(Point, Point),
    /// A page beside the others, and the gap it is over.
    Page(usize, Option<usize>),
}

/// What the words that are typed become.
enum Into {
    New,
    Note(usize),
    Piece(Box<(Plan, Piece)>),
}

pub(super) struct Typing {
    pub page: usize,
    pub at: Point,
    pub look: Look,
    into: Into,
    /// How it looked and what it said before.
    was: Look,
    pub field: Entity<PlainView>,
    /// The revision of the field that was told of.
    seen: u64,
}

/// A picture on its way to a page.
pub(super) struct Held {
    bytes: Rc<[u8]>,
    pub image: Arc<RenderImage>,
    /// How large it will be, in points.
    pub size: Size,
}

pub struct PdfView {
    pub(super) focus: FocusHandle,
    pub paper: Paper,
    pub(super) press: Press,
    _mail: Task<()>,
    pub(super) shots: Shots,
    /// How large it is shown; none fits it to the window.
    zoom: Option<f32>,
    pub(super) scroll: (f32, f32),
    pub(super) bounds: Bounds<Pixels>,
    pub(super) tops: Vec<f32>,
    /// A point of a page that is to be at a place of the window.
    anchor: Option<((usize, Point), (f32, f32))>,
    /// The page that is looked at.
    pub(super) here: usize,
    /// How far down and how large the pages were when that was found out: it stays until one goes on.
    here_at: Option<(f32, f32, f32)>,
    /// The pages of which the letters are kept.
    pub(super) near: std::ops::Range<usize>,
    pub(super) texts: HashMap<u64, Rc<Text>>,
    pub(super) indexes: HashMap<u64, Index>,
    /// Paper revision and number of consecutive indexed pages from the start.
    /// Indexes are never evicted, even when the page text is dropped.
    index_prefix: (u64, usize),
    pub(super) notes: HashMap<u64, Rc<Vec<Note>>>,
    pub tool: Tool,
    /// The text that is chosen: where that began and where it ends.
    pub(super) sel: Option<(Spot, Spot)>,
    pub(super) chosen: Option<(usize, usize)>,
    pub(super) drag: Drag,
    pub(super) mouse: Option<gpui::Point<Pixels>>,
    pub(super) typing: Option<Typing>,
    pub(super) held: Option<Held>,
    covering: Option<Typing>,
    /// How new words look, and the colour of marks.
    look: Look,
    pub marker: [f64; 3],
    /// What is looked for, in small letters.
    pub finding: String,
    pub(super) hits: Rc<Vec<(usize, usize, usize)>>,
    /// What the hits are of.
    hit_key: Option<(String, u64)>,
    /// Pages read or read again since the last search, in that revision of the paper.
    pending: Vec<usize>,
    /// It goes on to the next one when all pages are read.
    pub(super) waiting: Option<(String, bool)>,
    /// The pages beside the document.
    pub panel: bool,
    pub(super) panel_scroll: f32,
    pub(super) panel_bounds: Bounds<Pixels>,
    pub(super) strip: Option<(f32, f32)>,
    /// The page that was brought onto the screen beside.
    pub(super) strip_here: usize,
    pub(super) thumb_high: f32,
}

/// What is chosen, for the buttons beside it.
#[derive(Clone, Debug, PartialEq)]
pub enum Chosen {
    Text,
    Note(Kind, Option<Look>),
    /// Words that are being typed.
    Typing(Look),
    /// Words of the page that are being changed.
    Changing,
}

pub(super) fn tuple(p: gpui::Point<Pixels>) -> (f32, f32) {
    (p.x.into(), p.y.into())
}

impl PdfView {
    pub fn new(paper: Paper, cx: &mut Context<Self>) -> PdfView {
        let mail = Mail::default();
        let sender = mail.clone();
        let press = Press::new(paper.file(), move |done| sender.send(done));
        let task = cx.spawn(async move |view, cx| loop {
            let done = mail.next().await;
            if view
                .update(cx, |v: &mut PdfView, cx| v.came(done, cx))
                .is_err()
            {
                return;
            }
        });
        PdfView {
            focus: cx.focus_handle(),
            paper,
            press,
            _mail: task,
            shots: Shots::default(),
            zoom: None,
            scroll: (0., 0.),
            bounds: Bounds::default(),
            tops: Vec::new(),
            anchor: None,
            here: 0,
            here_at: None,
            near: 0..0,
            texts: HashMap::new(),
            indexes: HashMap::new(),
            index_prefix: (0, 0),
            notes: HashMap::new(),
            tool: Tool::Look,
            sel: None,
            chosen: None,
            drag: Drag::No,
            mouse: None,
            typing: None,
            held: None,
            covering: None,
            look: Look::default(),
            marker: MARKERS[0],
            finding: String::new(),
            hits: Rc::default(),
            hit_key: None,
            pending: Vec::new(),
            waiting: None,
            panel: true,
            panel_scroll: 0.,
            panel_bounds: Bounds::default(),
            strip: None,
            strip_here: 0,
            thumb_high: 0.,
        }
    }

    pub fn locked(&self) -> bool {
        self.paper.locked.is_some()
    }

    pub(super) fn tell(
        &self,
        what: impl std::convert::Into<Spoken>,
        alarm: bool,
        cx: &mut Context<Self>,
    ) {
        let what = what.into();
        cx.emit(Told { what, alarm });
    }

    /// Something was changed, or was to be.
    fn done<T>(&mut self, result: Result<T, Spoken>, cx: &mut Context<Self>) -> Option<T> {
        let known: Vec<u64> = self.paper.leaves().iter().map(|l| l.rev).collect();
        self.notes.retain(|rev, _| known.contains(rev));
        self.here = self.here.min(known.len() - 1);
        cx.notify();
        match result {
            Ok(done) => {
                cx.emit(Changed);
                // Removing a page or undoing an edit can leave no more reads to wait for.
                if self.waiting.is_some() {
                    let view = cx.entity();
                    cx.defer(move |cx| view.update(cx, Self::resume_find));
                }
                Some(done)
            }
            Err(why) => {
                self.tell(why, true, cx);
                None
            }
        }
    }

    pub fn back(&mut self, redo: bool, cx: &mut Context<Self>) {
        if let Some(typing) = &self.typing {
            return typing.field.update(
                cx,
                |field, cx| {
                    if redo {
                        field.redo(cx)
                    } else {
                        field.undo(cx)
                    }
                },
            );
        }
        self.covering = None;
        let Some(page) = self.paper.back(redo) else {
            return;
        };
        self.forget();
        self.done(Ok(()), cx);
        self.show(page, None);
    }

    /// What was chosen may not be there any more.
    fn forget(&mut self) {
        (self.sel, self.chosen) = (None, None);
        self.drag = Drag::No;
    }

    // ---- where things are ----

    /// How many pixels of the window a point is.
    pub fn scale(&self) -> f32 {
        if let Some(zoom) = self.zoom {
            return zoom * 96. / 72.;
        }
        let widest = self.paper.widest();
        let room = f32::from(self.bounds.size.width) - 2. * super::sheet::EDGE;
        // A small page is not blown up.
        (room / widest).clamp(0.1, 96. / 72. * 1.25)
    }

    pub fn zoom(&self) -> f32 {
        self.scale() * 72. / 96.
    }

    /// None fits it to the window. The point under the mouse stays there, or the one in the middle.
    pub fn set_zoom(&mut self, zoom: Option<f32>, cx: &mut Context<Self>) {
        let (w, h) = tuple(self.bounds.bottom_right());
        let (x, y) = tuple(self.bounds.origin);
        let middle = gpui::point(px((x + w) / 2.), px((y + h) / 2.));
        let at = self
            .mouse
            .filter(|m| self.bounds.contains(m))
            .unwrap_or(middle);
        if let Some(spot) = self.spot(at) {
            self.anchor = Some((spot, tuple(at)));
        }
        self.zoom = zoom.map(|z| ((z * 100.).round() / 100.).clamp(0.1, 6.));
        cx.notify();
    }

    /// Lays the pages out below one another.
    pub(super) fn lay(&mut self) {
        self.thumb_high = self.thumb_most();
        let scale = self.scale();
        self.tops.clear();
        let mut y = super::sheet::EDGE;
        for leaf in self.paper.leaves() {
            self.tops.push(y);
            y += leaf.size.1 as f32 * scale + super::sheet::GAP;
        }
        self.tops.push(y - super::sheet::GAP + super::sheet::EDGE);
        if let Some(((page, p), (x, y))) = self.anchor.take() {
            let page = page.min(self.paper.leaves().len() - 1);
            self.scroll.1 =
                self.tops[page] + p.y as f32 * scale - (y - f32::from(self.bounds.top()));
            let wide = self.across();
            let left = (wide - self.paper.leaves()[page].size.0 as f32 * scale) / 2.;
            self.scroll.0 = left + p.x as f32 * scale - (x - f32::from(self.bounds.left()));
        }
        self.clamp();
    }

    fn across(&self) -> f32 {
        let wide = self.paper.widest() * self.scale() + 2. * super::sheet::EDGE;
        wide.max(f32::from(self.bounds.size.width))
    }

    fn clamp(&mut self) {
        let high = f32::from(self.bounds.size.height);
        let all = self.tops.last().copied().unwrap_or(0.);
        self.scroll.1 = self.scroll.1.clamp(0., (all - high).max(0.));
        let wide = self.across();
        let over = (wide - f32::from(self.bounds.size.width)).max(0.);
        self.scroll.0 = self.scroll.0.clamp(0., over);
        let now = Some((self.scroll.1, self.scale(), high));
        if std::mem::replace(&mut self.here_at, now) == now {
            return;
        }
        let middle = self.scroll.1 + high / 2.;
        let here = self.tops.partition_point(|t| *t <= middle).max(1) - 1;
        self.here = here.min(self.paper.leaves().len() - 1);
        // The end is the last page, however small that is.
        if all > high && self.scroll.1 >= all - high - 1. {
            self.here = self.paper.leaves().len() - 1;
        } else if self.scroll.1 <= 1. {
            self.here = 0;
        }
    }

    /// Where a page is in the window.
    pub(super) fn frame(&self, page: usize) -> (f32, f32, f32, f32) {
        let scale = self.scale();
        let leaf = &self.paper.leaves()[page];
        let (w, h) = (leaf.size.0 as f32 * scale, leaf.size.1 as f32 * scale);
        let x = (self.across() - w) / 2. - self.scroll.0 + f32::from(self.bounds.left());
        let y = self.tops.get(page).copied().unwrap_or(0.) - self.scroll.1;
        (x, y + f32::from(self.bounds.top()), w, h)
    }

    /// The page nearest to a point of the window, and the point there.
    pub(super) fn spot(&self, p: gpui::Point<Pixels>) -> Option<(usize, Point)> {
        if self.tops.is_empty() {
            return None;
        }
        let (x, y) = tuple(p);
        let below = y - f32::from(self.bounds.top()) + self.scroll.1 + super::sheet::GAP / 2.;
        let page = self.tops.partition_point(|t| *t <= below).max(1) - 1;
        let page = page.min(self.paper.leaves().len() - 1);
        let (left, top, ..) = self.frame(page);
        let scale = f64::from(self.scale());
        let at = Point::new(f64::from(x - left) / scale, f64::from(y - top) / scale);
        Some((page, at))
    }

    /// The same, when it is on the page.
    fn on(&self, p: gpui::Point<Pixels>) -> Option<(usize, Point)> {
        let (page, at) = self.spot(p)?;
        let (w, h) = self.paper.leaves()[page].size;
        Rect::new(0., 0., w, h).contains(at).then_some((page, at))
    }

    /// Brings a page onto the screen, or a part of it.
    pub fn show(&mut self, page: usize, part: Option<Rect>) {
        self.lay();
        let Some(top) = self.tops.get(page).copied() else {
            return;
        };
        let high = f32::from(self.bounds.size.height);
        let Some(part) = part else {
            let end = self.tops[page + 1];
            // Where enough of it is seen it stays.
            let seen = end.min(self.scroll.1 + high) - top.max(self.scroll.1);
            if seen < high * 0.5 && seen < end - top - super::sheet::GAP {
                self.scroll.1 = top - super::sheet::GAP;
                self.clamp();
            }
            // Also where several are seen at once.
            self.here = page;
            return;
        };
        let scale = self.scale();
        let (a, b) = (top + part.y0 as f32 * scale, top + part.y1 as f32 * scale);
        if a < self.scroll.1 + 20. || b > self.scroll.1 + high - 20. {
            self.scroll.1 = a - high / 3.;
        }
        let (x, _, _, _) = self.frame(page);
        let left = x + part.x0 as f32 * scale - f32::from(self.bounds.left());
        let right = x + part.x1 as f32 * scale - f32::from(self.bounds.left());
        if left < 10. || right > f32::from(self.bounds.size.width) - 10. {
            self.scroll.0 += left - 40.;
        }
        self.clamp();
        self.here = page;
    }

    /// A part of a page in the window.
    pub(super) fn boxed(&self, page: usize, r: Rect) -> Bounds<Pixels> {
        let (x, y, ..) = self.frame(page);
        let s = self.scale();
        let at = gpui::point(px(x + r.x0 as f32 * s), px(y + r.y0 as f32 * s));
        Bounds::new(
            at,
            gpui::size(px(r.width() as f32 * s), px(r.height() as f32 * s)),
        )
    }

    // ---- what is on the pages ----

    /// The letters of a page. It is read here when it was not yet: that is as quick as drawing the window once.
    pub(super) fn text(&mut self, page: usize) -> Rc<Text> {
        let leaf = &self.paper.leaves()[page];
        if let Some(text) = self.texts.get(&leaf.rev) {
            return text.clone();
        }
        let text = match leaf.source() {
            super::paper::Source::File(n) => Text::of(&self.paper.file().pages()[n]),
            super::paper::Source::Own(own) => Text::of(&own.pages()[0]),
        };
        let text = Rc::new(text);
        self.texts.insert(leaf.rev, text.clone());
        text
    }

    pub(super) fn notes(&mut self, page: usize) -> Rc<Vec<Note>> {
        let rev = self.paper.leaves()[page].rev;
        if let Some(notes) = self.notes.get(&rev) {
            return notes.clone();
        }
        let notes = if self.locked() {
            Vec::new()
        } else {
            self.paper.notes(page)
        };
        let notes = Rc::new(notes);
        self.notes.insert(rev, notes.clone());
        notes
    }

    fn note(&mut self) -> Option<(usize, Note)> {
        let (page, nth) = self.chosen?;
        let note = self.notes(page).iter().find(|n| n.nth == nth).cloned();
        Some((page, note?))
    }

    fn note_at(&mut self, page: usize, p: Point) -> Option<Note> {
        let notes = self.notes(page);
        let hit = |n: &&Note| match &*n.boxes {
            [] => n.rect.contains(p),
            parts => parts.iter().any(|b| b.contains(p)),
        };
        notes.iter().rev().find(hit).cloned()
    }

    /// The letters that are chosen on a page.
    pub(super) fn chosen_on(&self, page: usize, letters: usize) -> std::ops::Range<usize> {
        let Some((a, b)) = self.sel else { return 0..0 };
        let (a, b) = (a.min(b), a.max(b));
        if page < a.0 || page > b.0 {
            return 0..0;
        }
        let from = if page == a.0 { a.1 } else { 0 };
        let to = if page == b.0 { b.1 } else { letters };
        from.min(letters)..to.min(letters)
    }

    pub fn selected(&mut self) -> String {
        let Some((a, b)) = self.sel else {
            return String::new();
        };
        let mut out = Vec::new();
        for page in a.0.min(b.0)..=a.0.max(b.0) {
            let text = self.text(page);
            out.push(text.words(self.chosen_on(page, text.letters.len())));
        }
        out.join("\n")
    }

    pub fn copy(&mut self, cx: &mut Context<Self>) {
        let text = self.selected();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text.replace('\n', "\r\n")));
            self.tell(lang::Text::new("已复制", "Copied"), false, cx);
        }
    }

    /// What is chosen, and the box around it in the window.
    pub fn chosen(&mut self) -> Option<(Chosen, Bounds<Pixels>)> {
        if let Some(typing) = &self.typing {
            if let Into::Piece(piece) = &typing.into {
                return Some((Chosen::Changing, self.boxed(typing.page, piece.1.rect)));
            }
            let row = typing.look.size * LINE;
            let area = Rect::from_origin_size(typing.at, (60., row));
            return Some((
                Chosen::Typing(typing.look.clone()),
                self.boxed(typing.page, area),
            ));
        }
        if !matches!(self.drag, Drag::No) {
            return None;
        }
        if let Some((page, note)) = self.note() {
            return Some((
                Chosen::Note(note.kind, note.look),
                self.boxed(page, note.rect),
            ));
        }
        let (a, b) = self.sel.filter(|s| s.0 != s.1)?;
        let page = b.0;
        let text = self.text(page);
        let range = self.chosen_on(page, text.letters.len());
        let boxes = text.boxes(range);
        let all = boxes.iter().copied().reduce(|a, b| a.union(b))?;
        let all = self.boxed(page, all);
        if a.0 == b.0 && all.size.height < self.bounds.size.height * 0.6 {
            return Some((Chosen::Text, all));
        }
        // Beside the end the mouse is at.
        let part = if b >= a { boxes.last() } else { boxes.first() };
        Some((Chosen::Text, self.boxed(page, *part?)))
    }

    /// The part of the window the pages are in.
    pub fn room(&self) -> Bounds<Pixels> {
        self.bounds
    }

    /// How much of the window is left of that.
    pub fn beside(&self) -> f32 {
        if self.panel {
            super::sheet::PANEL
        } else {
            0.
        }
    }

    // ---- changes ----

    pub fn set_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        if !self.settled(cx) || self.locked() && tool != Tool::Look {
            return;
        }
        if tool == Tool::Mark && self.sel.is_some_and(|s| s.0 != s.1) {
            // What is chosen already is what is meant.
            self.mark(self.marker, cx);
            return;
        }
        self.tool = tool;
        self.chosen = None;
        self.sel = None;
        if tool != Tool::Stick {
            self.held = None;
        }
        self.hint(cx);
        cx.emit(Moved);
        cx.notify();
    }

    /// Tells what the tool does.
    fn hint(&mut self, cx: &mut Context<Self>) {
        let hint = match self.tool {
            Tool::Look => return self.tell(Spoken::default(), false, cx),
            Tool::Mark => lang::Text::new(
                "拖过文字就涂上颜色，按 Esc 结束",
                "Drag over text to highlight it. Press Esc when you’re done",
            ),
            Tool::Write => lang::Text::new("点一下要写字的地方", "Click where you want to write"),
            Tool::Retype => {
                lang::Text::new("点一下要改的那行字", "Click the line you want to change")
            }
            Tool::Stick => lang::Text::new(
                "点一下要放的地方，按 Esc 取消",
                "Click where you want to put it. Press Esc to cancel",
            ),
        };
        self.tell(hint, false, cx);
    }

    /// Marks the text that is chosen.
    pub fn mark(&mut self, color: [f64; 3], cx: &mut Context<Self>) {
        if let Some((page, note)) = self.note().filter(|n| n.1.kind == Kind::Mark) {
            let done = self.paper.recolor(page, &note, color);
            if self.done(done, cx).is_some() {
                self.marker = color;
            }
            return;
        }
        self.marker = color;
        let Some((a, b)) = self.sel.take() else {
            return;
        };
        for page in a.0.min(b.0)..=a.0.max(b.0) {
            self.sel = Some((a, b));
            let text = self.text(page);
            let boxes = text.boxes(self.chosen_on(page, text.letters.len()));
            self.sel = None;
            if !boxes.is_empty() {
                let done = self.paper.highlight(page, &boxes, color);
                self.done(done, cx);
            }
        }
        cx.emit(Moved);
    }

    /// Takes away the note that is chosen.
    pub fn remove(&mut self, cx: &mut Context<Self>) {
        self.typing = None;
        if let Some((page, nth)) = self.chosen.take() {
            let done = self.paper.unnote(page, nth);
            self.done(done, cx);
            cx.emit(Moved);
        }
    }

    /// Changes how the words look that are typed or chosen.
    pub fn restyle(&mut self, change: impl FnOnce(&mut Look), cx: &mut Context<Self>) {
        if let Some(typing) = &mut self.typing {
            change(&mut typing.look);
            self.look = Look {
                text: String::new(),
                wide: None,
                fill: None,
                ..typing.look.clone()
            };
            cx.emit(Typed);
            cx.notify();
            return;
        }
        if let Some((page, note)) = self.note() {
            if let Some(mut look) = note.look {
                change(&mut look);
                let done = self
                    .paper
                    .rewrite(page, note.nth, note.rect.origin(), &look);
                self.done(done, cx);
            }
        }
    }

    /// Begins to type words.
    fn type_in(
        &mut self,
        page: usize,
        at: Point,
        look: Look,
        into: Into,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let single = matches!(into, Into::Piece(_));
        let face = self.face(page, at, &look, single);
        let field = cx.new(|cx| PlainView::over(&look.text, face, single, cx));
        let focus = field.focus_handle(cx);
        window.focus(&focus, cx);
        // The mouse would give the keys to the pages again.
        window.prevent_default();
        cx.observe(&field, |view, field, cx| {
            let now = field.read(cx).buffer.revision();
            if let Some(typing) = &mut view.typing {
                if typing.field == field && std::mem::replace(&mut typing.seen, now) != now {
                    cx.emit(Typed);
                }
            }
            cx.notify();
        })
        .detach();
        self.typing = Some(Typing {
            page,
            at,
            was: look.clone(),
            look,
            into,
            seen: field.read(cx).buffer.revision(),
            field,
        });
        self.sel = None;
        if !single {
            self.tell(
                lang::Text::new(
                    "点别处或按 Esc 完成",
                    "Click elsewhere or press Esc when you’re done",
                ),
                false,
                cx,
            );
        }
        cx.emit(Moved);
        cx.notify();
    }

    fn face(&self, page: usize, at: Point, look: &Look, single: bool) -> Face {
        let s = f64::from(self.scale());
        let [r, g, b] = look.color.map(|c| (c * 255.) as u32);
        // Up to the edge of the page.
        let room = self.paper.leaves()[page].size.0 - at.x - 2. * PAD - 4.;
        Face {
            family: look.style.shown(),
            bold: look.style.bold,
            slanted: look.style.slanted,
            size: (look.size * s) as f32,
            row: (look.size * LINE * s) as f32,
            color: gpui::rgb(r << 16 | g << 8 | b).into(),
            wide: (!single).then_some((look.wide.unwrap_or(room).max(look.size) * s) as f32),
        }
    }

    /// The box words are typed in: where it is and what it hides.
    pub(super) fn typed(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<(Bounds<Pixels>, Option<gpui::Hsla>)> {
        let typing = self.typing.as_ref()?;
        let single = matches!(typing.into, Into::Piece(_));
        let face = self.face(typing.page, typing.at, &typing.look, single);
        let (page, at) = (typing.page, typing.at);
        let (wide, high) = typing.field.update(cx, |f, cx| {
            f.set_look(face, cx);
            f.extent(window)
        });
        let s = self.scale();
        let pad = (PAD as f32) * s;
        let mut area = self.boxed(page, Rect::from_origin_size(at, (0., 0.)));
        area.origin += gpui::point(px(pad), px(pad));
        area.size = gpui::size(px((wide + 6. * s).max(12. * s)), px(high));
        let mut behind = typing.look.fill.map(paint);
        if let Into::Piece(piece) = &typing.into {
            let old = self.boxed(page, piece.1.rect);
            area.size.width = area.size.width.max(old.size.width);
            behind = Some(self.ground(page, piece.1.rect).into());
        }
        Some((area, behind))
    }

    /// The colour of the paper around a text.
    fn ground(&self, page: usize, near: Rect) -> gpui::Rgba {
        let leaf = &self.paper.leaves()[page];
        let at = Point::new(near.x0 - 1.5, near.y0 - 0.5);
        self.shots
            .color(leaf.rev, at)
            .unwrap_or(gpui::rgb(0xffffff))
    }

    /// Whether something is being typed.
    pub fn typing(&self) -> bool {
        self.typing.is_some()
    }

    /// Whether something is typed that the document does not have.
    pub fn unsettled(&self, cx: &App) -> bool {
        let new = |t: &Typing| {
            let text = t.field.read(cx).buffer.text();
            match &t.into {
                Into::New => !text.trim().is_empty(),
                Into::Note(_) => text != t.was.text || t.look != t.was,
                Into::Piece(piece) => text != piece.1.text,
            }
        };
        self.refused() || self.typing.as_ref().is_some_and(new)
    }

    /// How the words that are typed will look.
    fn typed_look(&self, typing: &Typing, cx: &App) -> Look {
        let mut look = Look {
            text: typing.field.read(cx).buffer.text(),
            ..typing.look.clone()
        };
        if look.wide.is_none() {
            // Lines that came to the edge of the page end there.
            let room = self.paper.leaves()[typing.page].size.0 - typing.at.x - 2. * PAD - 4.;
            let mut set = super::fonts::Set::new(look.style);
            if super::notes::lines(&mut set, &look).1 > room {
                look.wide = Some(room.max(look.size));
            }
        }
        look
    }

    /// What is being typed and not in the document yet, or did not go in, to go on with it after the program ended:
    /// null when there is nothing.
    pub fn pending(&self, cx: &App) -> Value {
        let say = |page: usize, at: Point, text: &str, look: &Look| {
            json!({
                "page": page,
                "at": [at.x, at.y],
                "text": text,
                "size": look.size,
                "color": look.color,
                "fill": look.fill,
                "wide": look.wide,
                "style": look.style.code(),
            })
        };
        let piece = |page: usize, piece: &Piece, text: &str| {
            let (at, look) = Self::over(piece);
            let mut out = say(page, at, text, &look);
            out["letter"] = json!(piece.letters.start);
            out["old"] = json!(piece.text);
            out
        };
        let Some(typing) = self
            .typing
            .as_ref()
            .or(self.covering.as_ref())
            .filter(|_| self.unsettled(cx))
        else {
            return Value::Null;
        };
        let text = typing.field.read(cx).buffer.text();
        match &typing.into {
            Into::New => say(typing.page, typing.at, &text, &typing.look),
            Into::Note(nth) => {
                let mut out = say(typing.page, typing.at, &text, &typing.look);
                out["note"] = json!(nth);
                out
            }
            Into::Piece(old) => piece(typing.page, &old.1, &text),
        }
    }

    /// Goes on with what [`PdfView::pending`] gave.
    pub fn go_on(&mut self, was: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let numbers =
            |v: &Value| -> Option<Vec<f64>> { v.as_array()?.iter().map(Value::as_f64).collect() };
        let color = |v: &Value| <[f64; 3]>::try_from(numbers(v)?).ok();
        let read = || {
            let page = was["page"].as_u64()? as usize;
            let [x, y] = numbers(&was["at"])?.try_into().ok()?;
            let look = Look {
                text: was["text"].as_str()?.into(),
                size: was["size"].as_f64().filter(|s| (1. ..1000.).contains(s))?,
                color: color(&was["color"])?,
                fill: color(&was["fill"]),
                wide: was["wide"].as_f64(),
                style: Style::from_code(was["style"].as_str()?)?,
            };
            (page < self.paper.leaves().len()).then_some((page, Point::new(x, y), look))
        };
        let Some((page, at, look)) = read() else {
            return;
        };
        // It is seen when the pages are there.
        let seen = Some(((page, at), (60., 260.)));
        if let (Some(letter), Some(old)) = (was["letter"].as_u64(), was["old"].as_str()) {
            let letter = letter as usize;
            self.retype(page, |_| Some(letter), Some(look.text.clone()), window, cx);
            let same = |t: &Typing| matches!(&t.into, Into::Piece(p) if p.1.text == old);
            if self.typing.as_ref().is_some_and(same) {
                self.anchor = seen;
                return;
            }
            self.typing = None;
        }
        let nth = was["note"].as_u64().map(|n| n as usize);
        let note = self
            .notes(page)
            .iter()
            .find(|n| Some(n.nth) == nth)
            .cloned();
        let old = note.and_then(|n| Some((n.nth, n.look?)));
        let into = old.as_ref().map_or(Into::New, |o| Into::Note(o.0));
        self.chosen = old.as_ref().map(|o| (page, o.0));
        self.type_in(page, at, look, into, window, cx);
        if let (Some(typing), Some((_, look))) = (&mut self.typing, old) {
            typing.was = look;
        }
        self.anchor = seen;
    }

    /// Where the words of a piece are typed, and how they look.
    fn over(piece: &Piece) -> (Point, Look) {
        let look = Look {
            text: piece.text.clone(),
            size: piece.size,
            color: piece.color,
            fill: None,
            wide: None,
            style: piece.style,
        };
        let y = piece.rect.center().y - piece.size * LINE / 2. - PAD;
        (Point::new(piece.rect.x0 - PAD, y), look)
    }

    /// Puts what is typed on the page.
    pub fn settle(&mut self, cx: &mut Context<Self>) {
        let Some(typing) = self.typing.take() else {
            return;
        };
        cx.notify();
        cx.emit(Moved);
        let look = self.typed_look(&typing, cx);
        let (page, at) = (typing.page, typing.at);
        let empty = look.text.trim().is_empty();
        match typing.into {
            Into::New if empty => {}
            Into::New => {
                let done = self.paper.write_words(page, at, &look);
                if let Some(nth) = self.done(done, cx) {
                    self.chosen = Some((page, nth));
                } else {
                    self.typing = Some(typing);
                }
            }
            Into::Note(nth) => {
                let same = self
                    .notes(page)
                    .iter()
                    .any(|n| n.nth == nth && n.look.as_ref() == Some(&look));
                if !same {
                    let done = if empty {
                        self.paper.unnote(page, nth)
                    } else {
                        self.paper.rewrite(page, nth, at, &look)
                    };
                    if self.done(done, cx).is_none() {
                        self.typing = Some(typing);
                        return;
                    }
                }
                self.chosen = (!empty).then_some((page, nth));
            }
            Into::Piece(ref piece) => {
                let (plan, piece) = &**piece;
                if look.text == piece.text {
                    return;
                }
                match self.paper.retype(page, plan, piece, &look.text) {
                    Ok(()) => {
                        self.done(Ok(()), cx);
                    }
                    Err(why) => {
                        self.covering = Some(typing);
                        cx.emit(Refused(why));
                    }
                }
            }
        }
    }

    /// Puts words over the ones that could not be changed.
    pub fn cover(&mut self, cx: &mut Context<Self>) {
        let Some(typing) = &self.covering else {
            return;
        };
        let Into::Piece(piece) = &typing.into else {
            return;
        };
        let page = typing.page;
        let text = typing.field.read(cx).buffer.text();
        let (at, look) = self.cover_look(page, &piece.1, text);
        let done = self.paper.write_words(page, at, &look);
        if let Some(nth) = self.done(done, cx) {
            self.covering = None;
            self.chosen = Some((page, nth));
        }
    }

    /// The words that lie over a piece, and where.
    fn cover_look(&self, page: usize, piece: &Piece, text: String) -> (Point, Look) {
        let ground = self.ground(page, piece.rect);
        let row = piece.size * LINE;
        let mut look = Look {
            text,
            size: piece.size,
            color: piece.color,
            fill: Some([ground.r, ground.g, ground.b].map(f64::from)),
            wide: None,
            style: piece.style,
        };
        let mut set = super::fonts::Set::new(look.style);
        let own = super::notes::lines(&mut set, &look).1;
        look.wide = Some(piece.rect.width().max(piece.size).max(own + 0.5));
        let y = piece.rect.center().y - row / 2. - PAD;
        (Point::new(piece.rect.x0 - PAD, y), look)
    }

    /// Whether something could not be changed, and nobody said yet what to do.
    pub fn refused(&self) -> bool {
        self.covering.is_some()
    }

    /// Goes on typing what did not go in.
    pub fn uncover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(typing) = self.covering.take() {
            window.focus(&typing.field.focus_handle(cx), cx);
            self.typing = Some(typing);
            cx.emit(Moved);
            cx.notify();
        }
    }

    /// Leaves the words of the page as they were.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        self.typing = None;
        self.hint(cx);
        cx.emit(Typed);
        cx.emit(Moved);
        cx.notify();
    }

    /// The tool that is at work: words are written after it was put away.
    pub fn at_work(&self) -> Tool {
        match &self.typing {
            Some(typing) if !matches!(typing.into, Into::Piece(_)) => Tool::Write,
            _ => self.tool,
        }
    }

    /// Takes a picture in the hand, to be put where the mouse goes. `sign` is one of a signature.
    pub fn hold(&mut self, bytes: &[u8], sign: bool, cx: &mut Context<Self>) -> bool {
        let Some((_, _, image)) = photo::read(bytes) else {
            return false;
        };
        let (w, h) = (f64::from(image.width()), f64::from(image.height()));
        let page = self.paper.leaves()[self.here].size;
        let most = if sign {
            130f64.min(page.0 * 0.4)
        } else {
            page.0 * 0.6
        };
        let shrink = (most / (w * 0.75)).min(page.1 * 0.6 / (h * 0.75));
        let shrink = if sign { shrink } else { shrink.min(1.) };
        // What follows the mouse need not be as fine as what is put down.
        let small = image.thumbnail(800, 800).to_rgba8();
        self.set_tool(Tool::Stick, cx);
        if self.tool != Tool::Stick {
            return false;
        }
        self.held = Some(Held {
            bytes: bytes.into(),
            image: super::sheet::picture(small),
            size: Size::new(w * 0.75 * shrink, h * 0.75 * shrink),
        });
        true
    }

    pub(super) fn held_at(&self, page: usize, p: Point) -> Option<Rect> {
        let size = self.held.as_ref()?.size;
        let (w, h) = self.paper.leaves()[page].size;
        let x = (p.x - size.width / 2.).clamp(0., (w - size.width).max(0.));
        let y = (p.y - size.height / 2.).clamp(0., (h - size.height).max(0.));
        Some(Rect::from_origin_size((x, y), size))
    }

    // ---- pages ----

    pub fn here(&self) -> usize {
        self.here
    }

    /// The page that is looked at, wherever it goes.
    pub fn here_id(&self) -> ObjectId {
        self.paper.leaves()[self.here].id
    }

    /// An unsuccessful edit still belongs to this page, either in the field or awaiting a cover decision.
    pub(crate) fn settled(&mut self, cx: &mut Context<Self>) -> bool {
        self.settle(cx);
        !self.typing() && !self.refused()
    }

    pub fn turn(&mut self, quarters: i64, cx: &mut Context<Self>) {
        if !self.settled(cx) {
            return;
        }
        self.forget();
        let here = self.here;
        let done = self.paper.turn(here, quarters);
        self.done(done, cx);
        self.show(here, None);
    }

    pub fn remove_page(&mut self, cx: &mut Context<Self>) {
        if !self.settled(cx) {
            return;
        }
        self.forget();
        let here = self.here;
        let done = self.paper.remove(here);
        if self.done(done, cx).is_some() {
            self.tell(
                Spoken::of(|| {
                    trf!(
                        "已删除第 {} 页，Ctrl+Z 可以撤销",
                        "Deleted page {}. Undo with Ctrl+Z",
                        here + 1
                    )
                }),
                false,
                cx,
            );
        }
    }

    fn shift_page(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if !self.settled(cx) {
            return;
        }
        self.forget();
        let done = self.paper.shift(from, to);
        self.done(done, cx);
        self.show(if to > from { to - 1 } else { to }, None);
    }

    /// Puts the pages of another file after one of these.
    pub fn insert(&mut self, after: ObjectId, bytes: &[u8], cx: &mut Context<Self>) {
        if !self.settled(cx) {
            return;
        }
        self.forget();
        let at = self.paper.leaves().iter().position(|l| l.id == after);
        let Some(at) = at.map(|at| at + 1) else {
            return self.tell(
                lang::Text::new(
                    "要插在后面的那一页已经不在了，没有插入",
                    "Nothing was inserted, because the page it was to follow is gone",
                ),
                true,
                cx,
            );
        };
        let done = self.paper.insert(at, bytes);
        if let Some(count) = self.done(done, cx) {
            let pages = Spoken::of(|| {
                trf!(
                    zh: ("已插入 {count} 页"),
                    en: ("Inserted {}", lang::count(count, "page", "pages"))
                )
            });
            self.tell(pages, false, cx);
            self.show(at, None);
        }
    }

    // ---- finding ----

    pub(super) fn first_unread(&mut self) -> usize {
        let revision = self.paper.revision();
        let (known, mut first) = self.index_prefix;
        if known != revision {
            first = 0;
        }
        let pages = self.paper.leaves();
        while first < pages.len() && self.indexes.contains_key(&pages[first].rev) {
            first += 1;
        }
        self.index_prefix = (revision, first);
        first
    }

    fn all_read(&mut self) -> bool {
        self.first_unread() == self.paper.leaves().len()
    }

    pub(super) fn indexed(&mut self, rev: u64, index: Index, page: Option<usize>) {
        self.indexes.insert(rev, index);
        if let Some((query, revision)) = &self.hit_key {
            if *revision != self.paper.revision() {
                // Even if an undo restores the old revision before the next paint,
                // this page number belongs to a different arrangement.
                self.hit_key = None;
            } else if !query.is_empty() {
                self.pending.extend(page);
            }
        }
    }

    pub(super) fn look_for(&mut self, cx: &mut Context<Self>) {
        self.cancel_changed_search(cx);
        let revision = self.paper.revision();
        if matches!(&self.hit_key, Some((q, r)) if q == &self.finding && *r == revision) {
            if self.pending.is_empty() {
                return;
            }
            self.pending.sort_unstable();
            self.pending.dedup();
            let hits = Rc::make_mut(&mut self.hits);
            for page in self.pending.drain(..) {
                let index = &self.indexes[&self.paper.leaves()[page].rev];
                let found = index
                    .find(&self.finding)
                    .into_iter()
                    .map(|(a, b)| (page, a, b));
                if hits.last().is_none_or(|h| h.0 < page) {
                    hits.extend(found);
                } else {
                    // A late page, or a fresh reading of one already shown.
                    let from = hits.partition_point(|h| h.0 < page);
                    let to = hits.partition_point(|h| h.0 <= page);
                    hits.splice(from..to, found);
                }
            }
            return;
        }
        self.pending.clear();
        let mut hits = Vec::new();
        if !self.finding.is_empty() {
            for (page, leaf) in self.paper.leaves().iter().enumerate() {
                if let Some(index) = self.indexes.get(&leaf.rev) {
                    let found = index.find(&self.finding).into_iter();
                    hits.extend(found.map(|(a, b)| (page, a, b)));
                }
            }
        }
        self.hits = hits.into();
        self.hit_key = Some((self.finding.clone(), revision));
    }

    fn cancel_changed_search(&mut self, cx: &mut Context<Self>) {
        if matches!(&self.waiting, Some((query, _)) if query != &self.finding) {
            self.waiting = None;
            // Clear the waiting message without reporting a failed search.
            self.tell(Spoken::default(), false, cx);
        }
    }

    /// Goes to the next place that is looked for. While pages are still read it says [`Found`] when it knows.
    pub fn find(&mut self, on: bool, cx: &mut Context<Self>) -> Option<Option<(usize, usize)>> {
        cx.notify();
        if !self.press.can_search(self.paper.leaves()) {
            self.waiting = None;
            self.tell(
                lang::Text::new(
                    "无法读取所有页面的文字，不能完成查找",
                    "Not all pages have text that can be read, so the search isn’t complete",
                ),
                true,
                cx,
            );
            return Some(None);
        }
        if !self.all_read() {
            self.waiting = Some((self.finding.clone(), on));
            return None;
        }
        self.waiting = None;
        self.look_for(cx);
        let hits = self.hits.clone();
        if hits.is_empty() {
            return Some(None);
        }
        let from = self.sel.map_or(
            (self.here, 0),
            |(a, b)| if on { a.max(b) } else { a.min(b) },
        );
        // look_for keeps page order. Within a page, Index::find returns both
        // starts and ends in order, with ties when a letter holds several matches.
        let nth = if on {
            hits.partition_point(|h| (h.0, h.1) < from) % hits.len()
        } else {
            hits.partition_point(|h| (h.0, h.2) <= from)
                .checked_sub(1)
                .unwrap_or(hits.len() - 1)
        };
        let (page, a, b) = hits[nth];
        self.sel = Some(((page, a), (page, b)));
        self.chosen = None;
        let part = self.text(page).boxes(a..b).first().copied();
        self.show(page, part);
        Some(Some((nth + 1, hits.len())))
    }

    /// After an index arrives or the set of pages changes.
    pub(super) fn resume_find(&mut self, cx: &mut Context<Self>) {
        self.cancel_changed_search(cx);
        let Some((_, on)) = self.waiting else {
            return;
        };
        if !self.all_read() {
            return;
        }
        if let Some(found) = self.find(on, cx) {
            cx.emit(Found(found));
        }
    }

    // ---- the mouse ----

    /// The points of a note that are taken to make it another size.
    pub(super) fn corners(note: &Note) -> Vec<Point> {
        let r = note.rect;
        match note.kind {
            Kind::Picture => vec![
                (r.x0, r.y0).into(),
                (r.x1, r.y0).into(),
                (r.x0, r.y1).into(),
                (r.x1, r.y1).into(),
            ],
            Kind::Words if note.look.is_some() => vec![(r.x1, r.center().y).into()],
            _ => Vec::new(),
        }
    }

    /// What a note becomes when one of its corners is pulled.
    pub(super) fn pulled(note: &Note, corner: Point, to: Point) -> Rect {
        let r = note.rect;
        if note.kind == Kind::Words {
            return Rect::new(r.x0, r.y0, to.x.max(r.x0 + 20.), r.y1);
        }
        let other = Point::new(r.x0 + r.x1 - corner.x, r.y0 + r.y1 - corner.y);
        let (was, now) = (corner - other, to - other);
        // As far as the mouse went along the line between the two corners.
        let by = (now.dot(was) / was.hypot2()).max(12. / r.width().max(r.height()));
        Rect::from_points(other, other + was * by)
    }

    fn corner_at(&mut self, p: gpui::Point<Pixels>) -> Option<Point> {
        let (page, note) = self.note()?;
        let near = |c: &Point| {
            let c = self
                .boxed(page, Rect::from_origin_size(*c, (0., 0.)))
                .origin;
            let (dx, dy) = tuple(c - p);
            dx.abs() < 8. && dy.abs() < 8.
        };
        Self::corners(&note).into_iter().find(near)
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let was = self.typing.is_some();
        if !self.settled(cx) {
            return window.prevent_default();
        }
        window.focus(&self.focus, cx);
        cx.notify();
        cx.emit(Moved);
        if let Some((y, len)) = self.bar() {
            if e.position.x > self.bounds.right() - px(14.) {
                let at = f32::from(e.position.y - self.bounds.top());
                let grip = if (y..y + len).contains(&at) {
                    at - y
                } else {
                    len / 2.
                };
                self.drag = Drag::Bar(grip);
                return self.pull(at - grip, cx);
            }
        }
        if let Some(corner) = self.corner_at(e.position) {
            self.drag = Drag::Size(corner, corner);
            return;
        }
        let Some((page, p)) = self.spot(e.position) else {
            return;
        };
        let on = self.on(e.position).is_some();
        if on {
            self.here = page;
        }
        match self.tool {
            Tool::Stick => {
                let area = self.held_at(page, p).filter(|_| on);
                // Beside the pages it stays in the hand.
                if let Some((area, held)) = area.and_then(|a| Some((a, self.held.take()?))) {
                    let done = self.paper.stick(page, area, &held.bytes);
                    let done = self.done(done, cx);
                    self.set_tool(Tool::Look, cx);
                    self.chosen = done.map(|nth| (page, nth));
                }
            }
            Tool::Write if on => {
                let note = self.note_at(page, p).filter(|n| n.look.is_some());
                if let Some(note) = note {
                    return self.retouch(page, note, window, cx);
                }
                // The end of what was typed before, not the beginning of more.
                if was {
                    return self.set_tool(Tool::Look, cx);
                }
                let look = self.look.clone();
                let at = Point::new(
                    (p.x - PAD).max(0.),
                    (p.y - PAD - look.size * LINE / 2.).max(0.),
                );
                self.type_in(page, at, look, Into::New, window, cx);
                self.tool = Tool::Look;
            }
            Tool::Retype if on => self.retype(page, |t| t.near(p), None, window, cx),
            Tool::Write | Tool::Retype => {}
            Tool::Look | Tool::Mark => {
                let note = self
                    .note_at(page, p)
                    .filter(|_| self.tool == Tool::Look && on);
                if let Some(note) = note {
                    self.sel = None;
                    self.chosen = Some((page, note.nth));
                    if e.click_count == 2 && note.look.is_some() {
                        return self.retouch(page, note, window, cx);
                    }
                    if note.kind != Kind::Mark {
                        self.drag = Drag::Move(p, p);
                    }
                    return;
                }
                self.chosen = None;
                let text = self.text(page);
                let at = text.at(p);
                if e.click_count >= 2 {
                    let letter = text
                        .under(p)
                        .unwrap_or(at.min(text.letters.len().max(1) - 1));
                    let (a, b) = match e.click_count {
                        2 => text.word(letter),
                        _ => {
                            let line = text.letters.get(letter).map_or(0, |l| l.line as usize);
                            let line = if text.lines.is_empty() {
                                0..0
                            } else {
                                text.line(line)
                            };
                            (line.start, line.end)
                        }
                    };
                    self.sel = Some(((page, a), (page, b)));
                    if self.tool == Tool::Mark {
                        self.mark(self.marker, cx);
                    }
                    return;
                }
                let from = self
                    .sel
                    .filter(|_| e.modifiers.shift)
                    .map_or((page, at), |s| s.0);
                self.sel = Some((from, (page, at)));
                self.drag = Drag::Select;
            }
        }
    }

    /// Types on in words that were put on the page.
    fn retouch(&mut self, page: usize, note: Note, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(look) = note.look {
            self.chosen = Some((page, note.nth));
            self.type_in(
                page,
                note.rect.origin(),
                look,
                Into::Note(note.nth),
                window,
                cx,
            );
        }
    }

    /// Types on in words of the page itself: those `near` finds. `text` is what they were to be when that did not work.
    fn retype(
        &mut self,
        page: usize,
        near: impl FnOnce(&Text) -> Option<usize>,
        text: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let made = self.paper.plan(page).and_then(|plan| {
            let near =
                near(&plan.text).ok_or(lang::Text::new("这里没有字", "There’s no text here"))?;
            let piece = self.paper.piece(page, &plan, near)?;
            Ok((plan, piece))
        });
        match made {
            Ok((plan, piece)) => {
                let (at, mut look) = Self::over(&piece);
                look.text = text.unwrap_or(look.text);
                self.type_in(
                    page,
                    at,
                    look,
                    Into::Piece(Box::new((plan, piece))),
                    window,
                    cx,
                );
                self.tell(
                    lang::Text::new("Enter 确定，Esc 取消", "Enter to confirm, Esc to cancel"),
                    false,
                    cx,
                );
            }
            Err(why) => self.tell(why, true, cx),
        }
    }

    pub(super) fn bar(&self) -> Option<(f32, f32)> {
        let high = f32::from(self.bounds.size.height);
        let all = self.tops.last().copied()?;
        if all <= high {
            return None;
        }
        let len = (high * high / all).max(36.);
        Some(((high - len) * self.scroll.1 / (all - high), len))
    }

    fn pull(&mut self, y: f32, cx: &mut Context<Self>) {
        let high = f32::from(self.bounds.size.height);
        if let Some((_, len)) = self.bar() {
            let all = self.tops.last().copied().unwrap_or(0.);
            self.scroll.1 = y / (high - len).max(1.) * (all - high);
            self.clamp();
            cx.notify();
        }
    }

    fn mouse_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.mouse = Some(e.position);
        if e.pressed_button != Some(MouseButton::Left) {
            if !matches!(self.drag, Drag::No | Drag::Page(..)) {
                self.mouse_up(cx);
            }
            if matches!(self.tool, Tool::Stick | Tool::Retype) {
                cx.notify();
            }
            return;
        }
        let at = f32::from(e.position.y - self.bounds.top());
        let spot = self.spot(e.position);
        match &mut self.drag {
            Drag::No | Drag::Page(..) => return,
            Drag::Bar(grip) => {
                let grip = *grip;
                return self.pull(at - grip, cx);
            }
            Drag::Select => {
                // Beyond an edge the pages come along.
                let high = f32::from(self.bounds.size.height);
                if at < 0. || at > high {
                    self.scroll.1 += if at < 0. { at } else { at - high };
                    self.clamp();
                }
                if let (Some((page, p)), Some((from, _))) = (spot, self.sel) {
                    let to = self.text(page).at(p);
                    self.sel = Some((from, (page, to)));
                }
            }
            Drag::Move(..) | Drag::Size(..) => {
                let Some((page, _)) = self.chosen else { return };
                let (x, y, ..) = self.frame(page);
                let s = f64::from(self.scale());
                let (mx, my) = tuple(e.position);
                let now = Point::new(f64::from(mx - x) / s, f64::from(my - y) / s);
                if let Drag::Move(_, to) | Drag::Size(_, to) = &mut self.drag {
                    *to = now;
                }
            }
        }
        cx.notify();
    }

    /// Where the note that is dragged will be.
    pub(super) fn dragged(&mut self) -> Option<(usize, Rect, Rect)> {
        let (page, note) = self.note()?;
        let to = match self.drag {
            Drag::Move(a, b) => {
                let (w, h) = self.paper.leaves()[page].size;
                let by = b - a;
                let r = note.rect;
                // It stays on its page.
                let x = by.x.clamp((-r.x0).min(0.), (w - r.x1).max(0.));
                let y = by.y.clamp((-r.y0).min(0.), (h - r.y1).max(0.));
                r + hayro::kurbo::Vec2::new(x, y)
            }
            Drag::Size(a, b) => Self::pulled(&note, a, b),
            _ => note.rect,
        };
        Some((page, note.rect, to))
    }

    fn mouse_up(&mut self, cx: &mut Context<Self>) {
        let dragged = self.dragged();
        match std::mem::replace(&mut self.drag, Drag::No) {
            Drag::Move(..) | Drag::Size(..) => {
                if let (Some((page, was, to)), Some((_, nth))) = (dragged, self.chosen) {
                    let far = (to.origin() - was.origin()).hypot()
                        + (to.size() - was.size()).to_vec2().hypot();
                    if far * f64::from(self.scale()) > 2. {
                        let done = self.paper.place(page, nth, to);
                        self.done(done, cx);
                    }
                }
            }
            Drag::Select => {
                if self.sel.is_some_and(|s| s.0 == s.1) {
                    self.sel = None;
                } else if self.tool == Tool::Mark {
                    self.mark(self.marker, cx);
                }
            }
            _ => {}
        }
        cx.emit(Moved);
        cx.notify();
    }

    fn wheel(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        if e.modifiers.control {
            return;
        }
        let (mut x, mut y) = match e.delta {
            ScrollDelta::Pixels(p) => tuple(p),
            ScrollDelta::Lines(l) => (l.x * 48., l.y * 48.),
        };
        if e.modifiers.shift {
            (x, y) = (y, 0.);
        }
        self.scroll.0 -= x;
        self.scroll.1 -= y;
        self.clamp();
        cx.emit(Moved);
        cx.notify();
    }

    // ---- the pages beside ----

    pub(super) fn panel_down(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.settled(cx) {
            return window.prevent_default();
        }
        window.focus(&self.focus, cx);
        if let Some(page) = self.thumb_at(e.position) {
            self.show_page(page, cx);
            if !self.locked() {
                self.drag = Drag::Page(page, None);
            }
        }
    }

    /// Goes to the top of a page.
    pub fn show_page(&mut self, page: usize, cx: &mut Context<Self>) {
        self.lay();
        self.scroll.1 = self.tops[page.min(self.tops.len() - 2)] - super::sheet::GAP;
        self.clamp();
        // At the end of a file it may not be in the middle.
        self.here = page;
        cx.emit(Moved);
        cx.notify();
    }

    pub(super) fn panel_move(
        &mut self,
        e: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Drag::Page(from, _) = self.drag {
            if e.pressed_button != Some(MouseButton::Left) {
                self.drag = Drag::No;
            } else {
                let gap = self.thumb_gap(e.position);
                self.drag = Drag::Page(from, Some(gap).filter(|g| *g != from && *g != from + 1));
            }
            cx.notify();
        }
    }

    pub(super) fn panel_up(&mut self, cx: &mut Context<Self>) {
        // What is pulled on a page also ends outside of the panel, and is not the panel's to end.
        if let Drag::Page(from, to) = self.drag {
            self.drag = Drag::No;
            if let Some(to) = to {
                self.shift_page(from, to, cx);
            }
            cx.notify();
        }
    }

    // ---- the keys ----

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let (ctrl, shift) = (k.modifiers.control, k.modifiers.shift);
        if k.modifiers.alt || k.modifiers.platform {
            return;
        }
        let key = k.key.as_str();
        if let Some(typing) = &self.typing {
            if typing.field.read(cx).composing() {
                return;
            }
            let piece = matches!(typing.into, Into::Piece(_));
            match key {
                "escape" if piece => self.cancel(cx),
                "escape" => self.settle(cx),
                "enter" if piece || ctrl => self.settle(cx),
                _ => return,
            }
            if !self.typing() {
                window.focus(&self.focus, cx);
            }
            cx.emit(Moved);
            cx.notify();
            return cx.stop_propagation();
        }
        let high = f32::from(self.bounds.size.height);
        let by = match (ctrl, key) {
            (true, "c") => {
                self.copy(cx);
                return cx.stop_propagation();
            }
            (true, "a") => {
                let page = self.here;
                let all = self.text(page).letters.len();
                self.sel = Some(((page, 0), (page, all)));
                self.chosen = None;
                self.tell(
                    lang::Text::new("选中了这一页的文字", "Selected the text on this page"),
                    false,
                    cx,
                );
                cx.emit(Moved);
                cx.notify();
                return cx.stop_propagation();
            }
            (true, "v") => {
                self.paste(cx);
                return cx.stop_propagation();
            }
            (true, "z") => {
                self.back(shift, cx);
                return cx.stop_propagation();
            }
            (true, "y") => {
                self.back(true, cx);
                return cx.stop_propagation();
            }
            (_, "home") => -1e9,
            (_, "end") => 1e9,
            (true, _) => return,
            (_, "escape") => {
                if self.tool != Tool::Look {
                    self.set_tool(Tool::Look, cx);
                }
                self.forget();
                cx.emit(Moved);
                cx.notify();
                return cx.stop_propagation();
            }
            (_, "delete" | "backspace") if self.chosen.is_some() => {
                self.remove(cx);
                return cx.stop_propagation();
            }
            (_, "up" | "down" | "left" | "right") if self.chosen.is_some() => {
                self.nudge(key, if shift { 10. } else { 1. }, cx);
                return cx.stop_propagation();
            }
            (_, "up") => -48.,
            (_, "down") => 48.,
            (_, "left" | "right") => {
                self.scroll.0 += if key == "left" { -48. } else { 48. };
                0.
            }
            (_, "pageup") => 40. - high,
            (_, "pagedown") => high - 40.,
            (_, "space") if shift => 40. - high,
            (_, "space") => high - 40.,
            _ => {
                let tool = match key {
                    "v" => Tool::Look,
                    "h" => Tool::Mark,
                    "t" => Tool::Write,
                    "e" => Tool::Retype,
                    _ => return,
                };
                self.set_tool(tool, cx);
                return cx.stop_propagation();
            }
        };
        self.scroll.1 += by;
        self.clamp();
        cx.emit(Moved);
        cx.notify();
        cx.stop_propagation();
    }

    fn nudge(&mut self, key: &str, by: f64, cx: &mut Context<Self>) {
        let Some((page, note)) = self.note().filter(|n| n.1.kind != Kind::Mark) else {
            return;
        };
        let by = match key {
            "up" => (0., -by),
            "down" => (0., by),
            "left" => (-by, 0.),
            _ => (by, 0.),
        };
        let to = note.rect + hayro::kurbo::Vec2::from(by);
        let done = self.paper.place(page, note.nth, to);
        self.done(done, cx);
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        for entry in item.entries() {
            if let ClipboardEntry::Image(image) = entry {
                self.hold(&image.bytes, false, cx);
                return;
            }
        }
    }

    /// Which way the mouse looks.
    fn cursor(&mut self) -> CursorStyle {
        match self.tool {
            Tool::Write => return CursorStyle::Crosshair,
            Tool::Stick => return CursorStyle::PointingHand,
            Tool::Mark | Tool::Retype => return CursorStyle::IBeam,
            Tool::Look => {}
        }
        let Some(mouse) = self.mouse else {
            return CursorStyle::Arrow;
        };
        if let Some(corner) = self.corner_at(mouse) {
            let Some((_, note)) = self.note() else {
                return CursorStyle::Arrow;
            };
            let middle = note.rect.center();
            return match note.kind {
                Kind::Words => CursorStyle::ResizeLeftRight,
                _ if (corner.x < middle.x) == (corner.y < middle.y) => {
                    CursorStyle::ResizeUpLeftDownRight
                }
                _ => CursorStyle::ResizeUpRightDownLeft,
            };
        }
        let Some((page, p)) = self.on(mouse) else {
            return CursorStyle::Arrow;
        };
        if self.note_at(page, p).is_some() {
            return CursorStyle::PointingHand;
        }
        let rev = self.paper.leaves()[page].rev;
        let over = self
            .texts
            .get(&rev)
            .is_some_and(|t| t.lines.iter().any(|l| l.1.contains(p)));
        if over {
            CursorStyle::IBeam
        } else {
            CursorStyle::Arrow
        }
    }
}

/// The colours to mark text with.
pub const MARKERS: [[f64; 3]; 4] = [
    [1., 0.88, 0.35],
    [0.68, 0.93, 0.55],
    [0.62, 0.86, 1.],
    [1., 0.74, 0.82],
];

pub(super) fn paint(c: [f64; 3]) -> gpui::Hsla {
    let [r, g, b] = c.map(|c| (c * 255.).round() as u32);
    gpui::rgb(r << 16 | g << 8 | b).into()
}

impl Focusable for PdfView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for PdfView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let me = cx.entity();
        let page = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    me.update(cx, |v, cx| v.paint(bounds, window, cx));
                });
            },
        );
        self.lay();
        let origin = self.bounds.origin;
        let field =
            self.typed(window, cx)
                .zip(self.typing.as_ref())
                .map(|((at, behind), typing)| {
                    div()
                        .absolute()
                        .left(at.left() - origin.x)
                        .top(at.top() - origin.y)
                        .w(at.size.width)
                        .h(at.size.height)
                        .when_some(behind, |d, color| d.bg(color))
                        .child(typing.field.clone())
                        .child(
                            div()
                                .absolute()
                                .inset(px(-2.))
                                .border_1()
                                .border_color(theme::button())
                                .rounded(px(2.)),
                        )
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                });
        let cursor = self.cursor();
        let sheets = div()
            .id("pages")
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .overflow_hidden()
            .bg(theme::canvas())
            .cursor(cursor)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(|v, _, _, cx| v.mouse_up(cx)))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| {
                    if !matches!(v.drag, Drag::No | Drag::Page(..)) {
                        v.mouse_up(cx);
                    }
                }),
            )
            .on_scroll(cx.listener(Self::wheel))
            .child(page.size_full())
            .children(field);
        div()
            .size_full()
            .flex()
            .track_focus(&self.focus)
            .key_context("pdf")
            .on_key_down(cx.listener(Self::key))
            .children(self.panel.then(|| self.panel_box(cx)))
            .child(sheets)
    }
}

#[cfg(test)]
mod search_tests {
    use super::*;
    use crate::pdf::press::Done;
    use crate::pdf::tests::{sample, HELLO};
    use gpui::TestAppContext;

    fn open(cx: &mut TestAppContext) -> Entity<PdfView> {
        let paper = Paper::open(sample(&[HELLO, "", HELLO, HELLO], 0)).unwrap();
        cx.new(|cx| PdfView::new(paper, cx))
    }

    fn delivery(v: &mut PdfView, page: usize) -> Done {
        let rev = v.paper.leaves()[page].rev;
        let index = v.text(page).index();
        Done::Read(rev, Text::default(), index)
    }

    fn check(v: &mut PdfView, cx: &mut Context<PdfView>) {
        v.look_for(cx);
        let mut expected = Vec::new();
        let mut first = v.paper.leaves().len();
        for (page, leaf) in v.paper.leaves().iter().enumerate() {
            if let Some(index) = v.indexes.get(&leaf.rev) {
                for (a, b) in index.find(&v.finding) {
                    expected.push((page, a, b));
                }
            } else {
                first = first.min(page);
            }
        }
        assert_eq!(v.first_unread(), first);
        assert_eq!(*v.hits, expected);
        assert!(v.hits.is_sorted_by_key(|h| (h.0, h.1)));
        assert!(v.hits.is_sorted_by_key(|h| (h.0, h.2)));
    }

    #[gpui::test]
    fn jumps_use_the_first_matching_start_and_last_matching_end(cx: &mut TestAppContext) {
        open(cx).update(cx, |v, cx| {
            v.finding = "hello".into();
            for page in [3, 0, 1] {
                let done = delivery(v, page);
                v.came(done, cx);
            }
            check(v, cx);
            v.here = 2;
            assert_eq!(v.find(true, cx), None);

            // The late page has three matches starting at the same letter.
            let mut text = Text::of(&v.paper.file().pages()[2]);
            text.letters[0].text = "hellohelloH".into();
            let index = text.index();
            let rev = v.paper.leaves()[2].rev;
            v.came(Done::Read(rev, text, index), cx);
            assert_eq!(v.sel, Some(((2, 0), (2, 1))));
            check(v, cx);
            assert_eq!(&v.hits[1..4], &[(2, 0, 1), (2, 0, 1), (2, 0, 5)]);

            for (start, end, next, previous) in [
                ((2, 0), (2, 0), 2, 1),
                ((2, 1), (2, 1), 5, 3),
                ((2, 2), (2, 4), 5, 3),
                ((3, 0), (2, 1), 5, 3),
                ((0, 0), (3, 5), 1, 5),
            ] {
                v.sel = Some((start, end));
                assert_eq!(v.find(true, cx), Some(Some((next, 5))));
                v.sel = Some((start, end));
                assert_eq!(v.find(false, cx), Some(Some((previous, 5))));
            }
            v.finding.clear();
            assert_eq!(v.find(true, cx), Some(None));
            assert_eq!(v.find(false, cx), Some(None));
        });
    }

    #[gpui::test]
    fn unread_page_moves_ahead_of_the_indexed_pages(cx: &mut TestAppContext) {
        open(cx).update(cx, |v, cx| {
            v.finding = "hello".into();
            assert_eq!(v.find(true, cx), None);
            for (page, first) in [(2, 0), (1, 0), (1, 0), (0, 3)] {
                let done = delivery(v, page);
                v.came(done, cx);
                assert_eq!(v.first_unread(), first);
            }
            let late = delivery(v, 3);
            v.paper.shift(3, 0).unwrap();
            assert_eq!(v.first_unread(), 0);
            v.paper.turn(0, 1).unwrap();
            v.came(late, cx);
            assert!(v.waiting.is_some());
            assert_eq!(v.first_unread(), 0);
            v.paper.back(false).unwrap();
            v.resume_find(cx);
            assert!(v.waiting.is_none());
            assert_eq!(v.sel, Some(((0, 0), (0, 5))));
            v.paper.back(true).unwrap();
            assert_eq!(v.first_unread(), 0);
            v.paper.back(false).unwrap();
            assert!(v.all_read());
            v.paper.insert(1, &sample(&[HELLO], 0)).unwrap();
            assert_eq!(v.first_unread(), 1);
        });
    }

    #[gpui::test]
    fn batches_replace_reread_pages_in_document_order(cx: &mut TestAppContext) {
        open(cx).update(cx, |v, cx| {
            v.finding = "o".into();
            check(v, cx);
            for batch in [&[3, 1][..], &[2, 0, 2], &[3, 2, 1, 0]] {
                for &page in batch {
                    let done = delivery(v, page);
                    v.came(done, cx);
                }
                check(v, cx);
            }
            assert!(v.hits.len() > 3);
            let rev = v.paper.leaves()[2].rev;
            v.came(Done::Read(rev, Text::default(), Index::default()), cx);
            check(v, cx);
            let done = delivery(v, 2);
            v.came(done, cx);
            check(v, cx);
            for query in ["", "  ", "world  second", "o"] {
                v.finding = query.into();
                check(v, cx);
            }
        });
    }

    #[gpui::test]
    fn late_indexes_follow_edits_and_undo_between_paints(cx: &mut TestAppContext) {
        open(cx).update(cx, |v, cx| {
            v.finding = "o".into();
            check(v, cx);
            let first = delivery(v, 0);
            let last = delivery(v, 3);
            let middle = delivery(v, 2);
            v.came(first, cx);
            v.paper.shift(3, 0).unwrap();
            v.came(last, cx);
            v.paper.back(false).unwrap();
            check(v, cx);
            v.paper.back(true).unwrap();
            check(v, cx);
            v.paper.remove(3).unwrap();
            check(v, cx);
            v.came(middle, cx);
            check(v, cx);
            v.paper.back(false).unwrap();
            check(v, cx);
            let old = delivery(v, 0);
            v.paper.turn(0, 1).unwrap();
            v.came(old, cx);
            check(v, cx);
            let rotated = delivery(v, 0);
            v.came(rotated, cx);
            check(v, cx);
            v.paper.back(false).unwrap();
            check(v, cx);
        });
    }

    #[gpui::test]
    fn deleting_the_last_unread_page_completes_a_waiting_jump(cx: &mut TestAppContext) {
        let view = open(cx);
        view.update(cx, |v, cx| {
            v.finding = "hello".into();
            for page in [0, 3, 2] {
                let done = delivery(v, page);
                v.came(done, cx);
            }
            check(v, cx);
            assert_eq!(v.find(true, cx), None);
            v.here = 1;
            v.remove_page(cx);
        });
        view.update(cx, |v, cx| {
            assert!(v.waiting.is_none());
            assert_eq!(v.sel, Some(((1, 0), (1, 5))));
            check(v, cx);
        });
    }

    #[gpui::test]
    fn waiting_jump_uses_latest_query_and_final_batch_before_paint(cx: &mut TestAppContext) {
        let view = open(cx);
        let (send, messages) = std::sync::mpsc::channel();
        let _watch = cx.update(|cx| {
            cx.subscribe(&view, move |_, told: &Told, _| {
                send.send((told.what.clone(), told.alarm)).unwrap();
            })
        });
        view.update(cx, |v, cx| {
            v.finding = "wide".into();
            assert_eq!(v.find(true, cx), None);
            v.finding.clear();
            check(v, cx);
            assert!(v.waiting.is_none());
            v.finding = "world".into();
            assert_eq!(v.find(true, cx), None);
            v.finding = "hello".into();
            let last = delivery(v, 3);
            v.came(last, cx);
            assert!(v.waiting.is_none());
            check(v, cx);
            assert_eq!(v.find(false, cx), None);
            for page in [2, 0, 0, 1] {
                assert!(v.sel.is_none());
                let done = delivery(v, page);
                v.came(done, cx);
            }
            assert_eq!(v.sel, Some(((3, 0), (3, 5))));
            assert_eq!(*v.hits, [(0, 0, 5), (2, 0, 5), (3, 0, 5)]);
            assert_eq!(v.find(true, cx), Some(Some((1, 3))));
            assert_eq!(v.find(false, cx), Some(Some((3, 3))));
        });
        // Both closing the search and typing a different query dismiss the waiting message.
        let cleared = messages.try_iter().collect::<Vec<_>>();
        assert_eq!(
            cleared,
            [(Spoken::default(), false), (Spoken::default(), false)]
        );
    }
}
