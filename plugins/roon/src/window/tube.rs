//! What only YouTube has: the way to it and back, the person's own lists, and what to do when nothing is to be heard.

use gpui::{AnyElement, ClickEvent};

use super::list::faint;
use super::*;
use crate::kept::Source;
use crate::tube::Standing;
use crate::zones::{State, Zone};

/// A few words to press.
pub(super) fn pill(id: &'static str, words: &'static str) -> gpui::Stateful<gpui::Div> {
    flat(id, words).hover(|s| s.opacity(0.8))
}

/// One that cannot be pressed.
fn flat(id: &'static str, words: impl Into<gpui::SharedString>) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(|| id.into())
        .flex_none()
        .h(px(28.))
        .px(px(11.))
        .flex()
        .items_center()
        .rounded_full()
        .bg(theme::fill())
        .text_size(px(12.))
        .child(words.into())
}

impl Board {
    /// How things are with it, while it is the source.
    pub(super) fn tube(&self) -> Option<Standing> {
        self.player().tube()
    }

    /// The music is to come from there, and what was searched for elsewhere is no longer good.
    pub(super) fn turn_to_source(&mut self, source: Source, cx: &mut Context<Self>) {
        self.over = None;
        self.player().switch(source);
        cx.notify();
    }

    /// Another source answers from here on.
    pub(super) fn follow_source(&mut self, cx: &gpui::App) {
        let source = self.player().source();
        if std::mem::replace(&mut self.source, source) == source {
            return;
        }
        self.clear_search();
        self.played = None;
        self.finder.forget();
        self.lists.forget();
        self.guess.forget();
        self.tastes = false;
        if let Some(panel) = &mut self.panel {
            panel.only = None;
            if source != Source::YouTube && panel.tab == super::panel::Tab::Lists {
                panel.tab = super::panel::Tab::Next;
            }
            (panel.begins, panel.sings) = (true, false);
            panel.turn.go(source, cx);
            self.shine.again();
            // It is still in FinalTools' box.
            self.waits = Some(panel.query.clone()).filter(|q| !q.is_empty());
        }
    }

    /// The person's own lists, or the way to them, in the small window.
    pub(super) fn library_pill(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let words = match self.tube()? {
            Standing { signing: true, .. } => "正在登录…",
            _ => "我的歌单",
        };
        let open = cx.listener(|board, _: &ClickEvent, window, cx| board.library(window, cx));
        Some(pill("library", words).on_click(open))
    }

    fn library(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(standing) = self.tube() else { return };
        let output = self.player().output().map(String::from);
        match output {
            Some(output) if standing.signed => {
                self.chosen = None;
                self.list = UniformListScrollHandle::new();
                self.finder.library(&output);
            }
            _ => return self.sign_in(window, cx),
        }
        cx.notify();
    }

    /// What is said in the place of the bar while there is none.
    /// With `short` there is little room for it.
    pub(super) fn no_bar(&self, zone: Option<&Zone>, short: bool) -> Option<gpui::SharedString> {
        let (standing, zone) = (self.tube()?, zone?);
        let playing = zone.playing.as_ref()?;
        match standing {
            Standing {
                trouble: Some(why), ..
            } => Some(why.text().into()),
            // Here only the site's own page has them. On a TV they are that one's.
            Standing {
                ad: Some(ad),
                tv: None,
                ..
            } => Some(match (ad.left, ad.nth) {
                (Some(left), _) if short => format!("广告 {left} 秒").into(),
                (Some(left), Some((n, of))) => {
                    format!("兼容模式的广告 {n}/{of}，还有 {left} 秒").into()
                }
                (Some(left), None) => format!("兼容模式的广告，还有 {left} 秒").into(),
                (None, _) if short => "兼容模式的广告".into(),
                (None, _) => "兼容模式会放广告，之后就是这首歌".into(),
            }),
            Standing { ad: Some(_), .. } => Some("广告之后就是这首歌".into()),
            Standing {
                fetches: Some(part),
                ..
            } => Some(format!("第一次使用，正在下载播放组件 {part}%").into()),
            Standing { tv: Some(_), .. } if zone.state == State::Loading => {
                Some("正在电视上打开…".into())
            }
            _ if zone.state == State::Loading => Some("正在准备…".into()),
            _ => playing.length.is_none().then_some("".into()),
        }
    }

    /// Beside that, during an ad: past it once the site lets it be skipped, and to the way that has none.
    pub(super) fn ad_pills(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let now = self.tube().filter(|s| s.trouble.is_none())?;
        let ad = now.ad?;
        let order = |id, words, order: Order| {
            let press = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                board.player().order(order.clone());
                cx.notify();
            });
            let pill = pill(id, words).h(px(22.)).text_color(theme::text());
            pill.on_click(press)
        };
        let skip = match ad.waits {
            _ if ad.skips => Some(order("skip-ad", "跳过广告", Order::Skip)),
            Some(waits) => {
                let words = format!("{waits} 秒后可跳过");
                let soon = flat("skip-soon", words).h(px(22.));
                Some(soon.text_color(theme::soft()).opacity(0.7))
            }
            None => None,
        };
        let back = (now.compat && now.tv.is_none())
            .then(|| order("no-ads", "换回默认方式", Order::Compat(false)));
        // An empty one would still take the room beside the words.
        (skip.is_some() || back.is_some()).then(|| {
            let line = div().flex_none().flex().items_center().gap(px(6.));
            line.children(skip).children(back)
        })
    }

    /// In the place of the volume, when nothing is to be heard: what can be done about it.
    pub(super) fn ways_out(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Standing {
            compat,
            tv,
            trouble: Some(_),
            ..
        } = self.tube()?
        else {
            return None;
        };
        let order = |id, words, order: Order, cx: &mut Context<Self>| {
            let press = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                board.player().order(order.clone());
                cx.notify();
            });
            pill(id, words).on_click(press)
        };
        let (words, way) = if compat {
            ("默认模式", Order::Compat(false))
        } else {
            ("这次用兼容模式", Order::CompatOnce)
        };
        let other = match tv {
            Some(_) => order("play-here", "在这台电脑上放", Order::Place(None), cx),
            None => order("other-way", words, way, cx),
        };
        let again = order("retry", "重试", Order::Retry, cx);
        let line = div().w_full().flex().justify_center().gap(px(8.));
        let line = line.child(other).child(again);
        Some(line.into_any_element())
    }

    /// Under what there is to say while there is no server.
    pub(super) fn instead_of_server(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.tube().is_some() {
            return None;
        }
        let turn = cx.listener(|board, _: &ClickEvent, _, cx| {
            board.turn_to_source(Source::YouTube, cx);
        });
        let line = div().flex_none().w_full().pb(px(24.)).flex().flex_col();
        let line = line.items_center().gap(px(8.));
        let line = line.child(faint("没有 Roon 也可以听"));
        let way = pill("to-youtube", "改听 YouTube").on_click(turn);
        Some(line.child(way).into_any_element())
    }
}
