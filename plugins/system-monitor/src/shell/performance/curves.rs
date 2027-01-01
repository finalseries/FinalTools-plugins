//! The curves: how they are drawn, what is at a place in one, and what is told of each in words.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::accesskit::Action;
use gpui::prelude::*;
use gpui::{
    canvas, div, fill, linear_color_stop, linear_gradient, pattern_slash, point, px, rems, size,
    AnyElement, App, Bounds, ContentMask, Context, FocusHandle, FontWeight, Hsla, KeyDownEvent,
    MouseButton, MouseMoveEvent, PathBuilder, Pixels, Point, Role, SharedString, Window,
};

use super::super::values::named_quietly;
use super::super::view::words_of;
use super::super::{Down, End, Home, Region, Shell, Up};
use crate::performance::items::{Class, Item, Key};
use crate::performance::plot::{plot, share};
use crate::performance::series::{find, Stretch};
use crate::performance::units::long;
use crate::performance::{summary_text, why_text, Chapter, Chart};
use crate::processes::field::missing;
use crate::theme::{color, Measured, Palette};
use crate::words;

/// Those of an item, among the controls, and all that are alike as one.
const CURVE: [&str; 3] = ["curve-0", "curve-1", "curve-2"];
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

/// How a small one looks.
pub struct Look {
    pub shade: Hsla,
    pub is_filled: bool,
    /// How it is to be seen that there was nothing.
    pub gap: Option<Hsla>,
}

pub fn of_class(class: Class, of: Measured) -> u32 {
    match class {
        Class::Processors | Class::Battery => of.processor,
        Class::Memory => of.memory,
        Class::Disk => of.disk,
        Class::Network => of.network,
        Class::Card => of.card,
    }
}

