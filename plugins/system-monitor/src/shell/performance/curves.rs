//! The curves: how they are drawn, what is at a place in one, and what is told of each in words.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::accesskit::Action;
use gpui::prelude::*;
use gpui::{
    canvas, div, fill, linear_color_stop, linear_gradient, pattern_slash, point, px, rems, size,
    AnyElement, App, Bounds, ContentMask, Context, FocusHandle, FontWeight, Hsla, KeyDownEvent,
    MouseButton, MouseMoveEvent, PathBuilder, Pixels, Role, SharedString, Window,
};

use super::super::values::named_quietly;
use super::super::view::words_of;
use super::super::{Down, End, Home, Region, Shell, Up};
use crate::performance::items::{Item, Key};
use crate::performance::plot::{plot, share};
use crate::performance::series::{find, Stretch};
use crate::performance::units::long;
use crate::performance::{summary_text, why_text, Chart};
use crate::processes::field::missing;
use crate::theme::{color, Palette};
use crate::words;

/// Those of an item, among the controls, and all of the logical processors as one.
const CURVE: [&str; 2] = ["curve-0", "curve-1"];
pub const CURVES: &str = "curves";

/// How thick a line is, how high the mark below it is where it has none, and the room round these.
const LINE: Pixels = px(2.);
const MARK: Pixels = px(4.);
const ROOM: Pixels = px(2.);

/// What is looked at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Probe {
    /// Which chart of the item.
    chart: usize,
    at: At,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum At {
    /// The keyboard is there, and goes with it as it moves to the left.
    Time(Instant),
    /// The pointer is over it, so far from the left, from 0 to 1.
    Under(f32),
}

impl Probe {
    pub fn is_before(&self, start: Option<Instant>) -> bool {
        matches!((self.at, start), (At::Time(at), Some(start)) if at < start)
    }
}

/// A chart, and all there is to be drawn and said of it.
pub struct Curve {
    place: usize,
    chart: Chart,
    lines: Vec<Vec<Stretch>>,
    summaries: Vec<SharedString>,
    top: f64,
    /// How far from the left it is looked at, from 0 to 1, and what there is.
    pub probe: Option<(f32, SharedString)>,
}

/// What is drawn of one.
struct Picture {
    lines: Vec<Vec<Stretch>>,
    range: Duration,
    at: Instant,
    top: f64,
    probe: Option<f32>,
    colors: Palette,
    #[cfg(feature = "trial")]
    name: String,
}

