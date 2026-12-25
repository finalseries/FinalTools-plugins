//! The window: a line that says what was found, the device below it, and what was counted.

mod keyboard;
mod list;
mod mouse;
mod pad;
#[cfg(test)]
mod tests;

use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    canvas, div, ease_out_quint, point, px, Animation, AnimationExt, AnyElement, BoxShadow,
    ClipboardItem, Context, Div, ElementId, Font, FontFallbacks, FontWeight, Hsla, SharedString,
    SpringAnimation, SpringConfig, Stateful, Subscription, Window, WindowControlArea,
};

use crate::book::Book;
use crate::keys::KEYS;
use crate::say::{self, Headline, Mark};
use crate::state::{Device, PadId, Rate, State, HOLD};
use crate::svg::Sheet;
use crate::theme;

const TOP: f32 = 52.;
const HEAD: f32 = 112.;
const FOOT: f32 = 72.;
/// How wide one of the three at the top is.
const TAB: f32 = 92.;

type Front = Rc<dyn Fn(&Window, bool)>;

/// What the window does to the world, so that a test has none.
#[derive(Clone)]
pub struct Tools {
    /// The window came to the front, or left it.
    pub front: Front,
    /// Has a pad's left or right motor run for a moment.
    pub shake: Rc<dyn Fn(u32, usize)>,
}

impl Default for Tools {
    fn default() -> Self {
        Tools {
            front: Rc::new(|_, _| ()),
            shake: Rc::new(|_, _| ()),
        }
    }
}

pub struct View {
    book: Book,
    tools: Tools,
    /// As it was when it was last looked at.
    state: State,
    /// The device that is shown. None at the start.
    device: Option<Device>,
    /// Its list instead of its picture.
    list: bool,
    /// How many touches were dealt with.
    counted: u64,
    /// Esc was held long enough. The window closes when it goes up: to whoever is in front then, it would go on.
    leaving: bool,
    copied: usize,
    just_copied: bool,
    shakes: usize,
    _front: Subscription,
}

