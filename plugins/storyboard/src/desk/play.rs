//! The board as a film: the picture large, and below it a line of time on which each shot is as wide as it is long.

use std::time::Instant;

use gpui::{
    canvas, fill, img, size, AnyElement, ContentMask, CursorStyle, FontWeight, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, RenderImage, ScrollEvent,
};

use super::bars::{icon, tip};
use super::*;
use crate::board::{seconds, LONGEST};
use crate::film::{self, Take};
use crate::{icons, theme};

/// How many pixels a second has on the line: at first, at least and at most.
const USUAL: f32 = 72.;
const LEAST: f32 = 14.;
const MOST: f32 = 320.;
/// Beside the first shot and the last one.
const ROOM: f32 = 20.;
/// The picture of a shot on the line, and what is written below it.
const SMALL: f32 = 48.;
const LABEL: f32 = 22.;
const RULER: f32 = 22.;
const HIGH: f32 = RULER + SMALL + LABEL + 18.;
/// Nobody drags a shot shorter than this, in tenths of a second: there would be nothing to hold any more.
const SHORTEST: u32 = 5;
/// The widest a picture is made, in pixels.
const WIDEST: u32 = 2400;
/// When the window is not drawn for longer than this, the film waits for it.
const LATE: f32 = 0.2;

pub(super) struct Player {
    /// Which second is seen.
    at: f32,
    /// When it was seen last, as long as the film runs.
    runs: Option<Instant>,
    /// Pixels for each second, and how many of them are out of sight to the left.
    k: f32,
    scroll: f32,
    /// How wide the line is.
    wide: f32,
    grab: Option<Grab>,
    prints: HashMap<(Slot, bool), Print>,
}

/// What the mouse holds on the line.
#[derive(Clone, Copy, PartialEq)]
enum Grab {
    /// Where the film is.
    Place,
    /// The end of a shot, where it was taken, and how long the shot was and is.
    End {
        shot: usize,
        from: f32,
        was: u32,
        is: u32,
    },
}

/// A picture as one image, large or for the line.
struct Print {
    of: Arc<Picture>,
    show: Show,
    width: u32,
    image: Option<Arc<RenderImage>>,
    job: Option<Task<()>>,
}

impl Player {
    fn x(&self, second: f32) -> f32 {
        ROOM + second * self.k - self.scroll
    }

    fn held(&self) -> Option<(usize, u32)> {
        match self.grab {
            Some(Grab::End { shot, is, .. }) => Some((shot, is)),
            _ => None,
        }
    }

    /// As far as there is something to see.
    fn scroll_to(&mut self, scroll: f32, whole: f32) {
        let most = whole * self.k + ROOM * 2. - self.wide;
        self.scroll = scroll.min(most).max(0.);
    }
}

impl Desk {
    fn takes(&self) -> Vec<Take> {
        let held = self.player.as_ref().and_then(Player::held);
        film::takes(&self.board, held)
    }

    /// The board is seen as a film, from the shot that is worked on.
    pub(super) fn play(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settle(cx);
        self.end_typing(cx);
        self.picked = None;
        let takes = self.takes();
        let whole = film::whole(&takes);
        // Those without anything in them are not in it.
        let from = takes.iter().find(|t| t.shot >= self.slot.shot);
        if whole == 0. {
            return self.say("还没有画东西，先画一格再播放", cx);
        }
        window.focus(&self.focus, cx);
        // All of it is seen at once if that is not too small to work with.
        let wide = f32::from(window.viewport_size().width);
        self.player = Some(Player {
            at: from.map_or(0., |t| t.from as f32 / 10.),
            runs: Some(Instant::now()),
            k: ((wide - ROOM * 2.) / whole).clamp(40., USUAL),
            scroll: 0.,
            wide,
            grab: None,
            prints: HashMap::new(),
        });
        self.follow(cx);
        cx.notify();
    }

    /// Back to the page, at the shot that was looked at. Who has seen all of it goes back to where they were.
    pub(super) fn leave(&mut self, cx: &mut Context<Self>) {
        let takes = self.takes();
        let Some(player) = self.drop_player() else {
            return;
        };
        if player.at < film::whole(&takes) {
            if let Some((take, over)) = film::at(&takes, player.at) {
                self.go(film::picture(&self.board, take.shot, over), cx);
            }
        }
        self.fits = true;
        cx.notify();
    }

