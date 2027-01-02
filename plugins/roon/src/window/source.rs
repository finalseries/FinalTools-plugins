//! Which source it is, in the panel: their names under the cover, of which another one is pressed to change to it, and the
//! room that YouTube's wide pictures take there. From the one to the other all of it goes at once.

use std::time::Instant;

use gpui::{img, linear_color_stop, linear_gradient, App, ClickEvent, FontWeight, ObjectFit};

use super::icons::{self, icon};
use super::parts::{shadow, tip};
use super::*;
use crate::tube::Plan;

/// How long the cover takes to become as wide as the other source's, and the light to go over the panel.
const TURNS: Duration = Duration::from_millis(440);
const SWEEPS: Duration = Duration::from_millis(700);
/// How long a cover takes to come where there was none.
const SHOWS: Duration = Duration::from_millis(240);

/// How wide the side is that has a square cover, how large that is at most, and what else there is under and over it.
const LEFT: f32 = 408.;
const COVER: f32 = 276.;
const REST: f32 = 304.;
/// The same of a wide picture, with the room on both sides of it. What plays it is in one row there.
const FILM: f32 = 315.;
const UNDER: f32 = 230.;
pub(super) const EDGE: f32 = 28.;
const LEAST: f32 = 160.;
/// The part of its place a square cover is while it does not play.
const LESS: f32 = 0.92;
/// The part of a wide place that a square cover is high, on a blurred one of itself.
const WITHIN: f32 = 0.8;

pub(super) fn name(source: Source) -> &'static str {
    match source {
        Source::Roon => "Roon",
        Source::YouTube => "YouTube",
        Source::External => tr!("外部音源", "External"),
    }
}

fn glyph(source: Source) -> &'static str {
    match source {
        Source::Roon => icons::radio,
        Source::YouTube => icons::film,
        Source::External => icons::note,
    }
}

/// Its colour, as [`theme::tint`] takes it.
pub(super) fn hue(source: Source) -> (f32, f32) {
    match source {
        Source::Roon => (0.66, 0.5),
        Source::YouTube => (0.978, 0.62),
        Source::External => (0.42, 0.56),
    }
}

fn goal(source: Source) -> f32 {
    f32::from(u8::from(source == Source::YouTube))
}

/// On the way from one source to the other.
pub(super) struct Turn {
    to: Source,
    /// How wide it was when it began, from 0 to 1, and when that was. None once it is there.
    from: f32,
    since: Option<Instant>,
    /// Since when there is a cover, after there was none.
    shows: Option<Instant>,
}

impl Turn {
    pub fn new(source: Source) -> Turn {
        Turn {
            to: source,
            from: goal(source),
            since: None,
            shows: None,
        }
    }

    pub fn go(&mut self, to: Source, cx: &App) {
        let now = cx.background_executor().now();
        self.from = self.broad(now);
        (self.to, self.since) = (to, (!cx.reduce_motion()).then_some(now));
    }

    pub fn shown(&mut self, cx: &App) {
        self.shows = (!cx.reduce_motion()).then(|| cx.background_executor().now());
    }

    /// Whether the cover is as wide as it will be.
    pub fn there(&self, now: Instant) -> bool {
        Self::part(self.since, TURNS, now) >= 1.
    }

    /// Whether anything of it still moves.
    pub fn moves(&mut self, now: Instant) -> bool {
        let over = |since: &Instant, long| now.saturating_duration_since(*since) >= long;
        self.since.take_if(|s| over(s, SWEEPS));
        self.shows.take_if(|s| over(s, SHOWS));
        self.since.is_some() || self.shows.is_some()
    }

    /// How much of the time is gone, from 0 to 1.
    fn part(since: Option<Instant>, long: Duration, now: Instant) -> f32 {
        let gone = |s: Instant| now.saturating_duration_since(s).as_secs_f32();
        since.map_or(1., |s| (gone(s) / long.as_secs_f32()).min(1.))
    }

