//! What stands at the edges of the canvas and over it, and all of the window put together.

use gpui::{
    div, percentage, px, svg, AnyElement, CursorStyle, ExternalPaths, FontWeight, MouseButton,
    Stateful, Transformation,
};
use lang::{tr, trf};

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

/// With no results and nothing missing, every drawing is due regardless of link order.
/// Only count subscription drawings here, where there is no price to add up.
fn draft_count(board: &Board, picked: Option<Id>) -> Option<u32> {
    if !board.results.is_empty() {
        return None;
    }
    let mut words = 0;
    let mut longest = 0;
    let mut count = 0;
    let mut has_unpicked = false;
    for node in &board.graph.nodes {
        match &node.kind {
            Kind::Words { text } => words += text.len() + 1,
            Kind::Picture(given) => {
                given.file.as_ref()?;
            }
            Kind::Draw(draw) => {
                if draw.lane != Lane::Account
                    || draw.paint.is_some()
                    || draw.text.trim_start().is_empty()
                {
                    return None;
                }
                longest = longest.max(draw.text.len());
                count += draw.count;
                has_unpicked |= Some(node.id) != picked;
            }
        }
    }
    // Each words box can feed a drawing at most once. Counting all their bytes plus
    // separators gives an upper bound on the character count checked by Graph::lacks.
    if words + longest > crate::api::MAX_PROMPT {
        return None;
    }
    Some(if has_unpicked { count } else { 0 })
}

