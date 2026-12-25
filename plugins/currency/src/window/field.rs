//! A box for one line of text: what is typed, the caret, a selection, the clipboard and the input method.

use std::ops::Range;

use gpui::prelude::*;
use gpui::{
    canvas, div, fill, point, px, size, App, Bounds, ClipboardItem, ContentMask, Context,
    CursorStyle, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, ShapedLine,
    SharedString, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window,
};

use super::theme;

/// More than anybody types here, and than is read.
const MOST: usize = 200;

/// What a field says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    Changed,
    Enter,
    Up,
    Down,
    Escape,
    Tab,
}

pub struct Field {
    focus: FocusHandle,
    text: String,
    /// Shown while there is no text.
    hint: SharedString,
    size: f32,
    /// Where the selection began and where the caret is, in bytes. The same when nothing is selected.
    anchor: usize,
    caret: usize,
    /// What the input method composes. The text itself changes when it is done.
    composing: String,
    bounds: Bounds<Pixels>,
    laid: ShapedLine,
    /// How much of the line is left of the box.
    shift: f32,
    selecting: bool,
}

impl EventEmitter<Said> for Field {}

impl Field {
    pub fn new(text: &str, hint: &'static str, size: f32, cx: &mut Context<Self>) -> Field {
        Field {
            focus: cx.focus_handle(),
            text: text.into(),
            hint: hint.into(),
            size,
            anchor: 0,
            caret: text.len(),
            composing: String::new(),
            bounds: Bounds::default(),
            laid: ShapedLine::default(),
            shift: 0.,
            selecting: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Another text, all of it selected, so that the next digit begins a new one. It says nothing of this.
    pub fn set(&mut self, text: &str, cx: &mut Context<Self>) {
        self.text = text.into();
        self.composing.clear();
        self.select_all(cx);
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        (self.anchor, self.caret) = (0, self.text.len());
        cx.notify();
    }

    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    fn go(&mut self, to: usize, extend: bool, cx: &mut Context<Self>) {
        self.caret = to;
        if !extend {
            self.anchor = to;
        }
        cx.notify();
    }

    fn put(&mut self, text: &str, cx: &mut Context<Self>) {
        let range = self.selection();
        let room = MOST.saturating_sub(self.text.chars().count());
        let room = room + self.text[range.clone()].chars().count();
        let text: String = text
            .chars()
            .filter(|c| !c.is_control())
            .take(room)
            .collect();
        if text.is_empty() && range.is_empty() {
            return;
        }
        self.text.replace_range(range.clone(), &text);
        self.go(range.start + text.len(), false, cx);
        cx.emit(Said::Changed);
    }

    fn before(&self, at: usize) -> usize {
        self.text[..at]
            .char_indices()
            .next_back()
            .map_or(0, |c| c.0)
    }

    fn after(&self, at: usize) -> usize {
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
            (false, "enter") => cx.emit(Said::Enter),
            (false, "up") => cx.emit(Said::Up),
            (false, "down") => cx.emit(Said::Down),
            (false, "escape") => cx.emit(Said::Escape),
            (false, "tab") => cx.emit(Said::Tab),
            (false, "left") if !shift && !selection.is_empty() => {
                self.go(selection.start, false, cx);
            }
            (false, "right") if !shift && !selection.is_empty() => {
                self.go(selection.end, false, cx);
            }
            (false, "left") => self.go(self.before(self.caret), shift, cx),
            (false, "right") => self.go(self.after(self.caret), shift, cx),
            (_, "home") | (true, "left") => self.go(0, shift, cx),
            (_, "end") | (true, "right") => self.go(end, shift, cx),
            (_, "backspace" | "delete") => {
                if selection.is_empty() {
                    self.anchor = match (k.key.as_str(), ctrl) {
                        ("backspace", false) => self.before(self.caret),
                        ("backspace", true) => 0,
                        (_, false) => self.after(self.caret),
                        (_, true) => end,
                    };
                }
                self.put("", cx);
            }
            (true, "a") => self.select_all(cx),
            (true, "c") if !selection.is_empty() => self.copy(cx),
            (true, "x") if !selection.is_empty() => {
                self.copy(cx);
                self.put("", cx);
            }
            (true, "v") => {
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    self.put(text.trim(), cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn at(&self, p: Point<Pixels>) -> usize {
        let x = p.x - self.bounds.left() + px(self.shift);
        let mut at = self.laid.closest_index_for_x(x).min(self.text.len());
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        // Of an empty box the hint is laid out.
        at
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self.focus.is_focused(window);
        window.focus(&self.focus, cx);
        // The first press is on the box, not into its text.
        if e.click_count > 1 || !focused {
            self.select_all(cx);
        } else {
            self.go(self.at(e.position), e.modifiers.shift, cx);
            self.selecting = true;
        }
    }

    fn mouse_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.selecting &= e.pressed_button == Some(MouseButton::Left);
        if self.selecting {
            self.go(self.at(e.position), true, cx);
        }
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.bounds = bounds;
        let style = window.text_style();
        let start = self.selection().start;
        let mut shown = self.text.clone();
        shown.insert_str(start, &self.composing);
        let empty = shown.is_empty();
        let run = |len, color, underline| TextRun {
            len,
            font: style.font(),
            color,
            background_color: None,
            underline,
            strikethrough: None,
        };
        let under = UnderlineStyle {
            thickness: px(1.),
            color: Some(theme::text()),
            wavy: false,
        };
        let runs = match empty {
            true => vec![run(self.hint.len(), theme::faint(), None)],
            false => vec![
                run(start, theme::text(), None),
                run(self.composing.len(), theme::text(), Some(under)),
                run(self.text.len() - start, theme::text(), None),
            ],
        };
        let runs: Vec<TextRun> = runs.into_iter().filter(|r| r.len > 0).collect();
        let text = if empty {
            self.hint.clone()
        } else {
            shown.into()
        };
        let system = window.text_system();
        self.laid = system.shape_line(text, px(self.size), &runs, None);

        let place = |at: usize| match empty {
            true => 0.,
            false => f32::from(self.laid.x_for_index(at)),
        };
        let caret = place(self.caret + self.composing.len());
        let room = f32::from(bounds.size.width) - 2.;
        let most = (f32::from(self.laid.width) - room).max(0.);
        self.shift = self.shift.min(most).clamp((caret - room).max(0.), caret);
        let left = bounds.left() - px(self.shift);
        let tall = px(self.size * 1.3);
        let top = bounds.top() + (bounds.size.height - tall) / 2.;
        let focused = self.focus.is_focused(window);
        let selection = self.selection();
        if focused && !selection.is_empty() && self.composing.is_empty() {
            let (from, to) = (place(selection.start), place(selection.end));
            let part = Bounds::new(point(left + px(from), top), size(px(to - from), tall));
            window.paint_quad(fill(part, theme::selection()));
        }
        let height = bounds.size.height;
        let _ = self.laid.paint(
            point(left, bounds.top()),
            height,
            TextAlign::Left,
            None,
            window,
            cx,
        );
        if focused {
            let at = point(left + px(caret), top);
            window.paint_quad(fill(Bounds::new(at, size(px(1.5), tall)), theme::text()));
        }
    }
}

impl Focusable for Field {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EntityInputHandler for Field {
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
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let length = self.composing.encode_utf16().count();
        (length > 0).then_some(0..length)
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.composing.clear();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composing.clear();
        if !text.is_empty() {
            self.put(text, cx);
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !text.is_empty() && !self.selection().is_empty() {
            self.put("", cx);
        }
        self.composing = text.into();
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let start = self.selection().start.min(self.laid.len());
        let x = self.laid.x_for_index(start) - px(self.shift);
        // The list of candidates is put half way down: twice the height is the bottom of the line.
        let tall = bounds.size.height * 2.;
        let at = point(bounds.left() + x, bounds.top());
        Some(Bounds::new(at, size(px(1.), tall)))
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
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|f, _, _, _| f.selecting = false),
            )
            .child(line.size_full())
    }
}