impl Picture {
    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        // Of many most are out of sight.
        if !window.content_mask().bounds.intersects(&bounds) {
            return;
        }
        let colors = self.colors;
        let marks = MARK * self.lines.len() as f32;
        let whole = bounds.size.height - marks - ROOM;
        let view = Bounds::new(bounds.origin, size(bounds.size.width, whole));
        let wide = f32::from(view.size.width);
        let line = color(colors.line);
        let edge = color(colors.edge);
        for part in [0.25, 0.5, 0.75] {
            let at = point(view.left(), view.top() + whole * part);
            window.paint_quad(fill(Bounds::new(at, size(view.size.width, px(1.))), line));
        }
        let plots = self.lines.iter();
        let plots: Vec<_> = plots
            .map(|line| plot(line, self.range, self.at, wide, self.top))
            .collect();
        #[cfg(feature = "trial")]
        {
            crate::trial::fake::drew(&self.name, (self.range, self.at), wide, self.top, &plots);
        }
        for (n, plot) in plots.iter().enumerate() {
            let below = view.bottom() + ROOM + MARK * n as f32;
            for (from, to) in &plot.gaps {
                let left = view.left() + px(*from);
                let wide = px(to - from);
                let gap = Bounds::new(point(left, view.top()), size(wide, whole));
                window.paint_quad(fill(gap, pattern_slash(edge, 1., 6.)));
                // Which of the lines it is that has none.
                let mark = Bounds::new(point(left, below), size(wide, MARK - px(1.)));
                window.paint_quad(fill(mark, color(colors.lines[n % 2])));
            }
        }
        // What is nothing is drawn on this, and not in it.
        let base = point(view.left(), view.bottom() - px(1.));
        window.paint_quad(fill(Bounds::new(base, size(view.size.width, px(1.))), edge));
        let high = whole - LINE * 2.;
        let to = |(x, y): (f32, f32)| {
            let y = view.bottom() - LINE - high * y.clamp(0., 1.);
            point(view.left() + px(x), y)
        };
        for (n, plot) in plots.iter().enumerate() {
            let shade = color(colors.lines[n % 2]);
            for run in &plot.runs {
                if let [one] = run[..] {
                    let at = to(one) - point(px(3.), px(3.));
                    let dot = fill(Bounds::new(at, size(px(6.), px(6.))), shade);
                    window.paint_quad(dot.corner_radii(px(3.)));
                    continue;
                }
                let mut path = PathBuilder::stroke(LINE);
                if n % 2 == 1 {
                    path = path.dash_array(&[px(6.), px(4.)]);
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
        if let Some(x) = self.probe {
            let at = point(view.left() + px(x * wide) - px(0.5), view.top());
            let line = Bounds::new(at, size(px(1.), whole));
            window.paint_quad(fill(line, color(colors.text)));
        }
    }
}

/// A small one beside its number, which only shows how that went. Where nothing was read there is no line.
pub fn small(
    of: Vec<Stretch>,
    range: Duration,
    at: Instant,
    top: f64,
    shade: Hsla,
    is_filled: bool,
) -> impl IntoElement {
    let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
        if !window.content_mask().bounds.intersects(&bounds) {
            return;
        }
        let high = bounds.size.height - LINE * 2.;
        let to = |(x, y): (f32, f32)| {
            let y = bounds.bottom() - LINE - high * y.clamp(0., 1.);
            point(bounds.left() + px(x), y)
        };
        for run in plot(&of, range, at, f32::from(bounds.size.width), top).runs {
            let (Some(first), Some(last)) = (run.first(), run.last()) else {
                continue;
            };
            if is_filled && run.len() > 1 {
                let mut below = PathBuilder::fill();
                below.move_to(point(to(*first).x, bounds.bottom()));
                run.iter().for_each(|at| below.line_to(to(*at)));
                below.line_to(point(to(*last).x, bounds.bottom()));
                below.close();
                if let Ok(below) = below.build() {
                    let ground = linear_gradient(
                        180.,
                        linear_color_stop(shade.opacity(0.32), 0.),
                        linear_color_stop(shade.opacity(0.04), 1.),
                    );
                    window.paint_path(below, ground);
                }
            }
            let mut line = PathBuilder::stroke(px(1.75));
            line.move_to(to(*first));
            match run.len() {
                1 => line.line_to(to(*first) + point(px(1.5), px(0.))),
                _ => run[1..].iter().for_each(|at| line.line_to(to(*at))),
            }
            if let Ok(line) = line.build() {
                window.paint_path(line, shade);
            }
        }
    };
    canvas(|_, _, _| (), paint).size_full()
}

/// How long before `at`.
fn ago(of: Instant, at: Instant) -> Option<SharedString> {
    let long_ago = at.saturating_duration_since(of);
    (long_ago.as_millis() >= 500).then(|| long(long_ago))
}

/// When a stretch was: what is read stands for the time up to then, and a gap has a beginning and an end.
fn when(of: &Stretch, at: Instant) -> SharedString {
    match (of.what, ago(of.from, at), ago(of.to, at)) {
        (_, None, None) | (Ok(_), _, None) => words::NOW.text(),
        (Ok(_), _, Some(to)) => words::AGO.with(&[&to]),
        (Err(_), Some(from), None) => words::AGO_SINCE.with(&[&from]),
        (Err(_), Some(from), Some(to)) => words::AGO_BETWEEN.with(&[&from, &to]),
        (Err(_), None, Some(to)) => words::AGO.with(&[&to]),
    }
}

impl Curve {
    /// What there is at `of`, and when that was (SM-REQ-625). Never what is beside it. None is before Windows was started.
    fn read(&self, of: Option<Instant>, at: Instant) -> SharedString {
        let Some(of) = of else {
            return words::NOT_RECORDED.text();
        };
        let found: Vec<_> = self.lines.iter().map(|line| find(line, of)).collect();
        let Some(first) = found.iter().flatten().next() else {
            let is_late = self.lines.iter().flatten().any(|s| s.to < of);
            let word = match is_late {
                true => words::NOT_READ_YET,
                false => words::NOT_RECORDED,
            };
            return word.text();
        };
        let said = |stretch: &Option<&Stretch>| match stretch.map(|s| s.what) {
            Some(Ok(value)) => {
                let text = self.chart.axis.text(value.value);
                match value.missing {
                    0 => text,
                    n => words::SAID_WITH_MARK.with(&[&text, &missing(n as usize)]),
                }
            }
            Some(Err(why)) => words::NO_VALUE_WHY.with(&[&why_text(why)]),
            None => words::NOT_READ_YET.text(),
        };
        let mut each: Vec<_> = found.iter().map(said).collect();
        let is_same_gap = first.what.is_err() && each.windows(2).all(|two| two[0] == two[1]);
        if is_same_gap {
            each.truncate(1);
        } else if each.len() > 1 {
            let names = self.chart.lines.iter().map(|(_, name)| name);
            let named = names
                .zip(&each)
                .map(|(name, said)| words::IS.with(&[name, said]));
            each = named.collect();
        }
        // Of a value it is when it was read, also if the other line has none there.
        let value = found.iter().flatten().find(|s| s.what.is_ok());
        let when = when(value.unwrap_or(first), at);
        let each: Vec<&str> = each.iter().map(SharedString::as_str).collect();
        words::IS.with(&[&when, &each.join(&words::AND.text())])
    }