/// What is below a line, so that it is seen where it was much.
pub fn paint_below(run: &[Point<Pixels>], bottom: Pixels, shade: Hsla, window: &mut Window) {
    let (Some(first), Some(last)) = (run.first(), run.last()) else {
        return;
    };
    if run.len() < 2 {
        return;
    }
    let mut below = PathBuilder::fill();
    below.move_to(point(first.x, bottom));
    run.iter().for_each(|at| below.line_to(*at));
    below.line_to(point(last.x, bottom));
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

/// What is drawn of one.
struct Picture {
    lines: Vec<Vec<Stretch>>,
    range: Duration,
    at: Instant,
    top: f64,
    probe: Option<f32>,
    colors: Palette,
    shade: Hsla,
    /// With lines behind it, to see how much and when.
    has_grid: bool,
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
        let line = match colors.contrast {
            true => color(colors.line).opacity(0.4),
            false => self.shade.opacity(0.14),
        };
        let edge = color(colors.edge);
        let shade = self.shade;
        for part in [0.25, 0.5, 0.75].into_iter().filter(|_| self.has_grid) {
            let at = point(view.left(), view.top() + whole * part);
            window.paint_quad(fill(Bounds::new(at, size(view.size.width, px(1.))), line));
            let at = point(view.left() + view.size.width * part, view.top());
            window.paint_quad(fill(Bounds::new(at, size(px(1.), whole)), line));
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
                window.paint_quad(fill(mark, shade));
            }
        }
        // What is nothing is drawn on this, and not in it.
        let base = point(view.left(), view.bottom() - px(1.));
        let ground = match self.has_grid {
            true if colors.contrast => edge,
            true => shade.opacity(0.4),
            false => line,
        };
        window.paint_quad(fill(
            Bounds::new(base, size(view.size.width, px(1.))),
            ground,
        ));
        let high = whole - LINE * 2.;
        let to = |(x, y): (f32, f32)| {
            let y = view.bottom() - LINE - high * y.clamp(0., 1.);
            point(view.left() + px(x), y)
        };
        for (n, plot) in plots.iter().enumerate() {
            for run in &plot.runs {
                if n == 0 && !colors.contrast {
                    let run: Vec<_> = run.iter().map(|at| to(*at)).collect();
                    paint_below(&run, view.bottom(), shade, window);
                }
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

/// A small one beside its number, which only shows how that went.
pub fn small(
    of: Vec<Stretch>,
    range: Duration,
    at: Instant,
    top: f64,
    look: Look,
) -> impl IntoElement {
    let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
        if !window.content_mask().bounds.intersects(&bounds) {
            return;
        }
        let shade = look.shade;
        let high = bounds.size.height - LINE * 2.;
        let to = |(x, y): (f32, f32)| {
            let y = bounds.bottom() - LINE - high * y.clamp(0., 1.);
            point(bounds.left() + px(x), y)
        };
        let plot = plot(&of, range, at, f32::from(bounds.size.width), top);
        for (from, to) in plot.gaps {
            let Some(gap) = look.gap else { continue };
            let at = point(bounds.left() + px(from), bounds.top());
            let gone = Bounds::new(at, size(px(to - from), bounds.size.height));
            window.paint_quad(fill(gone, pattern_slash(gap, 1., 6.)));
        }
        for run in plot.runs {
            let run: Vec<_> = run.into_iter().map(to).collect();
            let Some(first) = run.first() else {
                continue;
            };
            if look.is_filled {
                paint_below(&run, bounds.bottom(), shade, window);
            }
            let mut line = PathBuilder::stroke(px(1.75));
            line.move_to(*first);
            match run.len() {
                1 => line.line_to(*first + point(px(1.5), px(0.))),
                _ => run[1..].iter().for_each(|at| line.line_to(*at)),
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
        let model = self.performance.seen();
        let range = self.range();
        let lines = chart.lines.iter();
        let lines: Vec<_> = lines
            .map(|(line, _)| model.stretches(item, *line, range))
            .collect();
        let summary = |line| summary_text(&model.summary(item, line, range), chart.axis);
        let summaries = lines.iter().map(|line| summary(line)).collect();
        let most = lines.iter().flatten().filter_map(|s| s.what.ok());
        let most = most.fold(0., |most: f64, v| most.max(v.value));
        let known = chart.most.filter(|known| *known >= most && *known > 0.);
        let mut curve = Curve {
            place,
            top: known.unwrap_or_else(|| chart.axis.top(most)),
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

    /// The curves of an item: what is asked for in large, and what is told besides below it.
    pub(super) fn curves_view(
        &self,
        item: &Item,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let charts = self.performance.seen().charts(item, self.view());
        let curves = charts.into_iter().enumerate();
        let curves = curves.map(|(n, chart)| self.curve(item, n, chart));
        let (each, others): (Vec<_>, Vec<_>) =
            curves.partition(|curve| curve.chart.part == Chapter::Each);
        let (side, main): (Vec<_>, Vec<_>) = others
            .into_iter()
            .partition(|curve| curve.chart.part == Chapter::Side);
        let is_gap = |s: &Stretch| s.what.is_err();
        let all = each.iter().chain(&side).chain(&main);
        let has_gaps = all.flat_map(|c| &c.lines).flatten().any(is_gap);
        let mut out = Vec::new();
        if !each.is_empty() {
            out.push(self.seats_view(item, each, window, cx));
        }
        out.extend(main.into_iter().map(|c| self.main_view(item, c, cx)));
        if !side.is_empty() {
            let side = side.into_iter().enumerate();
            let side = side.map(|(n, curve)| self.side_view(item, n + 1, curve, cx));
            let side: Vec<_> = side.collect();
            let row = div().flex().flex_wrap().gap(rems(0.75));
            out.push(row.children(side).into_any_element());
        }
        // It is said once below all of them, and only where there is one.
        out.extend(has_gaps.then(|| self.gap_legend(item).into_any_element()));
        out
    }

    fn shade_of(&self, item: &Item) -> Hsla {
        color(of_class(item.class(), self.colors().of))
    }

    fn gap_legend(&self, item: &Item) -> impl IntoElement {
        let colors = self.colors();
        let sign = div()
            .w(rems(1.5))
            .h(rems(0.8))
            .flex_none()
            .border_b_2()
            .border_color(self.shade_of(item))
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

    /// The lines of a chart, as they are drawn: whole, or in pieces. With each what it is now.
    fn legend(&self, item: &Item, curve: &Curve) -> Vec<gpui::Div> {
        let shade = self.shade_of(item);
        let is_one = curve.chart.lines.len() == 1;
        let piece = |wide| div().w(px(wide)).h(LINE).bg(shade);
        let lines = curve.chart.lines.iter().zip(&curve.lines).enumerate();
        let line = |(n, ((line, name), of)): (usize, (&(usize, SharedString), &Vec<Stretch>))| {
            let sign = match n {
                0 => div().child(piece(16.)),
                _ => div().child(piece(6.)).child(piece(6.)),
            };
            let now = self.performance.seen();
            let now = now.now(item, *line, of, curve.chart.axis);
            div()
                .flex()
                .items_center()
                .gap(rems(0.35))
                .when(!is_one, |d| {
                    d.child(sign.flex_none().flex().gap(px(4.)).items_center())
                })
                .child(name.clone())
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(self.colors().text))
                        .child(now),
                )
        };
        lines.map(line).collect()
    }

    /// What every one has: the keyboard comes to it, goes from reading to reading in it, and it is said in words.
    fn held(
        &self,
        name: &'static str,
        curve: &Curve,
        cx: &mut Context<Self>,
    ) -> (gpui::Stateful<gpui::Div>, FocusHandle) {
        let n = curve.place;
        let (handle, mark) = self.controls.borrow_mut().part_in_page(name, cx);
        let handle = handle.tab_stop(self.is_reached(Some(Region::Page)));
        let said = curve.spoken(None);
        let range = words::RANGE_IS.with(&[&long(self.range())]);
        let top = words::TOP_IS.with(&[&curve.chart.axis.text(curve.top)]);
        let focus = handle.clone();
        let held = named_quietly(
            div().id(name).role(Role::Image),
            format!("{said} {range} {top}"),
        )
        .aria_description(words::HOW_TO_READ.text())
        .track_focus(&handle)
        .relative()
        .flex()
        .flex_col()
        .border_2()
        .border_color(gpui::transparent_black())
        .focus_visible(|d| d.border_color(color(self.colors().focus)))
        .child(mark)
        .on_a11y_action(Action::Focus, move |_, window, cx| window.focus(&focus, cx))
        .on_key_down(cx.listener(move |this, e: &KeyDownEvent, _, cx| {
            this.key_at_curve(n, e, cx);
        }));
        (held, handle)
    }

    /// One in all the width there is.
    fn main_view(&self, item: &Item, curve: Curve, cx: &mut Context<Self>) -> AnyElement {
        let faint = color(self.colors().faint);
        let (held, handle) = self.held(CURVE[0], &curve, cx);
        let legend = match curve.chart.lines.len() {
            // What it is of is said above it already.
            1 => Vec::new(),
            _ => self.legend(item, &curve),
        };
        let summaries = curve.chart.lines.iter().zip(&curve.summaries);
        let summaries = summaries.map(|((_, name), summary)| match legend.len() {
            0 => div().child(summary.clone()),
            _ => div().child(words::IS.with(&[name, summary])),
        });
        let summaries: Vec<_> = summaries.collect();
        let read = curve.probe.as_ref().map(|(_, read)| read.clone());
        let top = div()
            .absolute()
            .top(rems(0.2))
            .right(rems(0.5))
            .text_xs()
            .text_color(faint)
            .child(curve.chart.axis.text(curve.top));
        let plot = self
            .plot_view(item, &curve, handle, rems(9.5), cx)
            .child(top);
        held.p(rems(0.12))
            .mx(rems(-0.25))
            .gap(rems(0.25))
            .rounded(rems(0.75))
            .when(!legend.is_empty(), |d| {
                let row = div().flex().flex_wrap().gap_x(rems(1.2)).text_xs();
                d.child(row.text_color(faint).children(legend))
            })
            .child(plot)
            // What is looked at has its place between both ends, so that nothing moves when it comes.
            .child(
                self.ends_of_time()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_center()
                            .text_color(color(self.colors().text))
                            .children(read),
                    )
                    .child(div().flex_none().child(words::NOW.text())),
            )
            .child(div().text_xs().text_color(faint).children(summaries))
            .into_any_element()
    }

    /// A lower one, on a ground of its own.
    fn side_view(&self, item: &Item, n: usize, curve: Curve, cx: &mut Context<Self>) -> AnyElement {
        let colors = self.colors();
        let (held, handle) = self.held(CURVE[n.min(2)], &curve, cx);
        // Where it is looked at says what it was, and else what it is.
        let words = match &curve.probe {
            Some((_, read)) => div()
                .flex_1()
                .text_color(color(colors.text))
                .child(read.clone()),
            None => div()
                .flex_1()
                .flex()
                .flex_wrap()
                .gap_x(rems(1.))
                .children(self.legend(item, &curve)),
        };
        let top = curve.chart.axis.text(curve.top);
        let plot = self.plot_view(item, &curve, handle, rems(3.), cx);
        self.tinted(held, self.shade_of(item))
            .flex_1()
            .min_w(rems(13.))
            .child(
                div()
                    .px(rems(0.7))
                    .pt(rems(0.4))
                    .min_h(rems(1.7))
                    .flex()
                    .gap_2()
                    .text_xs()
                    .text_color(color(colors.faint))
                    .child(words.min_w_0())
                    .child(div().flex_none().child(top)),
            )
            .child(plot)
            .into_any_element()
    }

    /// A ground in the colour of what is drawn on it, by which it is one thing without a line round it.
    fn tinted(&self, of: gpui::Stateful<gpui::Div>, shade: Hsla) -> gpui::Stateful<gpui::Div> {
        let of = of.rounded(rems(0.625)).overflow_hidden();
        match self.colors().contrast {
            true => of.border_color(color(self.colors().line)),
            false => of.bg(shade.opacity(0.06)),
        }
    }

    /// What the left end is (SM-REQ-619). What the right one is comes after it.
    fn ends_of_time(&self) -> gpui::Div {
        div()
            .flex()
            .gap_2()
            .min_h(rems(1.2))
            .text_xs()
            .text_color(color(self.colors().faint))
            .child(
                div()
                    .flex_none()
                    .child(words::AGO.with(&[&long(self.range())])),
            )
    }

    fn plot_view(
        &self,
        item: &Item,
        curve: &Curve,
        handle: FocusHandle,
        high: gpui::Rems,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let n = curve.place;
        let at = self.performance.seen().at();
        let is_main = curve.chart.part == Chapter::Main;
        let shade = self.shade_of(item);
        let picture = Picture {
            lines: curve.lines.clone(),
            range: self.range(),
            at,
            top: curve.top,
            probe: curve.probe.as_ref().map(|(x, _)| *x),
            colors: self.colors(),
            shade,
            has_grid: is_main,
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
        let plot = div()
            .id(SharedString::from(format!("plot-{n}")))
            .relative()
            .w_full()
            .h(high)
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
            }));
        match is_main {
            true => self.tinted(plot, shade),
            false => plot,
        }
    }

    /// Those that are alike, such as of all logical processors: the keyboard comes to them once, and goes from one to the
    /// other in there.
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
        let is_focused = handle.is_focused(window) && window.last_input_was_keyboard();
        let count = curves.len();
        let at = self.performance.seat.min(count - 1);
        let shade = self.shade_of(item);
        let is_few = count <= 6;
        // All as wide as each other, also in the last row.
        let least = if is_few { 13. } else { 7.5 };
        let columns = ((self.room_for_details(window) + 0.5) / (least + 0.5)) as usize;
        let columns = match is_few {
            true => columns.clamp(1, 2),
            false => columns.max(1),
        };
        let top = curves[0].chart.axis.text(curves[0].top);
        let seats = curves.into_iter().map(|curve| {
            let n = curve.place;
            let is_at = n == at;
            let line = curve.chart.lines[0].0;
            let now = self.performance.seen();
            let now = now.now(item, line, &curve.lines[0], curve.chart.axis);
            let said = curve.spoken(Some(&now));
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
            let words = div()
                .px(rems(0.55))
                .pt(rems(0.3))
                .min_h(rems(1.5))
                .flex()
                .justify_between()
                .gap_2()
                .text_xs()
                .text_color(color(colors.faint));
            let words = match &curve.probe {
                Some((_, read)) => words.text_color(color(colors.text)).child(read.clone()),
                None => words.child(curve.chart.name.clone()).child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(colors.text))
                        .child(now),
                ),
            };
            let summary = curve.summaries[0].clone();
            let option = div().id(("seat", n)).role(Role::ListBoxOption);
            let option = named_quietly(option, said)
                .aria_position_in_set(n)
                .aria_selected(is_at)
                .when(is_at, |d| d.aria_active_descendant())
                .on_a11y_action(Action::Focus, move |_, window, cx| come_to(&(), window, cx))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| this.go_to_seat(|_| n, count, cx)),
                )
                .tooltip(self.tip(move || div().child(summary.clone()).into_any_element()))
                .relative()
                .min_w_0()
                .border_2()
                .border_color(gpui::transparent_black());
            self.tinted(option, shade)
                .when(is_at && is_focused, |d| d.border_color(color(colors.focus)))
                .children(mark)
                .child(words)
                .child(self.plot_view(
                    item,
                    &curve,
                    handle.clone(),
                    rems(if is_few { 3.6 } else { 2.4 }),
                    cx,
                ))
        });
        let seats: Vec<_> = seats.collect();
        let all = div()
            .id(CURVES)
            .role(Role::ListBox)
            .aria_label(match item.key {
                Key::Processors => words::EACH_ONE.text(),
                _ => words::ENGINES.text(),
            })
            .aria_description(format!(
                "{} {}",
                words::HOW_TO_CHOOSE.text(),
                words::HOW_TO_READ.text()
            ))
            .aria_size_of_set(count)
            .track_focus(&handle)
            .relative()
            .grid()
            .grid_cols(columns as u16)
            .gap(rems(0.5))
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
            .children(seats);
        let ends = self
            .ends_of_time()
            .justify_between()
            .child(words::TOP_IS.with(&[&top]))
            .child(words::NOW.text());
        div()
            .flex()
            .flex_col()
            .gap(rems(0.25))
            .child(all)
            .child(ends)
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
        let steps = self.performance.seen().steps(item, self.range());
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
        let charts = self.performance.seen().charts(item, self.view());
        let of = charts.into_iter().nth(chart);
        let read = of.and_then(|of| self.curve(item, chart, of).probe);
        if let Some((_, read)) = read {
            self.read_aloud(&read);
        }
        cx.notify();
    }
}
