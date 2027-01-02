//! What is on top of the rest until something else is pressed: where to play, two menus; and what is said for a moment.

use gpui::{point, AnyElement, ClickEvent, Modifiers, MouseDownEvent};

use super::icons::{self, icon};
use super::parts::{bar, button, button_in, plain, shadow, tip, Line};
use super::*;
use crate::finder::Kind;
use crate::keys::Combo;
use crate::tube::shelf::{HEARTS, NEVERS};
use crate::zones::{Output, State, Zone};

fn menu_wide() -> f32 {
    match lang::current() {
        lang::Lang::Zh => 188.,
        lang::Lang::En => 236.,
    }
}
pub(super) const LINE: f32 = 34.;
/// This near to where a volume is, a press is on its knob.
const KNOB: f32 = 7.;
/// What a notch of the wheel moves a volume by at the least, as a part of all there is, and how far a notch is.
const WHEEL: f64 = 0.02;
const NOTCH: f64 = 60.;

/// The keys as they are written, or why they cannot be a hotkey.
pub fn combo(mods: &Modifiers, key: &str) -> Result<String, Text> {
    // Shift and 5 come as a percent sign, without the Shift.
    let digit = match key.chars().next() {
        Some(sign) if key.len() == sign.len_utf8() => crate::win::digit(sign),
        _ => None,
    };
    let mut text = String::new();
    let held = [
        (mods.control, "Ctrl+"),
        (mods.alt, "Alt+"),
        (mods.shift || digit.is_some(), "Shift+"),
        (mods.platform, "Win+"),
    ];
    for (_, name) in held.iter().filter(|h| h.0) {
        text += name;
    }
    if held.iter().filter(|h| h.0).count() < 2 {
        return Err(Text::new(
            "要有 Ctrl、Alt、Shift、Win 里的至少两个",
            "Use at least two of Ctrl, Alt, Shift, and Win",
        ));
    }
    match digit {
        Some(digit) => text.push(digit),
        None => text += key,
    }
    let combo = Combo::read(&text).ok_or(Text::new(
        "这个键不能用，换一个",
        "This key can’t be used. Choose a different one",
    ))?;
    Ok(combo.to_string())
}

pub(super) fn sheet() -> gpui::Div {
    div()
        .absolute()
        .occlude()
        .p(px(6.))
        .rounded(px(12.))
        .bg(theme::raised())
        .border_1()
        .border_color(theme::line())
        .shadow(shadow(gpui::black().opacity(0.28), 12., 36.))
}

pub(super) fn rule() -> gpui::Div {
    div().h(px(1.)).mx(px(8.)).my(px(6.)).bg(theme::line())
}

impl Board {
    pub(super) fn over(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let over = self.over.clone()?;
        let sheet = match over {
            Over::Code => self.code_sheet(window, cx),
            Over::Devices if self.panel.is_some() => self.places(window, cx),
            Over::Devices => self.devices(window, cx),
            Over::More => self.more(window, cx),
            Over::Sites => self.sites(window, cx),
            Over::Screens => self.screens_sheet(window, cx),
            Over::Who => self.who_sheet(window, cx),
            Over::Save => self.save_sheet(window, cx),
            Over::Entry(entry, at) => self.entry_menu(*entry, at, window, cx),
        };
        let away = cx.listener(|board, _: &MouseDownEvent, _, cx| {
            board.leave_code(None);
            cx.notify();
        });
        Some(
            div()
                .id("over")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .on_mouse_down(MouseButton::Left, away)
                .child(sheet),
        )
    }