impl View {
    pub fn new(
        book: Book,
        tools: Tools,
        look: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> View {
        let front = cx.observe_window_activation(window, |view: &mut View, window, cx| {
            view.leaving = false;
            (view.tools.front)(window, window.is_window_active());
            cx.notify();
        });
        (tools.front)(window, window.is_window_active());
        let news = book.clone();
        cx.spawn_in(window, async move |view, cx| loop {
            news.news().await;
            if view.update_in(cx, View::look).is_err() {
                break;
            }
            // A pad has news a thousand times a second, a screen has none of that.
            let rest = Duration::from_millis(7);
            cx.background_executor().timer(rest).await;
        })
        .detach();
        let mut view = View {
            state: book.read(),
            book,
            tools,
            device: None,
            list: false,
            counted: 0,
            leaving: false,
            copied: 0,
            just_copied: false,
            shakes: 0,
            _front: front,
        };
        if let Some(look) = look {
            view.device = match look.split(',').next() {
                Some("keyboard") => Some(Device::Keyboard),
                Some("mouse") => Some(Device::Mouse),
                Some("pad") => Some(Device::Pad),
                _ => None,
            };
            view.list = look.contains("list");
            view.counted = view.state.touched.1;
        }
        view
    }

    /// There is something new.
    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let held = self.state.esc;
        self.state = self.book.read();
        let (touched, count) = self.state.touched;
        if count != self.counted {
            self.counted = count;
            match touched {
                // The wheel turns the list.
                Some(Device::Mouse) if self.list => {}
                Some(device) => self.show(device),
                None => {}
            }
        }
        match self.state.esc {
            Some(since) if held != Some(since) => {
                cx.spawn_in(window, async move |view, cx| {
                    cx.background_executor().timer(HOLD).await;
                    let _ = view.update(cx, |view, cx| {
                        if view.book.esc() == Some(since) {
                            view.leaving = true;
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            None if self.leaving => window.remove_window(),
            _ => {}
        }
        cx.notify();
    }

    fn show(&mut self, device: Device) {
        self.device = Some(device);
        self.list = false;
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(say::text(&self.state)));
        self.copied += 1;
        self.just_copied = true;
        let copied = self.copied;
        cx.spawn(async move |view, cx| {
            let while_seen = Duration::from_millis(1400);
            cx.background_executor().timer(while_seen).await;
            let _ = view.update(cx, |view: &mut View, cx| {
                if view.copied == copied {
                    view.just_copied = false;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn again(&mut self, cx: &mut Context<Self>) {
        self.book.write(|s| {
            s.forget();
            true
        });
        (self.device, self.list) = (None, false);
        cx.notify();
    }

    /// `id` is the pad that the button was drawn for. By now another may be shown.
    fn shake(&mut self, id: PadId, side: usize, cx: &mut Context<Self>) {
        let mut slot = None;
        self.book.write(|s| {
            if let Some(pad) = s.pad_mut().filter(|p| p.there && p.id == id) {
                if let PadId::Xbox(of) = pad.id {
                    pad.shaken[side] = true;
                    slot = Some(of);
                }
            }
            slot.is_some()
        });
        if let Some(slot) = slot {
            (self.tools.shake)(slot, side);
            self.shakes += 1;
            cx.notify();
        }
    }

    /// Something to press. What is behind it does not hear of the click, which is no test of the mouse.
    fn pressable(&self, id: impl Into<ElementId>) -> Stateful<Div> {
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .whitespace_nowrap()
            .occlude()
    }

    fn top(&self, window: &Window, cx: &Context<Self>) -> Div {
        let at = self.device.map(|d| d as usize);
        let thumb = div()
            .absolute()
            .top(px(2.))
            .w(px(TAB))
            .h(px(28.))
            .rounded(px(7.))
            .bg(theme::chosen())
            .shadow(vec![shadow(0., 1., 3., 0x00000033)])
            .when(at.is_none(), |d| d.invisible());
        // It goes a little too far and comes back.
        let spring = SpringAnimation::new(SpringConfig::new(420., 32., 1.));
        let to = px(2. + at.unwrap_or(0) as f32 * TAB);
        let thumb = thumb.with_spring("thumb", spring.to(to), |d, x| d.left(x));
        let tabs = Device::ALL.map(|device| {
            let bad = say::has_issue(device, &self.state);
            self.pressable(("tab", device as usize))
                .w(px(TAB))
                .h(px(28.))
                .gap(px(7.))
                .rounded(px(7.))
                .text_size(px(13.))
                .child(say::device(device))
                .when(bad, |d| d.child(drawing((9., 8.), 1., alert_mark)))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.show(device);
                    cx.notify();
                }))
        });
        let tabs = div()
            .occlude()
            .relative()
            .p(px(2.))
            .flex()
            .rounded(px(9.))
            .bg(theme::well())
            .child(thumb)
            .children(tabs);
        let esc = div()
            .absolute()
            .left(px(18.))
            .top(px(16.))
            .flex()
            .items_center()
            .gap(px(4.))
            .text_size(px(12.))
            .line_height(px(18.))
            .text_color(theme::dim())
            .child("按住")
            .child(
                div()
                    .px(px(5.))
                    .rounded(px(4.))
                    .bg(theme::well())
                    .child("Esc"),
            )
            .child("两秒关闭");
        div()
            .relative()
            .flex_none()
            .h(px(TOP))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(esc)
            .child(tabs)
            .child(self.caption(window))
    }

    /// The three buttons of the window. Windows itself does what they do.
    fn caption(&self, window: &Window) -> Div {
        let restore = window.is_maximized();
        let button = |id: &'static str, area, path: &'static str| {
            let close = area == WindowControlArea::Close;
            div()
                .id(id)
                .occlude()
                .window_control_area(area)
                .w(px(46.))
                .h(px(32.))
                .flex()
                .items_center()
                .justify_center()
                .group(id)
                .hover(|d| d.bg(if close { theme::close() } else { theme::well() }))
                .child(drawing((10., 10.), 1., move |sheet, window, _| {
                    sheet.line(path, 1., theme::ink(), window);
                }))
        };
        div()
            .absolute()
            .top_0()
            .right_0()
            .flex()
            .child(button("min", WindowControlArea::Min, "M0 5h10"))
            .child(button(
                "max",
                WindowControlArea::Max,
                match restore {
                    true => "M.5 2.5h7v7h-7zM2.500 2.500V.5h7v7H7.500",
                    false => "M.5.5h9v9h-9z",
                },
            ))
            .child(button(
                "close",
                WindowControlArea::Close,
                "M0 0l10 10M10 0L0 10",
            ))
    }

    fn headline(&self) -> Headline {
        match self.device {
            None => say::start(),
            Some(Device::Keyboard) if self.state.esc.is_some() => Headline {
                mark: Mark::None,
                title: "Esc 有反应".into(),
                under: match self.leaving {
                    true => "松开，就关闭窗口".into(),
                    false => "继续按住，就关闭窗口".into(),
                },
            },
            Some(device) => say::headline(device, &self.state),
        }
    }

    fn head(&self) -> impl IntoElement {
        let Headline { mark, title, under } = self.headline();
        let title = div()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .text_size(px(30.))
            .line_height(px(38.))
            .font_weight(FontWeight::BOLD)
            .when(mark == Mark::Look, |d| {
                d.child(drawing((26., 26.), 1., |sheet, window, _| {
                    let color = theme::alert();
                    let path = "M13 2.500L24.500 23H1.500z";
                    sheet.fill(path, color, window);
                    sheet.line(path, 3., color, window);
                    sheet.line("M13 9.500v6.500M13 19.700v.1", 2.5, theme::white(), window);
                }))
            })
            .when(mark == Mark::Done, |d| {
                d.child(drawing((26., 26.), 1., |sheet, window, _| {
                    sheet.disc((13., 13.), 13., theme::green(), window);
                    sheet.line("M7.500 13.500l4 4 7-8.500", 2.4, theme::paper(), window);
                }))
            })
            .child(title);
        let head = div()
            .flex_none()
            .h(px(HEAD))
            .pt(px(26.))
            .flex()
            .flex_col()
            .items_center()
            .child(title)
            .child(
                div()
                    .mt(px(5.))
                    .text_size(px(15.))
                    .line_height(px(22.))
                    .text_color(theme::dim())
                    .child(under),
            );
        self.enter("head", head)
    }

    /// Lets the headline and the device come up a little when there are others than before.
    fn enter(&self, what: &'static str, element: Div) -> impl IntoElement {
        let id = format!("{what} {:?} {}", self.device, self.list);
        let soft = Animation::new(Duration::from_millis(340)).with_easing(ease_out_quint());
        element
            .relative()
            .with_animation(SharedString::from(id), soft, |d, t| {
                d.opacity(t).top(px(8. * (1. - t)))
            })
    }

    fn stage(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let size = window.viewport_size();
        let (w, h) = (f32::from(size.width), f32::from(size.height));
        // As it was drawn, in a window of 940 to 620.
        let scale = (w / 940.)
            .min((h - TOP - HEAD - FOOT) / 384.)
            .clamp(0.7, 1.6);
        let shown: AnyElement = match self.device {
            None => self.start(scale, cx).into_any_element(),
            Some(device) if self.list && self.has_results() => {
                list::list(device, &self.state).into_any_element()
            }
            Some(Device::Keyboard) => keyboard::keyboard(&self.state, scale).into_any_element(),
            Some(Device::Mouse) => mouse::stage(&self.state.mouse, scale).into_any_element(),
            Some(Device::Pad) => self.pad_stage(scale, cx).into_any_element(),
        };
        let stage = div()
            .flex_1()
            .min_h_0()
            .flex()
            .items_center()
            .justify_center()
            .child(shown);
        self.enter("stage", stage)
    }

    fn start(&self, scale: f32, _: &Context<Self>) -> Div {
        let there = self.state.pad().is_some_and(|p| p.there);
        let column = |picture: AnyElement, name: Div| {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(22. * scale))
                .text_size(px(14.))
                .line_height(px(20.))
                .text_color(theme::dim())
                .child(picture)
                .child(name)
        };
        let small = keyboard::small(scale * 0.46).into_any_element();
        let mouse = mouse::picture(None, 160. * scale).into_any_element();
        let pad = pad::picture(None, 232. * scale).into_any_element();
        let pad_name = div().flex().child("手柄").when(there, |d| {
            d.child(div().text_color(theme::green()).child(" · 已连接"))
        });
        div()
            .flex()
            .items_end()
            .gap(px(58. * scale))
            .mt(px(-6.))
            .child(column(small, div().child("键盘")))
            .child(column(mouse, div().child("鼠标")))
            .child(column(pad, pad_name))
    }

    fn foot(&self, window: &Window, cx: &Context<Self>) -> Div {
        let narrow = window.viewport_size().width < px(880.);
        let gap = px(if narrow { 18. } else { 30. });
        let button = |id: &'static str, label: &'static str| {
            self.pressable(id)
                .h(px(32.))
                .px(px(14.))
                .rounded(px(16.))
                .text_size(px(13.))
                .child(label)
        };
        let copy = if self.just_copied {
            "已复制"
        } else {
            "复制结果"
        };
        let list = if self.list { "返回" } else { "明细" };
        let buttons = div()
            .flex_none()
            .flex()
            .gap(px(12.))
            .child(
                button("again", "重新开始")
                    .text_color(theme::dim())
                    .hover(|d| d.bg(theme::well()))
                    .on_click(cx.listener(|view, _, _, cx| view.again(cx))),
            )
            .child(
                button("list", list)
                    .bg(theme::well())
                    .hover(|d| d.bg(theme::hair()))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.list ^= true;
                        cx.notify();
                    })),
            )
            .child(
                button("copy", copy)
                    .min_w(px(80.))
                    .bg(theme::button())
                    .text_color(theme::white())
                    .font_weight(FontWeight::SEMIBOLD)
                    .hover(|d| d.opacity(0.9))
                    .on_click(cx.listener(|view, _, _, cx| view.copy(cx))),
            );
        div()
            .flex_none()
            .h(px(FOOT))
            .px(px(28.))
            .pb(px(8.))
            .flex()
            .items_center()
            .gap(gap)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(gap)
                    .children(self.metrics()),
            )
            .when(self.has_results(), |d| d.child(buttons))
    }

    /// Whether there is a device that something can be said of.
    fn has_results(&self) -> bool {
        match self.device {
            Some(Device::Pad) => self.state.known_pad().is_some(),
            device => device.is_some(),
        }
    }

    fn metrics(&self) -> Vec<Div> {
        let state = &self.state;
        match self.device {
            None => vec![metric(None, "只在这个窗口最前面时检测，不记录内容，不联网")],
            Some(Device::Keyboard) => {
                let mut all = vec![
                    metric(Some(part(say::on_board(state), KEYS.len())), "个键有反应"),
                    metric(Some(number(state.keys.held())), "正按着"),
                    metric(Some(number(state.most)), "最多同时按下"),
                ];
                if let Some(first) = state.others.values().next() {
                    let more = match state.others.len() {
                        1 => format!("{first} 也有反应"),
                        n => format!("{first} 等 {n} 个键也有反应"),
                    };
                    all.push(
                        div()
                            .px(px(10.))
                            .py(px(2.))
                            .rounded(px(11.))
                            .bg(theme::well())
                            .text_size(px(12.))
                            // It gives way to the numbers.
                            .min_w_0()
                            .truncate()
                            .child(more),
                    );
                }
                all
            }
            Some(Device::Mouse) => {
                let clicks: u32 = state.mouse.buttons.iter().map(|(_, p)| p.times).sum();
                vec![
                    rate(&state.mouse.rate, "回报率，要一直移动才准", true),
                    metric(Some(number(clicks as usize)), "次点击"),
                ]
            }
            Some(Device::Pad) => {
                let Some(pad) = state.known_pad() else {
                    return Vec::new();
                };
                let seen = pad.buttons.iter().count();
                let mut all = vec![
                    metric(Some(part(seen, pad.all().len())), "个键有反应"),
                    rate(&pad.rate, "回报率，动一动摇杆", false),
                ];
                if let Some(battery) = say::battery(pad.battery) {
                    all.push(metric(Some(div().child(battery)), "电量"));
                }
                all
            }
        }
    }
}

impl Render for View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let font = Font {
            family: "Segoe UI Variable Display".into(),
            features: Default::default(),
            fallbacks: Some(FontFallbacks::from_fonts(vec![
                "Segoe UI".into(),
                "Microsoft YaHei UI".into(),
            ])),
            weight: FontWeight::NORMAL,
            style: Default::default(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .font(font)
            .bg(theme::page())
            .text_color(theme::ink())
            // Not of one at a button, which keeps it to itself.
            .on_any_mouse_down(cx.listener(|view, _, _, cx| {
                view.show(Device::Mouse);
                cx.notify();
            }))
            .child(self.top(window, cx))
            .child(self.head())
            .child(self.stage(window, cx))
            .child(self.foot(window, cx))
    }
}

/// A shadow outside: how far right, how far down, how soft, and its colour.
fn shadow(x: f32, y: f32, soft: f32, color: impl IntoShade) -> BoxShadow {
    BoxShadow {
        color: color.shade(),
        offset: point(px(x), px(y)),
        blur_radius: px(soft),
        spread_radius: px(0.),
        inset: false,
    }
}

trait IntoShade {
    fn shade(self) -> Hsla;
}

impl IntoShade for u32 {
    fn shade(self) -> Hsla {
        gpui::rgba(self).into()
    }
}

impl IntoShade for Hsla {
    fn shade(self) -> Hsla {
        self
    }
}

/// A picture of so many units each way, one of which is `scale` pixels.
fn drawing(
    (w, h): (f32, f32),
    scale: f32,
    draw: impl Fn(&Sheet, &mut Window, &mut gpui::App) + 'static,
) -> Div {
    drawn((0., 0.), (w, h), scale, draw)
}

/// As [`drawing`], of a view box that begins at `corner`.
fn drawn(
    corner: (f32, f32),
    (w, h): (f32, f32),
    scale: f32,
    draw: impl Fn(&Sheet, &mut Window, &mut gpui::App) + 'static,
) -> Div {
    let paint = canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| draw(&Sheet::new(bounds, corner, scale), window, cx),
    );
    div()
        .relative()
        .flex_none()
        .w(px(w * scale))
        .h(px(h * scale))
        .child(paint.absolute().size_full())
}

/// The small triangle beside a name.
fn alert_mark(sheet: &Sheet, window: &mut Window, _: &mut gpui::App) {
    sheet.fill("M4.500 0L9 8H0z", theme::alert(), window);
}

fn number(n: usize) -> Div {
    div().child(n.to_string())
}

/// `54 / 104`, the second of them faint.
fn part(n: usize, of: usize) -> Div {
    div()
        .flex()
        .child(n.to_string())
        .child(div().opacity(0.45).child(format!(" / {of}")))
}

fn metric(value: Option<Div>, label: &'static str) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(13.))
        .line_height(px(22.))
        .text_color(theme::dim())
        .children(value.map(|v| {
            v.text_size(px(17.))
                .text_color(theme::ink())
                .font_weight(FontWeight::SEMIBOLD)
        }))
        .child(label)
}

fn rate(rate: &Rate, none: &'static str, line: bool) -> Div {
    let Some(hertz) = rate.hertz() else {
        return metric(Some(div().child("—")), none);
    };
    let tenths: Vec<f32> = rate.tenths.iter().copied().collect();
    let line = line.then(|| {
        drawing((148., 28.), 1., move |sheet, window, _| {
            sheet.line("M0 5.500h148M0 27h148", 1., theme::hair(), window);
            let step = 148. / (Rate::KEPT - 1) as f32;
            let from = 148. - (tenths.len() - 1) as f32 * step;
            let points = tenths.iter().enumerate();
            let points: Vec<_> = points
                .map(|(n, t)| {
                    let up = (t / hertz as f32).min(1.15) * 21.5;
                    (from + n as f32 * step, 27. - up)
                })
                .collect();
            sheet.trace(&points, 1.5, theme::blue(), window);
        })
        .ml(px(6.))
    });
    metric(Some(div().child(format!("{hertz} Hz"))), "回报率").children(line)
}

/// Words that lie on a drawing, with their middle at a place of it.
fn label(text: impl Into<SharedString>, at: (f32, f32), size: f32, color: Hsla, scale: f32) -> Div {
    const ROOM: f32 = 60.;
    let high = size * 1.4;
    div()
        .absolute()
        .left(px((at.0 - ROOM / 2.) * scale))
        .top(px((at.1 - high / 2.) * scale))
        .w(px(ROOM * scale))
        .h(px(high * scale))
        .text_center()
        .text_size(px(size * scale))
        .line_height(px(high * scale))
        .text_color(color)
        .child(text.into())
}
