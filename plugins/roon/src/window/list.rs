//! The right side: what plays next, or what was searched for, or what to do before there is a zone.

use std::ops::Range;

use gpui::{relative, uniform_list, AnyElement, ClickEvent, ScrollStrategy, WindowControlArea};

use super::icons::{self, icon};
use super::parts::{button, cover, time, tip, tip_of};
use super::*;
use crate::finder::{Found, Kind, Opened};
use crate::player::Items;
use crate::sood::Server;
use crate::zones::{Settings, Zones};

pub(super) const ROW: f32 = 52.;
/// And a heading over them, with what is around it.
const HEAD: f32 = 44.;
/// Of each kind before all of them are asked for.
const FEW: usize = 5;

pub(super) fn kind(kind: Option<Kind>) -> &'static str {
    match kind {
        None => tr!("最佳匹配", "Top Result"),
        Some(Kind::Track) => tr!("歌曲", "Songs"),
        Some(Kind::Album) => tr!("专辑", "Albums"),
        Some(Kind::Artist) => tr!("艺术家", "Artists"),
        Some(Kind::Composer) => tr!("作曲家", "Composers"),
        Some(Kind::Work) => tr!("作品", "Works"),
        Some(Kind::Playlist) => tr!("歌单", "Playlists"),
        Some(Kind::Video) => tr!("视频", "Videos"),
        Some(Kind::Other) => tr!("其他", "Other"),
    }
}

impl Board {
    pub(super) fn beside(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let (view, live, shown) = {
            let player = self.player();
            let live = player.live().is_some();
            (player.view().clone(), live, player.shown().is_some())
        };
        let chosen = self.begin_rows();
        let lost = matches!(view, View::Lost(_)) && shown;
        let searches = self.waits.is_some() || self.finder.found().is_some();
        let body = if self.keys {
            self.hotkeys(cx)
        } else if !shown {
            self.before(view, cx)
        } else if let Some(opened) = self.finder.opened() {
            self.opened(opened, live, cx)
        } else if searches {
            self.found(live, cx)
        } else {
            self.queue(live, cx)
        };
        self.end_rows(chosen);
        let whole = self.keys || shown;
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(theme::pane())
            .border_l_1()
            .border_color(theme::line())
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(px(12.))
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(self.top(whole, cx))
            .when(lost, |d| {
                d.child(
                    div()
                        .mx(px(12.))
                        .mt(px(10.))
                        .px(px(12.))
                        .py(px(7.))
                        .rounded(px(8.))
                        .bg(theme::fill())
                        .child(tr!(
                            "和 Roon 的连接断开了，正在重新连接…",
                            "Lost the connection to Roon. Reconnecting…"
                        )),
                )
            })
            .child(body)
    }

    /// The rows are about to be drawn anew. What was chosen, for [`Self::end_rows`].
    pub(super) fn begin_rows(&mut self) -> Option<(usize, Rows)> {
        let previous = std::mem::take(&mut self.rows);
        self.chosen.map(|n| (n, previous))
    }

    /// What was chosen, wherever it is by now, and not what took its place.
    pub(super) fn end_rows(&mut self, chosen: Option<(usize, Rows)>) {
        self.chosen = chosen.and_then(|(n, previous)| self.rows.chosen(&previous, n));
    }

    /// Of what was found, the kinds that are to be seen, and how many of each.
    fn sections(&self, found: &Found) -> (Vec<Section>, usize) {
        let only = self.panel.as_ref().and_then(|p| p.only);
        let of = |s: &&Section| only.is_none() || s.kind == only;
        let sections = found.sections.iter().filter(of).cloned().collect();
        (sections, if only.is_some() { usize::MAX } else { FEW })
    }

