//! The row of shots at the very bottom. While the film is seen it is a line of time, on which each shot is as wide as it is
//! long.

use gpui::{
    canvas, div, img, svg, AnyElement, BoxShadow, CursorStyle, FontWeight, MouseButton,
    MouseDownEvent, MouseMoveEvent, ObjectFit, ScrollEvent,
};

use super::bars::{icon, over, tip};
use super::*;
use crate::board::seconds;
use crate::film::{self, Take};
use crate::theme;

/// How high the pictures are, and where they and what stands below them begin.
const HIGH: f32 = 64.;
const TOP: f32 = 14.;
/// Before the first shot and between two.
const FROM: f32 = 12.;
const GAP: f32 = 8.;
/// No shot is narrower than this, however short it is.
const LEAST: f32 = 26.;
/// How wide a second is at least and at most.
const SECOND: (f32, f32) = (34., 96.);
/// The place for a new shot, and what is right of the row.
const NEW: f32 = 64.;
const END: f32 = 56.;

/// Where a shot is in the row, and when it is in the film.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Seg {
    pub shot: usize,
    pub x: f32,
    pub w: f32,
    /// In tenths of a second. One with nothing in it has no length.
    pub from: u32,
    pub long: u32,
}

/// `wide` is how wide a shot is, or a second.
pub(super) fn segs(shots: usize, takes: &[Take], wide: Result<f32, f32>) -> Vec<Seg> {
    let (mut x, mut from) = (FROM, 0);
    let mut takes = takes.iter().peekable();
    let one = |shot| {
        let long = takes.next_if(|t| t.shot == shot).map_or(0, |t| t.long);
        let w = match wide {
            Ok(shot) => shot,
            Err(second) => (long as f32 / 10. * second).max(LEAST),
        };
        let seg = Seg {
            shot,
            x,
            w,
            from,
            long,
        };
        x += w + GAP;
        from += long;
        seg
    };
    (0..shots).map(one).collect()
}

/// Which second is there.
pub(super) fn second(segs: &[Seg], x: f32) -> f32 {
    let after = segs.partition_point(|s| s.x <= x);
    let Some(seg) = segs[..after].last() else {
        return 0.;
    };
    let over = ((x - seg.x) / seg.w).min(1.);
    (seg.from as f32 + seg.long as f32 * over) / 10.
}

/// Where a second is.
pub(super) fn place(segs: &[Seg], second: f32) -> f32 {
    let tenth = second * 10.;
    let is = |s: &&Seg| s.long > 0 && s.from as f32 <= tenth;
    let Some(seg) = segs.iter().rfind(is) else {
        return FROM;
    };
    seg.x + seg.w * ((tenth - seg.from as f32) / seg.long as f32).min(1.)
}

/// Where one that is dragged belongs: its middle would be nearest there. Where it is now does not count, or it would go
/// to and fro between two that are not as wide as each other.
fn lands(segs: &[Seg], shot: usize, x: f32) -> usize {
    let wide = segs[shot].w;
    let mut from = FROM;
    let mut best = (0, f32::MAX);
    let others = segs.iter().filter(|s| s.shot != shot).map(|s| s.w);
    for (n, other) in others.chain([0.]).enumerate() {
        let far = (from + wide / 2. - x).abs();
        if far < best.1 {
            best = (n, far);
        }
        from += other + GAP;
    }
    best.0
}

impl Desk {
    /// How wide the pictures of the row are.
    fn thumb(&self) -> f32 {
        HIGH * self.board.ratio()
    }

    /// How wide a second is, so that all of the film is seen if that is not too small.
    pub(super) fn second_wide(&self) -> f32 {
        if let Some((_, _, wide)) = self.player.held() {
            return wide;
        }
        let shots = self.count() as f32;
        let room = self.frame().row().w - END - NEW - FROM * 2. - GAP * shots;
        (room / film::whole(&self.takes()).max(1.)).clamp(SECOND.0, SECOND.1)
    }

    pub(super) fn segs(&self) -> Vec<Seg> {
        let wide = if self.player.timed() {
            Err(self.second_wide())
        } else {
            Ok(self.thumb())
        };
        segs(self.count(), &self.takes(), wide)
    }

