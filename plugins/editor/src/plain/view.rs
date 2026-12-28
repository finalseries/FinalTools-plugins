//! Drawing plain text, and turning keys, the mouse and the input method into changes of it.

use std::collections::HashMap;
use std::ops::Range;

use gpui::prelude::*;
use gpui::{
    canvas, div, fill, font, point, px, size, App, Bounds, ClipboardItem, ContentMask, Context,
    CursorStyle, ElementInputHandler, EntityInputHandler, FocusHandle, Focusable, Font,
    FontFallbacks, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point,
    ScrollDelta, ScrollEvent, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window,
    WrappedLine,
};

use super::buffer::{found, Buffer, Place};
use crate::theme;

const PAD: f32 = 28.;
/// Columns between the stops of a tab.
const TAB: usize = 4;

/// A line as it was laid out, with spaces for its tabs.
struct Laid {
    line: WrappedLine,
    /// Each tab's source byte offset and the total extra bytes through that tab.
    tabs: Vec<(usize, usize)>,
}

/// Where a byte of the text is when every tab before it is spaces.
fn shown(tabs: &[(usize, usize)], at: usize) -> usize {
    let before = tabs.partition_point(|&(offset, _)| offset < at);
    at + tabs[..before].last().map_or(0, |&(_, extra)| extra)
}

impl Laid {
    fn shown(&self, at: usize) -> usize {
        shown(&self.tabs, at)
    }

    fn real(&self, shown: usize) -> usize {
        let mut more = 0;
        for &(at, extra) in &self.tabs {
            let start = at + more;
            if shown <= start {
                break;
            }
            let wide = extra - more + 1;
            if shown < start + wide {
                // Nearer to its beginning or to its end.
                return at + usize::from(shown - start > wide / 2);
            }
            more = extra;
        }
        shown - more
    }

    /// Where a place in the text is: across, and down from the top of the line.
    fn spot(&self, at: usize, row: f32) -> (f32, f32) {
        let spot = self.line.position_for_index(self.shown(at), px(row));
        spot.map_or((0., 0.), |p| (f32::from(p.x), f32::from(p.y)))
    }

    fn wrap(&self, n: usize) -> usize {
        let end = self.line.wrap_boundaries()[n];
        self.line.runs()[end.run_ix].glyphs[end.glyph_ix].index
    }

    /// The boxes of a part: left, right and row. `on` is a selection that goes on in the next line.
    fn rows(&self, range: Range<usize>, row: f32, on: bool) -> Vec<(f32, f32, usize)> {
        let nth = |y: f32| (y / row).round() as usize;
        let (from, first) = self.spot(range.start, row);
        let (to, last) = self.spot(range.end, row);
        let (first, last) = (nth(first), nth(last));
        let boxes = (first..=last).map(|n| {
            let a = if n == first { from } else { 0. };
            let b = if n == last {
                to + if on { 6. } else { 0. }
            } else {
                let end = self.line.position_for_index(self.wrap(n), px(row));
                end.map_or(0., |p| f32::from(p.x))
            };
            (a, b, n)
        });
        boxes.filter(|(a, b, _)| b > a).collect()
    }

    // Like GPUI's x_for_index, take the first matching glyph in paint order. Only
    // the queries increase. Even with RTL runs, a skipped glyph cannot match later.
    fn across(&self) -> impl FnMut(usize) -> f32 + '_ {
        let mut glyphs = self
            .line
            .runs()
            .iter()
            .flat_map(|run| &run.glyphs)
            .peekable();
        move |at| {
            while let Some(glyph) = glyphs.peek() {
                if glyph.index >= at {
                    return glyph.position.x.into();
                }
                glyphs.next();
            }
            self.line.unwrapped_layout.width.into()
        }
    }

    // A failed layout may be empty. Unordered wraps and rows that don't round-trip
    // through spot's pixel coordinates also need the original GPUI lookups.
    fn can_scan(&self, last: usize, row: f32) -> bool {
        if last > self.line.len() {
            return false;
        }
        let mut start = 0;
        for n in 0..self.line.wrap_boundaries().len() {
            let end = self.wrap(n);
            if last <= end {
                break;
            }
            let next = n + 1;
            if end <= start || ((next as f32 * row) / row).round() as usize != next {
                return false;
            }
            start = end;
        }
        true
    }

    /// Walk the line once for the hits, then paint the selection over them.
    fn highlights(
        &self,
        hits: Vec<Range<usize>>,
        selection: Option<(Range<usize>, bool)>,
        row: f32,
        mut paint: impl FnMut(f32, f32, usize, Hsla),
    ) {
        let last = hits
            .last()
            .map(|r| r.end)
            .max(selection.as_ref().map(|(r, _)| r.end));
        let Some(last) = last else { return };
        let wraps = self.line.wrap_boundaries().len();
        let single = hits.len() + usize::from(selection.is_some()) == 1;
        let hits = hits.into_iter().map(|r| (r, theme::found(), false));
        let marks = hits.chain(selection.map(|(r, on)| (r, theme::selection(), on)));
        // A single unwrapped mark has no other boxes to share the scan with.
        if (single && wraps == 0) || !self.can_scan(self.shown(last), row) {
            for (range, color, on) in marks {
                for (a, b, n) in self.rows(range, row, on) {
                    paint(a, b, n, color);
                }
            }
            return;
        }

        let mut x = self.across();
        let mut left = x(0);
        let (mut n, mut at) = (0, 0);
        for (range, color, on) in marks {
            let (from, to) = (self.shown(range.start), self.shown(range.end));
            if from < at {
                // The selection can start before the last hit.
                x = self.across();
                left = x(0);
                n = 0;
            }
            at = to;
            // position_for_index puts the wrap byte itself on the preceding row.
            while n < wraps && from > self.wrap(n) {
                left = x(self.wrap(n));
                n += 1;
            }
            let mut a = x(from) - left;
            while n < wraps && to > self.wrap(n) {
                let right = x(self.wrap(n));
                if right - left > a {
                    paint(a, right - left, n, color);
                }
                left = right;
                n += 1;
                a = 0.;
            }
            let b = x(to) - left + if on { 6. } else { 0. };
            if b > a {
                paint(a, b, n, color);
            }
        }
    }
}

