//! The curves of the history: the average as a whole line, the highest as one in pieces, and what is missing hatched. They
//! are of the past, and go by the minutes that were recorded (SM-REQ-1018, 1019).

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::accesskit::Action;
use gpui::prelude::*;
use gpui::{
    canvas, div, fill, pattern_slash, point, px, rems, size, AnyElement, App, Bounds, ContentMask,
    Context, FocusHandle, FontWeight, Hsla, KeyDownEvent, MouseButton, MouseMoveEvent, PathBuilder,
    Pixels, Role, SharedString, TextAlign, TextRun, Window,
};

use super::super::controls::Region;
use super::super::performance::curves::{of_class, paint_below};
use super::super::values::named_quietly;
use super::super::view::words_of;
use super::super::{End, Home, Shell};
use super::CURVES;
use crate::history::said;
use crate::history::track::{plot, At, Laid, Summary, Track, What};
use crate::history::view::{Index, Point, Strips};
use crate::history::Kind;
use crate::performance::items::Class;
use crate::theme::{color, Palette};
use crate::words;

const LINE: Pixels = px(2.);
/// How wide a gap of more than an hour is, in lengths of the text: so much that how long it was has room in it.
const FIXED: f32 = 4.2;
/// How high the line is that says when it was, and how much room there is between two.
const WHEN: f32 = 1.3;
const APART: f32 = 0.8;
/// How much room there is above the highest value, for the knob of what is chosen.
const ABOVE: f32 = 0.55;
/// How high the first of the curves is, and each that is below it.
const FIRST: f32 = 11.;
const NEXT: f32 = 5.;

/// The kind of device, by which it has its colour.
fn class(of: Kind) -> Class {
    match of {
        Kind::Processors => Class::Processors,
        Kind::Memory => Class::Memory,
        Kind::Disk => Class::Disk,
        Kind::Total | Kind::Network => Class::Network,
        Kind::Card => Class::Card,
        Kind::Battery => Class::Battery,
    }
}

/// What is drawn of one line.
struct Picture {
    track: Track,
    index: Arc<Index>,
    strips: Arc<Strips>,
    line: usize,
    top: f64,
    chosen: Option<super::Spot>,
    colors: Palette,
    shade: Hsla,
}