    /// Where in the row something is that the mouse points at.
    fn in_row(&self, x: Pixels) -> f32 {
        f32::from(x) - self.frame().row().x + self.player.scroll
    }

    pub(super) fn second_at(&self, x: Pixels) -> f32 {
        second(&self.segs(), self.in_row(x))
    }

    /// Where in the row, or in the list, a shot that is dragged belongs.
    pub(super) fn lands_in_row(&self, shot: usize, at: Point<Pixels>) -> Option<usize> {
        if self.skin() == Skin::List {
            let far = |n: &usize| {
                let at_ = self.list.bounds_for_item(*n);
                at_.map_or(f32::MAX, |b| f32::from(b.center().y - at.y).abs())
            };
            return (0..self.count()).min_by(|a, b| far(a).total_cmp(&far(b)));
        }
        let segs = &self.segs()[..self.board.used()];
        (shot < segs.len()).then(|| lands(segs, shot, self.in_row(at.x)))
    }

    pub(super) fn tap_in_row(&mut self, shot: usize, cx: &mut Context<Self>) {
        self.unskim(cx);
        self.card = None;
        self.skip_to(shot, cx);
    }

    /// As far as there is something to see.
    pub(super) fn scroll_row(&mut self, to: f32) {
        let segs = self.segs();
        let whole = segs.last().map_or(0., |s| s.x + s.w) + GAP + NEW + FROM;
        let most = whole - (self.frame().row().w - END);
        self.player.scroll = to.min(most).max(0.);
    }

    /// The shot that is worked on is in sight, and where the film is.
    fn follow_row(&mut self) {
        let (shot, timed) = (self.slot.shot, self.player.timed());
        let runs = self.player.runs();
        if self.player.follows == Some((shot, timed)) && !runs {
            return self.scroll_row(self.player.scroll);
        }
        self.player.follows = Some((shot, timed));
        let room = self.frame().row().w - END;
        let segs = self.segs();
        let (from, to) = if timed {
            let x = place(&segs, self.clock().0);
            (x, x)
        } else {
            let seg = segs[shot];
            (seg.x, seg.x + seg.w)
        };
        let scroll = self.player.scroll;
        let hidden = from < scroll + FROM || to > scroll + room - FROM;
        self.scroll_row(if hidden {
            (from + to) / 2. - room / if runs { 4. } else { 2. }
        } else {
            scroll
        });
    }