/// How text looks that is typed right on a page of something else, which then is all there is to see of its box.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub family: &'static str,
    pub bold: bool,
    pub slanted: bool,
    /// The height of the font and of a line.
    pub size: f32,
    pub row: f32,
    pub color: Hsla,
    /// Where lines end.
    pub wide: Option<f32>,
}

pub struct PlainView {
    focus: FocusHandle,
    pub buffer: Buffer,
    /// A fixed-width font, for source.
    mono: bool,
    pub locked: bool,
    /// One line, as in a box to type a name in.
    single: bool,
    look: Option<Look>,
    /// How much of that line is left of the box.
    shift: f32,
    zoom: f32,
    /// The first line on the screen, and how much of it is above.
    top: (usize, f32),
    bounds: Bounds<Pixels>,
    /// Lines as they were laid out last, by number.
    laid: HashMap<usize, Laid>,
    follow: bool,
    composing: String,
    selecting: bool,
    /// The x the caret keeps while it moves up and down.
    goal: Option<f32>,
    /// What is looked for, in small letters.
    pub finding: String,
}

/// Something in it changed.
pub struct Changed;

impl gpui::EventEmitter<Changed> for PlainView {}

impl PlainView {
    pub fn new(text: &str, mono: bool, cx: &mut Context<Self>) -> PlainView {
        PlainView {
            focus: cx.focus_handle(),
            buffer: Buffer::new(text),
            mono,
            locked: false,
            single: false,
            look: None,
            shift: 0.,
            zoom: 1.,
            top: (0, 0.),
            bounds: Bounds::default(),
            laid: HashMap::new(),
            follow: false,
            composing: String::new(),
            selecting: false,
            goal: None,
            finding: String::new(),
        }
    }

    /// A box for one line, all of it selected.
    pub fn field(text: &str, cx: &mut Context<Self>) -> PlainView {
        let mut view = PlainView::new(text, false, cx);
        view.single = true;
        view.buffer.select_all();
        view
    }

    /// A box on a page. `single` is one for a single line.
    pub fn over(text: &str, look: Look, single: bool, cx: &mut Context<Self>) -> PlainView {
        let mut view = PlainView::new(text, false, cx);
        view.look = Some(look);
        view.single = single;
        let end = view.buffer.end();
        view.buffer.select(end, false);
        view
    }

    pub fn set_look(&mut self, look: Look, cx: &mut Context<Self>) {
        if self.look.as_ref() != Some(&look) {
            self.look = Some(look);
            self.redraw(cx);
        }
    }