impl Picture {
    fn lay(&self, bounds: &Bounds<Pixels>, window: &Window) -> Laid {
        let fixed = window.rem_size() * FIXED;
        self.track.lay(bounds.size.width.into(), fixed.into())
    }

    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        if !window.content_mask().bounds.intersects(&bounds) {
            return;
        }
        let colors = self.colors;
        let below = window.rem_size() * WHEN;
        let above = window.rem_size() * ABOVE;
        let view = Bounds::new(
            bounds.origin + point(px(0.), above),
            size(bounds.size.width, bounds.size.height - below - above),
        );
        let (wide, whole) = (view.size.width, view.size.height);
        let (line, edge) = (color(colors.line), color(colors.edge));
        for part in [0., 0.5] {
            let at = point(view.left(), view.top() + whole * part);
            window.paint_quad(fill(Bounds::new(at, size(wide, px(1.))), line));
        }
        let laid = self.lay(&bounds, window);
        let laid = &laid;
        let drawn = plot(
            (&self.track, laid),
            &self.index,
            &self.strips,
            self.line,
            self.top,
        );
        for (from, to) in &drawn.gaps {
            let at = point(view.left() + px(*from), view.top());
            let gap = Bounds::new(at, size(px(to - from), whole));
            window.paint_quad(fill(gap, pattern_slash(edge, 1., 6.)));
        }
        let base = point(view.left(), view.bottom() - px(1.));
        window.paint_quad(fill(Bounds::new(base, size(wide, px(1.))), edge));
        let high = whole - LINE * 2.;
        let to = |(x, y): At| {
            let y = view.bottom() - LINE - high * y.clamp(0., 1.);
            point(view.left() + px(x), y)
        };
        for (n, runs) in [&drawn.most, &drawn.average].into_iter().enumerate() {
            let shade = [color(colors.faint), self.shade][n];
            for run in runs {
                if let [one] = run[..] {
                    let at = to(one) - point(px(2.5), px(2.5));
                    let dot = fill(Bounds::new(at, size(px(5.), px(5.))), shade);
                    window.paint_quad(dot.corner_radii(px(2.5)));
                    continue;
                }
                if n == 1 {
                    let run: Vec<_> = run.iter().map(|at| to(*at)).collect();
                    paint_below(&run, view.bottom(), shade, window);
                }
                let mut path = PathBuilder::stroke(if n == 0 { px(1.5) } else { LINE });
                if n == 0 {
                    path = path.dash_array(&[px(5.), px(3.)]);
                }
                for (n, at) in run.iter().enumerate() {
                    match n {
                        0 => path.move_to(to(*at)),
                        _ => path.line_to(to(*at)),
                    }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, shade);
                }
            }
        }
        self.marks(view, laid, window, cx);
        if let Some((from, end)) = self.chosen.and_then(|spot| self.track.place(laid, spot)) {
            let wide = px((end - from).max(1.5));
            let at = point(view.left() + px(from), view.top());
            let mark = Bounds::new(at, size(wide, whole));
            window.paint_quad(fill(mark, color(colors.text).opacity(0.12)));
            let middle = point(at.x + wide / 2. - px(0.75), at.y);
            let line = Bounds::new(middle, size(px(1.5), whole));
            window.paint_quad(fill(line, color(colors.text)));
            // It can be taken hold of, and is where nothing else is.
            let knob = above * 1.6;
            let at = point(at.x + wide / 2. - knob / 2., view.top() - above);
            let mut knob = fill(Bounds::new(at, size(knob, knob)), color(colors.card));
            knob.corner_radii = (above * 0.8).into();
            knob.border_widths = px(2.).into();
            knob.border_color = color(colors.text);
            window.paint_quad(knob);
        }
    }

    /// How long the long gaps were, where Windows was started and the clock was set, and when each part begins, as far as
    /// there is room: the list below the curves has all of it.
    fn marks(&self, view: Bounds<Pixels>, laid: &Laid, window: &mut Window, cx: &mut App) {
        let rem = window.rem_size();
        let small = rem * 0.75;
        let ink = color(self.colors.text);
        let quiet = color(self.colors.faint);
        let shape = |text: SharedString, ink: Hsla, window: &Window| {
            let run = TextRun {
                len: text.len(),
                font: window.text_style().font(),
                color: ink,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window.text_system().shape_line(text, small, &[run], None)
        };
        let mut free = view.left();
        let below = view.bottom() + rem * 0.15;
        let end = self.index.time(self.track.end.saturating_sub(1));
        let end = end.map(|t| shape(said::minute(said::end(t)), quiet, window));
        let last = view.right() - end.as_ref().map_or(px(0.), |e| e.width());
        for (piece, (from, to)) in self.track.pieces.iter().zip(laid) {
            let (from, to) = (view.left() + px(*from), view.left() + px(*to));
            match piece.what {
                What::Gap(long, _) => {
                    let text = shape(said::about(long), ink, window);
                    if to - from >= rem * 2. && text.width() + rem * 0.2 <= to - from {
                        let at = point(
                            from + (to - from - text.width()) / 2.,
                            view.top() + view.size.height / 2. - small,
                        );
                        let room = size(text.width() + rem * 0.2, small * 1.6);
                        let behind = Bounds::new(at - point(rem * 0.1, px(0.)), room);
                        window.paint_quad(fill(behind, color(self.colors.card)));
                        let _ = text.paint(at, small * 1.6, TextAlign::Left, None, window, cx);
                    }
                }
                What::Minutes { restarted, set } => {
                    if restarted || set {
                        let at = point(from, view.top());
                        let mark = Bounds::new(at, size(px(1.5), view.size.height));
                        window.paint_quad(fill(mark, ink));
                        // The one has a full head, the other an empty one.
                        let head = Bounds::new(at - point(px(3.), px(0.)), size(px(7.), px(7.)));
                        let mut quad = fill(
                            head,
                            if restarted {
                                ink
                            } else {
                                gpui::transparent_black()
                            },
                        );
                        quad.border_widths = px(1.5).into();
                        quad.border_color = ink;
                        window.paint_quad(quad);
                    }
                    let Some(time) = self.index.time(piece.first) else {
                        continue;
                    };
                    if from < free {
                        continue;
                    }
                    let text = shape(said::minute(time.at), quiet, window);
                    if from + text.width() + rem * APART <= last || self.track.pieces.len() == 1 {
                        let at = point(from, below);
                        let _ = text.paint(at, small * 1.4, TextAlign::Left, None, window, cx);
                        free = from + text.width() + rem * APART;
                    }
                }
                What::Lost => {}
            }
        }
        if let Some(end) = end.filter(|_| last >= free) {
            let at = point(last, below);
            let _ = end.paint(at, small * 1.4, TextAlign::Left, None, window, cx);
        }
    }
}