    /// All of it in words, for who cannot see it (SM-REQ-626, 640).
    fn spoken(&self, now: Option<&SharedString>) -> String {
        let mut all = vec![self.chart.name.to_string()];
        all.extend(now.map(ToString::to_string));
        for ((_, name), summary) in self.chart.lines.iter().zip(&self.summaries) {
            all.push(match self.chart.lines.len() {
                1 => summary.to_string(),
                _ => words::IS.with(&[name, summary]).to_string(),
            });
        }
        all.join(&words::AND.text())
    }
}

impl Shell {
    pub(super) fn curve(&self, item: &Item, place: usize, chart: Chart) -> Curve {
        let model = &self.performance.model;
        let range = self.range();
        let lines = chart.lines.iter();
        let lines: Vec<_> = lines
            .map(|(line, _)| model.stretches(item, *line, range))
            .collect();
        let summary = |line| summary_text(&model.summary(item, line, range), chart.axis);
        let summaries = lines.iter().map(|line| summary(line)).collect();
        let most = lines.iter().flatten().filter_map(|s| s.what.ok());
        let most = most.fold(0., |most: f64, v| most.max(v.value));
        let mut curve = Curve {
            place,
            top: chart.axis.top(most),
            chart,
            lines,
            summaries,
            probe: None,
        };
        let probe = self.performance.probe.filter(|p| p.chart == place);
        curve.probe = probe.map(|probe| {
            let at = model.at();
            let (x, of) = match probe.at {
                At::Time(of) => (share(of, range, at), Some(of)),
                At::Under(x) => (x, at.checked_sub(range.mul_f32((1. - x).clamp(0., 1.)))),
            };
            (x, curve.read(of, at))
        });
        curve
    }