    /// How wide and how high its text is.
    pub fn extent(&mut self, window: &Window) -> (f32, f32) {
        let mut size = (0f32, 0.);
        for line in 0..self.buffer.lines().len() {
            size.1 += self.height(line, window);
            let laid = &self.lay(line, window).line;
            size.0 = size.0.max(f32::from(laid.size(px(1.)).width));
        }
        size
    }

    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.top.1 *= zoom / self.zoom;
        self.zoom = zoom;
        self.redraw(cx);
    }

    pub fn redraw(&mut self, cx: &mut Context<Self>) {
        self.laid.clear();
        cx.notify();
    }

    pub fn composing(&self) -> bool {
        !self.composing.is_empty()
    }

    fn font(&self) -> Font {
        let mut one = font(match &self.look {
            Some(look) => look.family,
            None if self.mono => "Consolas",
            None => "Microsoft YaHei UI",
        });
        if let Some(look) = &self.look {
            one = if look.bold { one.bold() } else { one };
            one = if look.slanted { one.italic() } else { one };
        }
        let others = [
            "Microsoft YaHei UI",
            "Microsoft JhengHei UI",
            "Segoe UI Emoji",
        ];
        one.fallbacks = Some(FontFallbacks::from_fonts(others.map(String::from).to_vec()));
        one
    }

    /// Left of the text.
    fn pad(&self) -> f32 {
        if self.look.is_some() {
            -self.shift
        } else if self.single {
            8. - self.shift
        } else {
            PAD
        }
    }

    fn ink(&self) -> Hsla {
        self.look.as_ref().map_or_else(theme::text, |l| l.color)
    }

    fn size(&self) -> f32 {
        if let Some(look) = &self.look {
            return look.size;
        }
        if self.single {
            return 13.;
        }
        (if self.mono { 14. } else { 15. }) * self.zoom
    }

    fn row(&self) -> f32 {
        if let Some(look) = &self.look {
            return look.row;
        }
        (self.size() * 1.6).round()
    }

    fn width(&self) -> f32 {
        if let Some(look) = &self.look {
            return look.wide.unwrap_or(1e5);
        }
        if self.single {
            return 1e5;
        }
        (f32::from(self.bounds.size.width) - 2. * PAD).max(40.)
    }

    fn lay(&mut self, line: usize, window: &Window) -> &Laid {
        if !self.laid.contains_key(&line) {
            let mut text = self.buffer.lines()[line].clone();
            let start = self.buffer.selection().start;
            let mut own = 0..0;
            if self.composing() && start.line == line {
                text.insert_str(start.at, &self.composing);
                own = start.at..start.at + self.composing.len();
            }
            let mut tabs = Vec::new();
            if text.contains('\t') {
                let mut wide = String::with_capacity(text.len() + 16);
                let mut column = 0;
                for (at, c) in text.char_indices() {
                    if c == '\t' {
                        let n = TAB - column % TAB;
                        wide.extend(std::iter::repeat_n(' ', n));
                        tabs.push((at, wide.len() - (at + 1)));
                        column += n;
                    } else {
                        wide.push(c);
                        column += if (c as u32) < 0x1100 { 1 } else { 2 };
                    }
                }
                text = wide;
                own = shown(&tabs, own.start)..shown(&tabs, own.end);
            }
            let run = |len, underline| TextRun {
                len,
                font: self.font(),
                color: self.ink(),
                background_color: None,
                underline,
                strikethrough: None,
            };
            let under = UnderlineStyle {
                thickness: px(1.),
                color: Some(self.ink()),
                wavy: false,
            };
            let runs = [
                run(own.start, None),
                run(own.len(), Some(under)),
                run(text.len() - own.end, None),
            ];
            let size = px(self.size());
            let wide = px(self.width());
            let system = window.text_system();
            let shaped = system.shape_text(text.into(), size, &runs, Some(wide), None);
            let shaped = shaped.ok().and_then(|lines| lines.into_iter().next());
            let line_ = shaped.unwrap_or_default();
            self.laid.insert(line, Laid { line: line_, tabs });
        }
        &self.laid[&line]
    }

    fn height(&mut self, line: usize, window: &Window) -> f32 {
        let row = self.row();
        (self.lay(line, window).line.wrap_boundaries().len() + 1) as f32 * row
    }

    /// Where a place is on the screen from the top of its line.
    fn spot(&mut self, place: Place, window: &Window) -> (f32, f32) {
        let row = self.row();
        let mut at = place.at;
        if !self.composing.is_empty() && self.buffer.selection().start == place {
            at += self.composing.len();
        }
        self.lay(place.line, window).spot(at, row)
    }

    /// The place under a point of the window.
    fn at(&mut self, p: Point<Pixels>, window: &Window) -> Place {
        let x = f32::from(p.x - self.bounds.left()) - self.pad();
        let mut y = f32::from(p.y - self.bounds.top()) + self.top.1;
        let mut line = self.top.0;
        while y < 0. && line > 0 {
            line -= 1;
            y += self.height(line, window);
        }
        loop {
            let height = self.height(line, window);
            if y < height || line + 1 == self.buffer.lines().len() {
                y = y.clamp(0., height - 1.);
                break;
            }
            y -= height;
            line += 1;
        }
        self.place_in(line, x, y, window)
    }

    fn place_in(&mut self, line: usize, x: f32, y: f32, window: &Window) -> Place {
        let row = px(self.row());
        let laid = self.lay(line, window);
        let near = laid
            .line
            .closest_index_for_position(point(px(x.max(0.)), px(y)), row);
        let near = laid.real(near.unwrap_or_else(|e| e));
        let text = &self.buffer.lines()[line];
        let mut at = near.min(text.len());
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        Place { line, at }
    }

    fn scroll(&mut self, by: f32, window: &Window) {
        if self.look.is_some() {
            return;
        }
        self.top.1 += by;
        while self.top.1 < 0. && self.top.0 > 0 {
            self.top.0 -= 1;
            self.top.1 += self.height(self.top.0, window);
        }
        self.top.1 = self.top.1.max(0.);
        while self.top.0 + 1 < self.buffer.lines().len() {
            let height = self.height(self.top.0, window);
            if self.top.1 < height {
                break;
            }
            self.top.1 -= height;
            self.top.0 += 1;
        }
        let mut line = self.buffer.lines().len();
        // Every line after the partial first line takes at least one row, even
        // when empty. Here row() is rounded, so subtracting whole rows below
        // is exact while the viewport fits in f32's consecutive integer range.
        let screen = f32::from(self.bounds.size.height);
        let after = line.saturating_sub(self.top.0 + 1);
        if (0.0..=(1 << f32::MANTISSA_DIGITS) as f32).contains(&screen)
            && after as f32 * self.row() > screen
        {
            return;
        }
        // The last line does not go above the bottom.
        let mut below = screen - 16.;
        while line > 0 {
            line -= 1;
            let height = self.height(line, window);
            if height >= below {
                let last = (line, height - below);
                if last < self.top {
                    self.top = last;
                }
                return;
            }
            below -= height;
        }
        self.top = (0, 0.);
    }

    /// Brings the caret onto the screen.
    fn reveal(&mut self, window: &Window) {
        let caret = self.buffer.caret;
        let (_, y) = self.spot(caret, window);
        let row = self.row();
        let height = f32::from(self.bounds.size.height);
        if (caret.line, y) < self.top {
            self.top = (caret.line, y);
            return;
        }
        // Far below there is no need to know every line between.
        let mut above = -self.top.1;
        for line in self.top.0..caret.line {
            above += self.height(line, window);
            if above > height {
                break;
            }
        }
        if above + y + row > height - 8. {
            self.top = (caret.line, y);
            self.scroll(row + 8. - height, window);
        }
    }

    fn moved(&mut self, cx: &mut Context<Self>) {
        self.follow = true;
        self.goal = None;
        cx.notify();
    }

    fn go(&mut self, to: Place, extend: bool, cx: &mut Context<Self>) {
        self.buffer.select(to, extend);
        self.moved(cx);
    }

    pub fn go_to(&mut self, to: Place, cx: &mut Context<Self>) {
        self.go(to, false, cx);
    }

    fn change<R>(
        &mut self,
        cx: &mut Context<Self>,
        line: Option<usize>,
        change: impl FnOnce(&mut Buffer) -> R,
    ) {
        if self.locked {
            return;
        }
        let before = (self.buffer.revision(), self.buffer.lines().len());
        change(&mut self.buffer);
        if self.buffer.revision() != before.0 {
            match line {
                Some(n) if self.buffer.lines().len() == before.1 && self.buffer.caret.line == n => {
                    self.laid.remove(&n);
                }
                _ => self.laid.clear(),
            }
            cx.emit(Changed);
        }
        self.moved(cx);
    }

    /// Only typing and deletion are confined to the selection and leave the caret at the edit.
    fn edit_selection(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Buffer)) {
        self.change(cx, Some(self.buffer.selection().start.line), change);
    }

    pub fn edit(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Buffer)) {
        self.change(cx, None, change);
    }

    pub fn undo(&mut self, cx: &mut Context<Self>) {
        self.change(cx, None, Buffer::undo);
    }

    pub fn redo(&mut self, cx: &mut Context<Self>) {
        self.change(cx, None, Buffer::redo);
    }

    /// Selects the next place that is looked for: which one, from 1, and how many there are.
    pub fn find(&mut self, forward: bool, cx: &mut Context<Self>) -> Option<(usize, usize)> {
        let hit = self.buffer.find(&self.finding, forward)?;
        let (mut nth, mut all) = (0, 0);
        for (n, line) in self.buffer.lines().iter().enumerate() {
            for found in found(line, &self.finding) {
                all += 1;
                if (n, found.start) <= (hit.start.line, hit.start.at) {
                    nth = all;
                }
            }
        }
        (self.buffer.anchor, self.buffer.caret) = (hit.start, hit.end);
        self.moved(cx);
        Some((nth, all))
    }

    /// Puts another text in all places that say `what`. Gives how many there were.
    pub fn replace_all(&mut self, what: &str, with: &str, cx: &mut Context<Self>) -> usize {
        let mut count = 0;
        let lines = self.buffer.lines().iter().map(|line| {
            let mut out = String::with_capacity(line.len());
            let mut from = 0;
            for hit in found(line, what) {
                out.push_str(&line[from..hit.start]);
                out.push_str(with);
                from = hit.end;
                count += 1;
            }
            out.push_str(&line[from..]);
            out
        });
        let text = lines.collect::<Vec<_>>().join("\n");
        if count > 0 {
            let caret = self.buffer.caret;
            let all = Place::default()..self.buffer.end();
            self.edit(cx, |b| {
                b.replace(all, &text);
                let line = caret.line.min(b.lines().len() - 1);
                b.select(Place { line, at: 0 }, false);
            });
        }
        count
    }

    fn up_down(&mut self, by: f32, extend: bool, window: &Window, cx: &mut Context<Self>) {
        let caret = self.buffer.caret;
        let (x, y) = self.spot(caret, window);
        let x = self.goal.unwrap_or(x);
        let (mut line, mut y) = (caret.line, y + self.row() / 2. + by);
        while y < 0. && line > 0 {
            line -= 1;
            y += self.height(line, window);
        }
        loop {
            let height = self.height(line, window);
            if y < height {
                break;
            }
            if line + 1 == self.buffer.lines().len() {
                y = height - 1.;
                break;
            }
            y -= height;
            line += 1;
        }
        let to = self.place_in(line, x, y.max(0.), window);
        self.go(to, extend, cx);
        self.goal = Some(x);
    }

    /// Home and End: of the line as it is shown.
    fn row_end(&mut self, end: bool, extend: bool, window: &Window, cx: &mut Context<Self>) {
        let caret = self.buffer.caret;
        let (_, y) = self.spot(caret, window);
        let x = if end { 1e6 } else { 0. };
        let to = self.place_in(caret.line, x, y + self.row() / 2., window);
        self.go(to, extend, cx);
    }

    fn copy(&self, cx: &mut Context<Self>) -> bool {
        let text = self.buffer.selected();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text.replace('\n', "\r\n")));
        }
        !text.is_empty()
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let (ctrl, shift) = (k.modifiers.control, k.modifiers.shift);
        if k.modifiers.alt || k.modifiers.platform || self.composing() {
            return;
        }
        let caret = self.buffer.caret;
        let selection = self.buffer.selection();
        let page = f32::from(self.bounds.size.height) - 2. * self.row();
        if self.single && matches!(k.key.as_str(), "enter" | "tab" | "up" | "down") {
            return;
        }
        match (ctrl, k.key.as_str()) {
            (_, "left") if !ctrl && !shift && !selection.is_empty() => {
                self.go(selection.start, false, cx);
            }
            (_, "right") if !ctrl && !shift && !selection.is_empty() => {
                self.go(selection.end, false, cx);
            }
            (false, "left") => self.go(self.buffer.beside(caret, false), shift, cx),
            (false, "right") => self.go(self.buffer.beside(caret, true), shift, cx),
            (true, "left") => self.go(self.buffer.word(caret, false), shift, cx),
            (true, "right") => self.go(self.buffer.word(caret, true), shift, cx),
            (false, "up") => self.up_down(-self.row(), shift, window, cx),
            (false, "down") => self.up_down(self.row(), shift, window, cx),
            (false, "pageup") => self.up_down(-page, shift, window, cx),
            (false, "pagedown") => self.up_down(page, shift, window, cx),
            (false, "home") => self.row_end(false, shift, window, cx),
            (false, "end") => self.row_end(true, shift, window, cx),
            (true, "home") => self.go(Place::default(), shift, cx),
            (true, "end") => self.go(self.buffer.end(), shift, cx),
            (_, "backspace") => self.edit_selection(cx, |b| b.delete(false, ctrl)),
            (_, "delete") => self.edit_selection(cx, |b| b.delete(true, ctrl)),
            (false, "enter") => self.edit_selection(cx, |b| {
                // The next line begins as far in as this one.
                let start = b.selection().start;
                let line = &b.lines()[start.line][..start.at];
                let rest = line.trim_start_matches([' ', '\t', '\u{3000}']);
                let indent = line[..line.len() - rest.len()].to_owned();
                b.insert(&format!("\n{indent}"));
            }),
            (false, "tab") if !shift => self.edit_selection(cx, |b| b.insert("\t")),
            (true, "a") => {
                self.buffer.select_all();
                cx.notify();
            }
            (true, "c") => drop(self.copy(cx)),
            (true, "x") => {
                if !self.locked && self.copy(cx) {
                    self.edit_selection(cx, |b| b.insert(""));
                }
            }
            (true, "v") => {
                if let Some(mut text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    if self.single {
                        text = text.trim().replace(['\r', '\n'], " ");
                    }
                    self.edit_selection(cx, |b| b.insert(&text));
                }
            }
            (true, "z") if shift => self.redo(cx),
            (true, "z") => self.undo(cx),
            (true, "y") => self.redo(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let to = self.at(e.position, window);
        match e.click_count {
            2 => self.buffer.select_word(to),
            3 => {
                let end = self.buffer.lines()[to.line].len();
                self.buffer.anchor = Place { at: 0, ..to };
                self.buffer.caret = Place { at: end, ..to };
            }
            _ => {
                self.buffer.select(to, e.modifiers.shift);
                self.selecting = true;
            }
        }
        self.goal = None;
        cx.notify();
    }

    fn mouse_move(&mut self, e: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selecting {
            return;
        }
        if e.pressed_button != Some(MouseButton::Left) {
            self.selecting = false;
            return;
        }
        let to = self.at(e.position, window);
        if self.buffer.caret != to {
            self.buffer.select(to, true);
            // Beyond an edge the text comes along.
            self.follow = true;
            cx.notify();
        }
    }

    fn wheel(&mut self, e: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        if e.modifiers.control || self.single {
            return;
        }
        let y = match e.delta {
            ScrollDelta::Pixels(p) => f32::from(p.y),
            ScrollDelta::Lines(l) => l.y * 40.,
        };
        self.scroll(-y, window);
        cx.notify();
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.bounds.size.width != bounds.size.width {
            self.laid.clear();
        }
        self.bounds = bounds;
        self.top.0 = self.top.0.min(self.buffer.lines().len() - 1);
        if self.look.is_some() {
            // Its box is as large as it is.
            self.follow = false;
            self.top = (0, 0.);
        } else if self.single {
            // The one line is half way down the box.
            self.follow = false;
            self.top = (0, (self.row() - f32::from(bounds.size.height)) / 2.);
        } else if std::mem::take(&mut self.follow) {
            self.reveal(window);
        } else {
            self.scroll(0., window);
        }
        let row = self.row();
        if self.single && self.look.is_none() {
            let (x, _) = self.spot(self.buffer.caret, window);
            let room = f32::from(bounds.size.width) - 16.;
            self.shift = self.shift.clamp((x - room).max(0.), x);
        }
        let left = bounds.left() + px(self.pad());
        let height = f32::from(bounds.size.height);
        let selection = self.buffer.selection();
        let finding = self.finding.clone();
        let focused = self.focus.is_focused(window);
        let mut y = -self.top.1;
        let mut line = self.top.0;
        while y < height && line < self.buffer.lines().len() {
            let top = bounds.top() + px(y);
            let tall = self.height(line, window);
            let hits = found(&self.buffer.lines()[line], &finding);
            let mut selected = None;
            if !selection.is_empty() && (selection.start.line..=selection.end.line).contains(&line)
            {
                let from = if line == selection.start.line {
                    selection.start.at
                } else {
                    0
                };
                let whole = line < selection.end.line;
                let to = if whole {
                    self.buffer.lines()[line].len()
                } else {
                    selection.end.at
                };
                selected = Some((from..to, whole));
            }
            let laid = self.lay(line, window);
            laid.highlights(hits, selected, row, |a, b, n, color| {
                let at = point(left + px(a), top + px(n as f32 * row));
                window.paint_quad(fill(Bounds::new(at, size(px(b - a), px(row))), color));
            });
            let at = point(left, top);
            let _ = laid
                .line
                .paint(at, px(row), TextAlign::Left, None, window, cx);
            if line == self.buffer.caret.line && focused {
                let (x, dy) = self.spot(self.buffer.caret, window);
                let tall = self.size() * 1.25;
                let at = point(left + px(x - 0.5), top + px(dy + (row - tall) / 2.));
                window.paint_quad(fill(
                    Bounds::new(at, size(px(1.5), px(tall))),
                    if self.look.is_some() {
                        gpui::rgb(0x111111).into()
                    } else {
                        theme::caret()
                    },
                ));
            }
            y += tall;
            line += 1;
        }
        // Lines far away are laid out again when they come back.
        if self.laid.len() > 2000 {
            let near = self.top.0.saturating_sub(100)..line + 100;
            self.laid.retain(|l, _| near.contains(l));
        }
        let all = self.buffer.lines().len();
        let shown = line - self.top.0;
        if shown < all && !self.single && self.look.is_none() {
            let len = (height * shown as f32 / all as f32).max(30.);
            let y = (height - len) * self.top.0 as f32 / (all - shown).max(1) as f32;
            let at = point(
                bounds.right() - px(9.),
                bounds.top() + px(y.min(height - len)),
            );
            let bar = Bounds::new(at, size(px(6.), px(len)));
            window.paint_quad(fill(bar, theme::faint().opacity(0.4)).corner_radii(px(3.)));
        }
    }

    /// Shows what the input method composes. The text itself changes when it is done.
    fn compose(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.locked || self.composing == text {
            return;
        }
        self.composing = text.into();
        self.laid.remove(&self.buffer.selection().start.line);
        self.moved(cx);
    }
}