    pub(super) fn drop_player(&mut self) -> Option<Player> {
        let mut player = self.player.take()?;
        let images = player.prints.drain().filter_map(|p| p.1.image);
        self.old.extend(images);
        Some(player)
    }

    /// Runs, or stands still. At the end it begins again.
    fn run(&mut self, runs: bool, cx: &mut Context<Self>) {
        let whole = film::whole(&self.takes());
        if let Some(player) = &mut self.player {
            if runs && player.at >= whole {
                player.at = 0.;
            }
            player.runs = runs.then(Instant::now);
            cx.notify();
        }
    }

    pub(super) fn runs(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.runs.is_some())
    }

    fn turn(&mut self, cx: &mut Context<Self>) {
        self.run(!self.runs(), cx);
    }

    fn seek(&mut self, second: f32, cx: &mut Context<Self>) {
        let whole = film::whole(&self.takes());
        if let Some(player) = &mut self.player {
            player.at = second.clamp(0., whole);
            // The film may be shorter than it was.
            player.scroll_to(player.scroll, whole);
            cx.notify();
        }
    }

    /// A step back or forward. What is held is let go as it was, and the film may be shorter afterwards, or gone.
    pub(super) fn play_step(&mut self, back: bool, cx: &mut Context<Self>) {
        if let Some(player) = &mut self.player {
            player.grab = None;
        }
        self.step(back, cx);
        if self.takes().is_empty() {
            return self.leave(cx);
        }
        let at = self.player.as_ref().map_or(0., |p| p.at);
        self.seek(at, cx);
    }

    /// To where the next shot begins, or this one, or the one before when this one has only begun.
    fn skip(&mut self, back: bool, cx: &mut Context<Self>) {
        let takes = self.takes();
        let Some(at) = self.player.as_ref().map(|p| p.at) else {
            return;
        };
        let starts = || takes.iter().map(|t| t.from as f32 / 10.);
        let to = if back {
            starts().rfind(|s| *s < at - 0.4).unwrap_or(0.)
        } else {
            let next = starts().find(|s| *s > at + 0.001);
            next.unwrap_or(film::whole(&takes))
        };
        self.seek(to, cx);
        self.follow(cx);
    }

    /// The place that is seen is on the line, too.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let whole = film::whole(&self.takes());
        if let Some(player) = &mut self.player {
            let x = player.x(player.at);
            if !(ROOM..=player.wide - ROOM * 3.).contains(&x) {
                let to = player.scroll + x - player.wide * 0.25;
                player.scroll_to(to, whole);
                cx.notify();
            }
        }
    }

    /// So many seconds have gone by.
    pub(super) fn pass(&mut self, seconds: f32, cx: &mut Context<Self>) {
        let takes = self.takes();
        let whole = film::whole(&takes);
        let Some(player) = &mut self.player else {
            return;
        };
        // It waits for a picture that is not there yet.
        let slot = film::at(&takes, player.at)
            .map(|(take, over)| film::picture(&self.board, take.shot, over));
        let there = |slot| {
            player
                .prints
                .get(&(slot, true))
                .is_some_and(|p| p.image.is_some())
        };
        if !slot.is_some_and(there) {
            return;
        }
        player.at += seconds.min(LATE);
        if player.at >= whole {
            player.at = whole;
            player.runs = None;
        }
        self.follow(cx);
    }

    pub(super) fn play_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let held = event.is_held;
        let whole = film::whole(&self.takes());
        match (key.modifiers.control, key.key.as_str()) {
            (false, "space") if !held => self.turn(cx),
            (false, "escape" | "p") if !held => {
                let end = matches!(
                    self.player.as_ref().and_then(|p| p.grab),
                    Some(Grab::End { .. })
                );
                match &mut self.player {
                    // It is as long as it was.
                    Some(player) if end => player.grab = None,
                    _ => self.leave(cx),
                }
                cx.notify();
            }
            (false, "left") => self.skip(true, cx),
            (false, "right") => self.skip(false, cx),
            (false, "home") => {
                self.seek(0., cx);
                self.follow(cx);
            }
            (false, "end") => {
                self.seek(whole, cx);
                self.follow(cx);
            }
            (true, "z") => self.play_step(!key.modifiers.shift, cx),
            (true, "y") => self.play_step(false, cx),
            (true, "e") if !held && key.modifiers.shift => self.ask_files(cx),
            (true, "e") if !held => self.ask_save_pdf(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    // The line of time and the mouse.

    fn take_place(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if let Some(player) = &mut self.player {
            player.grab = Some(Grab::Place);
            player.runs = None;
        }
        self.move_grab(event.position, cx);
    }

    fn take_end(&mut self, take: Take, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if let Some(player) = &mut self.player {
            player.runs = None;
            player.grab = Some(Grab::End {
                shot: take.shot,
                from: f32::from(event.position.x) + player.scroll,
                was: take.long,
                is: take.long,
            });
            cx.notify();
        }
    }

    fn move_grab(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(player) = &mut self.player else {
            return;
        };
        let x = f32::from(at.x) + player.scroll;
        match &mut player.grab {
            None => {}
            Some(Grab::Place) => {
                let second = (x - ROOM) / player.k;
                self.seek(second, cx);
            }
            Some(Grab::End { from, was, is, .. }) => {
                let tenths = *was as f32 + (x - *from) / player.k * 10.;
                *is = (tenths.round() as u32).clamp(SHORTEST.min(*was), LONGEST);
                cx.notify();
            }
        }
    }

    fn drop_grab(&mut self, cx: &mut Context<Self>) {
        let grab = self.player.as_mut().and_then(|p| p.grab.take());
        if let Some(Grab::End { shot, was, is, .. }) = grab {
            // Only pressed, it stays one that nobody has said the length of.
            if was != is {
                self.keep(cx);
                self.board.shot_mut(shot).time = is;
                self.changed(cx);
            }
            let at = self.player.as_ref().map_or(0., |p| p.at);
            self.seek(at, cx);
        }
    }

    fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let whole = film::whole(&self.takes());
        let far = event.delta.pixel_delta(px(40.));
        let far = f32::from(if far.x.abs() > far.y.abs() {
            far.x
        } else {
            far.y
        });
        if let Some(player) = self.player.as_mut().filter(|p| p.grab.is_none()) {
            if event.modifiers.control {
                // What is under the mouse stays there.
                let x = f32::from(event.position.x);
                let second = (x + player.scroll - ROOM) / player.k;
                player.k = (player.k * (far * 0.004).exp()).clamp(LEAST, MOST);
                player.scroll_to(second * player.k + ROOM - x, whole);
            } else {
                player.scroll_to(player.scroll - far, whole);
            }
            cx.notify();
        }
    }

    // The pictures.

    /// Sees to it that a picture is there, or will be soon.
    fn print(&mut self, slot: Slot, large: bool, width: u32, cx: &mut Context<Self>) {
        let show = Show {
            marks: false,
            ..self.show
        };
        let picture = self.board.picture(slot);
        let Some(player) = &mut self.player else {
            return;
        };
        let print = player.prints.entry((slot, large));
        let print = print.or_insert_with(|| Print {
            of: picture.clone(),
            show,
            width: 0,
            image: None,
            job: None,
        });
        let same = Arc::ptr_eq(&print.of, picture) && print.show == show;
        if print.job.is_some() || same && print.width == width {
            return;
        }
        if !same {
            self.old.extend(print.image.take());
        }
        (print.of, print.show, print.width) = (picture.clone(), show, width);
        let (picture, ratio) = (picture.clone(), self.board.ratio());
        print.job = Some(cx.spawn(async move |this, cx| {
            let made =
                cx.background_spawn(async move { export::still(&picture, width, ratio, show) });
            let made = made.await;
            let _ = this.update(cx, |desk, cx| {
                let print = desk.player.as_mut();
                if let Some(print) = print.and_then(|p| p.prints.get_mut(&(slot, large))) {
                    print.job = None;
                    desk.old.extend(print.image.replace(made));
                    cx.notify();
                }
            });
        }));
    }

    /// What is seen now and next is made in the size it has there, and what has gone by is forgotten.
    fn print_large(&mut self, wide: f32, takes: &[Take], cx: &mut Context<Self>) {
        let Some(at) = self.player.as_ref().map(|p| p.at) else {
            return;
        };
        let Some((now, over)) = film::at(takes, at) else {
            return;
        };
        let place = takes.iter().position(|t| t.shot == now.shot).unwrap_or(0);
        let mut needs = Vec::new();
        for take in &takes[place..takes.len().min(place + 3)] {
            let near = film::nearest(&self.board, take.shot, take.long as f32 / 10.);
            let width = (wide * near.min(2.)).round() as u32;
            for over in [0., 1.] {
                let slot = film::picture(&self.board, take.shot, over);
                if !needs.iter().any(|(s, _)| *s == slot) {
                    needs.push((slot, width.clamp(1, WIDEST)));
                }
            }
        }
        let seen = film::picture(&self.board, now.shot, over);
        needs.sort_by_key(|(slot, _)| *slot != seen);
        if let Some(player) = &mut self.player {
            let old = &mut self.old;
            player.prints.retain(|(slot, large), print| {
                let stays = !large || needs.iter().any(|n| n.0 == *slot);
                if !stays {
                    old.extend(print.image.take());
                }
                stays
            });
        }
        for (slot, width) in needs {
            self.print(slot, true, width, cx);
        }
    }

    // What it looks like.

    pub(super) fn film(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let now = Instant::now();
        let Some(player) = &mut self.player else {
            return div().into_any_element();
        };
        player.wide = f32::from(window.viewport_size().width);
        if let Some(last) = &mut player.runs {
            let gone = now - std::mem::replace(last, now);
            self.pass(gone.as_secs_f32(), cx);
            window.request_animation_frame();
        }
        let takes = self.takes();
        let (at, runs) = match &self.player {
            Some(player) => (player.at, player.runs.is_some()),
            None => return div().into_any_element(),
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(theme::desk())
            .child(self.stage(cx))
            .child(self.told(&takes, at))
            .child(self.transport(at, runs, film::whole(&takes), cx))
            .child(self.time_line(&takes, at, window, cx))
            .into_any_element()
    }

    /// The picture, as the camera sees it.
    fn stage(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let me = cx.entity();
        let lay = {
            let me = me.clone();
            move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
                me.update(cx, |desk, cx| {
                    desk.drop_old(window);
                    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                    let ratio = desk.board.ratio();
                    let wide = (w - ROOM * 2.).min((h - ROOM) * ratio).max(1.);
                    let high = wide / ratio;
                    let place = Bounds {
                        origin: bounds.origin
                            + point(px((w - wide) / 2.), px((h - high + 8.) / 2.)),
                        size: size(px(wide), px(high)),
                    };
                    let takes = desk.takes();
                    desk.print_large(wide * window.scale_factor(), &takes, cx);
                    place
                })
            }
        };
        let paint =
            move |_: Bounds<Pixels>, place: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
                window.paint_quad(fill(place, gpui::white()));
                window.with_content_mask(Some(ContentMask { bounds: place }), |window| {
                    me.update(cx, |desk, _| desk.paint_film(place, window));
                });
                // Also outside of the line, as long as the button is held.
                let desk = me.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.bubble() {
                        desk.update(cx, |desk, cx| match event.pressed_button {
                            Some(MouseButton::Left) => desk.move_grab(event.position, cx),
                            // It was let go where nobody told of it.
                            _ => desk.drop_grab(cx),
                        });
                    }
                });
                let desk = me.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.bubble() && event.button == MouseButton::Left {
                        desk.update(cx, |desk, cx| desk.drop_grab(cx));
                    }
                });
            };
        div()
            .id("film")
            .flex_1()
            .min_h_0()
            .on_click(cx.listener(|desk, _, _, cx| desk.turn(cx)))
            .child(canvas(lay, paint).size_full())
    }

    fn paint_film(&self, place: Bounds<Pixels>, window: &mut Window) {
        let takes = self.takes();
        let Some(player) = &self.player else {
            return;
        };
        let Some((take, over)) = film::at(&takes, player.at) else {
            return;
        };
        let slot = film::picture(&self.board, take.shot, over);
        let print = player.prints.get(&(slot, true));
        let Some(image) = print.and_then(|p| p.image.clone()) else {
            return;
        };
        let long = take.long as f32 / 10.;
        let seen = film::seen(&self.board, take.shot, over, long);
        let k = f32::from(place.size.width) / seen.w;
        let high = WIDE / self.board.ratio();
        let whole = Bounds {
            origin: place.origin - point(px(seen.x * k), px((seen.y + high / 2.) * k)),
            size: size(px(WIDE * k), px(high * k)),
        };
        let _ = window.paint_image(whole, whole, Default::default(), image, 0, false);
    }

    /// What is said in the shot, and what it is.
    fn told(&self, takes: &[Take], at: f32) -> impl IntoElement {
        let shot = film::at(takes, at).map_or(0, |t| t.0.shot);
        let is = self.board.shot(shot);
        let one = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut what = vec![format!("镜头 {}", shot + 1)];
        what.extend(
            [is.tag(), one(&is.act)]
                .into_iter()
                .filter(|t| !t.is_empty()),
        );
        let line = || div().max_w_full().truncate();
        div()
            .flex_none()
            .h(px(56.))
            .px(px(40.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(3.))
            .child(
                line()
                    .text_size(px(16.))
                    .line_height(px(22.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(one(&is.say)),
            )
            .child(
                line()
                    .text_size(px(12.))
                    .text_color(theme::faint())
                    .child(what.join(" · ")),
            )
    }

    fn transport(
        &self,
        at: f32,
        runs: bool,
        whole: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (data, says) = if runs {
            (icons::PAUSE, "暂停（空格）")
        } else {
            (icons::PLAY, "播放（空格）")
        };
        let play = self
            .button("run", cx, |desk, _, _, cx| desk.turn(cx))
            .size(px(38.))
            .rounded_full()
            .bg(theme::accent())
            .hover(|d| d.bg(theme::accent().opacity(0.88)))
            .tooltip(tip(says))
            .child(icon(data, gpui::white()));
        let back = self.icon_button(
            icons::FIRST,
            "上一个镜头（←）",
            true,
            cx,
            |desk, cx| desk.skip(true, cx),
        );
        let on = self.icon_button(
            icons::NEXT,
            "下一个镜头（→）",
            true,
            cx,
            |desk, cx| desk.skip(false, cx),
        );
        let beside = || div().flex_1().min_w_0().px(px(ROOM));
        div()
            .flex_none()
            .h(px(54.))
            .flex()
            .items_center()
            .bg(theme::bar())
            .border_t_1()
            .border_color(theme::line())
            .child(beside().child(format!("{} / {} 秒", clock(at), clock(whole))))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .child(back)
                    .child(play)
                    .child(on),
            )
            .child(
                beside()
                    .text_right()
                    .text_size(px(12.))
                    .text_color(theme::faint())
                    .truncate()
                    .child("拖动格子的右边改时长"),
            )
    }

    fn time_line(
        &mut self,
        takes: &[Take],
        at: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ratio = self.board.ratio();
        let small = (SMALL * ratio * window.scale_factor()).round().max(1.) as u32;
        let Some((k, first, wide)) = self.player.as_ref().map(|p| (p.k, p.x(0.), p.wide)) else {
            return div().into_any_element();
        };
        let x = |tenths: u32| first + tenths as f32 / 10. * k;
        let seen: Vec<Take> = takes
            .iter()
            .filter(|t| x(t.from + t.long) > 0. && x(t.from) < wide)
            .copied()
            .collect();
        self.forget_small(&seen);
        for take in &seen {
            self.print(film::picture(&self.board, take.shot, 0.), false, small, cx);
        }
        let now = film::at(takes, at).map(|t| t.0.shot);
        let clips: Vec<_> = seen
            .iter()
            .map(|take| self.clip(*take, x(take.from), k, now == Some(take.shot), cx))
            .collect();
        // Numbers at least so far from each other.
        let step = [1, 2, 5, 10, 30, 60];
        let step = step
            .into_iter()
            .find(|s| *s as f32 * k >= 44.)
            .unwrap_or(60);
        let end = ((wide - first) / k).max(0.) as u32;
        let ticks = (((-first / k).max(0.)) as u32 / step..=end / step).map(|n| {
            div()
                .absolute()
                .left(px(first + (n * step) as f32 * k))
                .bottom_0()
                .h(px(16.))
                .pl(px(4.))
                .border_l_1()
                .border_color(theme::line())
                .text_size(px(11.))
                .line_height(px(14.))
                .whitespace_nowrap()
                .text_color(theme::faint())
                .child(format!("{}", n * step))
        });
        let head = div()
            .absolute()
            .left(px(first + at * k - 1.))
            .top(px(6.))
            .bottom(px(8.))
            .w(px(2.))
            .rounded(px(1.))
            .bg(theme::accent())
            .child(
                div()
                    .absolute()
                    .left(px(-4.))
                    .top(px(-1.))
                    .size(px(10.))
                    .rounded_full()
                    .bg(theme::accent()),
            );
        div()
            .id("time")
            .relative()
            .flex_none()
            .h(px(HIGH))
            .w_full()
            .overflow_hidden()
            .bg(theme::bar())
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|desk, event, _, cx| desk.take_place(event, cx)),
            )
            .on_scroll(cx.listener(|desk, event, _, cx| desk.wheel(event, cx)))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(px(RULER))
                    .children(ticks),
            )
            .children(clips)
            .child(head)
            .into_any_element()
    }

    /// Of a long film only some of the small pictures are kept.
    fn forget_small(&mut self, seen: &[Take]) {
        let Some(player) = self.player.as_mut().filter(|p| p.prints.len() > 200) else {
            return;
        };
        let old = &mut self.old;
        player.prints.retain(|(slot, large), print| {
            let stays = *large || seen.iter().any(|t| t.shot == slot.shot);
            if !stays {
                old.extend(print.image.take());
            }
            stays
        });
    }

    /// A shot on the line. Its end can be dragged.
    fn clip(&self, take: Take, x: f32, k: f32, on: bool, cx: &mut Context<Self>) -> AnyElement {
        let wide = take.long as f32 / 10. * k;
        let slot = film::picture(&self.board, take.shot, 0.);
        let player = self.player.as_ref();
        let image = player.and_then(|p| p.prints.get(&(slot, false))?.image.clone());
        let held = player.and_then(Player::held);
        let long = match take.guess {
            true => format!("默认 {} 秒", seconds(take.long)),
            false => format!("{} 秒", seconds(take.long)),
        };
        let edge = if on { theme::accent() } else { theme::line() };
        let end = div()
            .id(("end", take.shot))
            .absolute()
            .right(px(-2.))
            .top_0()
            .bottom_0()
            .w(px(10.))
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |desk, event, _, cx| {
                    cx.stop_propagation();
                    desk.take_end(take, event, cx);
                }),
            )
            .child(
                div()
                    .absolute()
                    .right(px(4.))
                    .top(px(16.))
                    .h(px(SMALL - 32.))
                    .w(px(3.))
                    .rounded(px(2.))
                    .bg(if held.is_some_and(|h| h.0 == take.shot) {
                        theme::accent()
                    } else {
                        theme::faint().opacity(0.6)
                    }),
            );
        let picture = div()
            .h(px(SMALL))
            .w_full()
            .overflow_hidden()
            .rounded_t(px(6.))
            .bg(gpui::white())
            .when_some(image, |d, image| {
                d.child(
                    img(image)
                        .h(px(SMALL))
                        .w(px(SMALL * self.board.ratio()))
                        .rounded_tl(px(6.))
                        .object_fit(ObjectFit::Fill),
                )
            });
        div()
            .absolute()
            .left(px(x))
            .top(px(RULER + 4.))
            .w(px((wide - 2.).max(2.)))
            .h(px(SMALL + LABEL))
            .child(
                div()
                    .size_full()
                    .overflow_hidden()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(edge)
                    .bg(if on { theme::tinted() } else { theme::well() })
                    .child(picture)
                    .child(
                        div()
                            .px(px(6.))
                            .text_size(px(11.))
                            .line_height(px(LABEL - 2.))
                            .truncate()
                            .text_color(if on { theme::accent() } else { theme::faint() })
                            .child(format!("{} · {long}", take.shot + 1)),
                    ),
            )
            .child(end)
            .into_any_element()
    }
}

/// 「3.2」, with the tenths also when there are none, for the numbers run.
fn clock(second: f32) -> String {
    format!("{:.1}", (second * 10.).floor() / 10.)
}

#[cfg(test)]
impl Desk {
    /// Which shot is seen, and which second it is.
    pub(super) fn now(&self) -> (usize, f32) {
        let at = self.player.as_ref().unwrap().at;
        let take = film::at(&self.takes(), at).unwrap().0;
        (take.shot, (at * 1000.).round() / 1000.)
    }

    /// Where a second is on the line, in the middle of the pictures there.
    pub(super) fn line_at(&self, second: f32, window: &Window) -> Point<Pixels> {
        let x = self.player.as_ref().unwrap().x(second);
        let below = bars::BELOW + HIGH - RULER - SMALL / 2.;
        point(px(x), window.viewport_size().height - px(below))
    }
}