    pub(super) fn curves_view(
        &self,
        item: &Item,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let charts = self.performance.model.charts(item, self.is_each());
        let is_many = item.key == Key::Processors && self.is_each() && charts.len() > 1;
        let charts = charts.into_iter().enumerate();
        let curves = charts.map(|(n, chart)| self.curve(item, n, chart));
        let mut out: Vec<_> = match is_many {
            true => vec![self.seats_view(item, curves.collect(), window, cx)],
            false => curves.map(|curve| self.curve_view(curve, cx)).collect(),
        };
        // It is said once below all of them.
        out.push(self.gap_legend().into_any_element());
        out
    }

    fn gap_legend(&self) -> impl IntoElement {
        let colors = self.colors();
        let sign = div()
            .w(rems(1.5))
            .h(rems(0.8))
            .flex_none()
            .border_b_2()
            .border_color(color(colors.lines[0]))
            .bg(pattern_slash(color(colors.edge), 1., 6.));
        div()
            .flex()
            .items_center()
            .gap_2()
            .text_xs()
            .text_color(color(colors.faint))
            .child(sign)
            .child(words_of("curves-gap", words::GAP_IS.text()))
    }

    /// One in all the width there is.
    fn curve_view(&self, curve: Curve, cx: &mut Context<Self>) -> AnyElement {
        let colors = self.colors();
        let n = curve.place;
        let name = CURVE[n.min(1)];
        let (handle, mark) = self.controls.borrow_mut().part_in_page(name, cx);
        let handle = handle.tab_stop(self.is_reached(Some(Region::Page)));
        let said = curve.spoken(None);
        let range = words::RANGE_IS.with(&[&long(self.range())]);
        let top = words::TOP_IS.with(&[&curve.chart.axis.text(curve.top)]);
        let legend = curve.chart.lines.iter().enumerate().map(|(n, (_, name))| {
            // As the line is drawn: whole, or in pieces.
            let shade = color(colors.lines[n % 2]);
            let piece = |wide| div().w(px(wide)).h(LINE).bg(shade);
            let sign = div().flex().gap_1().items_center().map(|d| match n % 2 {
                0 => d.child(piece(24.)),
                _ => d.child(piece(6.)).child(piece(6.)).child(piece(6.)),
            });
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(sign)
                .child(name.clone())
        });
        // One by itself is what the chart is called.
        let legend: Vec<_> = match curve.chart.lines.len() {
            1 => Vec::new(),
            _ => legend.collect(),
        };
        let summaries = curve.chart.lines.iter().zip(&curve.summaries);
        let summaries = summaries.map(|((_, name), summary)| match legend.len() {
            0 => div().child(summary.clone()),
            _ => div().child(words::IS.with(&[name, summary])),
        });
        let summaries: Vec<_> = summaries.collect();
        let read = curve.probe.as_ref().map(|(_, read)| read.clone());
        let plot = self.plot_view(&curve, handle.clone(), rems(9.), cx);
        let title = curve.chart.name.clone();
        named_quietly(
            div().id(name).role(Role::Image),
            format!("{said} {range} {top}"),
        )
        .aria_description(words::HOW_TO_READ.text())
        .track_focus(&handle)
        .relative()
        .p_2()
        .flex()
        .flex_col()
        .gap_1()
        .rounded_lg()
        .border_2()
        .border_color(gpui::transparent_black())
        .focus(|d| d.border_color(color(colors.focus)))
        .bg(color(colors.card))
        .child(mark)
        .on_a11y_action(Action::Focus, {
            let handle = handle.clone();
            move |_, window, cx| window.focus(&handle, cx)
        })
        .on_key_down(cx.listener(move |this, e: &KeyDownEvent, _, cx| {
            this.key_at_curve(n, e, cx);
        }))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_x_4()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .children(legend),
        )
        .child(self.top_view(top))
        .child(plot)
        .child(self.ends_of_time())
        // Its place is kept, so that nothing moves when it comes.
        .child(div().min_h(rems(1.4)).children(read))
        .child(
            div()
                .text_xs()
                .text_color(color(colors.faint))
                .children(summaries),
        )
        .into_any_element()
    }

