//! Songs that the person may like, where what plays next would be while nothing does. Only YouTube has them.

use std::ops::Range;

use gpui::{uniform_list, AnyElement, ClickEvent, FontWeight};

use super::list::{note, waiting};
use super::panel::Tab;
use super::tube::pill;
use super::*;

impl Board {
    /// They are what is on the right.
    pub(super) fn is_guessing(&self) -> bool {
        let next = self.panel.as_ref().is_none_or(|p| p.tab == Tab::Next);
        let finds = self.waits.is_some() || self.finder.found().is_some();
        let finds = finds || self.finder.opened().is_some();
        if !next || self.keys || self.is_searching() || (finds && !self.is_aside()) {
            return false;
        }
        let player = self.player();
        let Some(zone) = player.live().filter(|_| player.tube().is_some()) else {
            return false;
        };
        // More of what plays is on its way, but for who does not want that.
        let ends = zone.settings.is_some_and(|s| !s.radio);
        let left = zone.queue.unwrap_or(0).saturating_sub(1);
        zone.playing.is_none() || (ends && left == 0)
    }

    /// They are there as soon as they would be seen.
    pub(super) fn follow_guess(&mut self) {
        let standing = self.tube();
        let signed = standing.as_ref().is_some_and(|s| s.signed);
        if standing.is_none() || std::mem::replace(&mut self.guess_signed, signed) != signed {
            // They were for somebody else.
            self.guess.forget();
        }
        let seen = self.panel.as_ref().is_none_or(|p| p.open);
        if seen && self.guess.depth() == 0 && self.is_guessing() {
            let output = self.player().output().map(String::from);
            if let Some(output) = output {
                self.guess.guess(self.guess_at, &output);
            }
        }
    }

    /// Others, or the same once more when they did not come.
    fn guess_anew(&mut self, others: bool, cx: &mut Context<Self>) {
        if others {
            // No two of them are the same list.
            self.guess_at = crate::random() as u64 | 1;
        }
        self.guess.forget();
        self.guess_list = UniformListScrollHandle::new();
        self.chosen = None;
        self.follow_guess();
        cx.notify();
    }

    fn play_guess(&mut self, cx: &mut Context<Self>) {
        let output = self.player().output().map(String::from);
        if let Some(output) = output {
            self.played = None;
            self.guess.play_guess(self.guess_at, &output);
        }
        cx.notify();
    }

    /// It is not offered any more, and gone at once.
    pub(super) fn never(&mut self, entry: &Entry, cx: &mut Context<Self>) {
        self.unwanted.push(entry.clone());
        self.act(entry, Act::Never, cx);
    }

    /// `edge` is how far from the sides the words are.
    pub(super) fn guessed(&mut self, edge: f32, live: bool, cx: &mut Context<Self>) -> AnyElement {
        let opened = self.guess.opened();
        let (busy, all) = match opened {
            Some(opened) => (opened.busy, opened.entries),
            None => (true, Arc::default()),
        };
        let gone = |e: &Entry| self.unwanted.contains(e);
        let entries = match all.iter().any(gone) {
            true => Arc::new(all.iter().filter(|e| !gone(e)).cloned().collect()),
            false => all,
        };
        self.rows = Rows::Entries(entries.clone());
        let some = !entries.is_empty() && live;
        let play = cx.listener(|board, _: &ClickEvent, _, cx| board.play_guess(cx));
        let others = cx.listener(|board, _: &ClickEvent, _, cx| board.guess_anew(true, cx));
        let title = div()
            .debug_selector(|| "guessed".into())
            .text_size(px(15.))
            .font_weight(FontWeight::SEMIBOLD)
            .child("猜你喜欢");
        let head = div()
            .flex_none()
            .h(px(36.))
            .px(px(edge))
            .mb(px(4.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(title)
            .child(div().flex_1())
            .when(some, |d| {
                d.child(pill("guess-play", "全部播放").on_click(play))
                    .child(pill("guess-others", "换一批").on_click(others))
            });
        let body = match entries.is_empty() {
            true if busy => waiting().into_any_element(),
            true => {
                let again = cx.listener(|board, _: &ClickEvent, _, cx| {
                    board.guess_anew(false, cx);
                });
                let what = note("暂时猜不出来", "YouTube 没有回答，也可以直接打字搜索");
                what.child(pill("guess-again", "重试").mt(px(8.)).on_click(again))
                    .into_any_element()
            }
            false => {
                let count = entries.len();
                let rows = cx.processor(move |board: &mut Board, range: Range<usize>, _, cx| {
                    let one = |n: usize| board.entry(n, &entries, live, cx);
                    range.map(one).collect::<Vec<_>>()
                });
                uniform_list("guess", count, rows)
                    .track_scroll(&self.guess_list)
                    .flex_1()
                    .min_h_0()
                    .px(px(edge - 8.))
                    .into_any_element()
            }
        };
        let all = div().flex_1().min_h_0().w_full().flex().flex_col();
        all.child(head).child(body).into_any_element()
    }
}
