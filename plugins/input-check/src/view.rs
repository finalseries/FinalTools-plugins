//! The window: a line that says what was found, the device below it, and what was counted.
//!
//! In FinalTools' panel the test is locked or not. Locked, every key is the test's, and Esc held for two seconds gives the
//! keyboard back; then the results of all three stand side by side, and Esc is FinalTools' and closes the panel. In a window of its
//! own it is locked while that is in front, and Esc held closes it.

mod keyboard;
mod list;
mod mouse;
mod pad;
mod results;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use ft_plugin_guest::core::ui::Event;
use gpui::prelude::*;
use gpui::{
    canvas, div, ease_out_quint, point, px, Animation, AnimationExt, AnyElement, BoxShadow,
    ClipboardItem, Context, Div, ElementId, Font, FontFallbacks, FontWeight, Hsla, MouseDownEvent,
    SharedString, SpringAnimation, SpringConfig, Stateful, Subscription, Window, WindowControlArea,
};
use lang::{tr, trf, Lang};

use crate::book::Book;
use crate::keys::{self, KEYS};
use crate::say::{self, Headline, Mark};
use crate::state::{Battery, Device, PadId, Rate, State, HOLD};
use crate::svg::Sheet;
use crate::theme;

/// What FinalTools has room for under the input row.
pub const PANEL: (f32, f32) = (980., 592.);
const TOP: f32 = 50.;
const HEAD: f32 = 104.;
const FOOT: f32 = 66.;
/// How wide one of the three at the top is.
const TAB: f32 = 92.;

/// The lock, and the ring around it that fills while Esc is held.
const RING: &str = "M13 1.500C19.351 1.500 24.500 6.649 24.500 13S19.351 24.500 13 24.500S1.500 19.351 1.500 13S6.649 1.500 13 1.500";
const LOCK: &str = "M10.100 12h5.800Q17.500 12 17.500 13.600v3.300Q17.500 18.500 15.900 18.500h-5.800Q8.500 18.500 8.500 16.900v-3.300Q8.500 12 10.100 12z";
const SHUT: &str =
    "M10.500 12.500V10C10.500 8.600 11.600 7.500 13 7.500S15.500 8.600 15.500 10V12.500";
const OPEN: &str =
    "M15.500 12.500V9C15.500 7.600 16.600 6.500 18 6.500S20.500 7.600 20.500 9V10.500";

/// How long FinalTools may take to put the window in its panel, and itself in front.
const COMES: Duration = Duration::from_secs(3);

type Front = Rc<dyn Fn(&Window, bool)>;

/// FinalTools, when the window stands in its panel.
#[derive(Clone)]
pub struct Panel {
    /// Whether the keyboard is with FinalTools' input window, and this one is to be seen in it.
    pub holds: Rc<dyn Fn(&Window) -> bool>,
    /// Tells it that this window is the panel, and whether all keys are for it.
    pub tell: Rc<dyn Fn(bool)>,
    /// Brings its input window to the front: this one never has the keyboard.
    pub come: Rc<dyn Fn()>,
}

impl Default for Panel {
    fn default() -> Self {
        Panel {
            holds: Rc::new(|_| true),
            tell: Rc::new(|_| ()),
            come: Rc::new(|| ()),
        }
    }
}

/// What the window does to the world, so that a test has none.
pub struct Tools {
    /// The test has the keyboard now, or gives it back.
    pub front: Front,
    /// Has a pad's left or right motor run for a moment.
    pub shake: Rc<dyn Fn(u32, usize)>,
    pub panel: Option<Panel>,
}