    fn top_view(&self, top: SharedString) -> gpui::Div {
        let faint = color(self.colors().faint);
        div().text_xs().text_color(faint).child(top)
    }

    /// What the left end is, and the right one (SM-REQ-619).
    fn ends_of_time(&self) -> gpui::Div {
        div()
            .flex()
            .justify_between()
            .gap_2()
            .text_xs()
            .text_color(color(self.colors().faint))
            .child(words::AGO.with(&[&long(self.range())]))
            .child(words::NOW.text())
    }

    fn plot_view(
        &self,
        curve: &Curve,
        handle: FocusHandle,
        high: gpui::Rems,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let n = curve.place;
        let at = self.performance.model.at();
        let picture = Picture {
            lines: curve.lines.clone(),
            range: self.range(),
            at,
            top: curve.top,
            probe: curve.probe.as_ref().map(|(x, _)| *x),
            colors: self.colors(),
            #[cfg(feature = "trial")]
            name: format!("{} {}", self.chosen_item().map_or(0, |i| i.id), curve.place),
        };
        let place: Rc<Cell<Bounds<Pixels>>> = Rc::default();
        let known = place.clone();
        let canvas = canvas(
            move |bounds, _, _: &mut App| place.set(bounds),
            move |bounds, _, window, _| {
                let mask = Some(ContentMask { bounds });
                window.with_content_mask(mask, |window| {
                    window.paint_layer(|window| picture.paint(bounds, window));
                });
            },
        );
        div()
            .id(SharedString::from(format!("plot-{n}")))
            .w_full()
            .h(high)
            .border_1()
            .border_color(color(self.colors().line))
            .child(canvas.size_full())
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                window.focus(&handle, cx);
            })
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                let bounds = known.get();
                let share = (e.position.x - bounds.left()) / bounds.size.width.max(px(1.));
                let at = At::Under(share.clamp(0., 1.));
                let probe = Some(Probe { chart: n, at });
                if this.performance.probe != probe {
                    this.performance.probe = probe;
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(move |this, is_over: &bool, _, cx| {
                let is_own = |p: Probe| p.chart == n && matches!(p.at, At::Under(_));
                if !is_over && this.performance.probe.is_some_and(is_own) {
                    this.performance.probe = None;
                    cx.notify();
                }
            }))
    }

    /// Those of all logical processors: the keyboard comes to them once, and goes from one to the other in there.
    fn seats_view(
        &self,
        item: &Item,
        curves: Vec<Curve>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = self.colors();
        // What is brought into sight is the one it is at, also when it comes back to them.
        let one = Some(self.performance.curve.clone());
        let handle = self
            .controls
            .borrow_mut()
            .part(CURVES, Region::Page, one, cx);
        let handle = handle.tab_stop(self.is_reached(Some(Region::Page)));
        let is_focused = handle.is_focused(window);
        let count = curves.len();
        let at = self.performance.seat.min(count - 1);
        let seats = curves.into_iter().map(|curve| {
            let n = curve.place;
            let is_at = n == at;
            let line = curve.chart.lines[0].0;
            let now = self
                .performance
                .model
                .now(item, line, &curve.lines[0], curve.chart.axis);
            let said = curve.spoken(Some(&now));
            let top = curve.chart.axis.text(curve.top);
            let text = match &curve.probe {
                Some((_, read)) => read.clone(),
                None => curve.summaries[0].clone(),
            };
            let come_to = cx.listener(move |this, _: &(), window, cx| {
                if this.is_reached(Some(Region::Page)) {
                    this.focus_on(CURVES, window, cx);
                    this.go_to_seat(|_| n, count, cx);
                }
            });
            let mark = is_at.then(|| {
                let place = self.performance.curve.clone();
                let mark = canvas(move |bounds, _, _| place.set(bounds), |_, _, _, _| ());
                mark.absolute().inset_0()
            });
            let option = div().id(("seat", n)).role(Role::ListBoxOption);
            named_quietly(option, said)
                .aria_position_in_set(n)
                .aria_selected(is_at)
                .when(is_at, |d| d.aria_active_descendant())
                .on_a11y_action(Action::Focus, move |_, window, cx| come_to(&(), window, cx))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| this.go_to_seat(|_| n, count, cx)),
                )
                .relative()
                .w(rems(13.))
                .flex_grow(1.)
                .p_1()
                .rounded_md()
                .border_2()
                .border_color(match is_at && is_focused {
                    true => color(colors.focus),
                    false => gpui::transparent_black(),
                })
                .bg(color(colors.card))
                .children(mark)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_between()
                        .gap_x_2()
                        .child(curve.chart.name.clone())
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(now)),
                )
                .child(self.top_view(top))
                .child(self.plot_view(&curve, handle.clone(), rems(4.), cx))
                .child(self.ends_of_time())
                .child(
                    div()
                        .min_h(rems(3.4))
                        .text_xs()
                        .text_color(color(colors.faint))
                        .child(text),
                )
        });
        let seats: Vec<_> = seats.collect();
        div()
            .id(CURVES)
            .role(Role::ListBox)
            .aria_label(words::EACH_ONE.text())
            .aria_description(format!(
                "{} {}",
                words::HOW_TO_CHOOSE.text(),
                words::HOW_TO_READ.text()
            ))
            .aria_size_of_set(count)
            .track_focus(&handle)
            .relative()
            .flex()
            .flex_wrap()
            .gap_2()
            .on_action(cx.listener(move |this, _: &Down, _, cx| {
                this.go_to_seat(|n| n + 1, count, cx);
            }))
            .on_action(cx.listener(move |this, _: &Up, _, cx| {
                this.go_to_seat(|n| n.saturating_sub(1), count, cx);
            }))
            .on_action(cx.listener(move |this, _: &Home, _, cx| {
                this.go_to_seat(|_| 0, count, cx);
            }))
            .on_action(cx.listener(move |this, _: &End, _, cx| {
                this.go_to_seat(|_| usize::MAX, count, cx);
            }))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                this.key_at_curve(this.performance.seat, e, cx);
            }))
            .children(seats)
            .into_any_element()
    }

    fn go_to_seat(
        &mut self,
        to: impl FnOnce(usize) -> usize,
        count: usize,
        cx: &mut Context<Self>,
    ) {
        let performance = &mut self.performance;
        let seat = to(performance.seat).min(count.saturating_sub(1));
        if std::mem::replace(&mut performance.seat, seat) != seat {
            performance.probe = None;
        }
        performance.moved.set(true);
        cx.notify();
    }

    /// Left and right go from one reading to the next (SM-REQ-625).
    fn key_at_curve(&mut self, chart: usize, e: &KeyDownEvent, cx: &mut Context<Self>) {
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
        let Some(item) = self.chosen_item() else {
            return;
        };
        let steps = self.performance.model.steps(item, self.range());
        let before = self.performance.probe.filter(|p| p.chart == chart);
        let to = match before.map(|p| p.at) {
            Some(At::Time(at)) if is_right => steps.iter().find(|s| **s > at).or(steps.last()),
            Some(At::Time(at)) => steps.iter().rev().find(|s| **s < at).or(steps.first()),
            // It begins with what is newest.
            _ => steps.last(),
        };
        let Some(to) = to.copied() else {
            return self.read_aloud(&words::NOT_RECORDED.text());
        };
        let at = At::Time(to);
        self.performance.probe = Some(Probe { chart, at });
        let Some(item) = self.chosen_item() else {
            return;
        };
        let charts = self.performance.model.charts(item, self.is_each());
        let of = charts.into_iter().nth(chart);
        let read = of.and_then(|of| self.curve(item, chart, of).probe);
        if let Some((_, read)) = read {
            self.read_aloud(&read);
        }
        cx.notify();
    }
}