impl Desk {
    fn library_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let open = self.shelf.open;
        let says = if open {
            tr!("收起图库", "Hide Library")
        } else {
            tr!("图库", "Library")
        };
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
            .child(title.unwrap_or_else(|| tr!("新画布", "New Canvas").into()))
            .child(icon(icons::DOWN, 14., theme::pale()))
            .into_any_element()
    }

    /// Those that are to be drawn, unless it is only the one that is picked: that has its own button.
    fn due(&self) -> (u32, f64) {
        if let Some(count) = draft_count(&self.board, self.one()) {
            return (count, 0.);
        }
        let due = self.plan_all();
        if matches!(due.as_slice(), [only] if Some(*only) == self.one()) {
            return (0, 0.);
        }
        let draws = due.iter().filter_map(|id| self.board.graph.draw(*id));
        (self.count(&due), draws.filter_map(Draw::price).sum())
    }

    /// What is to be drawn on all of the canvas, or how much is on its way.
    fn due_button(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let going = self.queue.len();
        let (count, price) = if going > 0 { (0, 0.) } else { self.due() };
        let shows = going > 0 || count > 0;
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
                    .tooltip(tip(tr!(
                        "停下所有还没送出的",
                        "Stop everything not yet sent"
                    )))
                    .on_click(cx.listener(|d, _, _, cx| d.stop(None, cx)))
                    .child(tr!("停下", "Stop"))
            });
            let all = all
                .text_color(theme::faint())
                .child(sign)
                .child(trf!(
                    zh: ("正在画 {going} 张"),
                    en: ("Creating {}", lang::count(going, "image", "images"))
                ))
                .children(stop);
            return Some(all.into_any_element());
        }
        let price = if price > 0. {
            trf!(" · 约 {}", " · about {}", dollars(price))
        } else {
            String::new()
        };
        let all = all
            .group("due")
            .font_weight(FontWeight::SEMIBOLD)
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.bg(theme::accent()).text_color(gpui::white()))
            .tooltip(tip(tr!(
                "画还没画的和改过的（Ctrl+Shift+回车）",
                "Create what’s new or changed (Ctrl+Shift+Enter)"
            )))
            .on_click(cx.listener(|d, _, _, cx| d.draw_all(cx)))
            .child(
                div()
                    .size(px(7.))
                    .rounded(px(3.5))
                    .bg(theme::accent())
                    .group_hover("due", |s| s.bg(gpui::white())),
            )
            .child(trf!(
                zh: ("画 {} 张{price}", count),
                en: ("Create {}{price}", lang::count(count, "Image", "Images"))
            ));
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
            .tooltip(tip(tr!("看全部（Ctrl+0）", "Show All (Ctrl+0)")))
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
                After::Undo | After::PutBack(_) => tr!("撤销", "Undo"),
                After::Account => tr!("去登录", "Sign In"),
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
            .child(self.said.to_string())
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
                    .child(trf!(
                        zh: ("还有 {going} 张在画"),
                        en: ("Still creating {}", lang::count(going, "image", "images"))
                    )),
            )
            .child(
                div()
                    .text_color(theme::faint())
                    .line_height(px(20.))
                    .child(tr!(
                        "现在关掉，已经送出的图拿不回来，但可能照样计费。也可以先收起窗口，画完存好后自己关。",
                        "If you close now, images already sent will be lost, and you may still be charged for them. Or let the window minimize and close by itself once they’re saved."
                    )),
            )
            .child(
                div()
                    .mt(px(10.))
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        answer("stay", tr!("取消", "Cancel"))
                            .on_click(cx.listener(|d, _, _, cx| {
                                d.asks = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        answer("now", tr!("马上关", "Close Now"))
                            .text_color(theme::danger())
                            .on_click(cx.listener(|d, _, window, cx| d.leave_now(window, cx))),
                    )
                    .child(
                        answer("later", tr!("画完再关", "Close When Done"))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::book::tests::made;
    use crate::canvas::graph::tests::{draw, words};
    use crate::canvas::work::tests::ways;
    use crate::wallet::tests::Folder;

    #[test]
    fn draft_count_requires_every_drawing_to_be_ready() {
        let mut g = Graph::default();
        let w = g.add(0., 0., words("a"));
        let a = g.add(0., 0., draw("b"));
        g.link(w, a).unwrap();
        let mut board = Board::new(g);
        let count = |board: &Board| draft_count(board, None);
        *board.graph.text_mut(a).unwrap() = "b".repeat(crate::api::MAX_PROMPT - 2);
        assert_eq!(count(&board), Some(1));
        board.graph.text_mut(w).unwrap().push('c');
        assert_eq!(count(&board), None);
        assert!(board.graph.lacks(a).is_some());
        *board.graph.text_mut(a).unwrap() = "　".into();
        assert_eq!(count(&board), None);
        assert!(board.graph.lacks(a).is_none());
        *board.graph.text_mut(a).unwrap() = "猫".into();
        let p = board.graph.add(0., 0., Kind::Picture(Given::default()));
        board.graph.link(p, a).unwrap();
        assert_eq!(count(&board), None);
        board.graph.remove(&[p]);
        board.graph.draw_mut(a).unwrap().paint = Some(Default::default());
        assert_eq!(count(&board), None);
    }

    #[gpui::test]
    fn button_follows_the_current_plan(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let folder = Folder::new();
        let ways = ways(&folder, |_, _, _| unreachable!());
        let (desk, cx) = cx.add_window_view(|window, cx| Desk::new(ways, false, window, cx));
        desk.update(cx, |d, cx| {
            let mut g = Graph::default();
            let a = g.add(0., 0., draw("猫"));
            g.draw_mut(a).unwrap().count = 3;
            d.put(folder.0.join("one"), Board::new(g));
            assert_eq!(d.due(), (3, 0.));
            d.pick(a);
            assert!(d.due_button(cx).is_none());
            d.keep(cx);
            let b = d.board.graph.add(0., 0., draw("雪"));
            d.board.graph.link(a, b).unwrap();
            d.pick(a);
            assert_eq!(d.plan_all(), [a, b]);
            assert_eq!(d.due(), (4, 0.));
            d.step(true, cx);
            assert_eq!(d.due(), (0, 0.));
            d.step(false, cx);
            assert_eq!(d.due(), (4, 0.));
            d.queue.add(&d.path, &d.board, &[a, b]);
            assert!(d.due_button(cx).is_some());
            d.queue.stop(None);
            let recipe = d.board.recipe(a);
            let results = d.board.results.entry(a).or_default();
            results.add(made("first.png", &recipe), true);
            results.add(made("old.png", "old"), false);
            assert_eq!(d.due(), (1, 0.));
            d.board.results.get_mut(&a).unwrap().at = 1;
            assert_eq!(d.due(), (4, 0.));
            let mut g = Graph::default();
            let id = g.add(0., 0., draw("虎"));
            g.draw_mut(id).unwrap().pay_with(Lane::Gemini);
            let price = g.draw(id).unwrap().price().unwrap();
            d.put(folder.0.join("two"), Board::new(g));
            assert_eq!(d.due(), (1, price));
            d.board.graph.text_mut(id).unwrap().clear();
            assert!(d.due_button(cx).is_none());
        });
    }
}