    /// How loud one output is: a bar where it says so, and else a step at a time.
    pub(super) fn volume(
        &self,
        id: &str,
        zone: Option<&str>,
        output: &Output,
        look: Line,
        live: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(volume) = &output.volume else {
            let fixed = div().flex_1().text_size(px(11.)).text_color(theme::soft());
            return fixed
                .child(tr!("固定音量", "Fixed volume"))
                .into_any_element();
        };
        let Some(part) = volume.part() else {
            return self
                .all_volumes(zone, std::slice::from_ref(output), live, cx)
                .into_any_element();
        };
        let place: Rc<Cell<Bounds<Pixels>>> = Rc::default();
        let (of, at) = (output.id.clone(), place.clone());
        let zone = zone.map(String::from);
        let within = zone.clone();
        let press = cx.listener(move |board, e: &MouseDownEvent, window, cx| {
            let place = at.get();
            // Taken by its knob it does not move yet. Beside that it is there at once.
            let off = e.position.x - place.left() - place.size.width * part as f32;
            let on = off.abs() <= px(KNOB);
            board.held = Some(Held::Volume {
                zone: within.clone(),
                output: of.clone(),
                place,
                off: if on { off } else { px(0.) },
            });
            if !on {
                board.pull(e.position, window, cx);
            }
            cx.notify();
        });
        let held = match &self.held {
            Some(Held::Volume {
                zone: within,
                output: of,
                ..
            }) => *of == output.id && *within == zone,
            _ => false,
        };
        let look = Line { held, ..look };
        let of = output.id.clone();
        let wheel = cx.listener(move |board, e: &gpui::ScrollEvent, _, cx| {
            board.turn(zone.as_deref(), &of, e.delta);
            cx.stop_propagation();
            cx.notify();
        });
        let words = volume.shown().unwrap_or_default();
        bar(
            id.to_string(),
            part as f32,
            place,
            look,
            live.then_some(press),
        )
        .h(px(24.))
        .when(live, |d| d.on_scroll(wheel))
        .tooltip(tip(trf!("音量 {words}", "Volume: {words}")))
        .into_any_element()
    }

    /// The wheel was turned over that volume. A touchpad tells it in small bits, which count once they are a step.
    fn turn(&mut self, zone: Option<&str>, output: &str, by: gpui::ScrollDelta) {
        let by = f64::from(f32::from(by.pixel_delta(px(20.)).y)) / NOTCH;
        if by == 0. || self.held.is_some() {
            return;
        }
        let left = self.turned;
        let mut player = self.player();
        let Some(volume) = player.volume(zone, output) else {
            return;
        };
        let (Some(part), Some(step)) = (volume.part(), volume.step_part()) else {
            return;
        };
        let may = volume.may(by > 0.);
        let left = if left * by < 0. { 0. } else { left };
        let all = left + by * WHEEL.max(step);
        let steps = (all / step + 1e-6 * by.signum()).trunc();
        if may && steps != 0. {
            player.hold_in(zone, output, part + steps * step);
            player.let_go();
        }
        drop(player);
        self.turned = if may { all - steps * step } else { 0. };
    }

    /// One step quieter or louder for all of these.
    pub(super) fn all_volumes(
        &self,
        zone: Option<&str>,
        outputs: &[Output],
        live: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let step = |up: bool| {
            let may = |o: &&Output| o.volume.as_ref().is_some_and(|v| v.may(up));
            let able: Vec<String> = outputs.iter().filter(may).map(|o| o.id.clone()).collect();
            let zone = zone.map(String::from);
            (live && !able.is_empty()).then(|| {
                cx.listener(move |board: &mut Board, _: &ClickEvent, _, _| {
                    // Those that are in the zone still. The player leaves the others alone.
                    for output in &able {
                        board.player().nudge_in(zone.as_deref(), output, up);
                    }
                })
            })
        };
        let (less, more) = (step(false), step(true));
        div()
            .flex_1()
            .flex()
            .gap(px(4.))
            .child(button(
                "quieter",
                icons::minus,
                (28., 16.),
                tr!("小声一点", "Quieter"),
                less,
            ))
            .child(button(
                "louder",
                icons::plus,
                (28., 16.),
                tr!("大声一点", "Louder"),
                more,
            ))
    }

