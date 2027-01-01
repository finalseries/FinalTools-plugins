//! What is on top of the rest until something else is pressed: where to play, two menus; and what is said for a moment.

use gpui::{point, AnyElement, ClickEvent, Modifiers, MouseDownEvent};

use super::icons::{self, icon};
use super::parts::{bar, button, button_in, plain, shadow, tip, Line};
use super::*;
use crate::finder::Kind;
use crate::keys::Combo;
use crate::tube::shelf::{HEARTS, NEVERS};
use crate::zones::{Output, State, Zone};

const MENU: f32 = 188.;
pub(super) const LINE: f32 = 34.;
/// This near to where a volume is, a press is on its knob.
const KNOB: f32 = 7.;
/// What a notch of the wheel moves a volume by at the least, as a part of all there is, and how far a notch is.
const WHEEL: f64 = 0.02;
const NOTCH: f64 = 60.;

/// The keys as they are written, or why they cannot be a hotkey.
pub fn combo(mods: &Modifiers, key: &str) -> Result<String, &'static str> {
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
        return Err("要有 Ctrl、Alt、Shift、Win 里的至少两个");
    }
    match digit {
        Some(digit) => text.push(digit),
        None => text += key,
    }
    let combo = Combo::read(&text).ok_or("这个键不能用，换一个")?;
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
            return fixed.child("固定音量").into_any_element();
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
        .tooltip(tip(format!("音量 {words}")))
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
                "小声一点",
                less,
            ))
            .child(button("louder", icons::plus, (28., 16.), "大声一点", more))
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
                    .tooltip(tip("不再一起播放"))
                    .on_click(part),
                false => ticked,
            };
            let id = output.id.clone();
            let power = sleeps.filter(|_| live).map(|sleeps| {
                let words = if sleeps { "唤醒" } else { "待机" };
                let switch = cx.listener(move |board: &mut Board, _: &ClickEvent, _, _| {
                    board.player().sleep(&id, !sleeps);
                });
                let said = format!("power-{n}").into();
                button_in(said, "power", icons::power, (28., 16.), words, Some(switch))
            });
            let mut name = output.name.clone();
            if sleeps == Some(true) {
                name += "（待机中）";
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
                        .tooltip(tip("一起播放"))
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
                (State::Playing, Some(song)) => format!("正在播放「{song}」"),
                (State::Playing, None) => "正在播放".into(),
                _ => "未在播放".into(),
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
                                .tooltip(tip("把现在的音乐转到这里"))
                                .on_click(move |e, window, cx| {
                                    cx.stop_propagation();
                                    transfer(e, window, cx);
                                })
                                .child("转到这里"),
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
        if live {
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
    fn source_lines(&self, cx: &mut Context<Self>) -> [gpui::Stateful<gpui::Div>; 3] {
        let source = self.player().source();
        let to = |id, of: Source, cx: &mut Context<Self>| {
            let turn = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                board.turn_to_source(of, cx);
            });
            item(id, self.called(of), source == of).on_click(turn)
        };
        let head = div().px(px(10.)).pt(px(4.)).pb(px(2.)).text_size(px(11.));
        let head = head.text_color(theme::soft()).child("音乐来源");
        [
            head.id("told-source"),
            to("source-roon", Source::Roon, cx),
            to("source-youtube", Source::YouTube, cx),
        ]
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
        let head = head.text_color(theme::soft()).child("输入框上方的长条");
        [
            rule().id("rule-strip"),
            head.id("told-strip"),
            to("strip-words", "三行歌词", false, cx),
            to("strip-classic", "经典", true, cx),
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
        let keys = item("keys", "全局快捷键", false).on_click(keys);
        let mut keys = (!apart).then_some(keys);
        let mut lines = Vec::new();
        if !panel {
            // In the panel they are under the cover.
            lines.extend(self.source_lines(cx));
            lines.push(rule().id("rule-source"));
        }
        if panel {
            let away = cx.listener(|board, _: &ClickEvent, _, cx| board.shrink(cx));
            lines.push(item("small", "收成小窗口", false).on_click(away));
        } else {
            lines.extend(keys.take());
        }
        let words = match panel {
            true => "小窗口保持在最前面",
            false => "保持在最前面",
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
                item("lyrics", "显示歌词", look.lyrics).on_click(lyrics),
                item("sites", "歌词来源和翻译…", false).on_click(sites),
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
        lines.push(item("screens", "在电视上播放…", on).on_click(screens));
        lines.extend(keys);
        match self.tube() {
            None => {
                let afar = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                    board.chose(|look| look.afar = !look.afar, cx);
                });
                if !apart {
                    lines.push(item("afar", "媒体键也管别处的音箱", look.afar).on_click(afar));
                }
                lines.push(item("leave", "更换 Roon Server", false).on_click(leave));
            }
            Some(now) => {
                let compat = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                    board.over = None;
                    board.player().order(Order::Compat(!now.compat));
                    cx.notify();
                });
                let told = div().px(px(10.)).pb(px(6.)).text_size(px(11.));
                let told = told.text_color(theme::soft());
                let told = told.child("用看不见的网页播放，可能有广告。默认方式放不了时再打开");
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
                    "退出 Google 登录"
                } else {
                    "登录 Google"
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
                    item("taste", "我的口味", false).on_click(taste),
                ]);
                if !apart {
                    lines.extend([
                        item("forget", "清空听歌记录", false).on_click(forget),
                        rule().id("rule-compat"),
                        item("compat", "兼容播放模式", now.compat).on_click(compat),
                        told.id("told-compat"),
                    ]);
                }
            }
        }
        if apart {
            let where_ = "歌词、长条、快捷键：管理中心 › 我的扩展 › 音乐";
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
        let right = window.viewport_size().width - px(from_right + MENU);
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
            turn("meaning", "显示翻译", look.meaning, |l| &mut l.meaning),
            says("told-meaning", "中文意思放在歌词下面"),
            turn("ruby", "显示注音", look.ruby, |l| &mut l.ruby),
            turn("roman", "显示罗马拼音", look.roman, |l| &mut l.roman),
            turn("duet", "对唱分左右", look.duet, |l| &mut l.duet),
            says("told-extra", "只有部分歌词有。长条上不显示"),
            turn("effects", "歌词特效", look.effects, |l| &mut l.effects),
            says(
                "told-effects",
                "长音发光、每位歌手一种颜色、和声浮出，按歌词里写的来",
            ),
            rule().id("rule-sites"),
            turn("site-library", "FinalLyrics", look.library, |l| {
                &mut l.library
            }),
            says(
                "told-library",
                "最先查，有就不再问别的。翻译和注音多半由 AI 补上。歌名、歌手、专辑和时长会发给它",
            ),
            turn("site-amll", "AMLL", look.amll, |l| &mut l.amll),
            says(
                "told-amll",
                "逐字时间和翻译。在本机的清单里找，只下载这首歌的歌词",
            ),
            turn("site-lrclib", "lrclib", look.lrclib, |l| &mut l.lrclib),
            says(
                "told-lrclib",
                "歌曲最多。歌名、歌手、专辑和时长会发给 lrclib.net",
            ),
            rule().id("rule-stays"),
            says(
                "told-stays",
                "歌词只留在这台电脑。按了翻译，才会交给你的 Claude",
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
            ("now", "播放", Act::Now),
            ("after", "下一首播放", Act::Next),
            ("last", "加到队列最后", Act::Queue),
        ];
        if entry.opens {
            acts.insert(1, ("mixed", "随机播放", Act::Shuffle));
        }
        acts.push(("similar", "播放类似的音乐", Act::Radio));
        if self.is_guessing() && self.is_idle() {
            // Nothing plays that it could come after.
            acts.retain(|a| a.2 != Act::Next && a.2 != Act::Queue);
        }
        if self.tube().is_some() && !entry.opens && entry.kind == Kind::Track {
            acts.push(match entry.under.as_deref() {
                Some(HEARTS) => ("unlove", "从喜欢的歌里移除", Act::Unlove),
                _ => ("love", "喜欢这首", Act::Love),
            });
            acts.push(("save-to", "加到歌单…", Act::Save));
            match entry.under.as_deref() {
                Some(NEVERS) => acts.push(("allow", "可以再推荐这首", Act::Allow)),
                _ if self.is_guessing() => acts.push(("never", "不再推荐这首", Act::Never)),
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
        let left = (at.x - px(MENU)).min(room.width - px(MENU + 8.));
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
                        .child(told.text.clone()),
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
        .w(px(MENU))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .children(lines)
        .into_any_element()
}