impl Default for Tools {
    fn default() -> Self {
        Tools {
            front: Rc::new(|_, _| ()),
            shake: Rc::new(|_, _| ()),
            panel: None,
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
    /// All keys are the test's. Always so in a window of its own, which has them while it is in front.
    locked: bool,
    /// How often it was locked.
    locks: usize,
    /// Its contents are made up, and it stands in nothing.
    made_up: bool,
    /// Its list instead of its picture.
    list: bool,
    /// How many touches were dealt with.
    counted: u64,
    /// Esc was held long enough. The keyboard is given back, or the window closes, when it goes up: to whoever has the
    /// keyboard then, it would go on.
    leaving: bool,
    copied: usize,
    just_copied: bool,
    shakes: usize,
    failed_shake: Option<PadId>,
    controls: Rc<RefCell<Vec<[f32; 4]>>>,
    _front: Option<Subscription>,
}

impl View {
    pub fn new(
        book: Book,
        tools: Tools,
        look: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> View {
        let front = tools.panel.is_none().then(|| {
            (tools.front)(window, window.is_window_active());
            cx.observe_window_activation(window, |view: &mut View, window, cx| {
                view.leaving = false;
                (view.tools.front)(window, window.is_window_active());
                cx.notify();
            })
        });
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
            locked: true,
            locks: 0,
            made_up: look.is_some(),
            list: false,
            counted: 0,
            leaving: false,
            copied: 0,
            just_copied: false,
            shakes: 0,
            failed_shake: None,
            controls: Rc::default(),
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
            view.locked = !look.contains("open");
            view.counted = view.state.touched.1;
        } else if view.is_in_panel() {
            view.lock(window, cx);
        }
        view
    }

    pub fn is_in_panel(&self) -> bool {
        self.tools.panel.is_some()
    }

    /// All keys are the test's, as soon as FinalTools has the keyboard, and until something else has it.
    fn lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.tools.panel.clone() else {
            return;
        };
        (self.locked, self.leaving, self.list) = (true, false, false);
        self.locks += 1;
        (panel.tell)(true);
        if self.locks > 1 {
            // Its own button may have been pressed while another program is in front.
            (panel.come)();
        }
        let lock = self.locks;
        cx.spawn_in(window, async move |view, cx| {
            let (mut hears, mut waited) = (false, Duration::ZERO);
            loop {
                let goes_on = view.update_in(cx, |view, window, cx| {
                    if !view.locked || view.locks != lock {
                        return false;
                    }
                    match (panel.holds)(window) {
                        true if !hears => {
                            hears = true;
                            (view.tools.front)(window, true);
                        }
                        // Another program was gone to, or FinalTools never came.
                        false if hears || waited >= COMES => {
                            view.unlock(window, cx);
                            return false;
                        }
                        _ => {}
                    }
                    true
                });
                if !goes_on.unwrap_or(false) {
                    return;
                }
                let rest = Duration::from_millis(if hears { 100 } else { 15 });
                cx.background_executor().timer(rest).await;
                waited += rest;
            }
        })
        .detach();
        cx.notify();
    }

    /// The keyboard is the person's again, and what was found stays to be read.
    fn unlock(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(panel) = self.tools.panel.clone().filter(|_| self.locked) else {
            return;
        };
        (self.locked, self.leaving) = (false, false);
        (self.tools.front)(window, false);
        (panel.tell)(false);
        cx.notify();
    }

    /// A key that came by FinalTools. While the test is locked none does but what no finger pressed, as on a keyboard on the
    /// screen: an Esc of that kind is a way out too.
    pub fn pressed(&mut self, key: &Event, window: &mut Window, cx: &mut Context<Self>) {
        let Event::Key {
            key,
            ctrl: false,
            alt: false,
            shift: false,
            win: false,
            held: false,
        } = key
        else {
            return;
        };
        match (self.locked, key.as_str()) {
            (false, "enter") => self.lock(window, cx),
            (true, "escape") => self.unlock(window, cx),
            _ => {}
        }
    }

    /// There is something new.
    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let held = self.state.esc;
        self.state = self.book.read();
        if let Some((slot, ok)) = self.book.take_vibration() {
            let id = PadId::Xbox(slot);
            if self.state.pad().is_some_and(|p| p.id == id && p.there) {
                self.failed_shake = (!ok).then_some(id);
                if ok {
                    self.shakes += 1;
                }
            }
        }
        let (touched, count) = self.state.touched;
        if count != self.counted {
            self.counted = count;
            match touched.filter(|_| self.locked) {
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
            None if self.leaving && self.is_in_panel() => self.unlock(window, cx),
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

    fn again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.book.write(|s| {
            s.forget();
            true
        });
        (self.device, self.list) = (None, false);
        if !self.locked {
            self.lock(window, cx);
        }
        self.failed_shake = None;
        cx.notify();
    }

    /// `id` is the pad that the button was drawn for. By now another may be shown.
    fn shake(&mut self, id: PadId, side: usize, _: &mut Context<Self>) {
        let PadId::Xbox(slot) = id else { return };
        let mut current = false;
        self.book.write(|s| {
            current = s.pad().is_some_and(|p| p.there && p.id == id);
            false
        });
        if current {
            (self.tools.shake)(slot, side);
        }
    }

    /// Something to press. What is behind it does not hear of the click, which is no test of the mouse.
    fn pressable(&self, id: impl Into<ElementId>) -> Stateful<Div> {
        let controls = self.controls.clone();
        div()
            .id(id)
            .relative()
            .child(
                canvas(
                    move |bounds, window, _| {
                        let scale = window.scale_factor();
                        let end = bounds.bottom_right();
                        let rect = [bounds.origin.x, bounds.origin.y, end.x, end.y];
                        controls
                            .borrow_mut()
                            .push(rect.map(|p| f32::from(p) * scale));
                    },
                    |_, _, _, _| (),
                )
                .absolute()
                .inset_0(),
            )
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
            .shadow(vec![shadow(0., 1., 3., gpui::rgba(0x00000033).into())])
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
        let key = |name| {
            div()
                .px(px(5.))
                .rounded(px(4.))
                .bg(theme::well())
                .child(name)
        };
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
            .child(tr!("按住", "Hold"))
            .child(key("Esc"))
            .child(tr!("两秒关闭", "for 2 seconds to close"));
        if self.is_in_panel() {
            return div()
                .relative()
                .flex_none()
                .h(px(TOP))
                .flex()
                .items_center()
                .justify_center()
                .child(self.padlock(key, cx))
                .when(self.locked, |d| d.child(tabs));
        }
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

    /// Whether the keys are the test's, and how to change that: by key, or by pressing this.
    fn padlock(&self, key: impl Fn(&'static str) -> Div, cx: &Context<Self>) -> Stateful<Div> {
        let locked = self.locked;
        let held = match self.state.esc.filter(|_| locked) {
            Some(_) if self.leaving => 1.,
            Some(since) => (since.elapsed().as_secs_f32() / HOLD.as_secs_f32()).min(1.),
            None => 0.,
        };
        let picture = drawing((26., 26.), 1., move |sheet, window, _| {
            sheet.disc((13., 13.), 13., theme::well(), window);
            if held > 0. {
                sheet.line_to(RING, held, 2.5, theme::blue(), window);
            }
            let shackle = if locked { SHUT } else { OPEN };
            sheet.line(shackle, 1.5, theme::ink(), window);
            sheet.fill(LOCK, theme::ink(), window);
        });
        let says = div()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme::ink())
            .child(if locked {
                tr!("已锁定", "Locked")
            } else {
                tr!("已解锁", "Unlocked")
            });
        let lock = self
            .pressable("lock")
            .absolute()
            .left(px(14.))
            .top(px(9.))
            .h(px(32.))
            .pl(px(3.))
            .pr(px(12.))
            .gap(px(5.))
            .rounded(px(16.))
            .text_size(px(12.5))
            .line_height(px(18.))
            .text_color(theme::dim())
            .hover(|d| d.bg(theme::well()))
            .child(picture)
            .child(says.ml(px(3.)).mr(px(7.)));
        let lock = match locked {
            true => lock
                .child(tr!("按住", "Hold"))
                .child(key("Esc"))
                .child(tr!("两秒解锁", "for 2 seconds to unlock")),
            false => lock
                .child(key("Esc"))
                .child(tr!("关闭面板", "to close"))
                .child(key("Enter").ml(px(7.)))
                .child(tr!("继续", "to continue")),
        };
        lock.on_click(cx.listener(|view, _, window, cx| match view.locked {
            true => view.unlock(window, cx),
            false => view.lock(window, cx),
        }))
    }

    /// The three buttons of the window. Windows itself does what they do.
    fn caption(&self, window: &Window) -> Div {
        let restore = window.is_maximized();
        let button = |id: &'static str, area, path: &'static str| {
            let close = area == WindowControlArea::Close;
            self.pressable(id)
                .window_control_area(area)
                .w(px(46.))
                .h(px(32.))
                .flex()
                .items_center()
                .justify_center()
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
        if !self.locked {
            return say::results(&self.state);
        }
        match self.device {
            None => say::start(),
            Some(Device::Keyboard) if self.state.esc.is_some() => Headline {
                mark: Mark::None,
                title: tr!("Esc 有反应", "Esc works").into(),
                under: match (self.leaving, self.is_in_panel()) {
                    (true, true) => tr!("松开，就解锁", "Release to unlock"),
                    (true, false) => tr!("松开，就关闭窗口", "Release to close the window"),
                    (false, true) => tr!("继续按住，就解锁", "Keep holding to unlock"),
                    (false, false) => {
                        tr!("继续按住，就关闭窗口", "Keep holding to close the window")
                    }
                }
                .into(),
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
            .pt(px(20.))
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
        let id = format!("{what} {:?} {} {}", self.device, self.list, self.locked);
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
        // As it was drawn, in a window of 940 to 592.
        let room = h - TOP - HEAD - FOOT;
        let scale = (w / 940.).min(room / 372.).clamp(0.7, 1.6);
        // The keyboard is as wide as there is room, and leaves some above and below.
        let broad = (w / 940.).min(room / 300.).clamp(0.7, 1.6);
        let shown: AnyElement = match self.device {
            _ if !self.locked => {
                results::results(&self.state, w - 56., room - 12.).into_any_element()
            }
            None => self.start(scale, cx).into_any_element(),
            Some(device) if self.list && self.has_results() => {
                list::list(device, &self.state).into_any_element()
            }
            Some(Device::Keyboard) => keyboard::keyboard(&self.state, broad).into_any_element(),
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
        let pad_name = div()
            .flex()
            .child(tr!("手柄", "Controller"))
            .when(there, |d| {
                d.child(
                    div()
                        .text_color(theme::green())
                        .child(tr!(" · 已连接", " · Connected")),
                )
            });
        div()
            .flex()
            .items_end()
            .gap(px(58. * scale))
            .mt(px(-6.))
            .child(column(small, div().child(tr!("键盘", "Keyboard"))))
            .child(column(mouse, div().child(tr!("鼠标", "Mouse"))))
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
            tr!("已复制", "Copied")
        } else {
            tr!("复制结果", "Copy Results")
        };
        let list = if self.list {
            tr!("返回", "Back")
        } else {
            tr!("明细", "Details")
        };
        let buttons = div()
            .flex_none()
            .flex()
            .gap(px(12.))
            .child(
                button("again", tr!("重新开始", "Start Over"))
                    .text_color(theme::dim())
                    .hover(|d| d.bg(theme::well()))
                    .on_click(cx.listener(|view, _, window, cx| view.again(window, cx))),
            )
            .child(
                button(
                    "list",
                    if self.locked {
                        list
                    } else {
                        tr!("继续检测", "Keep Testing")
                    },
                )
                .bg(theme::well())
                .hover(|d| d.bg(theme::hair()))
                .on_click(cx.listener(|view, _, window, cx| {
                    if view.locked {
                        view.list ^= true;
                        cx.notify();
                    } else {
                        view.lock(window, cx);
                    }
                })),
            )
            .child(
                button("copy", copy)
                    // It stays as wide when it says that it was done.
                    .min_w(px(match lang::current() {
                        Lang::Zh => 80.,
                        Lang::En => 112.,
                    }))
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
            .when(!self.locked || self.has_results(), |d| d.child(buttons))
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
        if let Some(warning) = self.book.warning() {
            return vec![metric(None, warning.into()).text_color(theme::orange())];
        }
        if self.device == Some(Device::Pad)
            && state
                .pad()
                .is_some_and(|p| p.there && self.failed_shake == Some(p.id))
        {
            return vec![metric(
                None,
                tr!(
                    "手柄没有接受震动指令，请检查连接后重试",
                    "The controller didn’t vibrate. Check the connection and try again"
                ),
            )
            .text_color(theme::orange())];
        }
        if !self.locked {
            return vec![metric(
                None,
                tr!(
                    "「注意」只是提醒，没按过的不算坏",
                    "“Check” is only a reminder. Not tested doesn’t mean broken"
                ),
            )];
        }
        match self.device {
            None if self.is_in_panel() => vec![metric(
                None,
                tr!(
                    "锁定时，所有按键都归检测，不会打字，也不会切换窗口。不记录内容，不联网",
                    "While locked, keys are only for testing. They don’t type or switch windows. Nothing is recorded or sent online"
                ),
            )],
            None => vec![metric(
                None,
                tr!(
                    "只在这个窗口最前面时检测，不记录内容，不联网",
                    "Tests only while this window is in front. Nothing is recorded or sent online"
                ),
            )],
            Some(Device::Keyboard) => {
                let mut all = vec![
                    metric(
                        Some(part(say::on_board(state), KEYS.len())),
                        tr!("个键有反应", "keys work"),
                    ),
                    metric(Some(number(state.keys.held())), tr!("正按着", "held now")),
                    metric(Some(number(state.most)), tr!("最多同时按下", "most at once")),
                ];
                if let Some((code, virtual_key)) = state.others.iter().next() {
                    let first = keys::other(*code, *virtual_key);
                    let more = match state.others.len() {
                        1 => trf!("{first} 也有反应", "{first} works, too"),
                        n => trf!(
                            zh: ("{first} 等 {n} 个键也有反应"),
                            en: ("{first} and {} work, too", lang::count(n - 1, "other", "others"))
                        ),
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
                    rate(
                        &state.mouse.rate,
                        tr!("回报率，要一直移动才准", "polling rate (keep moving the mouse)"),
                        true,
                    ),
                    metric(
                        Some(number(clicks as usize)),
                        match clicks {
                            1 => tr!("次点击", "click"),
                            _ => tr!("次点击", "clicks"),
                        },
                    ),
                ]
            }
            Some(Device::Pad) => {
                let Some(pad) = state.known_pad() else {
                    return Vec::new();
                };
                let seen = pad.buttons.iter().count();
                let mut all = vec![
                    metric(Some(part(seen, pad.all().len())), tr!("个键有反应", "buttons work")),
                    rate(
                        &pad.rate,
                        if pad.parts.sticks.contains(&true) {
                            tr!("回报率，动一动摇杆", "polling rate (move a stick)")
                        } else {
                            tr!("回报率，按几下手柄键", "polling rate (press some buttons)")
                        },
                        false,
                    ),
                ];
                if let Some(battery) = say::battery(pad.battery) {
                    let label = match pad.battery {
                        Battery::Wired => tr!("电量", "connection"),
                        _ => tr!("电量", "battery"),
                    };
                    all.push(metric(Some(div().child(battery)), label));
                }
                all
            }
        }
    }
}

impl Render for View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.controls.borrow_mut().clear();
        let controls = self.controls.clone();
        let book = self.book.clone();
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
        if self.locked && self.state.esc.is_some() && !self.leaving && self.is_in_panel() {
            // The ring around the lock goes on.
            window.request_animation_frame();
        }
        let come = self.tools.panel.as_ref().map(|p| p.come.clone());
        div()
            .size_full()
            .flex()
            .flex_col()
            .font(font)
            .when(come.is_none(), |d| d.bg(theme::page()))
            .when(come.is_some() && self.made_up, |d| d.bg(theme::base()))
            // The keyboard may be with another program, and this window cannot take it.
            .capture_any_mouse_down(move |_: &MouseDownEvent, _, _| {
                if let Some(come) = &come {
                    come();
                }
            })
            .text_color(theme::ink())
            // Not of one at a button, which keeps it to itself.
            .on_any_mouse_down(cx.listener(|view, _, _, cx| {
                if view.locked {
                    view.show(Device::Mouse);
                    cx.notify();
                }
            }))
            .child(self.top(window, cx))
            .child(self.head())
            .child(self.stage(window, cx))
            .child(self.foot(window, cx))
            .child(
                canvas(
                    move |_, _, _| {
                        book.controls(std::mem::take(&mut *controls.borrow_mut()));
                    },
                    |_, _, _, _| (),
                )
                .absolute()
                .size_full(),
            )
    }
}

/// A shadow outside: how far right, how far down, how soft, and its colour.
fn shadow(x: f32, y: f32, soft: f32, color: Hsla) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(x), px(y)),
        blur_radius: px(soft),
        spread_radius: px(0.),
        inset: false,
    }
}

/// A picture of so many units each way, one of which is `scale` pixels.
fn drawing(
    (w, h): (f32, f32),
    scale: f32,
    draw: impl Fn(&Sheet, &mut Window, &mut gpui::App) + 'static,
) -> Div {
    drawn(None, (0., 0.), (w, h), scale, draw)
}

/// As [`drawing`], of a view box that begins at `corner`.
fn drawn(
    device: Option<ElementId>,
    corner: (f32, f32),
    (w, h): (f32, f32),
    scale: f32,
    draw: impl Fn(&Sheet, &mut Window, &mut gpui::App) + 'static,
) -> Div {
    let paint = canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let sheet = Sheet::new(bounds, corner, scale);
            match device {
                Some(id) => sheet.with_paths(id, window, |sheet, window| draw(sheet, window, cx)),
                None => draw(&sheet, window, cx),
            }
        },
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
    metric(
        Some(div().child(format!("{hertz} Hz"))),
        tr!("回报率", "polling rate"),
    )
    .children(line)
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