    /// Where it plays: the outputs that play the same, those that could, and the other zones.
    fn devices(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(standing) = self.tube() {
            return self.tube_places(standing, window, cx);
        }
        let (zone, joinable, others, live) = {
            let player = self.player();
            let zone = player.shown().cloned();
            let joinable = player.joinable().into_iter();
            let joinable: Vec<String> = joinable.map(|(_, o)| o.id.clone()).collect();
            let all = player.view().zones().map(|z| z.all.clone());
            let shown = zone.as_ref().map(|z| z.id.clone());
            let other = |z: &Zone| Some(&z.id) != shown.as_ref();
            let others: Vec<Zone> = all.unwrap_or_default().into_iter().filter(other).collect();
            let live = matches!(player.view(), View::Zones(_));
            (zone, joinable, others, live)
        };
        let tint = self.tint();
        let tick = |on: bool| {
            let round = div()
                .size(px(20.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full();
            match on {
                true => round.bg(tint.color).child(icon(icons::tick, 14., tint.on)),
                false => round.border_1().border_color(theme::faint()),
            }
        };
        let line = || {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .min_h(px(44.))
                .px(px(8.))
                .py(px(4.))
                .rounded(px(8.))
        };
        let mut lines: Vec<AnyElement> = Vec::new();
        let outputs = zone.as_ref().map_or(&[][..], |z| &z.outputs);
        for (n, output) in outputs.iter().enumerate() {
            let (id, sleeps) = (output.id.clone(), output.sleeps());
            let part = cx.listener(move |board, _: &ClickEvent, _, cx| {
                board.player().part(&id);
                cx.notify();
            });
            let ticked = div()
                .id(("part", n))
                .debug_selector(|| format!("part-{n}"))
                .child(tick(true));
            let ticked = match outputs.len() > 1 && live {
                true => ticked
                    .cursor_pointer()
                    .tooltip(tip(tr!("不再一起播放", "Remove from the group")))
                    .on_click(part),
                false => ticked,
            };
            let id = output.id.clone();
            let power = sleeps.filter(|_| live).map(|sleeps| {
                let words = if sleeps {
                    tr!("唤醒", "Wake")
                } else {
                    tr!("待机", "Standby")
                };
                let switch = cx.listener(move |board: &mut Board, _: &ClickEvent, _, _| {
                    board.player().sleep(&id, !sleeps);
                });
                let said = format!("power-{n}").into();
                button_in(said, "power", icons::power, (28., 16.), words, Some(switch))
            });
            let mut name = output.name.clone();
            if sleeps == Some(true) {
                name += tr!("（待机中）", " (on standby)");
            }
            let volume = self.volume(&format!("volume-{n}"), None, output, plain(), live, cx);
            lines.push(
                line()
                    .id(("output", n))
                    .child(ticked)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(name))
                            .child(div().h(px(18.)).flex().items_center().child(volume)),
                    )
                    .children(power)
                    .into_any_element(),
            );
        }
        if !lines.is_empty() && !others.is_empty() {
            lines.push(rule().into_any_element());
        }
        let moves = live && zone.as_ref().is_some_and(|z| z.queue != Some(0));
        let mut joins = 0usize;
        // An empty round is there to be ticked.
        let mut join = |output: &Output, cx: &mut Context<Self>| {
            let (id, n) = (output.id.clone(), joins);
            joins += 1;
            let join = cx.listener(move |board: &mut Board, _: &ClickEvent, _, _| {
                board.player().join(&id);
            });
            div()
                .id(("join", n))
                .debug_selector(|| format!("join-{n}"))
                .child(tick(false))
                .when(live, |d| {
                    d.cursor_pointer()
                        .tooltip(tip(tr!("一起播放", "Play the same music here")))
                        .on_click(move |e, window, cx| {
                            cx.stop_propagation();
                            join(e, window, cx);
                        })
                })
                .into_any_element()
        };
        for (n, other) in others.iter().enumerate() {
            let id = other.id.clone();
            let choose = cx.listener(move |board, _: &ClickEvent, window, cx| {
                board.over = None;
                board.player().choose_zone(&id);
                board.changed(window, cx);
            });
            let id = other.id.clone();
            let transfer = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                board.over = None;
                board.player().transfer(&id);
                cx.notify();
            });
            let song = other.playing.as_ref().and_then(|p| p.lines.line1.clone());
            let does = match (other.state, song) {
                (State::Playing, Some(song)) => trf!("正在播放「{song}」", "Playing “{song}”"),
                (State::Playing, None) => tr!("正在播放", "Playing").into(),
                _ => tr!("未在播放", "Not playing").into(),
            };
            let can = |o: &&Output| joinable.contains(&o.id);
            let before = match other.outputs.as_slice() {
                [one] if can(&one) => join(one, cx),
                _ => div()
                    .size(px(20.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(icons::speaker, 16., theme::soft()))
                    .into_any_element(),
            };
            lines.push(
                line()
                    .id(("zone", n))
                    .debug_selector(|| format!("zone-{n}"))
                    .when(live, |d| {
                        d.cursor_pointer()
                            .hover(|s| s.bg(theme::fill()))
                            .on_click(choose)
                    })
                    .child(before)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(other.name.clone()))
                            .child(small(&does)),
                    )
                    .when(moves, |d| {
                        d.child(
                            div()
                                .id(("move", n))
                                .debug_selector(|| format!("move-{n}"))
                                .flex_none()
                                .px(px(8.))
                                .py(px(4.))
                                .rounded(px(6.))
                                .text_size(px(12.))
                                .text_color(tint.color)
                                .hover(|s| s.bg(theme::fill()))
                                .tooltip(tip(tr!(
                                    "把现在的音乐转到这里",
                                    "Move the current music here"
                                )))
                                .on_click(move |e, window, cx| {
                                    cx.stop_propagation();
                                    transfer(e, window, cx);
                                })
                                .child(tr!("转到这里", "Move Here")),
                        )
                    })
                    .into_any_element(),
            );
            // Of a group each by itself.
            for output in other.outputs.iter().filter(|_| other.outputs.len() > 1) {
                if can(&output) {
                    let round = join(output, cx);
                    let name = div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(output.name.clone());
                    let line = line().pl(px(38.)).child(round).child(name);
                    lines.push(line.into_any_element());
                }
            }
        }
        let is_roon = self.player().source() == Source::Roon;
        if live && is_roon {
            if !lines.is_empty() {
                lines.push(rule().into_any_element());
            }
            lines.push(self.here_line(cx));
        }
        let high = window.viewport_size().height - px(76.);
        sheet()
            .left(px(12.))
            .bottom(px(56.))
            .w(px(296.))
            .child(
                div()
                    .id("places")
                    .max_h(high)
                    .overflow_y_scroll()
                    .children(lines),
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .into_any_element()
    }

    /// Where the music can come from, and where it does.
    fn source_lines(&self, cx: &mut Context<Self>) -> Vec<gpui::Stateful<gpui::Div>> {
        let (source, externals, active_ext) = {
            let player = self.player();
            (
                player.source(),
                player.externals().to_vec(),
                player.ext_active().map(String::from),
            )
        };
        let to = |id, of: Source, cx: &mut Context<Self>| {
            let turn = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                board.turn_to_source(of, cx);
            });
            item(id, self.called(of), source == of).on_click(turn)
        };
        let head = div().px(px(10.)).pt(px(4.)).pb(px(2.)).text_size(px(11.));
        let head = head
            .text_color(theme::soft())
            .child(tr!("音乐来源", "Music source"));
        let mut lines = vec![
            head.id("told-source"),
            to("source-roon", Source::Roon, cx),
            to("source-youtube", Source::YouTube, cx),
        ];
        for (idx, ext) in externals.into_iter().enumerate() {
            let ext_id = ext.id.clone();
            let label = ext.display_name().to_string();
            let on = source == Source::External
                && (active_ext.as_deref() == Some(ext_id.as_str())
                    || (active_ext.is_none() && idx == 0));
            let click_id = ext_id.clone();
            let turn = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                board.turn_to_ext(click_id.clone(), cx);
            });
            let sel = format!("source-ext-{ext_id}");
            lines.push(
                div()
                    .id(("source-ext-menu", idx))
                    .debug_selector(move || sel.clone())
                    .h(px(LINE))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .rounded(px(7.))
                    .hover(|s| s.bg(theme::fill()))
                    .child(label)
                    .when(on, |d| d.child(icon(icons::tick, 15., theme::text())))
                    .on_click(turn),
            );
        }
        lines
    }

    /// The strips there are to choose from, and the one that is shown.
    fn strip_lines(&self, cx: &mut Context<Self>) -> [gpui::Stateful<gpui::Div>; 4] {
        let is = self.player().look().classic;
        let to = |id, words, classic: bool, cx: &mut Context<Self>| {
            let turn = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                board.chose(|look| look.classic = classic, cx);
            });
            item(id, words, is == classic).on_click(turn)
        };
        let head = div().px(px(10.)).pt(px(4.)).pb(px(2.)).text_size(px(11.));
        let head = head
            .text_color(theme::soft())
            .child(tr!("输入框上方的长条", "Strip above the input box"));
        [
            rule().id("rule-strip"),
            head.id("told-strip"),
            to("strip-words", tr!("三行歌词", "Three Lines"), false, cx),
            to("strip-classic", tr!("经典", "Classic"), true, cx),
        ]
    }

    fn more(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (look, asked, strip, apart) = {
            let player = self.player();
            let (sites, strip) = (player.sites(), player.has_strip());
            (player.look(), sites, strip, player.apart)
        };
        let front = look.front;
        let front_ = cx.listener(|board, _: &ClickEvent, window, cx| board.front(window, cx));
        let lyrics = cx.listener(|board, _: &ClickEvent, _, cx| board.lyrics(cx));
        let keys = cx.listener(|board, _: &ClickEvent, _, cx| {
            (board.over, board.keys) = (None, true);
            cx.notify();
        });
        let leave = cx.listener(|board, _: &ClickEvent, _, cx| {
            board.over = None;
            board.player().order(Order::Leave);
            cx.notify();
        });
        let panel = self.panel.is_some();
        let keys = item("keys", tr!("全局快捷键", "Global Shortcuts"), false).on_click(keys);
        let mut keys = (!apart).then_some(keys);
        let mut lines = Vec::new();
        if !panel {
            // In the panel they are under the cover.
            lines.extend(self.source_lines(cx));
            lines.push(rule().id("rule-source"));
        }
        if panel {
            let away = cx.listener(|board, _: &ClickEvent, _, cx| board.shrink(cx));
            lines.push(
                item("small", tr!("收成小窗口", "Switch to Mini Player"), false).on_click(away),
            );
        } else {
            lines.extend(keys.take());
        }
        let words = match panel {
            true => tr!("小窗口保持在最前面", "Keep Mini Player on Top"),
            false => tr!("保持在最前面", "Keep on Top"),
        };
        lines.push(item("front", words, front).on_click(front_));
        if !apart && (strip || panel) {
            // Said where it is switched off and on.
            let told = div().px(px(10.)).pb(px(6.)).text_size(px(11.));
            let told = told.text_color(theme::soft()).child(asked.told());
            let sites = cx.listener(|board, _: &ClickEvent, _, cx| {
                board.over = Some(Over::Sites);
                cx.notify();
            });
            lines.extend([
                rule().id("rule-lyrics"),
                item("lyrics", tr!("显示歌词", "Show Lyrics"), look.lyrics).on_click(lyrics),
                item(
                    "sites",
                    tr!("歌词来源和翻译…", "Lyrics Sources & Translation…"),
                    false,
                )
                .on_click(sites),
                told.id("told-lyrics")
                    .debug_selector(|| "told-lyrics".into()),
            ]);
        }
        if !apart && strip {
            lines.extend(self.strip_lines(cx));
        }
        lines.push(rule().id("rule"));
        let screens = cx.listener(|board, _: &ClickEvent, _, cx| board.open_screens(cx));
        let on = self.has_screen();
        lines.push(item("screens", tr!("在电视上播放…", "Play on TV…"), on).on_click(screens));
        lines.extend(keys);
        let source = self.player().source();
        match source {
            Source::External => {
                let reload = cx.listener(|board, _: &ClickEvent, _, cx| {
                    board.over = None;
                    board.player().order(Order::ReloadExt);
                    cx.notify();
                });
                lines.push(
                    item(
                        "reload-ext",
                        tr!("重新加载外部音源", "Reload External Sources"),
                        false,
                    )
                    .on_click(reload),
                );
            }
            Source::Roon => {
                let afar = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                    board.chose(|look| look.afar = !look.afar, cx);
                });
                if !apart {
                    lines.push(
                        item(
                            "afar",
                            tr!("媒体键也管别处的音箱", "Media Keys Control All Speakers"),
                            look.afar,
                        )
                        .on_click(afar),
                    );
                }
                lines.push(
                    item(
                        "leave",
                        tr!("更换 Roon Server", "Change Roon Server"),
                        false,
                    )
                    .on_click(leave),
                );
            }
            Source::YouTube => {
                if let Some(now) = self.tube() {
                    let compat = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                        board.over = None;
                        board.player().order(Order::Compat(!now.compat));
                        cx.notify();
                    });
                    let told = div().px(px(10.)).pb(px(6.)).text_size(px(11.));
                    let told = told.text_color(theme::soft());
                    let told = told.child(tr!("用看不见的网页播放，可能有广告。默认方式放不了时再打开", "Plays through a hidden webpage and may have ads. Turn it on only if songs won’t play the usual way."));
                    let sign = cx.listener(move |board: &mut Board, _: &ClickEvent, window, cx| {
                        if !now.signed {
                            return board.sign_in(window, cx);
                        }
                        board.over = None;
                        board.finder.clear();
                        board.player().order(Order::SignOut);
                        cx.notify();
                    });
                    let words = if now.signed {
                        tr!("退出 Google 登录", "Sign Out of Google")
                    } else {
                        tr!("登录 Google", "Sign In to Google")
                    };
                    let taste =
                        cx.listener(|board, _: &ClickEvent, _, cx| board.turn_to_taste(true, cx));
                    let forget = cx.listener(|board, _: &ClickEvent, _, cx| {
                        board.over = None;
                        board.player().order(Order::Forget);
                        cx.notify();
                    });
                    lines.extend([
                        item("sign", words, false).on_click(sign),
                        item("taste", tr!("我的口味", "My Taste"), false).on_click(taste),
                    ]);
                    if !apart {
                        lines.extend([
                            item(
                                "forget",
                                tr!("清空听歌记录", "Clear Listening History"),
                                false,
                            )
                            .on_click(forget),
                            rule().id("rule-compat"),
                            item(
                                "compat",
                                tr!("兼容播放模式", "Compatibility Mode"),
                                now.compat,
                            )
                            .on_click(compat),
                            told.id("told-compat"),
                        ]);
                    }
                }
            }
        }
        if apart {
            let where_ = tr!(
                "歌词、长条、快捷键：管理中心 › 我的扩展 › 音乐",
                "Lyrics, strip, and shortcuts are in Management Center › My Extensions › Music."
            );
            let told = div().px(px(10.)).py(px(6.)).text_size(px(11.));
            let told = told.text_color(theme::soft()).child(where_);
            lines.extend([
                rule().id("rule-apart"),
                told.id("apart").debug_selector(|| "apart".into()),
            ]);
        }
        menu(self.under_more(window), lines, window)
    }

    pub(super) fn under_more(&self, window: &Window) -> Point<Pixels> {
        let from_right = if self.panel.is_some() { 24. } else { 12. };
        let right = window.viewport_size().width - px(from_right + menu_wide());
        point(right, px(46.))
    }

    /// Who is asked for the words, and what is told of that.
    fn sites(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let look = self.player().look();
        let turn = |id, words, is: bool, what: fn(&mut Look) -> &mut bool| {
            let turn = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                board.chose(|look| *what(look) = !is, cx);
                // Two may be switched one after another.
                board.over = Some(Over::Sites);
            });
            item(id, words, is).on_click(turn)
        };
        let says = |id: &'static str, text: &'static str| {
            let says = div().px(px(10.)).pb(px(6.)).text_size(px(11.));
            says.text_color(theme::soft()).child(text).id(id)
        };
        let lines = vec![
            turn("meaning", tr!("显示翻译", "Show Translation"), look.meaning, |l| &mut l.meaning),
            says("told-meaning", tr!("中文意思放在歌词下面", "Puts the meaning in Chinese under the lyrics.")),
            turn("ruby", tr!("显示注音", "Show Phonetic Guides"), look.ruby, |l| &mut l.ruby),
            turn("roman", tr!("显示罗马拼音", "Show Romanization"), look.roman, |l| &mut l.roman),
            turn("duet", tr!("对唱分左右", "Place Duets Left and Right"), look.duet, |l| &mut l.duet),
            says("told-extra", tr!("只有部分歌词有。长条上不显示", "Only some lyrics have these. The strip doesn’t show them.")),
            turn("effects", tr!("歌词特效", "Lyrics Effects"), look.effects, |l| &mut l.effects),
            says(
                "told-effects",
                tr!("长音发光、每位歌手一种颜色、和声浮出，按歌词里写的来", "Held notes glow, each singer has a color, and backing vocals float in, as written in the lyrics."),
            ),
            rule().id("rule-sites"),
            turn("site-library", "FinalLyrics", look.library, |l| {
                &mut l.library
            }),
            says(
                "told-library",
                tr!("最先查，有就不再问别的。翻译和注音多半由 AI 补上。歌名、歌手、专辑和时长会发给它", "Checked first; if it has the lyrics, nothing else is asked. Most translations and phonetic guides are added by AI. It receives the title, artist, album, and length."),
            ),
            turn("site-amll", "AMLL", look.amll, |l| &mut l.amll),
            says(
                "told-amll",
                tr!("逐字时间和翻译。在本机的清单里找，只下载这首歌的歌词", "Word-by-word timing and translations. Songs are looked up in a list on this PC, and only this song’s lyrics are downloaded."),
            ),
            turn("site-lrclib", "lrclib", look.lrclib, |l| &mut l.lrclib),
            says(
                "told-lrclib",
                tr!("歌曲最多。歌名、歌手、专辑和时长会发给 lrclib.net", "Has the most songs. lrclib.net receives the title, artist, album, and length."),
            ),
            rule().id("rule-stays"),
            says(
                "told-stays",
                tr!("歌词只留在这台电脑。按了翻译，才会交给你的 Claude", "Lyrics are kept only on this PC. They go to your Claude only when you choose to translate them."),
            ),
        ];
        menu(self.under_more(window), lines, window)
    }

    fn entry_menu(
        &mut self,
        entry: Entry,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut acts = vec![
            ("now", tr!("播放", "Play"), Act::Now),
            ("after", tr!("下一首播放", "Play Next"), Act::Next),
            ("last", tr!("加到队列最后", "Add to Queue"), Act::Queue),
        ];
        if entry.opens {
            acts.insert(1, ("mixed", tr!("随机播放", "Shuffle"), Act::Shuffle));
        }
        if self.source != Source::External {
            acts.push((
                "similar",
                tr!("播放类似的音乐", "Play Similar Music"),
                Act::Radio,
            ));
        }
        if self.is_guessing() && self.is_idle() {
            // Nothing plays that it could come after.
            acts.retain(|a| a.2 != Act::Next && a.2 != Act::Queue);
        }
        if self.tube().is_some() && !entry.opens && entry.kind == Kind::Track {
            acts.push(match entry.under.as_deref() {
                Some(HEARTS) => (
                    "unlove",
                    tr!("从喜欢的歌里移除", "Remove from Favorites"),
                    Act::Unlove,
                ),
                _ => ("love", tr!("喜欢这首", "Add to Favorites"), Act::Love),
            });
            acts.push(("save-to", tr!("加到歌单…", "Add to Playlist…"), Act::Save));
            match entry.under.as_deref() {
                Some(NEVERS) => acts.push((
                    "allow",
                    tr!("可以再推荐这首", "Allow Recommending"),
                    Act::Allow,
                )),
                _ if self.is_guessing() => {
                    acts.push(("never", tr!("不再推荐这首", "Don’t Recommend"), Act::Never))
                }
                _ => {}
            }
        }
        let high = LINE * acts.len() as f32 + 14.;
        let lines = acts.into_iter().map(|(id, words, act)| {
            let entry = entry.clone();
            let press = cx.listener(move |board, _: &ClickEvent, _, cx| match act {
                Act::Love | Act::Unlove | Act::Never | Act::Allow => board.judge(&entry, act, cx),
                act => board.act(&entry, act, cx),
            });
            item(id, words, false).on_click(press)
        });
        let lines = lines.collect();
        // All of it is to be seen.
        let room = window.viewport_size();
        let wide = menu_wide();
        let left = (at.x - px(wide)).min(room.width - px(wide + 8.));
        let top = at.y.min(room.height - px(high + 8.));
        menu(point(left.max(px(8.)), top.max(px(8.))), lines, window)
    }

    pub(super) fn toast(&self, small: bool) -> Option<impl IntoElement> {
        let told = self.toast.as_ref()?;
        let left = if small { 0. } else { SMALL };
        Some(
            div()
                .absolute()
                .bottom(px(match small {
                    true if self.has_foot() => foot::ROOM,
                    true => 60.,
                    false => 16.,
                }))
                .left(px(left))
                .right_0()
                .flex()
                .justify_center()
                .px(px(16.))
                .child(
                    div()
                        .debug_selector(|| "toast".into())
                        .px(px(14.))
                        .py(px(8.))
                        .rounded(px(10.))
                        .bg(theme::raised())
                        .border_1()
                        .border_color(theme::line())
                        .shadow(shadow(gpui::black().opacity(0.2), 6., 20.))
                        .child(told.text.to_string()),
                ),
        )
    }
}

pub(super) fn small(text: &str) -> gpui::Div {
    div()
        .truncate()
        .text_size(px(11.))
        .line_height(px(16.))
        .text_color(theme::soft())
        .child(text.to_string())
}

pub(super) fn item(
    id: &'static str,
    words: impl Into<gpui::SharedString>,
    ticked: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(|| id.into())
        .h(px(LINE))
        .px(px(10.))
        .flex()
        .items_center()
        .justify_between()
        .rounded(px(7.))
        .hover(|s| s.bg(theme::fill()))
        .child(words.into())
        .when(ticked, |d| d.child(icon(icons::tick, 15., theme::text())))
}

/// Where the window is too low for all of it, it scrolls.
pub(super) fn menu(
    at: Point<Pixels>,
    lines: Vec<gpui::Stateful<gpui::Div>>,
    window: &Window,
) -> AnyElement {
    sheet()
        .id("menu")
        .debug_selector(|| "menu".into())
        .max_h(window.viewport_size().height - at.y - px(8.))
        .overflow_y_scroll()
        .left(at.x)
        .top(at.y)
        .w(px(menu_wide()))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .children(lines)
        .into_any_element()
}