    fn top(&self, field: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let fold = cx.listener(|board, _: &ClickEvent, window, cx| board.fold(window, cx));
        let more = cx.listener(|board, _: &ClickEvent, _, cx| {
            board.over = Some(Over::More);
            cx.notify();
        });
        let close = cx.listener(|_, _: &ClickEvent, window: &mut Window, _| window.remove_window());
        let typed = !self.search.read(cx).text().is_empty();
        let clear = cx.listener(|board, _: &ClickEvent, window, cx| {
            board.leave_search(cx);
            board.focus(window, cx);
        });
        let find = div()
            .flex_1()
            .min_w_0()
            .h(px(32.))
            .mr(px(6.))
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(10.))
            .pr(px(4.))
            .rounded(px(8.))
            .bg(theme::fill())
            .child(icon(icons::find, 16., theme::soft()))
            .child(div().flex_1().h_full().min_w_0().child(self.search.clone()))
            .when(typed, |d| {
                d.child(button(
                    "clear",
                    icons::close,
                    (24., 12.),
                    tr!("清除", "Clear"),
                    Some(clear),
                ))
            });
        div()
            .flex_none()
            .pt(px(12.))
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(2.))
            .child(match field {
                true => find.into_any_element(),
                false => div()
                    .flex_1()
                    .h(px(32.))
                    .window_control_area(WindowControlArea::Drag)
                    .into_any_element(),
            })
            .child(button(
                "fold",
                icons::beside,
                (30., 17.),
                tr!("收起（Ctrl+Shift+M）", "Collapse (Ctrl+Shift+M)"),
                Some(fold),
            ))
            .child(button(
                "more",
                icons::more,
                (30., 17.),
                tr!("更多", "More"),
                Some(more),
            ))
            .child(button(
                "close",
                icons::close,
                (30., 16.),
                tr!("关闭", "Close"),
                Some(close),
            ))
    }

    pub(super) fn show_row(&self, n: usize) {
        if self.has_foot() && self.finder.opened().is_some() {
            let list = self.rows_at().0.borrow().base_handle.clone();
            if foot::show(&list, n as f32 * ROW) {
                return;
            }
        }
        let mut line = n;
        let rows = self.rows_at();
        if self.is_guessing() {
            line += self.heads_over(n);
            // From below, the heading that is right over it is seen again too.
            let seen_from = -rows.0.borrow().base_handle.offset().y;
            let headed = line > 0 && (n == 0 || line - n > self.heads_over(n - 1));
            if headed && px((line - 1) as f32 * self.row_high()) < seen_from {
                line -= 1;
            }
        }
        rows.scroll_to_item(line, ScrollStrategy::Nearest);
        if self.in_lists() {
            return self.lists_grid.scroll_to_item(n);
        }
        if self.is_guessing() {
            return;
        }
        // Of what was found there are the headings too, which are the children in between.
        let (mut child, mut heads) = (n, 0);
        if let Some(found) = self.finder.found() {
            let mut before = 0;
            let (sections, few) = self.sections(&found);
            for section in sections.iter() {
                child += 1;
                heads += 1;
                before += section.entries.len().min(few);
                if n < before {
                    break;
                }
            }
        }
        let top = heads as f32 * HEAD + n as f32 * ROW;
        if !self.has_foot() || !foot::show(&self.sections, top) {
            self.sections.scroll_to_item(child);
        }
    }

    /// What plays next.
    fn queue(&mut self, live: bool, cx: &mut Context<Self>) -> AnyElement {
        let settings = self.player().shown().and_then(|z| z.settings);
        let (body, count) = match self.is_guessing() {
            true => (self.guessed(20., live, cx), 0),
            false => self.next_up(live, cx),
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                heading(tr!("接下来", "Queue"))
                    .when(count > 0, |d| d.child(faint(trf!(zh: ("{count} 首"), en: ("{}", lang::count(count, "song", "songs"))))))
                    .child(div().flex_1())
                    .children(self.library_pill(cx))
                    .children(settings.map(|s| self.toggles(s, live, cx))),
            )
            .child(body)
            .into_any_element()
    }

    /// The list of that, or why there is none; and how many there are.
    pub(super) fn next_up(&mut self, live: bool, cx: &mut Context<Self>) -> (AnyElement, u64) {
        let (queue, left) = {
            let player = self.player();
            let left = player.shown().and_then(|z| z.queue).unwrap_or(0);
            (player.queue().cloned(), left)
        };
        let items = queue.map(|q| (q.ask, q.items));
        match items {
            Some((ask, Items::Told(items))) => {
                // If what plays couldn't be read, all the items are next.
                let start = usize::from(items.first().is_some_and(|i| i.first));
                let next = &items[start..];
                self.rows = Rows::Queued(next.iter().map(|i| (ask, i.id)).collect());
                let count = (left.saturating_sub(1)).max(next.len() as u64);
                (
                    match next.is_empty() {
                        true => note(
                            tr!("后面没有歌曲了", "Nothing else in the queue"),
                            tr!(
                                "搜索音乐，把喜欢的加进来",
                                "Search for music and add what you like."
                            ),
                        )
                        .into_any_element(),
                        false => self.queue_rows(ask, items, start, live, cx),
                    },
                    count,
                )
            }
            Some((_, Items::None)) => (
                note(
                    tr!("看不到播放队列", "The queue isn’t available"),
                    tr!(
                        "Roon 没有给出这个区域的队列",
                        "Roon doesn’t provide the queue of this zone."
                    ),
                )
                .into_any_element(),
                0,
            ),
            _ => (waiting().into_any_element(), 0),
        }
    }

    fn queue_rows(
        &mut self,
        ask: u64,
        items: Arc<Vec<Queued>>,
        start: usize,
        live: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // In the panel it is said after the last what comes then.
        let count = self.rows.len() + usize::from(self.panel.is_some());
        let rows = cx.processor(move |board: &mut Board, range: Range<usize>, _, cx| {
            let one = |n: usize| {
                let Some(item) = items.get(start + n) else {
                    return board.after_all(live, cx).into_any_element();
                };
                let id = item.id;
                let twice = cx.listener(move |board: &mut Board, e: &ClickEvent, _, cx| {
                    if live && e.click_count() == 2 {
                        board.play_queued(ask, id, cx);
                    }
                });
                let play = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                    board.play_queued(ask, id, cx);
                });
                let by = item.lines.line2.clone().unwrap_or_default();
                let title = item.lines.line1.clone();
                let right = item.length.filter(|l| *l > 0.).map(time);
                let picture = board.small(item.image.as_ref());
                let acts = live.then(|| vec![board.go("play-from", n, play).into_any_element()]);
                let title = title.unwrap_or(tr!("未知曲目", "Unknown Track").into());
                // Under the lists they are not what the keys are for.
                let chosen = board.chosen == Some(n) && !board.in_lists();
                board
                    .row(
                        n,
                        chosen,
                        (picture, None, false),
                        title,
                        (by, None),
                        right,
                        acts,
                    )
                    .on_click(twice)
                    .into_any_element()
            };
            range.map(one).collect::<Vec<_>>()
        });
        uniform_list("queue", count, rows)
            .track_scroll(&self.list)
            .flex_1()
            .min_h_0()
            .px(px(12.))
            .into_any_element()
    }

    /// A button for one of the zone's settings, `size` wide.
    #[allow(clippy::too_many_arguments)]
    fn toggle(
        &self,
        id: &'static str,
        (of, size): (&'static str, f32),
        on: bool,
        words: &'static str,
        name: &'static str,
        to: serde_json::Value,
        live: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let tint = self.tint();
        let set = cx.listener(move |board: &mut Board, _: &ClickEvent, _, _| {
            board.player().set(name, to.clone());
        });
        let color = match (live, on) {
            (false, _) => theme::faint(),
            (_, true) => tint.color,
            (_, false) => theme::soft(),
        };
        div()
            .id(id)
            .debug_selector(|| id.into())
            .size(px(size))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(size / 4.))
            .when(on, |d| d.bg(tint.color.opacity(0.15)))
            .child(icon(of, size * 0.58, color))
            .tooltip(tip_of(id, words))
            .when(live, |d| {
                d.when(!on, |d| d.hover(|s| s.bg(theme::fill())))
                    .on_click(set)
            })
    }

    pub(super) fn shuffle(
        &self,
        now: Settings,
        size: f32,
        live: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (on, of) = (now.shuffle, (icons::shuffle, size));
        let words = if on {
            tr!("随机播放：开", "Shuffle: On")
        } else {
            tr!("随机播放", "Shuffle")
        };
        self.toggle("shuffle", of, on, words, "shuffle", (!on).into(), live, cx)
    }

    pub(super) fn again(
        &self,
        now: Settings,
        size: f32,
        live: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (of, words, to) = match now.again {
            Again::Disabled => (icons::again, tr!("循环播放", "Repeat"), "loop"),
            Again::Loop => (
                icons::again,
                tr!(
                    "正在循环全部，按一下只循环这一首",
                    "Repeating all. Click to repeat only this song"
                ),
                "loop_one",
            ),
            Again::LoopOne => (
                icons::again_one,
                tr!(
                    "正在循环这一首，按一下关闭",
                    "Repeating this song. Click to turn off"
                ),
                "disabled",
            ),
        };
        let on = now.again != Again::Disabled;
        self.toggle("loop", (of, size), on, words, "loop", to.into(), live, cx)
    }

    pub(super) fn radio(
        &self,
        now: Settings,
        of: (&'static str, f32),
        live: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let on = now.radio;
        let words = match (self.tube().is_some(), on) {
            (false, true) => tr!(
                "Roon Radio：开。队列播完后继续放类似的音乐",
                "Roon Radio: On. Similar music keeps playing when the queue ends"
            ),
            (false, false) => tr!(
                "Roon Radio：队列播完后继续放类似的音乐",
                "Roon Radio: Keep playing similar music when the queue ends"
            ),
            (true, true) => tr!(
                "相似音乐：开。队列播完后继续放类似的音乐",
                "Similar Music: On. Similar music keeps playing when the queue ends"
            ),
            (true, false) => tr!(
                "队列播完后继续放类似的音乐",
                "Keep playing similar music when the queue ends"
            ),
        };
        self.toggle("radio", of, on, words, "auto_radio", (!on).into(), live, cx)
    }

    fn toggles(&self, now: Settings, live: bool, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .gap(px(4.))
            .child(self.shuffle(now, 28., live, cx))
            .child(self.again(now, 28., live, cx))
            .child(self.radio(now, (icons::radio, 28.), live, cx))
    }

    /// The round button that plays a row.
    fn go(
        &self,
        id: &'static str,
        n: usize,
        press: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
    ) -> impl IntoElement {
        let tint = self.tint();
        div()
            .id((id, n))
            .debug_selector(|| format!("{id}-{n}"))
            .size(px(30.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(tint.color)
            .hover(|s| s.opacity(0.88))
            .active(|s| s.opacity(0.7))
            .tooltip(tip(tr!("播放", "Play")))
            .child(icon(icons::play, 14., tint.on))
            .on_click(move |e, window, cx| {
                cx.stop_propagation();
                press(e, window, cx);
            })
    }

    /// The same over a cover, which is dark under it.
    fn play_over(
        &self,
        n: usize,
        // What a press does, when it is what plays or rests just now.
        main: Option<&'static str>,
        press: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
    ) -> impl IntoElement {
        let (of, words) = match main {
            Some(icons::pause) => (icons::pause, tr!("暂停", "Pause")),
            Some(icons::stop) => (icons::stop, tr!("停止", "Stop")),
            _ => (icons::play, tr!("播放", "Play")),
        };
        div()
            .id(("play", n))
            .debug_selector(move || format!("{of}-{n}"))
            .size(px(40.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(5.))
            .bg(gpui::black().opacity(0.5))
            .hover(|s| s.bg(gpui::black().opacity(0.62)))
            .active(|s| s.opacity(0.7))
            .tooltip(tip_of(format!("play-{n}"), words))
            .child(icon(of, 18., gpui::white()))
            .on_click(move |e, window, cx| {
                cx.stop_propagation();
                press(e, window, cx);
            })
    }

    /// What puts a song at the end of the queue: always there, at the right end of its row.
    fn add_button(
        &self,
        n: usize,
        entries: &Arc<Vec<Entry>>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tint = self.tint();
        let done = self.added.contains(&entries[n]);
        let entries = entries.clone();
        let add = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
            cx.stop_propagation();
            board.add(&entries[n], cx);
        });
        let (back, front, of) = match done {
            true => (tint.color, tint.on, icons::tick),
            false => (tint.color.opacity(0.17), tint.color, icons::queue),
        };
        let button = div()
            .id(("add", n))
            .debug_selector(|| format!("add-{n}"))
            .w(px(40.))
            .h(px(34.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(10.))
            .bg(back)
            .child(icon(of, 20., front));
        match done {
            true => button,
            false => button
                .hover(|s| s.bg(tint.color.opacity(0.32)))
                .active(|s| s.opacity(0.6))
                .tooltip(tip(tr!("加到队列最后", "Add to Queue")))
                .on_click(add),
        }
    }

    /// A row of either list. `acts` take the place of what is at its right while the pointer is on it, or the keys.
    #[allow(clippy::too_many_arguments)]
    fn row(
        &self,
        n: usize,
        chosen: bool,
        // With what is over it while the pointer is on the row, or always.
        (picture, over, stays): (Option<Arc<gpui::RenderImage>>, Option<AnyElement>, bool),
        title: String,
        // With why it is offered. All the room there is goes to that, until something else is to be there.
        (by, why): (String, Option<String>),
        right: Option<String>,
        acts: Option<Vec<AnyElement>>,
    ) -> gpui::Stateful<gpui::Div> {
        let has = acts.is_some();
        let gives_way = why.is_some() && has;
        let high = self.row_high();
        let lines = lines(title.clone(), by.clone(), why.clone(), high > ROW);
        let narrow = lines.when(gives_way && !chosen, |d| {
            d.invisible().group_hover("row", |s| s.visible())
        });
        // Beside the buttons there may be no room for the end of a long one.
        let whole = why.clone().filter(|_| high > ROW);
        let narrow = narrow.id("words");
        let narrow = narrow.when_some(whole, |d, why| d.tooltip(tip(why)));
        let wide = (gives_way && !chosen).then(|| {
            // While something plays the button that adds to the queue is at the end.
            let end = if self.is_idle() { 8. } else { 60. };
            // Over the place of the buttons, which are not seen as long as this is.
            let wide = div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(60.))
                .right(px(end));
            let wide = wide.flex().items_center();
            let wide = wide.group_hover("row", |s| s.invisible());
            wide.child(self::lines(title, by, why, high > ROW))
        });
        div()
            .id(("row", n))
            .debug_selector(|| format!("row-{n}"))
            .group("row")
            .relative()
            .h(px(high))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(8.))
            .rounded(px(8.))
            .when(chosen, |d| d.bg(theme::fill()))
            .hover(|s| s.bg(theme::fill()))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .child(cover(picture, 40., 5.))
                    .children(over.map(|over| {
                        let over = div().absolute().top_0().left_0().child(over);
                        over.when(!chosen && !stays, |d| {
                            d.invisible().group_hover("row", |s| s.visible())
                        })
                    })),
            )
            .child(narrow)
            .children(wide)
            .child(
                // Both keep their place: what comes and goes with the pointer is not to move anything.
                div()
                    .relative()
                    .flex_none()
                    .when(right.is_some(), |d| d.min_w(px(36.)))
                    .flex()
                    .items_center()
                    .justify_end()
                    .children(right.map(|right| {
                        faint(right)
                            .absolute()
                            .right_0()
                            .when(chosen && has, |d| d.invisible())
                            .when(has, |d| d.group_hover("row", |s| s.invisible()))
                    }))
                    .children(acts.map(|acts| {
                        div()
                            .flex()
                            .gap(px(2.))
                            .items_center()
                            .when(!chosen, |d| {
                                d.invisible().group_hover("row", |s| s.visible())
                            })
                            .children(acts)
                    })),
            )
    }

    pub(super) fn entry(
        &mut self,
        n: usize,
        entries: &Arc<Vec<Entry>>,
        live: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // A later page may have a different item at n. Each button keeps the page it was drawn from.
        let entry = &entries[n];
        let picture = self.small(entry.image.as_ref());
        let act = |act: Act| {
            let entries = entries.clone();
            cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                board.act(&entries[n], act, cx)
            })
        };
        let menu = {
            let entries = entries.clone();
            cx.listener(move |board: &mut Board, e: &ClickEvent, _, cx| {
                board.over = Some(Over::Entry(Box::new(entries[n].clone()), e.position()));
                cx.notify();
            })
        };
        let mut acts = Vec::new();
        // In the panel's column there is no room for it, and it is in the menu. While nothing plays there is no next.
        let idle = self.is_guessing() && self.is_idle();
        if !entry.opens && !self.in_lists() && !self.is_guessing() {
            let id = "play-next";
            let next = button(
                id,
                icons::up_next,
                (30., 17.),
                tr!("下一首播放", "Play Next"),
                Some(act(Act::Next)),
            );
            acts.push(div().id((id, n)).child(next).into_any_element());
        }
        let more = button(
            "entry-more",
            icons::more,
            (30., 17.),
            tr!("更多", "More"),
            Some(menu),
        );
        acts.push(div().id(("entry-more", n)).child(more).into_any_element());
        let play = {
            let entries = entries.clone();
            cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                board.play(&entries[n], cx);
            })
        };
        let play = live.then(|| {
            self.play_over(n, self.main_of(entry), play)
                .into_any_element()
        });
        if idle && !entry.opens && live {
            let entries = entries.clone();
            let play = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                board.play(&entries[n], cx);
            });
            acts.push(self.go("guess-go", n, play).into_any_element());
        }
        // It is seen which one plays, without looking for it with the pointer.
        let on = self.is_on(entry);
        let title = entry.title.clone();
        let by = (entry.subtitle.clone(), entry.why.clone());
        let chosen = self.chosen == Some(n);
        let picture = (picture, play, on);
        // With nothing in the queue it would do no more than play it.
        let add = (live && !entry.opens && !idle).then(|| self.add_button(n, entries, cx));
        let row = self.row(n, chosen, picture, title, by, None, live.then_some(acts));
        let row = row.children(add);
        let entries = entries.clone();
        if !entry.opens {
            let own = entries.clone();
            let looks = cx.listener(move |board: &mut Board, over: &bool, _, cx| match over {
                true => board.look_at(&entries[n], cx),
                false => board.look_away(&entries[n]),
            });
            let twice = {
                let entries = own.clone();
                cx.listener(move |board: &mut Board, e: &ClickEvent, _, cx| {
                    // What plays goes on.
                    let plays = board.main_of(&entries[n]) == Some(icons::pause);
                    if e.click_count() == 2 && !plays {
                        board.play(&entries[n], cx);
                    }
                })
            };
            let row = row.when(live, |d| d.on_hover(looks).on_click(twice));
            return row.into_any_element();
        }
        let open = cx.listener(move |board, _: &ClickEvent, _, cx| board.open(&entries[n], cx));
        row.child(icon(icons::forth, 16., theme::faint()))
            .when(live, |d| d.cursor_pointer().on_click(open))
            .into_any_element()
    }

    /// What was found, a few of each kind.
    pub(super) fn found(&mut self, live: bool, cx: &mut Context<Self>) -> AnyElement {
        let Some(found) = self.finder.found().filter(|_| self.waits.is_none()) else {
            return waiting().into_any_element();
        };
        let (sections, few) = self.sections(&found);
        if sections.is_empty() {
            return match (found.busy, found.failed) {
                (true, _) => waiting().into_any_element(),
                (_, true) => {
                    let how = match self.tube() {
                        None => tr!(
                            "Roon 没有回答，按 Enter 再试一次",
                            "Roon didn’t respond. Press Enter to try again."
                        ),
                        Some(_) => tr!(
                            "YouTube 没有回答，按 Enter 再试一次",
                            "YouTube didn’t respond. Press Enter to try again."
                        ),
                    };
                    note(tr!("没能搜索", "Couldn’t search"), how).into_any_element()
                }
                _ if !found.sections.is_empty() => {
                    let what = kind(self.panel.as_ref().and_then(|p| p.only));
                    let none = trf!(
                        zh: ("没有找到叫「{}」的{what}", found.text),
                        en: ("No results in {what} for “{}”", found.text)
                    );
                    note(&none, tr!("看看「全部」里有什么", "See what’s in All."))
                        .into_any_element()
                }
                _ => note(
                    &trf!("没有找到「{}」", "No results for “{}”", found.text),
                    tr!("换个关键词试试", "Try other words."),
                )
                .into_any_element(),
            };
        }
        let entries = Arc::new(
            sections
                .iter()
                .flat_map(|section| section.entries.iter().take(few).cloned())
                .collect(),
        );
        let mut n = 0;
        let floats = self.has_foot();
        let mut lines: Vec<AnyElement> = Vec::new();
        for (at, section) in sections.iter().enumerate() {
            let more = section.more || section.entries.len() > few;
            let tint = self.tint();
            let all = section.clone();
            let all = cx.listener(move |board, _: &ClickEvent, _, cx| board.open_all(&all, cx));
            let head = heading(kind(section.kind))
                .child(div().flex_1())
                .when(more && live, |d| {
                    d.child(
                        div()
                            .id(("all", at))
                            .debug_selector(|| format!("all-{at}"))
                            .px(px(8.))
                            .py(px(3.))
                            .rounded(px(6.))
                            .text_size(px(12.))
                            .text_color(tint.color)
                            .hover(|s| s.bg(theme::fill()))
                            .on_click(all)
                            .child(tr!("全部", "All")),
                    )
                });
            let top = at as f32 * HEAD + n as f32 * ROW;
            let head = head.mx(px(-12.));
            let head = head.when(floats, |d| d.opacity(foot::row_seen(&self.sections, top)));
            lines.push(head.into_any_element());
            for _ in section.entries.iter().take(few) {
                let entry = self.entry(n, &entries, live, cx);
                let top = (at + 1) as f32 * HEAD + n as f32 * ROW;
                lines.push(match floats {
                    true => {
                        let seen = foot::row_seen(&self.sections, top);
                        div()
                            .flex_none()
                            .opacity(seen)
                            .child(entry)
                            .into_any_element()
                    }
                    false => entry,
                });
                n += 1;
            }
        }
        self.rows = Rows::Entries(entries);
        div()
            .id("found")
            .flex_1()
            .min_h_0()
            .px(px(12.))
            // What is over the first heading is left out of how far it scrolls.
            .pb(px(10. + if floats { foot::ROOM } else { 8. }))
            .overflow_y_scroll()
            .track_scroll(&self.sections)
            .flex()
            .flex_col()
            .children(lines)
            .children(self.settles(&self.sections, cx).filter(|_| floats))
            .into_any_element()
    }

    /// One list of it.
    pub(super) fn opened(
        &mut self,
        opened: Opened,
        live: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let back = cx.listener(|board, _: &ClickEvent, _, cx| {
            board.finds().back();
            board.stand();
            board.chosen = None;
            cx.notify();
        });
        let back = button(
            "back",
            icons::back,
            (30., 18.),
            tr!("返回", "Back"),
            Some(back),
        );
        // At YouTube there is nothing to play then either.
        let silent = opened.entries.is_empty() && !opened.busy && self.tube().is_some();
        let head = match &opened.of {
            None if opened.own => titled(tr!("我的歌单", "My Playlists"), back),
            None => titled(kind(opened.kind), back),
            Some(of) => {
                let picture = self.small(of.image.as_ref());
                let (whole, mixed) = (of.clone(), of.clone());
                let play = cx.listener(move |board, _: &ClickEvent, _, cx| {
                    board.act(&whole, Act::Now, cx);
                });
                let shuffle = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                    board.act(&mixed, Act::Shuffle, cx);
                });
                div()
                    .flex_none()
                    .mt(px(12.))
                    .mb(px(6.))
                    .pl(px(8.))
                    .pr(px(20.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(back)
                    .child(cover(picture, 56., 6.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .ml(px(4.))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(14.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(of.title.clone()),
                            )
                            .child(faint(of.subtitle.clone()).truncate()),
                    )
                    .when(live && !silent, |d| {
                        d.child(button(
                            "mix",
                            icons::shuffle,
                            (30., 17.),
                            tr!("随机播放", "Shuffle"),
                            Some(shuffle),
                        ))
                        .child(self.go("play-all", 0, play))
                    })
            }
        };
        let entries = opened.entries;
        self.rows = Rows::Entries(entries.clone());
        let body = match (entries.is_empty(), opened.busy, opened.failed) {
            (true, true, _) => waiting().into_any_element(),
            (true, _, true) => {
                let how = match self.tube() {
                    None => tr!(
                        "Roon 没有回答，返回后再试一次",
                        "Roon didn’t respond. Go back and try again."
                    ),
                    Some(_) => tr!(
                        "YouTube 没有回答，返回后再试一次",
                        "YouTube didn’t respond. Go back and try again."
                    ),
                };
                note(tr!("没能打开", "Couldn’t open this"), how).into_any_element()
            }
            (true, ..) if opened.own => {
                let how = tr!(
                    "在 YouTube Music 里建立或收藏的歌单会显示在这里",
                    "Playlists you create or save in YouTube Music appear here."
                );
                note(tr!("还没有歌单", "No playlists yet"), how).into_any_element()
            }
            (true, ..) if self.tube().is_some() => note(
                tr!("里面没有歌", "No songs in it"),
                tr!(
                    "在 YouTube Music 里加入的歌会显示在这里",
                    "Songs you add in YouTube Music appear here."
                ),
            )
            .into_any_element(),
            (true, ..) => note(
                tr!("里面没有内容", "Nothing in it"),
                tr!("可以直接播放", "You can still play it."),
            )
            .into_any_element(),
            _ => {
                let floats = self.has_foot();
                let list = self.rows_at().0.borrow().base_handle.clone();
                let settles = self.settles(&list, cx).filter(|_| floats);
                // The last ones are empty: they are what can be drawn up from under the bar.
                let count = entries.len() + if floats { foot::ROWS } else { 0 };
                let rows = cx.processor(move |board: &mut Board, range: Range<usize>, _, cx| {
                    let one = |n: usize| {
                        if n >= entries.len() {
                            return div().h(px(ROW)).into_any_element();
                        }
                        let entry = board.entry(n, &entries, live, cx);
                        if !floats {
                            return entry;
                        }
                        let seen = foot::row_seen(&list, n as f32 * ROW);
                        div().w_full().opacity(seen).child(entry).into_any_element()
                    };
                    range.map(one).collect::<Vec<_>>()
                });
                let rows = uniform_list("opened", count, rows)
                    .track_scroll(self.rows_at())
                    .flex_1()
                    .min_h_0()
                    .px(px(12.));
                let place = div().relative().flex_1().min_h_0().flex().flex_col();
                place.child(rows).children(settles).into_any_element()
            }
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(head)
            .child(body)
            .into_any_element()
    }

    /// Before there is a zone to show.
    pub(super) fn before(&mut self, view: View, cx: &mut Context<Self>) -> AnyElement {
        let other = match view {
            View::Zones(_) => None,
            _ => self.instead_of_server(cx),
        };
        let body = self.before_zones(view, cx);
        let Some(other) = other else { return body };
        let both = div().flex_1().min_h_0().flex().flex_col();
        both.child(body).child(other).into_any_element()
    }

    fn before_zones(&mut self, view: View, cx: &mut Context<Self>) -> AnyElement {
        match view {
            // It is there in a moment.
            _ if self.tube().is_some() => waiting().into_any_element(),
            View::Zones(zones) if !zones.all.is_empty() => self.zones(&zones, cx),
            View::Zones(_) => note(
                tr!("没有播放区域", "No zones"),
                tr!(
                    "在 Roon 的「设置 → 音频」里启用一个音箱",
                    "Enable a speaker in Roon under Settings → Audio."
                ),
            )
            .into_any_element(),
            View::Looking | View::Lost(_) => note(
                tr!("正在连接 Roon Server…", "Connecting to Roon Server…"),
                tr!("第一次可能要几秒", "The first time may take a few seconds."),
            )
            .into_any_element(),
            View::Waiting(server) => {
                let on = trf!(
                    "打开 Roon，在「设置 → 扩展」里启用 FinalTools（{server}）",
                    "Open Roon and enable FinalTools under Settings → Extensions ({server})."
                );
                note(tr!("还差一步", "One more step"), &on).into_any_element()
            }
            View::Refused(why) => note(
                tr!(
                    "Roon Server 拒绝了连接",
                    "Roon Server refused the connection"
                ),
                &why,
            )
            .into_any_element(),
            View::Found { servers, failed } => self.servers(servers, failed, cx),
        }
    }

    fn zones(&mut self, zones: &Zones, cx: &mut Context<Self>) -> AnyElement {
        let row = |(n, zone): (usize, &crate::zones::Zone)| {
            let id = zone.id.clone();
            let choose = cx.listener(move |board: &mut Board, _: &ClickEvent, window, cx| {
                board.player().choose_zone(&id);
                board.changed(window, cx);
            });
            let song = zone.playing.as_ref().and_then(|p| p.lines.line1.clone());
            plain(
                n,
                icons::speaker,
                &zone.name,
                &song.unwrap_or(tr!("未在播放", "Not playing").into()),
            )
            .on_click(choose)
        };
        div()
            .id("zones")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(12.))
            .child(heading(tr!("在哪里播放？", "Where do you want to play?")).mx(px(-12.)))
            .children(zones.all.iter().enumerate().map(row))
            .into_any_element()
    }

    fn servers(
        &mut self,
        servers: Vec<Server>,
        failed: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let none = servers.is_empty();
        let words = match (&failed, none) {
            (Some(address), _) => trf!(
                "{address} 没有回应，请检查地址",
                "{address} didn’t respond. Check the address."
            ),
            (None, true) => tr!(
                "请确认 Roon Server 开着，并且和这台电脑在同一个网络",
                "Make sure Roon Server is running and on the same network as this PC."
            )
            .into(),
            (None, false) => String::new(),
        };
        let row = |(n, server): (usize, Server)| {
            let (name, at) = (server.name.clone(), server.at.to_string());
            let choose = cx.listener(move |board: &mut Board, _: &ClickEvent, _, _| {
                board.player().order(Order::Choose(server.clone()));
            });
            plain(n, icons::speaker, &name, &at).on_click(choose)
        };
        let rows: Vec<_> = servers.into_iter().enumerate().map(row).collect();
        let tint = self.tint();
        let connect = cx.listener(|board, _: &ClickEvent, window, cx| {
            let address = board.address.clone();
            board.address_said(&address, &Said::Enter, window, cx);
        });
        div()
            .id("servers")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(12.))
            .child(
                heading(if none {
                    tr!("没有找到 Roon Server", "No Roon Server found")
                } else {
                    tr!("选择 Roon Server", "Choose a Roon Server")
                })
                .mx(px(-12.)),
            )
            .children(rows)
            .when(!words.is_empty(), |d| {
                d.child(div().px(px(8.)).text_color(theme::soft()).child(words))
            })
            // There it is typed in FinalTools' box.
            .when(self.panel.is_some(), |d| {
                let how = tr!("也可以在上面的输入框里写它的地址，例如 192.168.1.10，再按 Enter", "You can also type its address in the input box above, such as 192.168.1.10, and press Enter.");
                let how = div().px(px(8.)).pt(px(14.)).child(how);
                d.child(how.text_color(theme::soft()))
            })
            .when(self.panel.is_none(), |d| {
                d.child(
                    div()
                        .mt(px(14.))
                        .px(px(8.))
                        .flex()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .h(px(32.))
                                .px(px(10.))
                                .rounded(px(8.))
                                .bg(theme::fill())
                                .child(self.address.clone()),
                        )
                        .child(
                            div()
                                .id("connect")
                                .debug_selector(|| "connect".into())
                                .h(px(32.))
                                .px(px(16.))
                                .flex()
                                .items_center()
                                .rounded(px(8.))
                                .bg(tint.color)
                                .text_color(tint.on)
                                .hover(|s| s.opacity(0.9))
                                .on_click(connect)
                                .child(tr!("连接", "Connect")),
                        ),
                )
            })
            .into_any_element()
    }

    /// The keys that work in other programs.
    pub(super) fn hotkeys(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let known = self.player().keys().cloned();
        let back = cx.listener(|board, _: &ClickEvent, window, cx| {
            (board.keys, board.setting, board.wrong) = (false, None, None);
            board.focus(window, cx);
            cx.notify();
        });
        let tint = self.tint();
        let names = [
            (Press::Play, "key-play", tr!("播放 / 暂停", "Play / Pause")),
            (Press::Previous, "key-previous", tr!("上一首", "Previous")),
            (Press::Next, "key-next", tr!("下一首", "Next")),
        ];
        let line = |(press, id, name): (Press, &'static str, &'static str)| {
            let sets = self.setting == Some(press);
            let keys = known.as_ref().map(|k| k.0.of(press).to_string());
            let taken = known.as_ref().is_some_and(|k| k.1.contains(&press));
            let words = match (&keys, sets) {
                (_, true) => tr!("按下快捷键…", "Press a shortcut…").to_string(),
                (Some(keys), _) if !keys.is_empty() => keys.clone(),
                _ => tr!("设置", "Set").into(),
            };
            let below = match self.wrong {
                Some(wrong) if sets => wrong.s(),
                _ if sets => tr!(
                    "按 Backspace 清除，按 Esc 取消",
                    "Press Backspace to clear, or Esc to cancel"
                ),
                _ if taken => tr!(
                    "别的程序已经在用，换一个",
                    "Another app is using this shortcut. Choose a different one"
                ),
                _ => "",
            };
            let may = keys.is_some();
            let set = cx.listener(move |board: &mut Board, _: &ClickEvent, window, cx| {
                (board.setting, board.wrong) = (Some(press), None);
                board.focus(window, cx);
                cx.notify();
            });
            div()
                .min_h(px(ROW))
                .px(px(8.))
                .flex()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .child(name)
                        .when(!below.is_empty(), |d| d.child(faint(below))),
                )
                .child(
                    div()
                        .id(id)
                        .debug_selector(|| id.into())
                        .h(px(30.))
                        .min_w(px(120.))
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(8.))
                        .bg(theme::fill())
                        .border_1()
                        .border_color(if sets {
                            tint.color
                        } else {
                            gpui::transparent_black()
                        })
                        .when(may, |d| d.on_click(set))
                        .child(words),
                )
        };
        let lines: Vec<_> = names.into_iter().map(line).collect();
        let filled = known.as_ref().map(|k| k.0.filled());
        let filled = filled.filter(|f| known.as_ref().is_some_and(|k| k.0 != *f));
        let fill = filled.map(|filled| {
            let fill = cx.listener(move |board: &mut Board, _: &ClickEvent, window, cx| {
                (board.setting, board.wrong) = (None, None);
                board.player().set_keys(filled.clone());
                board.focus(window, cx);
                cx.notify();
            });
            div().pt(px(8.)).flex().child(
                div()
                    .id("keys-fill")
                    .debug_selector(|| "keys-fill".into())
                    .h(px(30.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .rounded(px(8.))
                    .text_color(tint.color)
                    .hover(|s| s.bg(theme::fill()))
                    .on_click(fill)
                    .child(tr!("使用推荐按键", "Use Suggested Shortcuts")),
            )
        });
        div()
            .flex_1()
            .px(px(12.))
            .child(
                titled(
                    tr!("全局快捷键", "Global Shortcuts"),
                    button("back", icons::back, (30., 18.), tr!("返回", "Back"), Some(back)),
                )
                .mx(px(-12.)),
            )
            .children(lines)
            .children(fill)
            .child(
                div()
                    .px(px(8.))
                    .pt(px(8.))
                    .text_size(px(12.))
                    .line_height(px(19.))
                    .text_color(theme::soft())
                    .child(tr!("在别的程序里也能用，这个窗口关着也可以。控制的是最后显示的播放区域。", "These work in other apps too, even when this window is closed. They control the zone shown last.")),
            )
            .child(
                div()
                    .px(px(8.))
                    .pt(px(8.))
                    .text_size(px(12.))
                    .line_height(px(19.))
                    .text_color(theme::soft())
                    .child(
                        tr!("键盘和耳机上的播放、上一首、下一首键不用设置，在这台电脑上放歌时就能用。", "The play, previous, and next keys on keyboards and headphones need no setup and work while this PC plays music."),
                    ),
            )
            .into_any_element()
    }
}

