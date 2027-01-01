//! What stands at the edges of the canvas and over it, and all of the window put together.

use gpui::{
    div, percentage, px, svg, AnyElement, CursorStyle, ExternalPaths, FontWeight, MouseButton,
    Stateful, Transformation,
};

use super::parts::{colored, filled, icon, lifted, panel, tip, FONT};
use super::shown::Look;
use super::talk::{dollars, Box_};
use super::*;
use crate::canvas::icons;

/// How far the buttons at the top are from the edges, and how high they are.
const OFF: f32 = 14.;
const HIGH: f32 = 40.;
/// A picture on its way from the library.
const GHOST: f32 = 96.;

impl Desk {
    fn library_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let open = self.shelf.open;
        let says = if open { "收起图库" } else { "图库" };
        let color = if open { theme::accent() } else { theme::text() };
        let button = colored("library", icons::LIBRARY, 34., says, color).on_click(cx.listener(
            |d, _, _, cx| {
                let open = !d.shelf.open;
                d.open_shelf(open, false, cx);
            },
        ));
        panel(HIGH / 2.)
            .absolute()
            .left(px(OFF))
            .top(px(OFF))
            .size(px(HIGH))
            .flex()
            .items_center()
            .justify_center()
            .child(button)
            .into_any_element()
    }

    /// What the canvas is called. A press shows the others.
    fn title(&self, left: f32, cx: &mut Context<Self>) -> AnyElement {
        let title = self.board.graph.title();
        let open = matches!(self.menu, Some(Menu::Boards { .. }));
        div()
            .id("title")
            .absolute()
            .left(px(left))
            .top(px(OFF))
            .h(px(HIGH))
            .max_w(px(300.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(5.))
            .rounded(px(12.))
            .text_size(px(15.))
            .font_weight(FontWeight::SEMIBOLD)
            .whitespace_nowrap()
            .occlude()
            .cursor(CursorStyle::PointingHand)
            .when(open, |s| s.bg(theme::fill()))
            .hover(|s| s.bg(theme::fill()))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|d, _, _, cx| {
                d.save(cx);
                let all = d.book().list();
                d.toggle(Menu::Boards { all, sure: false }, cx);
            }))
            .child(title.unwrap_or_else(|| "新画布".into()))
            .child(icon(icons::DOWN, 14., theme::pale()))
            .into_any_element()
    }

    /// Those that are to be drawn, unless it is only the one that is picked: that has its own button.
    pub(super) fn due(&self) -> Vec<Id> {
        let due = self.plan_all();
        match (self.one(), &due[..]) {
            (Some(one), [only]) if one == *only => Vec::new(),
            _ => due,
        }
    }

    /// What is to be drawn on all of the canvas, or how much is on its way.
    fn due_button(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let going = self.queue.len();
        let due = if going > 0 { Vec::new() } else { self.due() };
        let shows = going > 0 || !due.is_empty();
        let there = self.moves.to(Key::Due, f32::from(u8::from(shows)));
        if !shows {
            return None;
        }
        let all = panel(HIGH / 2.)
            .id("due")
            .absolute()
            .right(px(OFF))
            .top(px(OFF - 8. * (1. - there)))
            .h(px(HIGH))
            .pl(px(15.))
            .pr(px(18.))
            .flex()
            .items_center()
            .gap(px(9.))
            .whitespace_nowrap()
            .opacity(there.clamp(0., 1.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if going > 0 {
            let turned = self.turned(cx);
            let stops = self.queue.can_stop();
            let sign = svg()
                .data(icons::TURNING.as_bytes())
                .size(px(15.))
                .flex_none()
                .text_color(theme::accent())
                .with_transformation(Transformation::rotate(percentage(turned)));
            let stop = stops.then(|| {
                div()
                    .id("stop_all")
                    .mr(px(-10.))
                    .px(px(8.))
                    .h(px(28.))
                    .flex()
                    .items_center()
                    .rounded(px(14.))
                    .cursor(CursorStyle::PointingHand)
                    .text_color(theme::text())
                    .hover(|s| s.bg(theme::fill()))
                    .tooltip(tip("停下所有还没送出的"))
                    .on_click(cx.listener(|d, _, _, cx| d.stop(None, cx)))
                    .child("停下")
            });
            let all = all
                .text_color(theme::faint())
                .child(sign)
                .child(format!("正在画 {going} 张"))
                .children(stop);
            return Some(all.into_any_element());
        }
        let draws = due.iter().filter_map(|id| self.board.graph.draw(*id));
        let price: f64 = draws.filter_map(Draw::price).sum();
        let price = if price > 0. {
            format!(" · 约 {}", dollars(price))
        } else {
            String::new()
        };
        let all = all
            .group("due")
            .font_weight(FontWeight::SEMIBOLD)
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.bg(theme::accent()).text_color(gpui::white()))
            .tooltip(tip("画还没画的和改过的（Ctrl+Shift+回车）"))
            .on_click(cx.listener(|d, _, _, cx| d.draw_all(cx)))
            .child(
                div()
                    .size(px(7.))
                    .rounded(px(3.5))
                    .bg(theme::accent())
                    .group_hover("due", |s| s.bg(gpui::white())),
            )
            .child(format!("画 {} 张{price}", self.count(&due)));
        Some(all.into_any_element())
    }

    fn zoom_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.board.graph.nodes.is_empty() {
            return None;
        }
        let all = div()
            .id("zoom")
            .absolute()
            .right(px(16.))
            .bottom(px(24.))
            .px(px(6.))
            .py(px(4.))
            .rounded(px(7.))
            .text_color(theme::faint())
            .occlude()
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.bg(theme::fill()))
            .tooltip(tip("看全部（Ctrl+0）"))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|d, _, _, cx| d.fit_all(cx)))
            .child(format!("{:.0}%", self.eye.k * 100.));
        Some(all.into_any_element())
    }

    /// What was said, for a while, with what can be done about it.
    fn message(&mut self, left: f32, place: Box_, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.said.is_empty() {
            self.moves.forget(|k| *k == Key::Say);
            return None;
        }
        let comes = self.moves.from(Key::Say, 0., 1.);
        let does = self.then.as_ref().map(|then| {
            let name = match then {
                After::Undo | After::PutBack(_) => "撤销",
                After::Account => "去登录",
            };
            div()
                .id("say_does")
                .px(px(12.))
                .py(px(5.))
                .rounded(px(15.))
                .text_color(theme::accent())
                .font_weight(FontWeight::SEMIBOLD)
                .cursor(CursorStyle::PointingHand)
                .hover(|s| s.bg(theme::fill()))
                .on_click(cx.listener(|d, _, _, cx| d.do_after(cx)))
                .child(name)
        });
        let pill = panel(21.)
            .min_h(px(42.))
            .max_w(px(560.))
            .pl(px(18.))
            .pr(px(if does.is_some() { 6. } else { 18. }))
            .py(px(6.))
            .flex()
            .items_center()
            .gap(px(8.))
            .opacity(comes.clamp(0., 1.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.said.clone())
            .children(does);
        let by = 12. * (1. - comes);
        let paints = self.large.as_ref().is_some_and(Large::paints);
        let all = div().absolute().right_0().flex().justify_center();
        let all = match (&self.large, self.board.graph.nodes.is_empty()) {
            (Some(_), _) => all.left_0().top(px(if paints { 72. } else { 20. } - by)),
            // The box is in the middle there.
            (None, true) => all.left(px(left)).bottom(px(28. - by)),
            _ => all.left(px(left)).bottom(px(place.above + 2. - by)),
        };
        Some(all.child(pill).into_any_element())
    }

    /// The picture that is carried from the library.
    fn ghost(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Some(Hold::Shelf {
            files,
            at,
            moved: true,
            ..
        }) = &self.hold
        else {
            return None;
        };
        let (path, count, at) = (files.first()?.clone(), files.len(), *at);
        let shown = self.picture(&path, Look::Tiny, cx);
        let number = (count > 1).then(|| {
            div()
                .absolute()
                .right(px(-7.))
                .top(px(-7.))
                .min_w(px(22.))
                .h(px(22.))
                .px(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(11.))
                .bg(theme::accent())
                .text_color(gpui::white())
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(count.to_string())
        });
        let all = div()
            .absolute()
            .left(at.x - px(GHOST / 2.))
            .top(at.y - px(GHOST / 2.))
            .size(px(GHOST))
            .rounded(px(14.))
            .bg(theme::card())
            .shadow(lifted(1.))
            .children(filled(&shown, 14.))
            .children(number);
        Some(all.into_any_element())
    }

    fn question(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.asks {
            return None;
        }
        let going = self.queue.len();
        let card = panel(22.)
            .w(px(400.))
            .p(px(22.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("还有 {going} 张在画")),
            )
            .child(
                div()
                    .text_color(theme::faint())
                    .line_height(px(20.))
                    .child("现在关掉，已经送出的图拿不回来，但可能照样计费。也可以先收起窗口，画完存好后自己关。"),
            )
            .child(
                div()
                    .mt(px(10.))
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        answer("stay", "取消")
                            .on_click(cx.listener(|d, _, _, cx| {
                                d.asks = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        answer("now", "马上关")
                            .text_color(theme::danger())
                            .on_click(cx.listener(|d, _, window, cx| d.leave_now(window, cx))),
                    )
                    .child(
                        answer("later", "画完再关")
                            .bg(theme::accent())
                            .text_color(gpui::white())
                            .font_weight(FontWeight::SEMIBOLD)
                            .on_click(cx.listener(|d, _, window, cx| d.leave_later(window, cx))),
                    ),
            );
        let all = div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::black().opacity(0.3))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(card);
        Some(all.into_any_element())
    }

    /// The box is about what is picked now, and has the keys.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.edits != self.edits_now() {
            self.end_typing(cx);
            if matches!(self.menu, Some(Menu::More | Menu::Better)) && self.one().is_none() {
                self.menu = None;
            }
            self.refill(cx);
        }
        let looks = self.large.as_ref().is_some_and(|l| !l.paints());
        let focus = if self.asks {
            self.focus.clone()
        } else if let Some(focus) = self.sheet_focus(cx) {
            focus
        } else if looks {
            self.focus.clone()
        } else if self.shelf.open && self.shelf.find.focus_handle(cx).is_focused(window) {
            return;
        } else {
            self.field.focus_handle(cx)
        };
        if !focus.is_focused(window) {
            window.focus(&focus, cx);
        }
    }

    /// From where it is seen in this frame.
    fn move_eye(&mut self) {
        let View { x, y, k } = self.view;
        let x = self.moves.to(Key::ViewX, -x * k);
        let y = self.moves.to(Key::ViewY, -y * k);
        let k = self.moves.to(Key::ViewK, k).max(0.01);
        self.eye = View {
            x: -x / k,
            y: -y / k,
            k,
        };
    }
}

