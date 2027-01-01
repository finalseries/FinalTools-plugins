//! Songs that the person may like, where what plays next would be while nothing does, and what is known of their taste. Only
//! YouTube has them.

use std::ops::Range;

use gpui::{uniform_list, AnyElement, ClickEvent, FontWeight};
use lang::Text;

use super::icons::{self, icon};
use super::list::{faint, note, strong, waiting, ROW};
use super::panel::Tab;
use super::parts::{button, tip_of};
use super::tube::pill;
use super::*;
use crate::tube::shelf::{heading, CLAUDE, HEARTS, NEVERS};
use crate::tube::{Picks, Unpicked};

/// A row that has a reason of two lines.
const TALL: f32 = 66.;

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
        if self.tastes {
            // The person asked for it, whatever plays.
            return true;
        }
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
        let forgot = standing.as_ref().map_or(0, |s| s.forgot);
        if std::mem::replace(&mut self.guess_forgot, forgot) != forgot {
            // Here, or on the page of the settings.
            self.guess_new();
        }
        let picks = standing.map_or(Picks::Off, |s| s.picks);
        if std::mem::replace(&mut self.picks, picks) != picks {
            if let Picks::There(number) = picks {
                // They were asked for, and take the place of the others.
                self.guess_at = number;
                if !self.tastes {
                    self.guess_new();
                }
            }
        }
        let seen = self.panel.as_ref().is_none_or(|p| p.open);
        if seen && self.guess.depth() == 0 && self.is_guessing() {
            let output = self.player().output().map(String::from);
            match output {
                Some(output) if self.tastes => self.guess.taste(&output),
                Some(output) => self.guess.guess(self.guess_at, &output),
                None => {}
            }
        }
    }

    /// What is known of their taste is in that place, or is not any more.
    pub(super) fn turn_to_taste(&mut self, on: bool, cx: &mut Context<Self>) {
        (self.tastes, self.over) = (on, None);
        self.guess_new();
        if on {
            self.leave_search(cx);
            // Follows by itself.
            self.turn_to(Tab::Next, cx);
        }
        self.follow_guess();
        self.stand();
        cx.notify();
    }

    /// One step back in it. False when there is none.
    pub(super) fn back_from_taste(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.tastes || !self.is_guessing() {
            return false;
        }
        match self.guess.depth() > 1 {
            true => drop(self.guess.back()),
            false => self.turn_to_taste(false, cx),
        }
        true
    }

    /// It is asked for anew.
    fn guess_new(&mut self) {
        self.guess.forget();
        self.guess_list = UniformListScrollHandle::new();
        self.unwanted.clear();
        self.chosen = None;
    }

    /// Others, or the same once more when they did not come.
    fn guess_anew(&mut self, others: bool, cx: &mut Context<Self>) {
        if others {
            // No two of them are the same list.
            self.guess_at = crate::random() as u64 | 1;
        }
        self.guess_new();
        self.follow_guess();
        cx.notify();
    }

    fn play_guess(&mut self, cx: &mut Context<Self>) {
        let output = self.player().output().map(String::from);
        if let Some(output) = output {
            self.played = None;
            self.guess.play_guess(self.guess_at, &output);
            self.turn_to_words(cx);
        }
        cx.notify();
    }

    /// What the person says of a song. Where that is no longer true of it, it is gone at once.
    pub(super) fn judge(&mut self, entry: &Entry, act: Act, cx: &mut Context<Self>) {
        let gone = match entry.under.as_deref() {
            Some(HEARTS) => act != Act::Love,
            Some(NEVERS) => act != Act::Never,
            _ => act == Act::Never,
        };
        if gone && self.is_guessing() {
            self.unwanted.push(entry.clone());
        }
        self.act(entry, act, cx);
    }

    /// What is there is what Claude chose.
    fn is_claudes(&self) -> bool {
        let first = match &self.rows {
            Rows::Entries(entries) => entries.first(),
            _ => None,
        };
        let own = first.is_some_and(|e| e.under.as_deref() == Some(CLAUDE));
        own && self.is_guessing()
    }

    /// How high the rows are that are there.
    pub(super) fn row_high(&self) -> f32 {
        if self.is_claudes() {
            TALL
        } else {
            ROW
        }
    }

    /// Over the songs: Claude can choose some of them, once the person wants that. What it is told is said before.
    fn claudes(&self, edge: f32, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        const TOLD: Text = Text::new(
            "听过的歌名会发给 Anthropic，用你自己的 Claude 额度",
            "Your songs, artists, and genres go to Anthropic. This uses your own Claude usage.",
        );
        let own = self.is_claudes();
        let (title, does, press) = match self.tube()?.picks {
            Picks::Off => return None,
            Picks::Waits => (
                tr!("Claude 正在挑…", "Claude is choosing…"),
                tr!(
                    "大约要一分钟，可以先听别的",
                    "This takes about a minute. You can play something else meanwhile."
                ),
                None,
            ),
            Picks::Not(Unpicked::TooFew) => (
                tr!("Claude 还不够了解你", "Claude doesn’t know your taste yet"),
                tr!(
                    "先听几首，或者给喜欢的歌按 ♥",
                    "Play a few songs, or click ♥ for the ones you like."
                ),
                Some(tr!("再试", "Try Again")),
            ),
            Picks::Not(Unpicked::Failed) => (
                tr!("这次没挑成", "No songs were chosen this time"),
                tr!(
                    "可能是 Claude 额度用完了，或者还没有登录 Claude Code",
                    "You may have reached your Claude usage limit, or Claude Code isn’t signed in."
                ),
                Some(tr!("再试", "Try Again")),
            ),
            _ if own => (
                tr!("想换一些？", "Want something else?"),
                TOLD.s(),
                Some(tr!("再挑一次", "Choose Again")),
            ),
            _ => (
                tr!("让 Claude 帮你挑", "Let Claude choose for you"),
                TOLD.s(),
                Some(tr!("开始挑", "Start")),
            ),
        };
        let color = self.tint().color;
        let order = cx.listener(|board: &mut Board, _: &ClickEvent, _, cx| {
            board.player().order(Order::Pick);
            cx.notify();
        });
        // All of it is to be read before it is pressed.
        let does = div().debug_selector(|| "claude-does".into()).child(does);
        let does = does.text_size(px(11.)).line_height(px(16.));
        let does = does.text_color(theme::soft());
        let words = div().flex_1().min_w_0();
        let words = words.child(div().truncate().line_height(px(18.)).child(title));
        let block = div()
            .debug_selector(|| "claude".into())
            .flex_none()
            .min_h(px(50.))
            .py(px(7.))
            .mx(px(edge))
            .mb(px(6.))
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(12.))
            .rounded(px(10.))
            .bg(theme::fill())
            .child(words.child(does))
            .children(press.map(|press| {
                pill("claude-pick", press)
                    .bg(color.opacity(0.17))
                    .text_color(color)
                    .on_click(order)
            }));
        Some(block)
    }

    /// How many headings are over this row, itself included.
    pub(super) fn heads_over(&self, n: usize) -> usize {
        match &self.rows {
            Rows::Entries(entries) if self.guess.depth() == 1 => {
                let lines = lines(entries, self.tastes);
                let at = lines
                    .iter()
                    .position(|l| matches!(l, Line::Row(row) if *row == n));
                at.map_or(0, |at| at - n)
            }
            _ => 0,
        }
    }

    /// Beside the name of what plays: whether the person likes it.
    pub(super) fn heart(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let loved = self.tube()?.loved;
        let player = self.player();
        player.live()?.playing.as_ref()?;
        let tint = self.tint();
        let press = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
            board.player().order(Order::Love(!loved));
            cx.notify();
        });
        let (of, color, words) = match loved {
            true => (
                icons::heart_full,
                tint.color,
                tr!("不再喜欢", "Remove from Favorites"),
            ),
            false => (
                icons::heart,
                theme::soft(),
                tr!(
                    "喜欢。以后多推荐这样的歌",
                    "Add to Favorites. Songs like this are recommended more often"
                ),
            ),
        };
        let heart = div()
            .id("heart")
            .debug_selector(|| "heart".into())
            .flex_none()
            .size(px(30.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .hover(|s| s.bg(theme::fill()))
            .active(|s| s.opacity(0.6))
            .tooltip(tip_of("heart", words))
            .on_click(press)
            .child(icon(of, 19., color));
        Some(heart)
    }

    /// `edge` is how far from the sides the words are.
    pub(super) fn guessed(&mut self, edge: f32, live: bool, cx: &mut Context<Self>) -> AnyElement {
        let opened = self.guess.opened();
        if let Some(opened) = opened.clone().filter(|_| self.guess.depth() > 1) {
            return self.opened(opened, live, cx);
        }
        let tastes = self.tastes;
        let (busy, all) = match opened {
            Some(opened) => (opened.busy, opened.entries),
            None => (true, Arc::default()),
        };
        let gone = |e: &Entry| self.unwanted.iter().any(|u| u.is(e));
        let entries = match all.iter().any(gone) {
            true => Arc::new(all.iter().filter(|e| !gone(e)).cloned().collect()),
            false => all,
        };
        self.rows = Rows::Entries(entries.clone());
        let some = !entries.is_empty() && live;
        let play = cx.listener(|board, _: &ClickEvent, _, cx| board.play_guess(cx));
        let others = cx.listener(|board, _: &ClickEvent, _, cx| board.guess_anew(true, cx));
        let title = |id: &'static str, words: &'static str| {
            let title = div().debug_selector(move || id.into()).text_size(px(15.));
            title.font_weight(FontWeight::SEMIBOLD).child(words)
        };
        let taste = |on: bool| {
            cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                board.turn_to_taste(on, cx);
            })
        };
        let head = div()
            .flex_none()
            .h(px(36.))
            .px(px(edge))
            .mb(px(4.))
            .flex()
            .items_center()
            .gap(px(8.))
            .map(|d| match tastes {
                true => {
                    let back = button(
                        "back",
                        icons::back,
                        (30., 18.),
                        tr!("返回", "Back"),
                        Some(taste(false)),
                    );
                    d.child(back.ml(px(-8.)))
                        .child(title("tastes", tr!("我的口味", "My Taste")))
                }
                false => d
                    .child(title("guessed", tr!("猜你喜欢", "For You")))
                    .child(div().flex_1())
                    .when(some, |d| {
                        d.child(pill("guess-play", tr!("全部播放", "Play All")).on_click(play))
                            .child(
                                pill("guess-others", tr!("换一批", "Show Others")).on_click(others),
                            )
                    })
                    .child(pill("to-taste", tr!("我的口味", "My Taste")).on_click(taste(true))),
            });
        let body = match entries.is_empty() {
            true if busy => waiting().into_any_element(),
            true if tastes => {
                let how = tr!(
                    "听过的歌，和按过 ♥ 的歌，会记在这里",
                    "Songs you play and songs you click ♥ for are kept here."
                );
                note(
                    tr!(
                        "还不知道你喜欢什么",
                        "Nothing is known about your taste yet"
                    ),
                    how,
                )
                .into_any_element()
            }
            true => {
                let again = cx.listener(|board, _: &ClickEvent, _, cx| {
                    board.guess_anew(false, cx);
                });
                let what = note(
                    tr!("暂时猜不出来", "No recommendations right now"),
                    tr!(
                        "YouTube 没有回答，也可以直接打字搜索",
                        "YouTube didn’t respond. You can also type to search."
                    ),
                );
                what.child(
                    pill("guess-again", tr!("重试", "Try Again"))
                        .mt(px(8.))
                        .on_click(again),
                )
                .into_any_element()
            }
            false => {
                let lines = lines(&entries, tastes);
                let (count, high) = (lines.len(), self.row_high());
                let rows = cx.processor(move |board: &mut Board, range: Range<usize>, _, cx| {
                    let one = |n: usize| match &lines[n] {
                        Line::Row(n) => board.entry(*n, &entries, live, cx),
                        Line::Head(words, count) => {
                            head_of(heading(words), *count, high).into_any_element()
                        }
                    };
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
        let claudes = (some && !tastes).then(|| self.claudes(edge, cx)).flatten();
        all.child(head)
            .children(claudes)
            .child(body)
            .into_any_element()
    }
}

/// What is under the other in the list.
enum Line {
    /// With how many are under it.
    Head(String, usize),
    Row(usize),
}

/// The rows, with a heading where another sort begins. One alone needs none, unless it says what the list is.
fn lines(entries: &[Entry], always: bool) -> Vec<Line> {
    let under = |n: usize| entries[n].under.as_deref();
    let always = always || (!entries.is_empty() && under(0) == Some(CLAUDE));
    let several = (1..entries.len()).any(|n| under(n) != under(0));
    let mut lines = Vec::new();
    for n in 0..entries.len() {
        let begins = n == 0 || under(n) != under(n - 1);
        if let Some(words) = under(n).filter(|_| begins && (several || always)) {
            let count = entries.iter().filter(|e| e.under.as_deref() == Some(words));
            lines.push(Line::Head(words.into(), count.count()));
        }
        lines.push(Line::Row(n));
    }
    lines
}

/// As high as a row, which all lines of such a list are.
fn head_of(words: &str, count: usize, high: f32) -> gpui::Div {
    let id = format!("head-{words}");
    div()
        .debug_selector(move || id)
        .w_full()
        .h(px(high))
        .px(px(8.))
        .pb(px(8.))
        .flex()
        .items_end()
        .gap(px(8.))
        .child(strong(words))
        .child(faint(format!("{count}")))
}
