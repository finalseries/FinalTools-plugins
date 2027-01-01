//! A box for one line of text: what is typed, the caret, a selection, the clipboard and the input method.

#[path = "../../../shared/field_text.rs"]
mod field_text;
#[path = "../../../shared/utf16.rs"]
mod utf16;

use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    canvas, div, fill, point, px, size, App, Bounds, ClipboardItem, ContentMask, Context,
    CursorStyle, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, Role,
    ShapedLine, SharedString, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window,
};
use utf16::{bytes, units};

/// More than anybody types here, and than is read.
const MOST: usize = 200;

/// What it is drawn with. Asked for each time it is drawn, so that another theme needs nothing more.
#[derive(Clone, Copy, Debug)]
pub struct Colors {
    pub text: Hsla,
    pub hint: Hsla,
    pub selection: Hsla,
    pub caret: Hsla,
}

/// What a field says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    Changed,
    Enter,
    Up,
    Down,
    Escape,
    Tab,
    /// A space for a box with nothing in it, which does not take it.
    Space,
    /// What was to be pasted has more than one line. Nothing is changed.
    Lines,
}

/// What only a field says that takes all of a text or nothing: see [`Field::whole`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    /// It would have been so long, in units of UTF-16. Nothing is changed.
    TooLong(usize),
    /// What was pasted ended with the end of a line, which is not in the field.
    LineEnd,
}

/// What becomes of a text that is pasted, and whether the end of a line at its end was left out.
type Clean = fn(&str) -> (String, bool);

pub struct Field {
    focus: FocusHandle,
    text: String,
    /// Shown while there is no text.
    hint: SharedString,
    size: f32,
    colors: Rc<dyn Fn() -> Colors>,
    /// See [`Said::Space`].
    spaceless: bool,
    /// See [`Field::whole`].
    whole: Option<(usize, Clean)>,
    /// What a screen reader calls it.
    name: Option<SharedString>,
    /// Where the selection began and where the caret is, in bytes. The same when nothing is selected.
    anchor: usize,
    caret: usize,
    /// What the input method composes, and what of the text it is shown in place of. The text itself changes when it is done.
    composing: String,
    replaced: Range<usize>,
    bounds: Bounds<Pixels>,
    laid: ShapedLine,
    /// How much of the line is left of the box.
    shift: f32,
    selecting: bool,
}

impl EventEmitter<Said> for Field {}
impl EventEmitter<Left> for Field {}

impl Field {
    pub fn new(
        text: &str,
        hint: impl Into<SharedString>,
        size: f32,
        colors: impl Fn() -> Colors + 'static,
        cx: &mut Context<Self>,
    ) -> Field {
        Field {
            focus: cx.focus_handle(),
            text: text.into(),
            hint: hint.into(),
            size,
            colors: Rc::new(colors),
            spaceless: false,
            whole: None,
            name: None,
            anchor: 0,
            caret: text.len(),
            composing: String::new(),
            replaced: 0..0,
            bounds: Bounds::default(),
            laid: ShapedLine::default(),
            shift: 0.,
            selecting: false,
        }
    }

    /// A space that would be the first is said and not taken.
    pub fn spaceless(mut self) -> Field {
        self.spaceless = true;
        self
    }

    /// At most `most` units of UTF-16. What would be more is not taken at all, and nothing is cut without a word. Of what
    /// is pasted `clean` makes what is taken.
    pub fn whole(mut self, most: usize, clean: Clean) -> Field {
        self.whole = Some((most, clean));
        self
    }

    pub fn named(mut self, name: impl Into<SharedString>) -> Field {
        self.name = Some(name.into());
        self
    }

    /// It is called something else now, as in another language. What is typed and selected stays.
    pub fn rename(
        &mut self,
        hint: impl Into<SharedString>,
        name: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        (self.hint, self.name) = (hint.into(), Some(name.into()));
        cx.notify();
    }