    pub(super) fn row(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        self.follow_row();
        let at = self.frame().row();
        let (scroll, timed) = (self.player.scroll, self.player.timed());
        let room = at.w - END;
        let segs = self.segs();
        let seen = |s: &&Seg| s.x + s.w > scroll && s.x < scroll + room;
        let seen: Vec<Seg> = segs.iter().filter(seen).copied().collect();
        let slots: Vec<_> = seen
            .iter()
            .map(|s| film::picture(&self.board, s.shot, 0.))
            .collect();
        self.forget_small(&slots);
        let wide = (self.thumb() * window.scale_factor()).round() as u32;
        for slot in &slots {
            self.print(*slot, Print::Small, wide, cx);
        }
        let clips: Vec<_> = seen.iter().map(|s| self.clip(*s, cx)).collect();
        let end = segs.last().map_or(FROM, |s| s.x + s.w + GAP);
        let new = self
            .button("new", cx, |desk, _, _, cx| desk.go_new(cx))
            .absolute()
            .left(px(end - scroll))
            .top(px(TOP))
            .w(px(NEW))
            .h(px(HIGH))
            .rounded(px(7.))
            .border_1()
            .border_dashed()
            .border_color(theme::pale())
            .hover(|d| d.border_color(theme::faint()))
            .tooltip(tip(tr!("加一格（Ctrl+Enter）", "Add Shot (Ctrl+Enter)")))
            .child(icon(icons::ADD, theme::faint()).size(px(16.)));
        let fold = (self.player.runs() || self.wall) && !self.sounds.mixes;
        let fold = fold.then(|| {
            let (data, says) = if self.store.open {
                (
                    icons::DOWN,
                    tr!(
                        "收起进度条，画面变大",
                        "Hide the timeline for a larger picture"
                    ),
                )
            } else {
                (
                    icons::CHEVRON_UP,
                    tr!("一直展开进度条", "Keep the timeline open"),
                )
            };
            self.button("fold", cx, |desk, _, _, cx| desk.fold(cx))
                .absolute()
                .right(px(12.))
                .top(px((at.h - 40.) / 2.))
                .size(px(40.))
                .rounded(px(12.))
                .hover(|d| d.bg(theme::hover()))
                .tooltip(tip(says))
                .child(icon(data, theme::text()))
        });
        let grabber = (!timed && !self.wall).then(|| {
            div()
                .absolute()
                .left(px(at.w / 2. - 22.))
                .top(px(8.))
                .w(px(44.))
                .h(px(5.))
                .rounded(px(3.))
                .bg(theme::pale())
        });
        let sounds = self.sound_lanes(&segs, cx);
        let pads = self.sounds.mixes.then(|| self.pads_bar(cx));
        let lane = div()
            .absolute()
            .left_0()
            .top_0()
            .w(px(room))
            .h_full()
            .overflow_hidden()
            .children(clips)
            .child(new)
            .children(sounds)
            .when(timed, |d| d.children(self.times(&segs, &seen, cx)));
        div()
            .id("row")
            .absolute()
            .left(px(at.x))
            .top(px(at.y))
            .w(px(at.w))
            .h(px(at.h))
            .rounded_tl(px(16.))
            .bg(theme::bar())
            .shadow(vec![BoxShadow::new(
                px(0.),
                px(2.),
                gpui::black().opacity(0.16),
            )
            .blur_radius(px(18.))])
            .occlude()
            .on_hover(cx.listener(|desk, on: &bool, _, cx| {
                desk.near = *on;
                if !on {
                    desk.folded = false;
                    desk.unskim(cx);
                }
                cx.notify();
            }))
            .on_scroll(cx.listener(|desk, event: &ScrollEvent, _, cx| {
                let far = event.delta.pixel_delta(px(40.));
                let far = f32::from(if far.x.abs() > far.y.abs() {
                    far.x
                } else {
                    far.y
                });
                desk.scroll_row(desk.player.scroll - far);
                cx.notify();
            }))
            .child(over(&self.solid))
            .child(lane)
            .children(grabber)
            .children(fold)
            .children(pads)
            .on_drop(cx.listener(|desk, paths: &ExternalPaths, window, cx| {
                desk.dropped(paths, window.mouse_position(), cx);
            }))
            .into_any_element()
    }

    /// The row stays up while the film runs, or does not.
    fn fold(&mut self, cx: &mut Context<Self>) {
        self.land();
        self.store.open ^= true;
        self.store.keep();
        self.folded = !self.store.open;
        self.fly_home();
        cx.notify();
    }

