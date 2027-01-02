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

    /// Switch to the external source with this folder ID.
    pub(super) fn turn_to_ext(&mut self, id: String, cx: &mut Context<Self>) {
        self.over = None;
        self.player().switch_ext(id);
        cx.notify();
    }

    /// Another source answers from here on, and nothing of the one before is kept. Another language is less than that: what is
    /// open stays open and is read once more ([`Board::relabel`]).
    pub(super) fn follow_source(&mut self, cx: &gpui::App) {
        let (source, ext_active) = {
            let player = self.player();
            (player.source(), player.ext_active().map(String::from))
        };
        let same_source = std::mem::replace(&mut self.source, source) == source;
        let same_ext = std::mem::replace(&mut self.ext_active, ext_active) == self.ext_active;
        if same_source && (source != Source::External || same_ext) {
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
            Standing { signing: true, .. } => tr!("正在登录…", "Signing in…"),
            _ => tr!("我的歌单", "My Playlists"),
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
                (Some(left), _) if short => trf!("广告 {left} 秒", "Ad: {left} s").into(),
                (Some(left), Some((n, of))) => trf!(
                    "兼容模式的广告 {n}/{of}，还有 {left} 秒",
                    "Ad {n} of {of} in compatibility mode, {left} s left"
                )
                .into(),
                (Some(left), None) => trf!(
                    "兼容模式的广告，还有 {left} 秒",
                    "Ad in compatibility mode, {left} s left"
                )
                .into(),
                (None, _) if short => tr!("兼容模式的广告", "Ad in compatibility mode").into(),
                (None, _) => tr!(
                    "兼容模式会放广告，之后就是这首歌",
                    "Compatibility mode plays ads. Your song is next"
                )
                .into(),
            }),
            Standing { ad: Some(_), .. } => {
                Some(tr!("广告之后就是这首歌", "Your song plays after the ad").into())
            }
            Standing {
                fetches: Some(part),
                ..
            } => Some(
                trf!(
                    "第一次使用，正在下载播放组件 {part}%",
                    "Downloading playback components for first use: {part}%"
                )
                .into(),
            ),
            Standing { tv: Some(_), .. } if zone.state == State::Loading => {
                Some(tr!("正在电视上打开…", "Opening on the TV…").into())
            }
            _ if zone.state == State::Loading => Some(tr!("正在准备…", "Getting ready…").into()),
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
            _ if ad.skips => Some(order("skip-ad", tr!("跳过广告", "Skip Ad"), Order::Skip)),
            Some(waits) => {
                let words = trf!("{waits} 秒后可跳过", "Skip in {waits} s");
                let soon = flat("skip-soon", words).h(px(22.));
                Some(soon.text_color(theme::soft()).opacity(0.7))
            }
            None => None,
        };
        let back = (now.compat && now.tv.is_none()).then(|| {
            order(
                "no-ads",
                tr!("换回默认方式", "Use Standard Mode"),
                Order::Compat(false),
            )
        });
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
            (tr!("默认模式", "Use Standard Mode"), Order::Compat(false))
        } else {
            (
                tr!("这次用兼容模式", "Use Compatibility Mode Once"),
                Order::CompatOnce,
            )
        };
        let other = match tv {
            Some(_) => order(
                "play-here",
                tr!("在这台电脑上放", "Play on This PC"),
                Order::Place(None),
                cx,
            ),
            None => order("other-way", words, way, cx),
        };
        let again = order("retry", tr!("重试", "Try Again"), Order::Retry, cx);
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
        let line = line.child(faint(tr!(
            "没有 Roon 也可以听",
            "You can listen without Roon, too"
        )));
        let way = pill("to-youtube", tr!("改听 YouTube", "Use YouTube")).on_click(turn);
        Some(line.child(way).into_any_element())
    }
}
