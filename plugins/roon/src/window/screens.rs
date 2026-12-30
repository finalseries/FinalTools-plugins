//! The TV that shows what plays: which there are, and how it is with the one the person chose.

use gpui::{AnyElement, ClickEvent};

use super::icons::{self, icon};
use super::over::{item, menu, rule, LINE};
use super::*;
use crate::cast::find::Tv;
use crate::cast::{How, Why};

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
        let (screens, big) = {
            let player = self.player();
            (player.screens().clone(), player.look().under_first)
        };
        let mut lines = vec![
            says(
                "told-screens",
                "电视显示封面和歌词，声音还是从现在的音箱出来",
            )
            .pt(px(6.)),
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
                How::Opens if on => "正在打开…",
                How::Shows if on => "正在显示，再按一次就停止",
                How::Not(reason) if of(&screens.last) => why(reason),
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
        lines.extend([
            rule().id("rule-under-first"),
            item("under-first", "电视上用中文大字", big).on_click(turn),
            says("told-under-first", "有翻译时，中文是大字，原文在下面"),
        ]);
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