impl Shell {
    pub(super) fn history_curves(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = self.colors();
        let history = &self.history;
        let items = self.history_items(cx);
        let (Some(seen), Some(strips)) = (&history.seen, history.strips()) else {
            let reading = words_of("history-values", words::WHY_NOT_LOADED.text());
            let reading = div().h(rems(FIRST + WHEN)).child(reading);
            return self.card().child(reading).child(items).into_any_element();
        };
        let shade = color(of_class(class(history.key.kind), colors.of));
        let range = self.range_of_history();
        let mut said = vec![words::HISTORY_PAST.text(), range.clone()];
        for (line, _, text) in &seen.lines {
            said.push(words::IS.with(&[&line.name.text(), text]));
        }
        said.extend(seen.charges.clone());
        let said = said::join(&said, words::AND);
        let (handle, mark) = self.controls.borrow_mut().part_in_page(CURVES, cx);
        let handle = handle.tab_stop(self.is_reached(Some(Region::Page)));
        let curves = seen.lines.iter().enumerate().map(|(n, (line, _, text))| {
            let picture = Picture {
                track: seen.track.clone(),
                index: history.index.clone(),
                strips: strips.clone(),
                line: n,
                top: seen.tops[n],
                chosen: history.chosen,
                colors,
                shade,
            };
            let top = words::TOP_IS.with(&[&line.text(seen.tops[n])]);
            let faint = || div().text_xs().text_color(color(colors.faint));
            let row = || div().flex().flex_wrap().items_center().gap_x_3();
            let name = div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(line.name.text());
            let legend = (n == 0).then(|| {
                faint().child(
                    row()
                        .child(self.history_legend(true, words::HISTORY_AVERAGE.text(), shade))
                        .child(self.history_legend(false, words::HISTORY_MOST.text(), shade)),
                )
            });
            div()
                .flex()
                .flex_col()
                .gap(rems(0.2))
                .child(
                    row()
                        .justify_between()
                        .child(row().child(name).child(faint().child(top)))
                        .children(legend),
                )
                .child(self.history_plot(n, picture, handle.clone(), window, cx))
                .child(faint().child(text.clone()))
        });
        let curves: Vec<_> = curves.collect();
        let charges = seen.charges.clone();
        let whole = named_quietly(div().id(CURVES).role(Role::Image), said.to_string())
            .aria_description(words::HISTORY_HOW.text())
            .track_focus(&handle)
            .relative()
            // The ring is outside of what it is round.
            .m(rems(-0.5))
            .p(rems(0.38))
            .flex()
            .flex_col()
            .gap_3()
            .rounded(rems(0.7))
            .border_2()
            .border_color(gpui::transparent_black())
            .focus_visible(|d| d.border_color(color(colors.focus)))
            .child(mark)
            .on_a11y_action(Action::Focus, {
                let handle = handle.clone();
                move |_, window, cx| window.focus(&handle, cx)
            })
            .on_action(cx.listener(|this, _: &Home, _, cx| this.go_to_end_of_history(false, cx)))
            .on_action(cx.listener(|this, _: &End, _, cx| this.go_to_end_of_history(true, cx)))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                let held = e.keystroke.modifiers;
                if held.alt || held.platform || held.control || held.shift {
                    return;
                }
                let is_right = match e.keystroke.key.as_str() {
                    "left" => false,
                    "right" => true,
                    _ => return,
                };
                cx.stop_propagation();
                this.step_history(is_right, cx);
            }))
            .children(curves)
            .children(charges.map(|text| words_of("history-charges", text)));
        let faint = |name, word: words::Word| {
            let text = words_of(name, word.text());
            div().text_xs().text_color(color(colors.faint)).child(text)
        };
        // What the signs are is said only where there are any.
        let pieces = || seen.track.pieces.iter().map(|p| p.what);
        let is_missing = |s: &Summary| s.gaps > 0 || s.unsure > 0;
        let has_gaps = seen.lines.iter().any(|(_, summary, _)| is_missing(summary));
        let has_marks = pieces()
            .any(|what| matches!(what, What::Minutes { restarted, set } if restarted || set));
        let gaps = has_gaps.then(|| faint("history-gap", words::HISTORY_GAP_IS));
        let marks = has_marks.then(|| faint("history-marks", words::HISTORY_MARKS));
        let range = words_of("history-range", range);
        let range = div().text_xs().text_color(color(colors.faint)).child(range);
        self.card()
            .child(range)
            .child(whole)
            .when(has_gaps || has_marks, |d| {
                d.child(div().mt(rems(-0.5)).children(gaps).children(marks))
            })
            .child(div().flex().child(items))
            .into_any_element()
    }

    /// As the line is drawn: whole, or in pieces.
    fn history_legend(&self, is_whole: bool, name: SharedString, shade: Hsla) -> impl IntoElement {
        let faint = color(self.colors().faint);
        let piece = |wide| div().w(px(wide)).h(LINE);
        let sign = div()
            .flex()
            .gap(px(3.))
            .items_center()
            .map(|d| match is_whole {
                true => d.child(piece(20.).bg(shade)),
                false => d.children([(); 3].map(|()| piece(5.).bg(faint))),
            });
        div().flex().items_center().gap_1().child(sign).child(name)
    }

    fn history_plot(
        &self,
        n: usize,
        picture: Picture,
        handle: FocusHandle,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let place: Rc<Cell<Bounds<Pixels>>> = Rc::default();
        let (known, moved) = (place.clone(), place.clone());
        let fixed = window.rem_size() * FIXED;
        let canvas = canvas(
            move |bounds, _, _: &mut App| place.set(bounds),
            move |bounds, _, window, cx| {
                let mask = Some(ContentMask { bounds });
                window.with_content_mask(mask, |window| {
                    window.paint_layer(|window| picture.paint(bounds, window, cx));
                });
            },
        );
        let choose =
            move |this: &mut Shell, x: Pixels, bounds: Bounds<Pixels>, cx: &mut Context<Shell>| {
                let history = &this.history;
                let (Some(seen), Some(strips)) = (&history.seen, history.strips()) else {
                    return;
                };
                let laid = seen.track.lay(bounds.size.width.into(), fixed.into());
                let most = |place: u64| {
                    let hour = history.index.hour(place);
                    let point = hour.and_then(|hour| strips.points(hour, place, n).next());
                    match point {
                        Some(Point::Value { most, .. }) => Some(most),
                        _ => None,
                    }
                };
                let x = f32::from(x - bounds.left());
                if let Some(spot) = seen.track.at(&laid, x, most) {
                    this.choose_spot(spot, cx);
                }
            };
        div()
            .id(("history-plot", n))
            .w_full()
            .h(rems(if n == 0 { FIRST } else { NEXT } + ABOVE + WHEN))
            .child(canvas.size_full())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                    window.focus(&handle, cx);
                    choose(this, e.position.x, known.get(), cx);
                }),
            )
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button == Some(MouseButton::Left) {
                    choose(this, e.position.x, moved.get(), cx);
                }
            }))
    }
}