    /// From 0, with a square cover, to 1, with a wide one.
    fn broad(&self, now: Instant) -> f32 {
        let part = eased(Self::part(self.since, TURNS, now));
        between(self.from, goal(self.to), part)
    }
}

/// How large all is on the side of what plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shape {
    pub broad: f32,
    pub left: f32,
    pub wide: f32,
    pub high: f32,
}

impl Shape {
    /// In a panel that is `high`. The cover gives way where that leaves less for it.
    pub fn of(high: f32, broad: f32) -> Shape {
        let cover = (high - REST).clamp(LEAST, COVER).floor();
        let film = (high - UNDER).clamp(LEAST, FILM).floor();
        let wide = (film * 16. / 9.).round();
        Shape {
            broad,
            left: between(LEFT, wide + 2. * EDGE, broad),
            wide: between(cover, wide, broad),
            high: between(cover, film, broad),
        }
    }
}

impl Board {
    /// How it is now, and how it will be once it is there.
    pub(super) fn shape(&self, window: &Window, cx: &App) -> (Shape, Shape) {
        let now = cx.background_executor().now();
        let turn = self.panel.as_ref().map(|p| &p.turn);
        let broad = turn.map_or(0., |t| t.broad(now));
        let high = window.viewport_size().height.into();
        (Shape::of(high, broad), Shape::of(high, goal(self.source)))
    }

    /// How much there is to see of what came with the source.
    pub(super) fn came(&self, cx: &App) -> f32 {
        let now = cx.background_executor().now();
        let since = self.panel.as_ref().and_then(|p| p.turn.since);
        eased(Turn::part(since, TURNS, now))
    }

    /// What the person pays for there, once it is known.
    pub(super) fn paid(&self, source: Source) -> Option<Plan> {
        let who = self.tube().filter(|_| source == Source::YouTube)?.who;
        who?.plan
    }

    /// Its name and what the person pays for there, in one line.
    pub(super) fn called(&self, source: Source) -> gpui::SharedString {
        if source == Source::External {
            if let Some(ext) = self.player().current_ext() {
                return ext.display_name().to_string().into();
            }
        }
        match self.paid(source) {
            Some(plan) => format!("{} {}", name(source), plan.name()).into(),
            None => name(source).into(),
        }
    }

    /// Moves one step left or right across the available sources without wrapping.
    pub(super) fn step_source(&mut self, right: bool, cx: &mut Context<Self>) {
        enum Choice {
            BuiltIn(Source),
            External(String),
        }
        let (current, active_ext, externals) = {
            let player = self.player();
            let ids: Vec<String> = player.externals().iter().map(|s| s.id.clone()).collect();
            (player.source(), player.ext_active().map(String::from), ids)
        };
        let mut all = vec![
            Choice::BuiltIn(Source::Roon),
            Choice::BuiltIn(Source::YouTube),
        ];
        for id in externals {
            all.push(Choice::External(id));
        }
        let at = match current {
            Source::Roon => 0,
            Source::YouTube => 1,
            Source::External => active_ext
                .as_deref()
                .and_then(|id| {
                    all.iter()
                        .position(|c| matches!(c, Choice::External(cid) if cid == id))
                })
                .unwrap_or(2.min(all.len() - 1)),
        };
        let next = if right {
            (at + 1).min(all.len() - 1)
        } else {
            at.saturating_sub(1)
        };
        if next == at {
            return;
        }
        match &all[next] {
            Choice::BuiltIn(source) => self.turn_to_source(*source, cx),
            Choice::External(id) => self.turn_to_ext(id.clone(), cx),
        }
    }

