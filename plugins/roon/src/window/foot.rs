//! What plays, on a bar that floats over the foot of what was found: it can be paused, skipped, wound and made louder
//! without leaving the search.

use gpui::{
    linear_color_stop, linear_gradient, AnyElement, App, BoxShadow, ClickEvent, FontWeight,
    ScrollHandle,
};

use super::icons::{self, icon};
use super::list::{faint, ROW};
use super::parts::{button, cover, time, tip, Line};
use super::*;
use crate::tube::Standing;
use crate::zones::Zone;

const WIDE: f32 = 820.;
const HIGH: f32 = 54.;
/// From there to the lower edge.
const UNDER: f32 = 10.;
/// What a list keeps free under its last row, so that it can be drawn up from under the bar.
pub(super) const ROOM: f32 = HIGH + UNDER + 8.;
/// As many rows as that takes.
pub(super) const ROWS: usize = (ROOM / ROW) as usize + 1;
/// What is at either side, both as wide, so that the buttons are in the middle.
const SIDE: f32 = 218.;
/// No longer is the line for the time.
const LINE: f32 = 356.;

/// How much of a row is seen whose middle is this far from the list's lower edge: the less, the further it is under the bar.
/// What is behind the panel is not known here, so it cannot be drawn over with that.
fn seen(up: f32) -> f32 {
    // All of it until it touches the bar, and nothing once the bar is over most of it: its ends would stick out.
    let (all, none) = (ROOM + ROW / 2., UNDER + HIGH * 0.6);
    ((up - none) / (all - none)).clamp(0., 1.)
}

/// How high a list is and how far it is scrolled, once it was drawn.
fn stands(list: &ScrollHandle) -> Option<(f32, f32)> {
    let high = f32::from(list.bounds().size.height);
    (high > 0.).then(|| (high, -f32::from(list.offset().y)))
}

/// How much is seen of the row that begins there in the list.
pub(super) fn row_seen(list: &ScrollHandle, top: f32) -> f32 {
    stands(list).map_or(1., |(high, by)| seen(high + by - top - ROW / 2.))
}

/// Scrolls no further than it takes to have that row over the bar. False when the list was not drawn yet.
pub(super) fn show(list: &ScrollHandle, top: f32) -> bool {
    let Some((high, by)) = stands(list) else {
        return false;
    };
    let most = (top + ROW + ROOM - high).max(0.);
    let to = by.min(top).max(most);
    list.set_offset(gpui::point(list.offset().x, px(-to)));
    true
}

impl Board {
    /// It is there while something plays, or rests, and what was searched for is looked at.
    pub(super) fn has_foot(&self) -> bool {
        let player = self.player();
        let plays = player.shown().is_some_and(|z| z.playing.is_some());
        drop(player);
        plays && self.is_searching()
    }

    /// Draws once more when `list` was not there yet: only then is it known which of its rows are under the bar.
    pub(super) fn settles(&self, list: &ScrollHandle, cx: &Context<Self>) -> Option<AnyElement> {
        if stands(list).is_some() {
            return None;
        }
        let board = cx.weak_entity();
        let again = move |_: &mut Window, cx: &mut App| {
            let _ = board.update(cx, |_, cx| cx.notify());
        };
        let once = gpui::canvas(
            move |_, window, _| window.on_next_frame(again),
            |_, _, _, _| (),
        );
        Some(once.absolute().size_0().into_any_element())
    }

