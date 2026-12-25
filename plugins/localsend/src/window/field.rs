//! A box for text, of one line or of many: what is typed, the caret, a selection, the clipboard and the input method.

use std::ops::Range;
use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{
    canvas, div, fill, point, px, size, App, Bounds, ClipboardEntry, ClipboardItem, ContentMask,
    Context, CursorStyle, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle,
    Focusable, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point,
    ScrollEvent, SharedString, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window,
    WrappedLine,
};

use super::theme;

/// Characters of one line, and of many.
const ONE: usize = 200;
const MANY: usize = 50_000;
/// How often what was typed can be taken back.
const BACK: usize = 100;

/// What a field says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Changed,
    /// Of one line.
    Enter,
    /// Files were pasted.
    Files(Vec<PathBuf>),
    /// Not all of it found room.
    Full,
}

pub struct Field {
    focus: FocusHandle,
    text: String,
    /// Shown while there is no text.
    hint: SharedString,
    size: f32,
    /// The height of a line, when there may be more than one.
    lines: Option<f32>,
    /// Where the selection began and where the caret is, in bytes. The same when nothing is selected.
    anchor: usize,
    caret: usize,
    /// What the input method composes, and what of the text it is shown in place of. The text itself changes when it is done.
    composing: String,
    replaced: Range<usize>,
    /// What the input method selects in that, or where its caret is.
    marked: Range<usize>,
    bounds: Bounds<Pixels>,
    /// The lines as they are drawn, and where each begins.
    laid: Vec<(usize, WrappedLine)>,
    /// How much is left of the box, or above it.
    shift: Point<Pixels>,
    /// The caret is to be in sight.
    follow: bool,
    selecting: bool,
    /// Texts before this one, with their carets.
    before: Vec<(String, usize)>,
}

impl EventEmitter<Said> for Field {}

impl Field {
    pub fn new(hint: &'static str, size: f32, lines: Option<f32>, cx: &mut Context<Self>) -> Field {
        Field {
            focus: cx.focus_handle(),
            text: String::new(),
            hint: hint.into(),
            size,
            lines,
            anchor: 0,
            caret: 0,
            composing: String::new(),
            replaced: 0..0,
            marked: 0..0,
            bounds: Bounds::default(),
            laid: Vec::new(),
            shift: Point::default(),
            follow: true,
            selecting: false,
            before: Vec::new(),
        }
    }