/// The heading of what another list opened, with the way back before it.
fn titled(words: &str, back: impl IntoElement) -> gpui::Div {
    line().pl(px(8.)).child(back).child(strong(words))
}

fn heading(words: &str) -> gpui::Div {
    line().pl(px(20.)).child(strong(words))
}

pub(super) fn strong(words: &str) -> gpui::Div {
    div()
        .text_size(px(14.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .child(words.to_string())
}

fn line() -> gpui::Div {
    div()
        .flex_none()
        .mt(px(10.))
        .mb(px(2.))
        .pr(px(16.))
        .h(px(32.))
        .flex()
        .items_center()
        .gap(px(8.))
}

pub(super) fn faint(words: impl Into<gpui::SharedString>) -> gpui::Div {
    div()
        .text_size(px(12.))
        .text_color(theme::soft())
        .child(words.into())
}

/// A row without a cover.
fn plain(n: usize, of: &'static str, name: &str, by: &str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(("plain", n))
        .debug_selector(|| format!("plain-{n}"))
        .h(px(ROW))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(12.))
        .rounded(px(8.))
        .cursor_pointer()
        .hover(|s| s.bg(theme::fill()))
        .child(
            div()
                .size(px(40.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .bg(theme::blank())
                .child(icon(of, 20., theme::soft())),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().truncate().child(name.to_string()))
                .child(faint(by.to_string()).truncate()),
        )
        .child(icon(icons::forth, 16., theme::faint()))
}

/// Rows without anything in them, while it comes.
pub(super) fn waiting() -> gpui::Div {
    let line = |wide: f32| {
        div()
            .h(px(10.))
            .w(px(wide))
            .rounded(px(5.))
            .bg(theme::fill())
    };
    let row = |(wide, less): (f32, f32)| {
        div()
            .h(px(ROW))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(12.))
            .child(div().size(px(40.)).rounded(px(5.)).bg(theme::fill()))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .child(line(wide))
                    .child(line(less)),
            )
    };
    let rows = [
        (150., 90.),
        (200., 70.),
        (120., 110.),
        (170., 80.),
        (140., 100.),
    ];
    div()
        .flex_1()
        .debug_selector(|| "waiting".into())
        .pt(px(12.))
        .px(px(12.))
        .children(rows.map(row))
}

