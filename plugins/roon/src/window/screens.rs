//! The TV that shows what plays: which there are, and how it is with the one the person chose.

use gpui::{AnyElement, ClickEvent};

use super::icons::{self, icon};
use super::over::{item, menu, rule, LINE};
use super::*;
use crate::cast::find::Tv;
use crate::cast::{How, Why};
use crate::here::Standing;
use crate::player::Silent;

fn says(id: &'static str, text: impl Into<gpui::SharedString>) -> gpui::Stateful<gpui::Div> {
    let says = div().px(px(10.)).pb(px(6.)).text_size(px(11.));
    let says = says.text_color(theme::soft()).child(text.into());
    says.id(id).debug_selector(|| id.into())
}

fn why(why: Why) -> &'static str {
    match why {
        Why::Silent => "电视没有回应。请确认它开着，再按一次",
        Why::Refused => "电视没有打开画面。请确认它能上网，再按一次",
        Why::Page => "电视打开了画面，但没有连上。请再按一次",
        Why::Left => "电视上打开了别的，或画面被关掉了",
    }
}

/// Why nothing is heard there, and what the person can do about it.
fn silent(why: Silent, here: Option<Standing>) -> String {
    let own = crate::here::name();
    match why {
        Silent::Wanted => "正在显示，声音留在原来的地方。再按一次就停止".into(),
        Silent::Page => "正在显示，但这台电视的画面是旧的，还不能放声音。停止后再选一次".into(),
        Silent::Mute => "正在显示，但这台电视放不出声音".into(),
        Silent::Compat => "正在显示。兼容模式的声音不能转到电视".into(),
        Silent::Linked => "正在显示，声音由连接的电视上的 YouTube 播放".into(),
        Silent::Refused => "画面有了，但 Roon 没有把声音转过来。停止后再选一次，或在音箱清单里选这台电脑".into(),
        Silent::Elsewhere => "正在显示，只有画面。要让声音从电视出来，就在音箱清单里选这台电脑".into(),
        Silent::Speaker => match here {
            Some(Standing::Silent) => "画面有了，声音还差一步：在 Roon 的「设置 → Setup」里打开「Enable Squeezebox Support」".into(),
            Some(Standing::Known | Standing::On) => format!("画面有了，声音还差一步：在 Roon 的「设置 → 音频」里启用「{own}」，名字不要改"),
            _ => "画面有了，正在把声音转过去…".into(),
        },
    }
}

impl Board {
    /// Whether one shows it, or is about to.
    pub(super) fn has_screen(&self) -> bool {
        self.player().screens().wanted.is_some()
    }

    /// They are looked for each time this is opened.
    pub(super) fn open_screens(&mut self, cx: &mut Context<Self>) {
        self.over = Some(Over::Screens);
        self.player().screen(|s| s.look());
        cx.notify();
    }

    pub(super) fn screens_sheet(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (screens, look, why_silent, apart) = {
            let player = self.player();
            let why = player.silent().map(|why| silent(why, player.here()));
            (player.screens().clone(), player.look(), why, player.apart)
        };
        let (big, only) = (look.under_first, look.tv_silent);
        let about = match only {
            true => "电视只显示封面和歌词，声音留在原来的地方",
            false => "声音和歌词画面都到电视上，停止后回到原来的地方",
        };
        let mut lines = vec![
            says("told-screens", about).pt(px(6.)),
            rule().id("rule-screens"),
        ];
        // The one that shows it is there also when it did not answer this time.
        let mut all = screens.found.clone();
        let own = screens.wanted.iter().chain(&screens.last);
        for tv in own {
            if !all.iter().any(|a| a.id == tv.id) {
                all.push(tv.clone());
            }
        }
        for (n, tv) in all.iter().enumerate() {
            let of = |other: &Option<Tv>| other.as_ref().is_some_and(|o| o.id == tv.id);
            let on = of(&screens.wanted);
            lines.push(self.one_screen(n, tv, on, cx));
            let how = match screens.how {
                How::Opens if on => "正在打开…".into(),
                How::Shows if on => match &why_silent {
                    Some(why) => why.clone(),
                    None => "正在播放，再按一次就停止".into(),
                },
                How::Not(reason) if of(&screens.last) => why(reason).to_string(),
                _ => continue,
            };
            lines.push(says("told-screen", how).pl(px(36.)));
        }
        if screens.looks {
            lines.push(says("told-looks", "正在找电视…").pt(px(6.)));
        } else {
            if all.is_empty() {
                let none = "没有找到电视。要有 Google Cast，开着，并和电脑在同一个网络";
                lines.push(says("told-none", none).pt(px(6.)));
            }
            let again = cx.listener(|board, _: &ClickEvent, _, cx| board.open_screens(cx));
            lines.push(item("look-again", "再找一次", false).on_click(again));
        }
        let turn = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
            board.chose(|look| look.under_first = !big, cx);
            board.over = Some(Over::Screens);
        });
        let quiet = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
            board.chose(|look| look.tv_silent = !only, cx);
            board.over = Some(Over::Screens);
        });
        lines.extend([
            rule().id("rule-under-first"),
            item("tv-silent", "只显示画面", only).on_click(quiet),
            says("told-tv-silent", "声音不到电视上，留在原来的地方"),
        ]);
        // With a settings' page it is there, with the rest of what is about the words.
        if !apart {
            lines.extend([
                item("under-first", "电视上用中文大字", big).on_click(turn),
                says("told-under-first", "有翻译时，中文是大字，原文在下面"),
            ]);
        }
        menu(self.under_more(window), lines, window)
    }

    fn one_screen(
        &self,
        n: usize,
        tv: &Tv,
        on: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let own = tv.clone();
        let press = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
            let to = (!on).then(|| own.clone());
            board.player().screen(|s| s.show(to));
            cx.notify();
        });
        let color = if on { self.tint().color } else { theme::soft() };
        div()
            .id(("screen", n))
            .debug_selector(move || format!("screen-{n}"))
            .h(px(LINE))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(7.))
            .hover(|s| s.bg(theme::fill()))
            .on_click(press)
            .child(icon(icons::tv, 18., color))
            .child(div().flex_1().min_w_0().truncate().child(tv.name.clone()))
            .when(on, |d| d.child(icon(icons::tick, 15., theme::text())))
    }
}