    /// Another size of text.
    pub fn resize(&mut self, size: f32, cx: &mut Context<Self>) {
        self.size = size;
        cx.notify();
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

    /// Whether the input method has a word that is not done.
    pub fn composes(&self) -> bool {
        !self.composing.is_empty()
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        (self.anchor, self.caret) = (0, self.text.len());
        cx.notify();
    }

    /// Nothing is selected, and what is typed goes on from the end.
    pub fn go_on(&mut self, cx: &mut Context<Self>) {
        self.go(self.text.len(), false, cx);
    }

    /// The word is done: `text` is in place of `range` of what is to be seen, or else of what is composed or selected.
    fn done(&mut self, range: Option<Range<usize>>, text: &str, cx: &mut Context<Self>) {
        let (shown, composed) = self.shown();
        let composing = !self.composing.is_empty();
        self.composing.clear();
        match range.map(|r| bytes(&shown, r.start)..bytes(&shown, r.end.max(r.start))) {
            Some(r) if composing && r != composed => {
                return self.part(&shown, composed, r, text, cx)
            }
            Some(r) if !composing => (self.anchor, self.caret) = (r.start, r.end),
            _ if composing => {
                (self.anchor, self.caret) = (self.replaced.start, self.replaced.end);
            }
            _ => {}
        }
        self.put(text, cx);
    }

    /// A part of the word is done, or something beside it: `text` is in place of `range`, and the rest of the word stays, as
    /// much of it as there is room for. The word is `composed` in `shown`.
    fn part(
        &mut self,
        shown: &str,
        composed: Range<usize>,
        range: Range<usize>,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        let text = allowed(text, usize::MAX);
        let count = |text: &str| text.chars().count();
        let all = count(shown) - count(&shown[range.clone()]) + count(&text);
        let mut over = match self.whole {
            Some(_) => 0,
            None => all.saturating_sub(MOST),
        };
        let mut fit = |part: &str| {
            let has = count(part);
            let stays = has.saturating_sub(over);
            over -= has - stays;
            part.chars().take(stays).collect::<String>()
        };
        // What is left of the word before the range and after it. What was there before the word is never cut.
        let first = composed.start.min(range.start)..composed.end.min(range.start);
        let last = composed.start.max(range.end)..composed.end.max(range.end);
        let after = fit(&shown[last.clone()]);
        let text = fit(&text);
        let before = fit(&shown[first.clone()]);
        let before = [
            &shown[..first.start],
            &before,
            &shown[first.end..range.start],
        ]
        .concat();
        let after = [&shown[range.end..last.start], &after, &shown[last.end..]].concat();
        let new = [&*before, &text, &after].concat();
        if self.is_too_long(&new, cx) {
            return;
        }
        let changed = self.text != new;
        self.text = new;
        self.go(before.len() + text.len(), false, cx);
        if changed {
            cx.emit(Said::Changed);
        }
    }

    /// How many characters there may be in place of `range`.
    fn room(&self, range: &Range<usize>) -> usize {
        let rest = self.text.chars().count() - self.text[range.clone()].chars().count();
        MOST.saturating_sub(rest)
    }

    /// Whether that is more than is taken, which is said then.
    fn is_too_long(&self, text: &str, cx: &mut Context<Self>) -> bool {
        let long = text.encode_utf16().count();
        let is = self.whole.is_some_and(|(most, _)| long > most);
        if is {
            cx.emit(Left::TooLong(long));
        }
        is
    }

    fn go(&mut self, to: usize, extend: bool, cx: &mut Context<Self>) {
        self.caret = to;
        if !extend {
            self.anchor = to;
        }
        cx.notify();
    }

    /// Whether it was taken.
    fn put(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let range = self.selection();
        let room = match self.whole {
            Some(_) => usize::MAX,
            None => self.room(&range),
        };
        let text = allowed(text, room);
        if text.is_empty() && range.is_empty() {
            return true;
        }
        let mut new = self.text.clone();
        new.replace_range(range.clone(), &text);
        if self.is_too_long(&new, cx) {
            return false;
        }
        self.text = new;
        self.go(range.start + text.len(), false, cx);
        cx.emit(Said::Changed);
        true
    }

    fn paste(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some((_, clean)) = self.whole {
            let (text, has_left) = clean(text);
            if self.put(&text, cx) && has_left {
                cx.emit(Left::LineEnd);
            }
            return;
        }
        // Lines put together would be another number.
        match text.trim() {
            text if text.contains(char::is_control) => cx.emit(Said::Lines),
            text => {
                self.put(text, cx);
            }
        }
    }

    fn copy(&self, cx: &mut Context<Self>) {
        let text = &self.text[self.selection()];
        cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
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
            // Held down it is one press: what asks for a second one is not to be answered by it.
            (false, "enter") if e.is_held => {}
            (false, "enter") => cx.emit(Said::Enter),
            (false, "up") => cx.emit(Said::Up),
            (false, "down") => cx.emit(Said::Down),
            (false, "escape") => cx.emit(Said::Escape),
            (false, "tab") => cx.emit(Said::Tab),
            (false, "space") if self.text.is_empty() && self.spaceless => cx.emit(Said::Space),
            (false, "left") if !shift && !selection.is_empty() => {
                self.go(selection.start, false, cx);
            }
            (false, "right") if !shift && !selection.is_empty() => {
                self.go(selection.end, false, cx);
            }
            (false, "left") => self.go(self.left_of(self.caret), shift, cx),
            (false, "right") => self.go(self.right_of(self.caret), shift, cx),
            (_, "home") | (true, "left") => self.go(0, shift, cx),
            (_, "end") | (true, "right") => self.go(end, shift, cx),
            (_, "backspace" | "delete") => {
                if selection.is_empty() {
                    self.anchor = match (k.key.as_str(), ctrl) {
                        ("backspace", false) => self.left_of(self.caret),
                        ("backspace", true) => 0,
                        (_, false) => self.right_of(self.caret),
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
                    self.paste(&text, cx);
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
        if !self.composing.is_empty() {
            return;
        }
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
        let colors = (self.colors)();
        let style = window.text_style();
        let (shown, composed) = self.shown();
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
            color: Some(colors.text),
            wavy: false,
        };
        let runs = match empty {
            true => vec![run(self.hint.len(), colors.hint, None)],
            false => vec![
                run(composed.start, colors.text, None),
                run(composed.len(), colors.text, Some(under)),
                run(shown.len() - composed.end, colors.text, None),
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
        let caret = place(match self.composing.is_empty() {
            true => self.caret,
            false => composed.end,
        });
        let room = f32::from(bounds.size.width) - 2.;
        self.shift = shifted(self.shift, caret, f32::from(self.laid.width), room);
        let left = bounds.left() - px(self.shift);
        let tall = px(self.size * 1.3);
        let top = bounds.top() + (bounds.size.height - tall) / 2.;
        let focused = self.focus.is_focused(window);
        let selection = self.selection();
        if focused && !selection.is_empty() && self.composing.is_empty() {
            let (from, to) = (place(selection.start), place(selection.end));
            let part = Bounds::new(point(left + px(from), top), size(px(to - from), tall));
            window.paint_quad(fill(part, colors.selection));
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
            window.paint_quad(fill(Bounds::new(at, size(px(1.5), tall)), colors.caret));
        }
    }
}

/// How much of a line `wide` is to be left of a box with this much room, so that the caret is to be seen.
fn shifted(shift: f32, caret: f32, wide: f32, room: f32) -> f32 {
    // A box may have no width at all while the window is laid out.
    let room = room.max(0.);
    let most = (wide - room).max(0.);
    shift.min(most).clamp((caret - room).max(0.), caret)
}

/// What a line may have of `text`: at most `room` characters.
fn allowed(text: &str, room: usize) -> String {
    let plain = text.chars().filter(|c| !c.is_control());
    plain.take(room).collect()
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
            false => composed.end..composed.end,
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
        } else {
            self.done(range, text, cx);
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.update_composition(range, &allowed(text, usize::MAX));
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
        // Of an empty box the hint is laid out.
        let x = self.laid.x_for_index(at.min(self.laid.len())) - px(self.shift);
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
            .id("field")
            .when_some(self.name.clone(), |d, name| {
                d.role(Role::TextInput)
                    .aria_label(name)
                    .aria_value(self.text.clone())
            })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_caret_is_in_sight_whatever_the_width() {
        for (shift, caret, wide, room, is) in [
            (0., 0., 0., -2., 0.),
            (9., 30., 30., -2., 30.),
            (0., 80., 100., 50., 30.),
            (90., 80., 100., 50., 50.),
            (9., 5., 20., 50., 0.),
        ] {
            assert_eq!(shifted(shift, caret, wide, room), is, "{caret} in {room}");
        }
    }

    #[gpui::test]
    fn a_line_is_no_longer_than_it_may_be(cx: &mut gpui::TestAppContext) {
        let colors = || {
            let [text, hint, selection, caret] = [gpui::black(); 4];
            Colors {
                text,
                hint,
                selection,
                caret,
            }
        };
        let (field, cx) = cx.add_window_view(|_, cx| Field::new("", "", 13., colors, cx));
        field.update_in(cx, |f, w, cx| {
            let full = "a".repeat(199);
            f.set(&full, cx);
            f.replace_text_in_range(Some(199..199), "", w, cx);
            f.replace_and_mark_text_in_range(None, "你好", None, w, cx);
            // Only the last character of the word is replaced.
            f.replace_text_in_range(Some(200..201), "们", w, cx);
            assert_eq!(f.text(), format!("{full}你"));
            // With room for what is there in the end nothing is lost on the way.
            let full = "a".repeat(197);
            f.set(&full, cx);
            f.replace_text_in_range(Some(197..197), "", w, cx);
            f.replace_and_mark_text_in_range(None, "甲乙丙丁", None, w, cx);
            f.replace_text_in_range(Some(197..199), "戊", w, cx);
            assert_eq!(f.text(), format!("{full}戊丙丁"));
            // What was there before the word is never cut.
            f.set(&"b".repeat(200), cx);
            f.replace_text_in_range(Some(100..100), "", w, cx);
            f.replace_and_mark_text_in_range(None, "你", None, w, cx);
            f.replace_text_in_range(Some(200..200), "好", w, cx);
            assert_eq!(f.text(), "b".repeat(200));
            f.set("ab", cx);
            f.replace_text_in_range(Some(1..1), "", w, cx);
            f.replace_and_mark_text_in_range(None, "你好", None, w, cx);
            f.replace_text_in_range(Some(2..3), "们", w, cx);
            assert_eq!(f.text(), "a你们b");
        });
    }

    #[gpui::test]
    fn another_name_changes_nothing_that_is_typed_or_selected(cx: &mut gpui::TestAppContext) {
        let colors = || {
            let [text, hint, selection, caret] = [gpui::black(); 4];
            Colors {
                text,
                hint,
                selection,
                caret,
            }
        };
        let (field, cx) =
            cx.add_window_view(|_, cx| Field::new("abcd", "找", 13., colors, cx).named("找什么"));
        field.update_in(cx, |f, w, cx| {
            (f.anchor, f.caret) = (1, 3);
            f.rename("Find", "Find what", cx);
            assert_eq!((&*f.hint, f.name.as_deref()), ("Find", Some("Find what")));
            f.replace_text_in_range(None, "x", w, cx);
            assert_eq!(f.text(), "axd");
        });
    }

    #[gpui::test]
    fn all_of_a_text_is_taken_or_nothing(cx: &mut gpui::TestAppContext) {
        let colors = || {
            let [text, hint, selection, caret] = [gpui::black(); 4];
            Colors {
                text,
                hint,
                selection,
                caret,
            }
        };
        let clean = |text: &str| match text.strip_suffix('\n') {
            Some(rest) => (rest.replace('\n', "|"), true),
            None => (text.replace('\n', "|"), false),
        };
        let (field, cx) =
            cx.add_window_view(|_, cx| Field::new("ab", "", 13., colors, cx).whole(6, clean));
        let said = Rc::new(std::cell::RefCell::new(Vec::new()));
        let to = said.clone();
        cx.update(|_, cx| {
            cx.subscribe(&field, move |_, left: &Left, _| to.borrow_mut().push(*left))
                .detach();
        });
        let paste = |cx: &mut gpui::VisualTestContext, text: &str| {
            field.update(cx, |f, cx| {
                f.select_all(cx);
                f.paste(text, cx);
            });
            let text = field.read_with(cx, |f, _| f.text().to_owned());
            (text, said.borrow_mut().drain(..).collect::<Vec<_>>())
        };
        assert_eq!(paste(cx, "123456"), ("123456".into(), vec![]));
        assert_eq!(
            paste(cx, "1234567"),
            ("123456".into(), vec![Left::TooLong(7)])
        );
        // Counted as Windows counts: two for each of these.
        assert_eq!(paste(cx, "𝄞𝄞𝄞"), ("𝄞𝄞𝄞".into(), vec![]));
        assert_eq!(paste(cx, "𝄞𝄞𝄞\n"), ("𝄞𝄞𝄞".into(), vec![Left::LineEnd]));
        // Fewer bytes than there were, and too much all the same.
        assert_eq!(paste(cx, "1234567").1, [Left::TooLong(7)]);
        assert_eq!(
            paste(cx, "1\n2 "),
            ("1|2 ".into(), vec![]),
            "as it is, but for the lines"
        );
        field.update_in(cx, |f, w, cx| {
            // By an input method.
            f.replace_text_in_range(None, "你好吗", w, cx);
            assert_eq!(f.text(), "1|2 ");
            f.replace_text_in_range(None, "你好", w, cx);
            assert_eq!(f.text(), "1|2 你好");
        });
        assert_eq!(*said.borrow(), [Left::TooLong(7)]);
    }
}