/// Something to say in place of a list.
pub(super) fn note(what: &str, how: &str) -> gpui::Div {
    div()
        .flex_1()
        .debug_selector(|| "note".into())
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .px(px(40.))
        .pb(px(48.))
        .child(strong(what))
        .child(
            div()
                .text_center()
                .text_color(theme::soft())
                .child(how.to_string()),
        )
}

/// What a row says: a title, and under it by whom that is, which is the first to be cut where it says why it is offered too.
/// With `tall` the reason is the most of it, and has two lines of its own.
fn lines(title: String, by: String, why: Option<String>, tall: bool) -> gpui::Div {
    if let Some(why) = why.clone().filter(|_| tall) {
        let by = div()
            .flex_none()
            .max_w(relative(0.45))
            .truncate()
            .text_size(px(12.))
            .text_color(theme::soft())
            .child(format!("\u{a0}· {by}"));
        let name = div().flex().items_center().line_height(px(18.));
        let why = div().w_full().line_clamp(2).child(why);
        let why = why.debug_selector(|| "why".into()).text_size(px(12.));
        return div()
            .flex_1()
            .min_w_0()
            .child(
                name.child(div().min_w_0().truncate().child(title))
                    .child(by),
            )
            .child(why.line_height(px(17.)).text_color(theme::soft()));
    }
    let dot = (!by.is_empty() && why.is_some()).then(|| div().flex_none().child("\u{a0}· "));
    let why = why.map(|why| {
        let why = div().flex_none().max_w(relative(0.8)).truncate().child(why);
        why.debug_selector(|| "why".into())
    });
    let under = div()
        .flex()
        .text_size(px(12.))
        .line_height(px(17.))
        .text_color(theme::soft())
        .child(div().min_w_0().truncate().child(by.clone()));
    div()
        .flex_1()
        .min_w_0()
        .child(div().truncate().line_height(px(18.)).child(title))
        .when(!by.is_empty() || why.is_some(), |d| {
            d.child(under.children(dot).children(why))
        })
}