    /// The seconds above the shots, the ends that can be dragged, and where the film is.
    fn times(&self, segs: &[Seg], seen: &[Seg], cx: &mut Context<Self>) -> Vec<AnyElement> {
        let scroll = self.player.scroll;
        let ruler = div()
            .id("ruler")
            .absolute()
            .left_0()
            .top_0()
            .w_full()
            .h(px(TOP))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|desk, event: &MouseDownEvent, _, cx| {
                    desk.take_place(event.position, cx);
                }),
            );
        let mut all = vec![ruler.into_any_element()];
        for seg in seen.iter().filter(|s| s.long > 0) {
            let tick = div()
                .absolute()
                .left(px(seg.x - scroll))
                .top(px(2.))
                .h(px(11.))
                .pl(px(4.))
                .border_l_1()
                .border_color(theme::pale())
                .text_size(px(11.))
                .line_height(px(11.))
                .whitespace_nowrap()
                .text_color(theme::faint())
                .child(seconds(seg.from));
            all.push(tick.into_any_element());
            let shot = seg.shot;
            let held = self.player.held().is_some_and(|h| h.0 == shot);
            let end = div()
                .id(("end", shot))
                .absolute()
                .left(px(seg.x + seg.w - 9. - scroll))
                .top(px(TOP))
                .w(px(18.))
                .h(px(HIGH))
                .cursor(CursorStyle::ResizeLeftRight)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |desk, event: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        desk.take_end(shot, event.position, cx);
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(3.))
                        .top(px(20.))
                        .w(px(4.))
                        .h(px(24.))
                        .rounded(px(2.))
                        .bg(if held { theme::accent() } else { theme::pale() }),
                );
            all.push(end.into_any_element());
        }
        let x = place(segs, self.clock().0) - scroll;
        let head = div()
            .id("head")
            .absolute()
            .left(px(x - 11.))
            .top(px(2.))
            .w(px(22.))
            .h(px(TOP + 6.))
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|desk, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    desk.take_place(event.position, cx);
                }),
            )
            .child(
                div()
                    .absolute()
                    .left(px(6.))
                    .top(px(7.))
                    .size(px(10.))
                    .rounded_full()
                    .bg(theme::accent()),
            );
        let line = div()
            .absolute()
            .left(px(x - 1.))
            .top(px(TOP))
            .w(px(2.))
            .h(px(match self.sounds.mixes {
                true => self.lanes_end() - TOP,
                false => HIGH + 10.,
            }))
            .rounded(px(1.))
            .bg(theme::accent());
        all.extend([line.into_any_element(), head.into_any_element()]);
        all
    }

    /// A small picture of a shot.
    pub(super) fn small(&self, shot: usize, wide: f32, cx: &Context<Self>) -> gpui::Div {
        let slot = film::picture(&self.board, shot, 0.);
        let image = self.printed(slot, Print::Small);
        let high = wide / self.board.ratio();
        let picture = div().relative().w(px(wide)).h(px(high)).flex_none();
        let picture = picture.when_some(image, |d, image| {
            d.child(
                img(image)
                    .w(px(wide))
                    .h(px(high))
                    .rounded(px(6.))
                    .object_fit(ObjectFit::Fill),
            )
        });
        picture.children(self.small_sign(shot, wide, cx))
    }

    /// That a shot has two pictures.
    pub(super) fn two(&self, shot: usize) -> Option<gpui::Div> {
        let two = !self.board.shot(shot).last.blank();
        two.then(|| {
            div()
                .absolute()
                .right(px(5.))
                .top(px(5.))
                .px(px(5.))
                .rounded(px(5.))
                .text_size(px(11.))
                .line_height(px(16.))
                .bg(gpui::rgba(0x1c1c1ecc))
                .text_color(gpui::white())
                .child(tr!("首尾", "2 Frames"))
        })
    }

    /// What can be done with the shot that is worked on.
    pub(super) fn more(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        self.opener(Card::Shot, tr!("这一格", "This Shot"), cx)
            .absolute()
            .w(px(30.))
            .h(px(26.))
            .rounded(px(8.))
            .bg(gpui::rgba(0x1c1c1ed9))
            .text_color(gpui::white())
            .child(
                svg()
                    .data(icons::MORE.as_bytes())
                    .size(px(16.))
                    .text_color(gpui::white()),
            )
    }

    fn clip(&self, seg: Seg, cx: &mut Context<Self>) -> AnyElement {
        let shot = seg.shot;
        let (on, timed) = (shot == self.slot.shot, self.player.timed());
        let is = self.board.shot(shot);
        let carried = self
            .carried
            .as_ref()
            .is_some_and(|c| c.goes && c.shot == shot && c.row);
        let long = match self.player.held() {
            Some((held, long, _)) if held == shot => long,
            _ => film::long(is),
        };
        let edge = if on {
            theme::accent()
        } else {
            gpui::transparent_black()
        };
        let label = div()
            .absolute()
            .left(px(4.))
            .right(px(4.))
            .top(px(HIGH + 6.))
            .h(px(18.))
            .flex()
            .justify_between()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_size(px(12.))
            .line_height(px(18.))
            .text_color(if on { theme::text() } else { theme::faint() })
            .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
            .child(self.board.number(shot).to_string())
            .when(!is.blank() && (timed || seg.w > 70.), |d| {
                d.child(trf!("{} 秒", "{} sec", seconds(long)))
            });
        let picture = div()
            .absolute()
            .left(px(2.))
            .top(px(2.))
            .w(px(seg.w))
            .h(px(HIGH))
            .overflow_hidden()
            .rounded(px(7.))
            .bg(gpui::white())
            .child(self.small(shot, self.thumb(), cx));
        let me = cx.entity();
        // How far the mouse is from where the shot begins says which moment is seen.
        let from = self.frame().row().x + seg.x - self.player.scroll;
        div()
            .id(("shot", shot))
            .absolute()
            .left(px(seg.x - 2. - self.player.scroll))
            .top(px(TOP - 2.))
            .w(px(seg.w + 4.))
            .h(px(HIGH + 26.))
            .cursor_pointer()
            .when(carried, |d| d.opacity(0.25))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |desk, event: &MouseDownEvent, window, cx| {
                    desk.settle(cx);
                    window.focus(&desk.focus, cx);
                    desk.unskim(cx);
                    desk.carry(shot, event.position, true);
                }),
            )
            .on_mouse_move(move |event: &MouseMoveEvent, _, cx| {
                let over =
                    ((f32::from(event.position.x) - from - 6.) / (seg.w - 12.)).clamp(0., 1.);
                if event.pressed_button.is_none() && seg.long > 0 {
                    me.update(cx, |desk, cx| desk.skim(shot, over, cx));
                }
            })
            .child(picture)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .w(px(seg.w + 4.))
                    .h(px(HIGH + 4.))
                    .rounded(px(9.))
                    .border_2()
                    .border_color(edge)
                    .when(!on, |d| d.hover(|d| d.border_color(theme::pale()))),
            )
            .child(label)
            .when(!timed, |d| d.children(self.two(shot)))
            .when(on && !timed, |d| {
                d.child(self.more(cx).right(px(6.)).top(px(36.)))
            })
            .into_any_element()
    }

    /// The shot that is held, where the hand is.
    pub(super) fn ghost(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let carried = self.carried.as_ref().filter(|c| c.goes)?;
        let wide = self.thumb() * 1.06;
        let high = wide / self.board.ratio();
        let ghost = div()
            .absolute()
            .left(carried.at.x - px(wide / 2.))
            .top(carried.at.y - px(high / 2.))
            .rounded(px(9.))
            .overflow_hidden()
            .bg(gpui::white())
            .shadow_xl()
            .child(self.small(carried.shot, wide, cx));
        Some(ghost.into_any_element())
    }
}