    /// The names. The one that it is has its colour and is larger, and the others are pressed.
    pub(super) fn source_names(&self, broad: f32, cx: &mut Context<Self>) -> gpui::Div {
        let (externals, active_ext) = {
            let player = self.player();
            (
                player.externals().to_vec(),
                player.ext_active().map(String::from),
            )
        };
        let one = |id: &'static str, of: Source, cx: &mut Context<Self>| {
            let on = self.source == of;
            let part = 1. - (goal(of) - broad).abs();
            let color = theme::tint(Some(hue(of))).color;
            let plan = self.paid(of).filter(|_| on);
            let turn = cx.listener(move |board, _: &ClickEvent, _, cx| {
                board.turn_to_source(of, cx);
            });
            div()
                .id(id)
                .debug_selector(|| id.into())
                .h_full()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(between(14., 17., part)))
                .map(|d| match (on, plan) {
                    (true, Some(plan)) => d
                        .on_hover(cx.listener(|board, over: &bool, _, cx| {
                            board.shine.pointed(*over, cx);
                            cx.notify();
                        }))
                        // The cover's edge shines where the pointer is.
                        .on_mouse_move(cx.listener(|_, _: &MouseMoveEvent, _, cx| cx.notify()))
                        .child(self.shine.names((glyph(of), name(of)), plan, color, cx)),
                    (true, None) => d
                        .text_color(color)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(icon(glyph(of), between(14., 18., part), color))
                        .child(name(of)),
                    (false, _) => d
                        .text_color(theme::soft())
                        .hover(|s| s.text_color(theme::text()))
                        .tooltip(tip(trf!("换成 {}", "Switch to {}", name(of))))
                        .on_click(turn)
                        .child(name(of)),
                })
        };
        let mut row = div()
            .h(px(24.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(16.))
            .child(one("source-roon", Source::Roon, cx))
            .child(one("source-youtube", Source::YouTube, cx));
        for (idx, ext) in externals.into_iter().enumerate() {
            let ext_id = ext.id.clone();
            let label = ext.display_name().to_string();
            let on = self.source == Source::External
                && (active_ext.as_deref() == Some(ext_id.as_str())
                    || (active_ext.is_none() && idx == 0));
            let part = 1. - (goal(Source::External) - broad).abs();
            let color = theme::tint(Some(hue(Source::External))).color;
            let click_id = ext_id.clone();
            let turn = cx.listener(move |board, _: &ClickEvent, _, cx| {
                board.turn_to_ext(click_id.clone(), cx);
            });
            let sel = format!("source-ext-{ext_id}");
            row = row.child(
                div()
                    .id(("source-ext", idx))
                    .debug_selector(move || sel.clone())
                    .h_full()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(between(14., 17., part)))
                    .map(|d| match on {
                        true => d
                            .text_color(color)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(icon(
                                glyph(Source::External),
                                between(14., 18., part),
                                color,
                            ))
                            .child(label),
                        false => d
                            .text_color(theme::soft())
                            .hover(|s| s.text_color(theme::text()))
                            .tooltip(tip(trf!("换成 {}", "Switch to {}", label)))
                            .on_click(turn)
                            .child(label),
                    }),
            );
        }
        row.child(div().flex_1())
            // Where there is the room for one.
            .children(match broad >= 1. {
                true => self.films_pill(cx),
                false => None,
            })
    }

    /// The cover of what plays: a square, or as wide as YouTube's pictures are, where a square one has a blurred one of itself
    /// on both sides.
    pub(super) fn picture(&self, shape: Shape, plays: bool, cx: &App) -> impl IntoElement {
        let Shape {
            broad, wide, high, ..
        } = shape;
        let round = px(between(14., 12., broad));
        let large = self.covers.large();
        let tint = self.tint();
        let shade = match large {
            Some(_) if theme::dark() => gpui::black().opacity(0.5),
            Some(_) => tint.color.opacity(0.28),
            None => gpui::transparent_black(),
        };
        let shows = self.panel.as_ref().and_then(|p| p.turn.shows);
        let shows = Turn::part(shows, SHOWS, cx.background_executor().now());
        let whole = |of: &Arc<gpui::RenderImage>| {
            let whole = img(of.clone()).absolute().top_0().left_0().size_full();
            whole.rounded(round).object_fit(ObjectFit::Cover)
        };
        let place = div()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .rounded(round)
            .shadow(shadow(shade, 14., 32.));
        let place = match large {
            None => {
                let color = theme::tint(Some(hue(self.source))).color;
                let of = icon(glyph(self.source), 84., color.opacity(0.85));
                place.bg(color.opacity(0.13)).child(of)
            }
            Some(large) => {
                let side = high * WITHIN;
                let within = large.sides.as_ref().filter(|_| broad > 0.);
                let within = within.map(|sides| {
                    let cover = img(large.picture.clone()).size_full();
                    let cover = cover.rounded(px(8.)).object_fit(ObjectFit::Cover);
                    let square = div().relative().size(px(side)).rounded(px(8.));
                    let square = square.shadow(shadow(gpui::black().opacity(0.3), 8., 24.));
                    (whole(sides), square.child(cover))
                });
                match within {
                    Some((sides, square)) => place.child(sides).child(square),
                    None => place.child(whole(&large.picture)),
                }
                .opacity(shows)
            }
        };
        let less = between(LESS, 1., broad);
        let (from, to) = if plays { (less, 1.) } else { (1., less) };
        place.with_animation(
            ("cover", usize::from(plays)),
            Animation::new(Duration::from_millis(360)).with_easing(eased),
            move |place, t| {
                let part = between(from, to, t);
                place.w(px(wide * part)).h(px(high * part))
            },
        )
    }

    /// The light in the colour of the source that goes over the panel, from the side that this one's name is on.
    pub(super) fn sweep(&self, window: &Window, cx: &App) -> Option<impl IntoElement> {
        let turn = &self.panel.as_ref()?.turn;
        let part = Turn::part(Some(turn.since?), SWEEPS, cx.background_executor().now());
        let all = f32::from(window.viewport_size().width);
        // As far as from one edge to the other, and half of it is before the brightest line.
        let half = all * 0.45;
        let (from, to) = match turn.to {
            Source::YouTube | Source::External => (all, -2. * half),
            Source::Roon => (-2. * half, all),
        };
        let much = if theme::dark() { 0.42 } else { 0.32 };
        let color = theme::tint(Some(hue(turn.to))).color;
        let (none, most) = (color.opacity(0.), color.opacity(much));
        let side = |from, to| {
            let (from, to) = (linear_color_stop(from, 0.), linear_color_stop(to, 1.));
            let side = div().w(px(half)).h_full().flex_none();
            side.bg(linear_gradient(90., from, to))
        };
        // Slow at both ends.
        let part = part * part * (3. - 2. * part);
        let light = div().absolute().top_0().h_full().flex();
        let light = light.left(px(between(from, to, part)));
        Some(light.child(side(none, most)).child(side(most, none)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_picture_has_the_room_of_a_square_one_and_more() {
        // Without FinalTools' bar, with it, and with a line that it says something in.
        for (high, cover, film) in [(592., 276., 315.), (552., 248., 315.), (528., 224., 298.)] {
            let square = Shape::of(high, 0.);
            assert_eq!(
                (square.left, square.wide, square.high),
                (LEFT, cover, cover)
            );
            let wide = Shape::of(high, 1.);
            assert_eq!(wide.high, film);
            assert!((wide.wide / wide.high - 16. / 9.).abs() < 0.01, "{wide:?}");
            assert_eq!(wide.left, wide.wide + 2. * EDGE);
            let between = Shape::of(high, 0.5);
            assert!(between.left > square.left && between.left < wide.left);
        }
    }

    #[test]
    fn it_turns_back_from_where_it_is() {
        let mut turn = Turn::new(Source::Roon);
        let begun = Instant::now();
        assert_eq!((turn.broad(begun), turn.moves(begun)), (0., false));
        (turn.to, turn.since) = (Source::YouTube, Some(begun));
        assert_eq!(turn.broad(begun), 0.);
        let half = turn.broad(begun + TURNS / 2);
        assert!(half > 0.5 && half < 1., "{half}");
        assert!(turn.moves(begun + TURNS), "the light still goes");
        (turn.from, turn.to) = (half, Source::Roon);
        assert_eq!(turn.broad(begun), half);
        assert_eq!(turn.broad(begun + TURNS), 0.);
        assert!(!turn.moves(begun + SWEEPS));
    }
}