impl Focusable for PlainView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EntityInputHandler for PlainView {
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
            self.edit_selection(cx, |b| b.insert(&text));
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
        let start = self.buffer.selection().start;
        // Where what is composed begins, in the line as it is shown with it.
        let row = self.row();
        let (x, mut y) = self.lay(start.line, window).spot(start.at, row);
        for line in self.top.0..start.line {
            y += self.height(line, window);
        }
        let at = point(px(x + self.pad()), px(y - self.top.1)) + self.bounds.origin;
        // The list of candidates is put half way down: twice the height is the bottom of the line.
        Some(Bounds::new(at, size(px(1.), px(row * 2.))))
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

impl Render for PlainView {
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
            .when(self.look.is_none(), |d| d.bg(theme::paper()))
            .track_focus(&self.focus)
            .key_context("plainText")
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _, _, _| v.selecting = false),
            )
            .on_scroll(cx.listener(Self::wheel))
            .child(page.size_full())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    fn check_highlights(
        laid: &Laid,
        row: f32,
        hits: Vec<Range<usize>>,
        selection: Range<usize>,
        on: bool,
    ) {
        let mut expected = Vec::new();
        for hit in &hits {
            for (a, b, n) in laid.rows(hit.clone(), row, false) {
                expected.push((a, b, n, theme::found()));
            }
        }
        for (a, b, n) in laid.rows(selection.clone(), row, on) {
            expected.push((a, b, n, theme::selection()));
        }
        let mut actual = Vec::new();
        laid.highlights(hits, Some((selection, on)), row, |a, b, n, color| {
            actual.push((a, b, n, color))
        });
        assert_eq!(actual, expected);
    }

    #[gpui::test]
    fn highlights_match_gpui_at_wraps_and_when_the_selection_goes_back(cx: &mut TestAppContext) {
        let text = "abc 123 xyz ".repeat(20);
        let (view, cx) = cx.add_window_view(|_, cx| PlainView::new(&text, false, cx));
        view.update_in(cx, |v, window, _| {
            v.bounds.size.width = px(180.);
            v.laid.clear();
            let row = v.row();
            let laid = v.lay(0, window);
            assert!(laid.can_scan(text.len(), row));
            let end = laid.wrap(0);
            check_highlights(laid, row, vec![0..end, end..text.len()], 1..end, false);
            check_highlights(laid, row, found(&text, "abc"), 0..text.len(), true);
        });
    }

    #[test]
    fn highlights_when_shaping_failed() {
        let laid = Laid {
            line: WrappedLine::default(),
            tabs: vec![(0, 3)],
        };
        check_highlights(&laid, 24., vec![0..1, 1..2], 0..2, true);
    }

    #[gpui::test]
    fn one_highlight_in_an_unwrapped_field(cx: &mut TestAppContext) {
        let text = "a\t界".repeat(128);
        let (view, cx) = cx.add_window_view(|_, cx| PlainView::field(&text, cx));
        view.update_in(cx, |v, window, _| {
            let row = v.row();
            let laid = v.lay(0, window);
            assert!(laid.line.wrap_boundaries().is_empty());
            let mut boxes = Vec::new();
            laid.highlights(
                Vec::new(),
                Some((0..text.len(), false)),
                row,
                |a, b, n, color| boxes.push((a, b, n, color)),
            );
            assert_eq!(
                boxes,
                [(0., f32::from(laid.line.width()), 0, theme::selection())]
            );
        });
    }

    #[test]
    #[ignore = "uses the Windows fonts on this computer"]
    fn highlights_with_directwrite() {
        use gpui::Platform;
        let platform = gpui_platform_windows::WindowsPlatform::new(false).unwrap();
        let mut app = TestAppContext::build_with_text_system(
            gpui::TestDispatcher::new(0),
            None,
            platform.text_system(),
        );
        let text = "a\t中文 👩🏽‍💻 אבג مرحبا e\u{301} ".repeat(20);
        let (view, cx) = app.add_window_view(|_, cx| PlainView::new(&text, false, cx));
        view.update_in(cx, |v, window, cx| {
            v.go_to(Place { line: 0, at: 2 }, cx);
            v.replace_and_mark_text_in_range(None, "輸入", None, window, cx);
            for zoom in [0.75, 1., 1.5] {
                v.zoom = zoom;
                v.bounds.size.width = px(300.);
                v.laid.clear();
                let row = v.row();
                let laid = v.lay(0, window);
                assert!(laid.line.runs().len() > 1);
                assert!(!laid.line.wrap_boundaries().is_empty());
                let hits = text
                    .char_indices()
                    .map(|(i, c)| i..i + c.len_utf8())
                    .collect();
                check_highlights(laid, row, hits, 1..text.len(), true);
            }
        });
    }

    #[gpui::test]
    fn tab_offsets_and_clicks(cx: &mut TestAppContext) {
        // Consecutive tabs, all four widths, and byte offsets that differ from columns.
        let text = "\t\tx\t界\tabc\té";
        let (view, cx) = cx.add_window_view(|_, cx| PlainView::new(text, false, cx));
        view.update_in(cx, |v, window, _| {
            let laid = v.lay(0, window);
            assert_eq!(laid.line.text.as_ref(), "        x   界  abc é");
            let offsets = [0, 4, 8, 9, 12, 15, 17, 18, 19, 20, 21, 23];
            for (at, shown) in text
                .char_indices()
                .map(|(i, _)| i)
                .chain([text.len()])
                .zip(offsets)
            {
                assert_eq!(laid.shown(at), shown);
                assert_eq!(laid.real(shown), at);
            }
            // A click halfway through a tab stays at its start.
            assert_eq!(laid.real(6), 1);
            assert_eq!(laid.real(7), 2);
            assert_eq!(laid.real(10), 3);
            assert_eq!(laid.real(11), 4);
            assert_eq!(laid.real(16), 7);
        });
    }

    #[gpui::test]
    fn replacing_all_redraws_lines_far_from_the_caret(cx: &mut TestAppContext) {
        let (view, cx) =
            cx.add_window_view(|_, cx| PlainView::new("old\n\n\n\nold\n\n\n", false, cx));
        view.update_in(cx, |v, window, cx| {
            assert_eq!(v.lay(4, window).line.text.as_ref(), "old");
            assert_eq!(v.replace_all("old", "new", cx), 2);
            assert_eq!(v.lay(4, window).line.text.as_ref(), "new");
            v.undo(cx);
            assert_eq!(v.lay(4, window).line.text.as_ref(), "old");
            v.redo(cx);
            assert_eq!(v.lay(4, window).line.text.as_ref(), "new");
        });
    }

    #[gpui::test]
    fn composing_after_a_tab(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| PlainView::new("\tx", false, cx));
        cx.run_until_parked();
        view.update_in(cx, |v, window, cx| {
            v.go_to(Place { line: 0, at: 1 }, cx);
            v.replace_and_mark_text_in_range(None, "abcd", None, window, cx);
            // The input method may ask before the line is drawn again.
            let bounds = v.bounds;
            let caret = v.bounds_for_range(0..0, bounds, window, cx).unwrap();
            assert!(caret.left() > bounds.left() + px(v.pad()));
            assert_eq!(caret.size.height, px(2. * v.row()));
            assert_eq!(v.laid[&0].line.text.as_ref(), "    abcdx");
            assert_eq!(v.laid[&0].tabs, [(0, 3)]);
        });
        cx.run_until_parked();
        view.update_in(cx, |v, window, cx| {
            v.replace_text_in_range(None, "字", window, cx);
            assert_eq!(v.buffer.text(), "\t字x");
        });
    }

    #[gpui::test]
    fn zoom_skips_layout_of_distant_lines(cx: &mut TestAppContext) {
        let text = "first\n\n\n\nlast";
        let (view, cx) = cx.add_window_view(|_, cx| PlainView::new(text, false, cx));
        view.update_in(cx, |v, window, cx| {
            v.top = (0, 3.);
            v.set_zoom(1.5, cx);
            let row = v.row();
            v.bounds.size.height = px(3. * row + 0.5);
            v.scroll(0., window);
            assert_eq!(v.top, (0, 4.5));
            assert!(!v.laid.contains_key(&4));

            v.scroll(10. * row, window);
            assert_eq!(v.top, (2, 15.5));
            assert!(v.laid.contains_key(&4));
            v.scroll(-10. * row, window);
            assert_eq!(v.top, (0, 0.));
        });
    }

    #[gpui::test]
    fn a_single_line_still_clamps_at_zero_height(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| PlainView::new("", false, cx));
        view.update_in(cx, |v, window, _| {
            for screen in [0., -1.] {
                v.bounds.size.height = px(screen);
                v.scroll(80., window);
                assert_eq!(v.top, (0, v.row() + 16. - screen));
            }
        });
    }

    #[gpui::test]
    fn the_last_line_stays_at_the_bottom(cx: &mut TestAppContext) {
        let text = vec!["a"; 500].join("\n");
        let (view, cx) = cx.add_window_view(|_, cx| PlainView::new(&text, false, cx));
        cx.run_until_parked();
        view.update_in(cx, |v, window, _| {
            let screen = f32::from(v.bounds.size.height);
            assert!(screen > 100.);
            for by in [1e6, 40., 40.] {
                v.scroll(by, window);
                let above = (500 - v.top.0) as f32 * v.row() - v.top.1;
                assert!((above - (screen - 16.)).abs() < 1., "{:?}", v.top);
            }
            v.scroll(-1e6, window);
            assert_eq!(v.top, (0, 0.));
        });
    }
}