/// Tells where something is, when it is drawn.
pub(super) fn told(tell: impl FnOnce(Bounds<Pixels>) + 'static) -> impl IntoElement {
    canvas(move |bounds, _, _| tell(bounds), |_, _, _, _| ())
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn takes(all: &[(usize, u32)]) -> Vec<Take> {
        let mut from = 0;
        let take = |&(shot, long): &(usize, u32)| {
            let take = Take { shot, from, long };
            from += long;
            take
        };
        all.iter().map(take).collect()
    }

    #[test]
    fn a_shot_is_as_wide_as_it_is_long() {
        let takes = takes(&[(0, 20), (2, 5), (3, 40)]);
        let all = segs(4, &takes, Err(50.));
        let at: Vec<_> = all.iter().map(|s| (s.x, s.w, s.from)).collect();
        // The second has nothing in it, and the third would be too narrow.
        assert_eq!(
            at,
            [
                (12., 100., 0),
                (120., 26., 20),
                (154., 26., 20),
                (188., 200., 25)
            ]
        );
        // There and back.
        for s in [0., 0.7, 1.9, 2.2, 4., 6.4] {
            assert!((second(&all, place(&all, s)) - s).abs() < 0.001, "{s}");
        }
        assert_eq!((second(&all, 0.), second(&all, 999.)), (0., 6.5));
        // Between two shots it is where the first one ends.
        assert_eq!(second(&all, 115.), 2.);
        // One that is dragged stays where it has gone, however wide the others are.
        let two = |a, b| segs(2, &self::takes(&[(0, a), (1, b)]), Err(50.));
        for x in 0..400 {
            let to = lands(&two(10, 60), 0, x as f32);
            let there = if to == 0 { two(10, 60) } else { two(60, 10) };
            assert_eq!(lands(&there, to, x as f32), to, "{x}");
        }
        assert_eq!(lands(&all, 3, 0.), 0);
        assert_eq!((lands(&all, 0, 190.), lands(&all, 0, 999.)), (2, 3));
        let even = segs(3, &takes, Ok(80.));
        assert!(even.iter().all(|s| s.w == 80.));
        assert_eq!(even[2].x, 12. + 88. * 2.);
    }
}