    pub(super) fn foot(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if !self.has_foot() {
            return None;
        }
        let (zone, live) = {
            let player = self.player();
            (player.shown().cloned()?, player.live().is_some())
        };
        let tint = self.tint().color;
        let wash = tint.opacity(if theme::dark() { 0.11 } else { 0.065 });
        let shade =
            |light: f32, dark: f32| gpui::black().opacity(if theme::dark() { dark } else { light });
        let bar = div()
            .debug_selector(|| "foot".into())
            .group("foot")
            .relative()
            .w(px(WIDE))
            .h(px(HIGH))
            .flex()
            .items_center()
            .gap(px(16.))
            .px(px(8.))
            .rounded(px(18.))
            .border_1()
            .border_color(theme::rim())
            .bg(linear_gradient(
                180.,
                linear_color_stop(theme::foot(), 0.),
                linear_color_stop(theme::foot_under(), 1.),
            ))
            .shadow(vec![
                BoxShadow::new(px(0.), px(1.), shade(0.05, 0.34)).blur_radius(px(1.)),
                BoxShadow::new(px(0.), px(8.), shade(0.09, 0.4)).blur_radius(px(12.)),
                BoxShadow::new(px(0.), px(16.), shade(0.05, 0.1)).blur_radius(px(18.)),
            ])
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded(px(17.))
                    .bg(linear_gradient(
                        90.,
                        linear_color_stop(wash, 0.),
                        linear_color_stop(tint.opacity(0.), 0.42),
                    )),
            )
            .child(self.foot_song(&zone, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(1.))
                    .child(self.foot_keys(&zone, live, cx))
                    .child(self.foot_line(&zone, live, cx)),
            )
            .child(self.foot_sound(&zone, live, cx));
        // All along the foot: what is beside the bar and under it is hardly seen there, and not to be pressed either.
        let place = div().absolute().left_0().right_0().bottom_0().h(px(ROOM));
        let place = place.pb(px(UNDER)).block_mouse_except_scroll();
        Some(place.flex().items_end().justify_center().child(bar))
    }

    /// The song, which is the way back to all of it.
    fn foot_song(&self, zone: &Zone, cx: &mut Context<Self>) -> impl IntoElement {
        let lines = zone.playing.as_ref().map(|p| &p.lines);
        let title = lines.and_then(|l| l.line1.clone());
        let title = title.unwrap_or(tr!("未知曲目", "Unknown Track").into());
        let by = lines.and_then(|l| l.line2.clone()).unwrap_or_default();
        let on_tv = matches!(self.tube(), Some(Standing { tv: Some(_), .. }));
        let picture = self.covers.large().map(|l| l.picture.clone());
        let back = cx.listener(|board, _: &ClickEvent, _, cx| board.go_aside(true, cx));
        div()
            .id("foot-song")
            .debug_selector(|| "foot-song".into())
            .relative()
            .w(px(SIDE))
            .h(px(42.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .pl(px(2.))
            .pr(px(8.))
            .rounded(px(12.))
            .cursor_pointer()
            .hover(|s| s.bg(theme::fill()))
            .active(|s| s.opacity(0.72))
            .tooltip(tip(tr!("回到播放器", "Back to Player")))
            .on_click(back)
            .child(cover(picture, 38., 10.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .line_height(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .text_size(px(11.5))
                            .line_height(px(16.))
                            .text_color(theme::soft())
                            .when(on_tv, |d| d.child(icon(icons::tv, 13., self.tint().color)))
                            .child(div().min_w_0().truncate().child(by)),
                    ),
            )
    }

    fn foot_keys(&self, zone: &Zone, live: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let main = zone.main().filter(|_| live);
        let (of, words) = match main {
            Some("pause") => (icons::pause, tr!("暂停", "Pause")),
            Some("stop") => (icons::stop, tr!("停止", "Stop")),
            _ => (icons::play, tr!("播放", "Play")),
        };
        let control = |what: &'static str| {
            cx.listener(move |board: &mut Board, _: &ClickEvent, _, _| {
                board.player().control(what);
            })
        };
        let previous = (zone.previous && live).then(|| control("previous"));
        let next = (zone.next && live).then(|| control("next"));
        let main = main.map(control);
        div()
            .h(px(28.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(button(
                "foot-previous",
                icons::previous,
                (28., 18.),
                tr!("上一首", "Previous"),
                previous,
            ))
            .child(button("foot-main", of, (28., 24.), words, main))
            .child(button(
                "foot-next",
                icons::next,
                (28., 18.),
                tr!("下一首", "Next"),
                next,
            ))
    }

    /// How far it is, or what there is to say instead.
    fn foot_line(&self, zone: &Zone, live: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let line = div().w_full().max_w(px(LINE)).min_h(px(15.)).flex_none();
        let line = line.flex().items_center().justify_center().gap(px(8.));
        if let Some(words) = self.no_bar(Some(zone), true) {
            let words = div().min_w_0().truncate().child(words);
            let line = line.text_size(px(11.)).text_color(theme::soft());
            return line.child(words).children(self.ad_pills(cx));
        }
        let look = Line {
            thin: 2.5,
            thick: 5.,
            ..Line::of(self.tint().color)
        };
        let Some((at, length, wind)) = self.wind(Some(zone), live, look, cx) else {
            let dot = div().size(px(6.)).rounded_full().bg(theme::live());
            let line = line.text_size(px(11.)).text_color(theme::live());
            return line.child(dot).child(tr!("直播", "Live"));
        };
        let beside = |seconds: String| {
            div()
                .min_w(px(32.))
                .flex_none()
                .text_size(px(10.5))
                .line_height(px(15.))
                .text_color(theme::soft())
                .opacity(0.62)
                .group_hover("foot", |s| s.opacity(1.))
                .child(seconds)
        };
        line.child(beside(time(at)).text_right())
            .child(wind)
            .child(beside(format!("−{}", time(length - at))))
    }

    /// How loud, and the other way back.
    fn foot_sound(&self, zone: &Zone, live: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = zone.muted() == Some(true);
        let look = Line {
            thin: 3.,
            thick: 5.,
            ..Line::of(theme::text().opacity(if muted { 0.2 } else { 0.5 }))
        };
        let line = div().flex_1().min_w_0().h(px(28.));
        let line = line.flex().items_center().justify_end().gap(px(6.));
        let line = match (self.ways_out(cx), &zone.outputs[..]) {
            (Some(ways), _) => line.child(div().flex_none().child(ways)),
            (None, []) => line,
            (None, [one]) => line.child(self.mute_button(Some(zone), live, cx)).child(
                div()
                    .w(px(82.))
                    .flex_none()
                    .flex()
                    .child(self.volume("volume", None, one, look, live, cx)),
            ),
            (None, several) => line
                .child(self.mute_button(Some(zone), live, cx))
                .child(
                    div()
                        .flex_none()
                        .child(self.all_volumes(None, several, live, cx)),
                )
                .child(faint(super::panel::speakers(several.len())).flex_none()),
        };
        let back = cx.listener(|board, _: &ClickEvent, _, cx| board.go_aside(true, cx));
        div()
            .relative()
            .w(px(SIDE))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(line)
            .child(button(
                "foot-open",
                icons::open,
                (30., 17.),
                tr!("回到播放器", "Back to Player"),
                Some(back),
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_is_seen_less_the_further_it_is_under_the_bar() {
        assert_eq!(seen(ROOM + ROW / 2.), 1.);
        let half = seen(UNDER + HIGH);
        assert!(0. < half && half < 0.5, "{half}");
        assert_eq!((seen(UNDER + HIGH / 2.), seen(-40.)), (0., 0.));
    }
}