    pub fn focus(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Another text, with the caret at its end. It says nothing of this.
    pub fn set(&mut self, text: &str, cx: &mut Context<Self>) {
        self.text = text.replace("\r\n", "\n");
        self.composing.clear();
        self.before.clear();
        self.go(self.text.len(), false, cx);
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        (self.anchor, self.caret) = (0, self.text.len());
        cx.notify();
    }

    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    /// What is to be seen, and which part of it is composed.
    fn shown(&self) -> (String, Range<usize>) {
        if self.composing.is_empty() {
            let at = self.selection().start;
            return (self.text.clone(), at..at);
        }
        let mut shown = self.text.clone();
        shown.replace_range(self.replaced.clone(), &self.composing);
        let start = self.replaced.start;
        (shown, start..start + self.composing.len())
    }

    /// What the input method composes from here on, in place of `range` of what is to be seen, which it names in UTF-16.
    /// The text and the selection stay, to be there again when nothing comes of it. `marked` is of the new text, also in
    /// UTF-16.
    pub fn compose(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        marked: Option<Range<usize>>,
    ) {
        self.follow = true;
        let marked = marked.map(|m| bytes(text, m.start)..bytes(text, m.end.max(m.start)));
        self.marked = marked.unwrap_or(text.len()..text.len());
        let (shown, composed) = self.shown();
        let composing = !self.composing.is_empty();
        let named = range.map(|r| bytes(&shown, r.start)..bytes(&shown, r.end.max(r.start)));
        match named {
            // Away from the word, which nothing came of then: the place is the one in the text without it.
            Some(r) if composing && r.end < composed.start => self.replaced = r,
            Some(r) if composing && r.start > composed.end => {
                let own = |at: usize| at - composed.end + self.replaced.end;
                self.replaced = own(r.start)..own(r.end);
            }
            // From here on the word is all from the first to the last of the two, with what is left of it around `text`.
            Some(r) if composing => {
                let all = r.start.min(composed.start)..r.end.max(composed.end);
                // The same in the text, where the word is not.
                let start = self.replaced.start - (composed.start - all.start);
                let end = self.replaced.end + (all.end - composed.end);
                self.replaced = start..end;
                let (before, after) = (&shown[all.start..r.start], &shown[r.end..all.end]);
                self.marked = before.len() + self.marked.start..before.len() + self.marked.end;
                self.composing = [before, text, after].concat();
                return;
            }
            Some(r) => self.replaced = r,
            None if composing => {}
            None => self.replaced = self.selection(),
        }
        self.composing = text.into();
    }

    /// The word is done: `text` is in place of `range` of what is to be seen, or else of what is composed or selected.
    fn done(&mut self, range: Option<Range<usize>>, text: &str, cx: &mut Context<Self>) {
        let (shown, composed) = self.shown();
        let composing = !self.composing.is_empty();
        let named = range.map(|r| bytes(&shown, r.start)..bytes(&shown, r.end.max(r.start)));
        let (of, place) = match named {
            // The rest of the word stays.
            Some(r) if composing && r != composed => (shown, r),
            Some(r) if !composing => (shown, r),
            _ if composing => (self.text.clone(), self.replaced.clone()),
            _ => (shown, self.selection()),
        };
        self.composing.clear();
        self.change(of, place, text, cx);
    }

    fn go(&mut self, to: usize, extend: bool, cx: &mut Context<Self>) {
        self.caret = to;
        self.follow = true;
        if !extend {
            self.anchor = to;
        }
        cx.notify();
    }

    fn put(&mut self, text: &str, cx: &mut Context<Self>) {
        self.change(self.text.clone(), self.selection(), text, cx);
    }

    /// The text is `of` from now on, with `text` in place of a part of it; or it stays as it is when that is too long.
    fn change(&mut self, of: String, place: Range<usize>, text: &str, cx: &mut Context<Self>) {
        let lines = self.lines.is_some();
        let fit = |c: &char| !c.is_control() || (lines && matches!(c, '\n' | '\t'));
        let text: String = text.replace("\r\n", "\n").chars().filter(fit).collect();
        let caret = place.start + text.len();
        let mut new = of;
        new.replace_range(place, &text);
        let (most, count) = (if lines { MANY } else { ONE }, new.chars().count());
        if count > most && count > self.text.chars().count() {
            // A part of it would be taken for all.
            self.follow = true;
            cx.notify();
            return cx.emit(Said::Full);
        }
        if new == self.text {
            // Nothing in place of nothing leaves the selection as well.
            let to = if text.is_empty() { self.caret } else { caret };
            return self.go(to, text.is_empty(), cx);
        }
        if self.before.len() >= BACK {
            self.before.remove(0);
        }
        let old = std::mem::replace(&mut self.text, new);
        self.before.push((old, self.caret));
        self.go(caret, false, cx);
        cx.emit(Said::Changed);
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        if let Some((text, caret)) = self.before.pop() {
            self.text = text;
            self.go(caret, false, cx);
            cx.emit(Said::Changed);
        }
    }

    fn left_of(&self, at: usize) -> usize {
        self.text[..at]
            .char_indices()
            .next_back()
            .map_or(0, |c| c.0)
    }

    fn right_of(&self, at: usize) -> usize {
        self.text[at..]
            .chars()
            .next()
            .map_or(at, |c| at + c.len_utf8())
    }

    fn copy(&self, cx: &mut Context<Self>) {
        let text = &self.text[self.selection()];
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
        }
    }

