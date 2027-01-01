//! The left side: what plays, and what is done with it most.

use gpui::{img, Animation, AnimationExt, MouseDownEvent, WindowControlArea};

use super::icons::{self, icon};
use super::parts::{bar, button, cover, plain, shadow, time, tip, Line};
use super::*;
use crate::zones::{State, Zone};

/// Room beside the cover.
const EDGE: f32 = 32.;
const COVER: f32 = 256.;
/// While nothing plays.
const LESS: f32 = 232.;

impl Board {
    pub(super) fn now(&mut self, small: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let (zone, live) = {
            let player = self.player();
            (player.shown().cloned(), player.live().is_some())
        };
        let large = self.covers.large().cloned();
        let glow = large.as_ref().map(|l| {
            img(l.glow.clone())
                .absolute()
                .left(px(-72.))
                .top(px(-96.))
                .size(px(500.))
                .opacity(if theme::dark() { 0.5 } else { 0.42 })
        });
        let plays = zone
            .as_ref()
            .is_some_and(|z| matches!(z.state, State::Playing | State::Loading));
        let picture = large.map(|l| l.picture);
        let shade = gpui::black().opacity(if picture.is_some() { 0.22 } else { 0. });
        let (from, to) = if plays { (LESS, COVER) } else { (COVER, LESS) };
        let picture = cover(picture, to, 12.)
            .shadow(shadow(shade, 10., 28.))
            .with_animation(
                ("cover", usize::from(plays)),
                Animation::new(Duration::from_millis(260)).with_easing(|t| 1. - (1. - t).powi(3)),
                move |cover, t| cover.size(px(from + (to - from) * t)),
            );
        let top = div()
            .w(px(COVER))
            .h(px(COVER))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .window_control_area(WindowControlArea::Drag)
            .child(picture);
        div()
            .relative()
            .w(px(SMALL))
            .when(small, |d| d.w_full())
            .h_full()
            .flex_none()
            .overflow_hidden()
            .bg(theme::base())
            .children(glow)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(px(28.))
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .pt(px(28.))
                    .pb(px(16.))
                    .px(px(EDGE))
                    // In a tall window it stays together.
                    .child(div().flex_1().max_h(px(120.)))
                    .child(top)
                    .child(self.what(zone.as_ref(), live, small, cx))
                    .child(div().flex_1())
                    .child(self.sound(zone.as_ref(), live, cx)),
            )
            .when(small && self.fold.is_none(), |d| d.child(self.corner(cx)))
    }

    /// The window's own buttons, while there is no other side that has them.
    fn corner(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let unfold = cx.listener(|board, _, window, cx| board.fold(window, cx));
        let close = cx.listener(|_, _, window: &mut Window, _| window.remove_window());
        div()
            .absolute()
            .top(px(2.))
            .right(px(4.))
            .flex()
            .invisible()
            .group_hover("window", |s| s.visible())
            .child(button(
                "unfold",
                icons::beside,
                (26., 16.),
                tr!("展开", "Expand"),
                Some(unfold),
            ))
            .child(button(
                "close",
                icons::close,
                (26., 15.),
                tr!("关闭", "Close"),
                Some(close),
            ))
    }

    /// The names, the bar and the three buttons.
    fn what(
        &self,
        zone: Option<&Zone>,
        live: bool,
        small: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let playing = zone.and_then(|z| z.playing.as_ref());
        let line = |l: &Option<String>| l.clone().unwrap_or_default();
        let (title, by) = match playing {
            Some(playing) => {
                let lines = &playing.lines;
                let by = [line(&lines.line2), line(&lines.line3)];
                let by: Vec<String> = by.into_iter().filter(|b| !b.is_empty()).collect();
                let title = lines.line1.clone();
                (
                    title.unwrap_or(tr!("未知曲目", "Unknown Track").into()),
                    by.join(" — "),
                )
            }
            // The other side says it already.
            None if zone.is_none() && !small => Default::default(),
            None => self.instead(zone),
        };
        let length = playing.and_then(|p| p.length).filter(|l| *l >= 1.);
        let at = playing.and_then(|p| p.position).unwrap_or(0.);
        let song = self.player().song();
        let held = match self.held {
            Some(Held::Song(of, part)) if of == song => Some(part),
            _ => None,
        };
        let no_bar = self.no_bar(zone, true);
        let middle = match length.filter(|_| no_bar.is_none()) {
            Some(length) => {
                let part = held.unwrap_or((at / length) as f32);
                let at = held.map_or(at, |h| f64::from(h) * length).min(length);
                let may = live && zone.is_some_and(|z| z.seek);
                let place = self.song_bar.clone();
                let of = place.clone();
                let press = cx.listener(move |board, e: &MouseDownEvent, _, cx| {
                    let part = super::parts::part(of.get(), e.position);
                    board.held = Some(Held::Song(song, part));
                    cx.notify();
                });
                let times = div()
                    .w_full()
                    .flex()
                    .justify_between()
                    .text_size(px(11.))
                    .line_height(px(14.))
                    .text_color(theme::soft())
                    .child(time(at))
                    .child(format!("−{}", time(length - at)));
                div()
                    .w_full()
                    .child(div().flex().child(bar(
                        "song",
                        part,
                        place,
                        Line {
                            held: held.is_some(),
                            ..plain()
                        },
                        may.then_some(press),
                    )))
                    .child(times)
            }
            // What has no end has no bar, and all else keeps its place.
            None => div()
                .w_full()
                .h(px(30.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(11.))
                .text_color(theme::soft())
                .gap(px(10.))
                .when(playing.is_some(), |d| {
                    d.child(no_bar.unwrap_or(tr!("直播", "Live").into()))
                })
                .children(self.ad_pills(cx)),
        };
        let written = playing.and_then(|p| p.lines.written());
        div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .child(
                self.copies(
                    div()
                        .id("title")
                        .debug_selector(|| "title".into())
                        .mt(px(14.))
                        .max_w_full()
                        .h(px(23.))
                        .truncate()
                        .text_size(px(16.))
                        .line_height(px(23.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .when(title.chars().count() > 15, |d| {
                            d.tooltip(tip(title.clone()))
                        })
                        .child(title),
                    written.clone(),
                    cx,
                ),
            )
            .child(
                self.copies(
                    div()
                        .id("by")
                        .debug_selector(|| "by".into())
                        .max_w_full()
                        .h(px(18.))
                        .truncate()
                        .line_height(px(18.))
                        .text_color(theme::soft())
                        .when(by.chars().count() > 19, |d| d.tooltip(tip(by.clone())))
                        .child(by),
                    written,
                    cx,
                ),
            )
            .child(div().h(px(6.)))
            .child(middle)
            .child(self.buttons(zone, live, cx))
    }

    /// What there is to say when nothing plays.
    pub(super) fn instead(&self, zone: Option<&Zone>) -> (String, String) {
        let player = self.player();
        let (title, by) = match (player.view(), zone) {
            (_, Some(_)) if player.tube().is_some() => (
                tr!("想听什么？", "What do you want to hear?"),
                tr!(
                    "搜索音乐，或粘贴 YouTube 链接",
                    "Search for music or paste a YouTube link"
                )
                .into(),
            ),
            (_, Some(zone)) if zone.outputs.len() < 2 => {
                (tr!("未在播放", "Not playing"), zone.name.clone())
            }
            (_, Some(_)) => (tr!("未在播放", "Not playing"), String::new()),
            (View::Zones(zones), None) if zones.all.is_empty() => (
                tr!("没有播放区域", "No zones"),
                tr!("Roon 里没有可用的音箱", "Roon has no speakers available").into(),
            ),
            (View::Zones(_), None) => (
                tr!("在哪里播放？", "Where do you want to play?"),
                tr!("按下面的「选择音箱」", "Click Choose Speaker below").into(),
            ),
            (View::Looking, _) => (tr!("正在连接…", "Connecting…"), String::new()),
            (View::Lost(_), _) => (tr!("正在重新连接…", "Reconnecting…"), String::new()),
            (View::Found { servers, .. }, _) if servers.is_empty() => (
                tr!("没有找到 Roon Server", "No Roon Server found"),
                String::new(),
            ),
            (View::Found { .. }, _) => (
                tr!("选择 Roon Server", "Choose a Roon Server"),
                String::new(),
            ),
            (View::Waiting(_), _) => (
                tr!("在 Roon 里启用", "Enable in Roon"),
                tr!(
                    "设置 → 扩展 → FinalTools",
                    "Settings → Extensions → FinalTools"
                )
                .into(),
            ),
            (View::Refused(_), _) => (
                tr!(
                    "Roon Server 拒绝了连接",
                    "Roon Server refused the connection"
                ),
                String::new(),
            ),
        };
        (title.into(), by)
    }

    fn buttons(&self, zone: Option<&Zone>, live: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let zone = zone.filter(|_| live);
        let main = zone.and_then(Zone::main);
        let (of, words) = match main {
            Some("pause") => (icons::pause, tr!("暂停", "Pause")),
            Some("stop") => (icons::stop, tr!("停止", "Stop")),
            _ => (icons::play, tr!("播放", "Play")),
        };
        let control = |what: &'static str| {
            cx.listener(move |board: &mut Board, _: &gpui::ClickEvent, _, _| {
                board.player().control(what);
            })
        };
        let back = zone.is_some_and(|z| z.previous);
        let on = zone.is_some_and(|z| z.next);
        div()
            .mt(px(4.))
            .h(px(52.))
            .flex()
            .items_center()
            .gap(px(24.))
            .child(button(
                "previous",
                icons::previous,
                (44., 26.),
                tr!("上一首", "Previous"),
                back.then(|| control("previous")),
            ))
            .child(button("main", of, (52., 36.), words, main.map(control)))
            .child(button(
                "next",
                icons::next,
                (44., 26.),
                tr!("下一首", "Next"),
                on.then(|| control("next")),
            ))
    }

    /// The lowest line: how loud, and where.
    fn sound(&self, zone: Option<&Zone>, live: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = zone.and_then(Zone::muted).filter(|_| live);
        let of = if muted == Some(true) {
            icons::muted
        } else {
            icons::sound
        };
        let words = if muted == Some(true) {
            tr!("取消静音", "Unmute")
        } else {
            tr!("静音", "Mute")
        };
        let mute = muted.map(|muted| {
            cx.listener(move |board: &mut Board, _: &gpui::ClickEvent, _, _| {
                board.player().mute(!muted);
            })
        });
        let outputs = zone.map_or(&[][..], |z| &z.outputs);
        // One has its own volume here. How loud several are is not one number.
        let volume = match outputs {
            [one] => self
                .volume("volume", None, one, plain(), live, cx)
                .into_any_element(),
            [] => div().flex_1().into_any_element(),
            _ => self.all_volumes(None, outputs, live, cx).into_any_element(),
        };
        let name = match outputs {
            [] => tr!("选择音箱", "Choose Speaker").to_string(),
            [_] => zone.map(|z| z.name.clone()).unwrap_or_default(),
            [first, others @ ..] => format!("{} +{}", first.name, others.len()),
        };
        let zones = self.player().view().zones().map_or(0, |z| z.all.len());
        let open = matches!(self.over, Some(Over::Devices));
        let tint = self.tint();
        let (back, front) = if open {
            (tint.color, tint.on)
        } else {
            (theme::fill(), theme::text())
        };
        let pill = div()
            .id("devices")
            .debug_selector(|| "devices".into())
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .h(px(28.))
            .max_w(px(128.))
            .px(px(10.))
            .rounded_full()
            .bg(back)
            .text_size(px(12.))
            .text_color(front)
            .child(icon(self.place_icon(), 14., front))
            .child(div().truncate().child(name))
            .on_click(cx.listener(|board, _, _, cx| {
                board.over = Some(Over::Devices);
                cx.notify();
            }));
        let line = div()
            .w_full()
            .h(px(32.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.));
        if let Some(ways) = self.ways_out(cx) {
            return line.child(ways);
        }
        line.when(!outputs.is_empty(), |d| {
            d.child(
                div()
                    .ml(px(-6.))
                    .child(button("mute", of, (30., 18.), words, mute)),
            )
        })
        .child(volume)
        .when(zones > 0, |d| d.child(pill))
    }
}
