//! What only YouTube has: the way to it and back, the person's own lists, and what to do when nothing is to be heard.

use gpui::{AnyElement, ClickEvent, ClipboardItem};

use super::icons::{self, icon};
use super::list::faint;
use super::parts::tip;
use super::*;
use crate::kept::Source;
use crate::tube::{Standing, Why};
use crate::zones::{State, Zone};

/// Windows' own way to get programs, which has both.
const GET_PROGRAM: &str = "winget install yt-dlp.yt-dlp";
const GET_RUNTIME: &str = "winget install DenoLand.Deno";

/// A few words to press.
pub(super) fn pill(id: &'static str, words: &'static str) -> gpui::Stateful<gpui::Div> {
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
        .hover(|s| s.opacity(0.8))
        .child(words)
}

pub(super) fn name(source: Source) -> &'static str {
    match source {
        Source::Roon => "Roon",
        Source::YouTube => "YouTube",
    }
}

impl Board {
    /// Which source it is, and the way to the other one.
    pub(super) fn source_pill(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let open = cx.listener(|board, _: &ClickEvent, _, cx| {
            board.over = Some(Over::Source);
            cx.notify();
        });
        let at = self.source_at.clone();
        let place = canvas(move |bounds, _, _| at.set(bounds), |_, _, _, _| ());
        pill("source", name(self.player().source()))
            .relative()
            .gap(px(3.))
            .pr(px(7.))
            .child(icon(icons::down, 14., theme::soft()))
            .child(place.absolute().top_0().left_0().size_full())
            .when(self.over.is_none(), |d| d.tooltip(tip("音乐来源")))
            .on_click(open)
    }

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
    pub(super) fn follow_source(&mut self) {
        let source = self.player().source();
        if std::mem::replace(&mut self.source, source) == source {
            return;
        }
        self.clear_search();
        self.finder.forget();
        if let Some(panel) = &mut self.panel {
            panel.only = None;
            // It is still in FinalTools' box.
            self.waits = Some(panel.query.clone()).filter(|q| !q.is_empty());
        }
    }

    /// The person's own lists, or the way to them.
    pub(super) fn library_pill(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let words = match self.tube()? {
            Standing { signing: true, .. } => "正在登录…",
            _ => "我的歌单",
        };
        let open = cx.listener(|board, _: &ClickEvent, _, cx| board.library(cx));
        Some(pill("library", words).on_click(open))
    }

    fn library(&mut self, cx: &mut Context<Self>) {
        let Some(standing) = self.tube() else { return };
        let output = self.player().output().map(String::from);
        match output {
            Some(output) if standing.signed => {
                self.chosen = None;
                self.list = UniformListScrollHandle::new();
                self.finder.library(&output);
            }
            _ => return self.sign_in(cx),
        }
        cx.notify();
    }

    /// In a window of its own, which the panel would be in the way of.
    pub(super) fn sign_in(&mut self, cx: &mut Context<Self>) {
        self.over = None;
        self.player().sign_in();
        if self.panel.is_some() {
            self.leave();
        }
        cx.notify();
    }

    /// What is said in the place of the bar while there is none.
    pub(super) fn no_bar(&self, zone: Option<&Zone>) -> Option<&'static str> {
        let (standing, zone) = (self.tube()?, zone?);
        let playing = zone.playing.as_ref()?;
        match standing {
            Standing {
                trouble: Some(why), ..
            } => Some(why.text()),
            Standing { ad: true, .. } => Some("广告之后就是这首歌"),
            _ if zone.state == State::Loading => Some("正在准备…"),
            _ => playing.length.is_none().then_some(""),
        }
    }

    /// Beside that, while an ad can be skipped.
    pub(super) fn skip_pill(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        self.tube().filter(|s| s.skips)?;
        let skip = cx.listener(|board, _: &ClickEvent, _, _| board.player().order(Order::Skip));
        Some(pill("skip-ad", "跳过广告").h(px(22.)).on_click(skip))
    }

    /// In the place of the volume, when nothing is to be heard: what can be done about it.
    pub(super) fn ways_out(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Standing {
            compat,
            trouble: Some(why),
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
        let command = match why {
            Why::NoProgram => Some(GET_PROGRAM),
            Why::NoRuntime => Some(GET_RUNTIME),
            _ => None,
        };
        let copy = command.map(|command| {
            let copy = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(command.into()));
                let text = "已复制。在终端里粘贴运行，装好后按「重试」".into();
                board.say(Told { text, wrong: false }, cx);
            });
            pill("copy-command", "复制安装命令").on_click(copy)
        });
        let words = if compat {
            "默认模式"
        } else {
            "兼容模式"
        };
        let other = order("other-way", words, Order::Compat(!compat), cx);
        let again = order("retry", "重试", Order::Retry, cx);
        let line = div().w_full().flex().justify_center().gap(px(8.));
        let line = line.children(copy).child(other).child(again);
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