    fn key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let (ctrl, shift) = (k.modifiers.control, k.modifiers.shift);
        if k.modifiers.alt || k.modifiers.platform || !self.composing.is_empty() {
            return;
        }
        let selection = self.selection();
        let end = self.text.len();
        match (ctrl, k.key.as_str()) {
            (false, "enter") if self.lines.is_some() => self.put("\n", cx),
            (false, "enter") => cx.emit(Said::Enter),
            (false, "up") if self.lines.is_some() => self.go(self.beside(-1.), shift, cx),
            (false, "down") if self.lines.is_some() => self.go(self.beside(1.), shift, cx),
            (false, "left") if !shift && !selection.is_empty() => {
                self.go(selection.start, false, cx);
            }
            (false, "right") if !shift && !selection.is_empty() => {
                self.go(selection.end, false, cx);
            }
            (false, "left") => self.go(self.left_of(self.caret), shift, cx),
            (false, "right") => self.go(self.right_of(self.caret), shift, cx),
            (false, "home") => self.go(self.row_end(false), shift, cx),
            (false, "end") => self.go(self.row_end(true), shift, cx),
            (true, "home") => self.go(0, shift, cx),
            (true, "end") => self.go(end, shift, cx),
            (true, "left") => self.go(self.word(false), shift, cx),
            (true, "right") => self.go(self.word(true), shift, cx),
            (_, "backspace" | "delete") => {
                if selection.is_empty() {
                    self.anchor = match (k.key.as_str(), ctrl) {
                        ("backspace", false) => self.left_of(self.caret),
                        ("backspace", true) => self.word(false),
                        (_, false) => self.right_of(self.caret),
                        (_, true) => self.word(true),
                    };
                }
                self.put("", cx);
            }
            (true, "a") => self.select_all(cx),
            (true, "z") if !shift => self.back(cx),
            (true, "c") if !selection.is_empty() => self.copy(cx),
            (true, "x") if !selection.is_empty() => {
                self.copy(cx);
                self.put("", cx);
            }
            (true, "v") => {
                let Some(held) = cx.read_from_clipboard() else {
                    return;
                };
                let files = held.entries().iter().find_map(|e| match e {
                    ClipboardEntry::ExternalPaths(paths) => Some(paths.paths().to_vec()),
                    _ => None,
                });
                match (files, held.text()) {
                    (Some(files), _) if self.lines.is_some() => cx.emit(Said::Files(files)),
                    (_, Some(text)) if self.lines.is_some() => self.put(&text, cx),
                    (_, Some(text)) => self.put(text.trim(), cx),
                    _ => {}
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn tall(&self) -> Pixels {
        px(self.lines.unwrap_or(self.size * 1.3))
    }

    /// The place in the text at this one of the whole of it as it is drawn.
    fn at(&self, p: Point<Pixels>) -> usize {
        let tall = self.tall();
        let (mut y, mut at) = (px(0.), 0);
        for (start, line) in &self.laid {
            let high = tall * (line.wrap_boundaries().len() + 1) as f32;
            let within = point(p.x.max(px(0.)), (p.y - y).clamp(px(0.), high - px(1.)));
            let found = line.closest_index_for_position(within, tall);
            at = start + found.unwrap_or_else(|near| near);
            y += high;
            if p.y < y {
                break;
            }
        }
        // Of an empty box the hint is laid out.
        let mut at = at.min(self.text.len());
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        at
    }

    /// The reverse, for what is to be seen.
    fn place(&self, at: usize) -> Point<Pixels> {
        let tall = self.tall();
        let mut y = px(0.);
        for (start, line) in &self.laid {
            if (*start..=start + line.len()).contains(&at) {
                let place = line.position_for_index(at - start, tall);
                let place = place.unwrap_or_default();
                return point(place.x, y + place.y);
            }
            y += tall * (line.wrap_boundaries().len() + 1) as f32;
        }
        Point::default()
    }

    /// The caret so many lines down.
    fn beside(&self, lines: f32) -> usize {
        let place = self.place(self.caret);
        let y = place.y + self.tall() * (lines + 0.5);
        match y {
            y if y < px(0.) => 0,
            y if y > self.high() => self.text.len(),
            y => self.at(point(place.x, y)),
        }
    }

    fn row_end(&self, last: bool) -> usize {
        if self.lines.is_none() {
            return if last { self.text.len() } else { 0 };
        }
        let y = self.place(self.caret).y + self.tall() / 2.;
        self.at(point(if last { px(1e6) } else { px(0.) }, y))
    }

    /// The next place where a word begins or ends.
    fn word(&self, right: bool) -> usize {
        let kind = |c: char| (c.is_whitespace(), c.is_alphanumeric());
        let mut at = self.caret;
        let mut last = None;
        loop {
            let next = match right {
                true => self.text[at..].chars().next(),
                false => self.text[..at].chars().next_back(),
            };
            let Some(c) = next else { return at };
            // The gap before a word goes with it.
            if last.is_some_and(|l: (bool, bool)| l != kind(c) && !l.0) {
                return at;
            }
            last = Some(kind(c));
            at = if right {
                at + c.len_utf8()
            } else {
                at - c.len_utf8()
            };
        }
    }

    /// The height of all of it.
    fn high(&self) -> Pixels {
        let rows = self.laid.iter().map(|(_, l)| l.wrap_boundaries().len() + 1);
        self.tall() * rows.sum::<usize>() as f32
    }

    fn wheel(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let most = (self.high() - self.bounds.size.height).max(px(0.));
        if self.lines.is_some() && most > px(0.) {
            let by = e.delta.pixel_delta(self.tall()).y;
            self.shift.y = (self.shift.y - by).clamp(px(0.), most);
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self.focus.is_focused(window);
        window.focus(&self.focus, cx);
        if !self.composing.is_empty() {
            return;
        }
        // The first press on one line is on the box, not into its text.
        if e.click_count > 2 || (self.lines.is_none() && (e.click_count > 1 || !focused)) {
            self.select_all(cx);
        } else {
            let at = self.at(e.position - self.bounds.origin + self.shift);
            self.go(at, e.modifiers.shift, cx);
            self.selecting = true;
        }
    }

    fn mouse_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.selecting &= e.pressed_button == Some(MouseButton::Left);
        if self.selecting {
            self.go(
                self.at(e.position - self.bounds.origin + self.shift),
                true,
                cx,
            );
        }
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.bounds = bounds;
        let style = window.text_style();
        let (shown, composed) = self.shown();
        let empty = shown.is_empty();
        let focused = self.focus.is_focused(window);
        let selection = match focused && self.composing.is_empty() {
            true => self.selection(),
            false => 0..0,
        };
        let run = |range: Range<usize>| TextRun {
            len: range.len(),
            font: style.font(),
            color: if empty { theme::ink3() } else { theme::ink() },
            background_color: (selection.contains(&range.start) && !empty).then(theme::selection),
            underline: composed.contains(&range.start).then(|| UnderlineStyle {
                thickness: px(1.),
                color: Some(theme::ink()),
                wavy: false,
            }),
            strikethrough: None,
        };
        let text = match empty {
            true => self.hint.clone(),
            false => shown.into(),
        };
        // Wherever the look of it changes.
        let mut cuts = vec![0, text.len()];
        if !empty {
            cuts.extend([composed.start, composed.end, selection.start, selection.end]);
        }
        cuts.sort_unstable();
        cuts.dedup();
        let runs: Vec<TextRun> = cuts.windows(2).map(|w| run(w[0]..w[1])).collect();
        let wrap = self.lines.map(|_| bounds.size.width);
        let system = window.text_system();
        let laid = system.shape_text(text, px(self.size), &runs, wrap, None);
        let mut start = 0;
        let with_start = |line: WrappedLine| {
            let at = start;
            start += line.len() + 1;
            (at, line)
        };
        self.laid = laid
            .unwrap_or_default()
            .into_iter()
            .map(with_start)
            .collect();

        let tall = self.tall();
        let caret = match (empty, self.composing.is_empty()) {
            (true, _) => Point::default(),
            (_, true) => self.place(self.caret),
            (_, false) => self.place(composed.start + self.marked.end),
        };
        let shift = &mut self.shift;
        if self.lines.is_some() {
            let room = bounds.size.height;
            if std::mem::take(&mut self.follow) {
                let low = (caret.y + tall - room).max(px(0.));
                shift.y = shift.y.clamp(low, caret.y.max(low));
            }
            self.shift.y = self.shift.y.min((self.high() - room).max(px(0.)));
        } else {
            let room = bounds.size.width - px(2.);
            let wide = self.laid.first().map_or(px(0.), |(_, l)| l.width());
            let low = (caret.x - room).max(px(0.));
            shift.x = shift
                .x
                .min((wide - room).max(px(0.)))
                .clamp(low, caret.x.max(low));
        }
        let above = match self.lines {
            Some(_) => px(0.),
            None => (bounds.size.height - tall) / 2.,
        };
        let origin = bounds.origin + point(px(0.), above) - self.shift;
        let mut at = origin;
        for (_, line) in &self.laid {
            let high = tall * (line.wrap_boundaries().len() + 1) as f32;
            // A long text is mostly out of sight.
            if at.y + high >= bounds.top() && at.y <= bounds.bottom() {
                let left = TextAlign::Left;
                let _ = line.paint_background(at, tall, left, None, window, cx);
                let _ = line.paint(at, tall, left, None, window, cx);
            }
            at.y += high;
        }
        if focused {
            let thin = px(self.size * 1.25);
            let at = origin + caret + point(px(0.), (tall - thin) / 2.);
            window.paint_quad(fill(Bounds::new(at, size(px(1.5), thin)), theme::blue()));
        }
    }
}

/// Where the input method's place in a text, in UTF-16, is in bytes.
fn bytes(text: &str, units: usize) -> usize {
    let mut before = 0;
    for (at, c) in text.char_indices() {
        if before >= units {
            return at;
        }
        before += c.len_utf16();
    }
    text.len()
}

/// The other way round.
fn units(text: &str, bytes: usize) -> usize {
    text[..bytes].encode_utf16().count()
}

impl Focusable for Field {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EntityInputHandler for Field {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let (shown, _) = self.shown();
        let from = bytes(&shown, range.start);
        Some(shown[from..bytes(&shown, range.end).max(from)].into())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let (shown, composed) = self.shown();
        let range = match self.composing.is_empty() {
            true => self.selection(),
            false => composed.start + self.marked.start..composed.start + self.marked.end,
        };
        Some(UTF16Selection {
            range: units(&shown, range.start)..units(&shown, range.end),
            reversed: self.composing.is_empty() && self.caret < self.anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let (shown, composed) = self.shown();
        let range = units(&shown, composed.start)..units(&shown, composed.end);
        (!range.is_empty()).then_some(range)
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.composing.clear();
        self.follow = true;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if text.is_empty() && range.is_none() {
            // It was given up: all is as it was.
            self.composing.clear();
            self.follow = true;
        } else {
            self.done(range, text, cx);
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        marked: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.compose(range, text, marked);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (shown, composed) = self.shown();
        // The candidates stay where the word begins.
        let at = match self.composing.is_empty() {
            true => bytes(&shown, range.start),
            false => composed.start,
        };
        let place = match shown.is_empty() {
            true => Point::default(),
            false => self.place(at),
        };
        let tall = match self.lines {
            Some(tall) => px(tall),
            None => bounds.size.height,
        };
        let at = bounds.origin + place - self.shift;
        // The list of candidates is put half way down: twice the height is the bottom of the line.
        Some(Bounds::new(at, size(px(1.), tall * 2.)))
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

impl Render for Field {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let me = cx.entity();
        let line = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let focus = me.read(cx).focus.clone();
                window.handle_input(&focus, ElementInputHandler::new(bounds, me.clone()), cx);
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    me.update(cx, |f, cx| f.paint(bounds, window, cx));
                });
            },
        );
        div()
            .size_full()
            .track_focus(&self.focus.clone().tab_stop(true).tab_index(0))
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_scroll(cx.listener(Self::wheel))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|f, _, _, _| f.selecting = false),
            )
            .child(line.size_full())
    }
}