fn answer(id: &'static str, name: &'static str) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(34.))
        .px(px(15.))
        .flex()
        .items_center()
        .rounded(px(17.))
        .bg(theme::fill())
        .cursor(CursorStyle::PointingHand)
        .hover(|s| s.opacity(0.85))
        .child(name)
}

impl Render for Desk {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let room = window.viewport_size();
        let room = (f32::from(room.width), f32::from(room.height));
        let other = std::mem::replace(&mut self.room, room) != room;
        self.moves.now = Instant::now();
        self.moves.still |= other || cx.reduce_motion();
        // Until somebody looks elsewhere, all of it is in sight, however large the window becomes.
        if self.fit && (other || self.new) {
            self.view = View::fit(&self.board, &self.clear_room());
        }
        self.new = false;
        self.follow(window, cx);
        self.move_eye();
        let left = self.moves.to(Key::Left, self.shelf.wide());

        let ids = self.in_sight();
        let aimed = if ids.is_empty() { None } else { self.aimed() };
        let boxes: Vec<_> = ids
            .into_iter()
            .filter_map(|id| self.show_box(id, aimed == Some(id), cx))
            .collect();
        let around = self.around(cx);
        let start = self.welcome(left, cx);
        let (composer, place) = self.composer(left, window, cx);
        let menu = self.open_menu(place, cx);
        let beside = if self.shelf.open {
            self.shelf.wide() + 8.
        } else {
            OFF + HIGH + 6.
        };
        let beside = self.moves.to(Key::Title, beside);
        let boards = self.boards(beside, cx);
        let shelf = self.show_shelf(cx);
        let due = self.due_button(cx);
        let large = self.show_large_one(cx);
        let paints = self.large.as_ref().is_some_and(Large::paints);
        let sheet = self.show_sheet(cx);
        let message = self.message(left, place, cx);
        let ghost = self.ghost(cx);
        self.let_go(window, cx);
        let (composer, over) = if paints {
            (None, Some(composer))
        } else {
            (Some(composer), None)
        };
        let all = div()
            .id("desk")
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(theme::desk())
            .font_family(FONT)
            .text_size(px(13.))
            .text_color(theme::text())
            .track_focus(&self.focus)
            .cursor(match &self.hold {
                Some(Hold::Pan { moved: true, .. } | Hold::Shelf { moved: true, .. }) => {
                    CursorStyle::ClosedHand
                }
                _ => CursorStyle::Arrow,
            })
            .capture_key_down(cx.listener(Self::first_key))
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::press))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::press))
            .on_scroll(cx.listener(|d, e, _, cx| d.wheel(e, cx)))
            .on_drop(cx.listener(|d, paths: &ExternalPaths, window, cx| {
                d.drop_files(paths, window.mouse_position(), cx);
            }))
            .child(self.ground(cx))
            .children(boxes)
            .children(self.over_all())
            .children(around)
            .children(start)
            .children(self.zoom_button(cx))
            .child(self.title(beside, cx))
            .children(due)
            .children(composer)
            .children(shelf)
            .child(self.library_button(cx))
            .children(menu)
            .children(boards)
            .children(large)
            .children(over)
            .children(sheet)
            .children(message)
            .children(ghost)
            .children(self.question(cx));
        self.moves.still = false;
        if self.moves.go() {
            window.request_animation_frame();
        }
        all
    }
}
