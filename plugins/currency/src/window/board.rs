//! What is in the window: on the left all in common use, with what the amount is in each and how it went; on the right the
//! two that are looked at, large, and their line. One that is pressed in the list takes the place of the one of the two
//! that has the frame. The box takes whole questions as FinalTools' does.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    div, img, px, AnyElement, Bounds, Context, Div, Entity, Focusable, FontWeight, Image,
    ImageFormat, KeyDownEvent, MouseMoveEvent, Pixels, ScrollHandle, SharedString, Stateful,
    Subscription, Task, Window,
};
use line_field::{Field, Said};

use super::{line, theme};
use crate::beside::Listening;
use crate::book::{change, Ask, Book, Trend};
use crate::flags::flag;
use crate::history::Span;
use crate::kept::{Chosen, Folder, MAX_COMMON, MIN_COMMON};
use crate::money::all;
use crate::panel::{unclear, Pair, UNFINISHED};
use crate::rates::{exact, grouped, short};
use crate::typed::{plain, read, Money, Typed};

/// How often it looks whether something is old.
const TICK: Duration = Duration::from_secs(60);
/// Seconds after which prices nobody looks at are fetched again.
const IDLE: i64 = 600;
/// How long what was done is said.
const SAID: Duration = Duration::from_secs(3);

/// Fetches an address; none when there is no good answer.
pub type Get = Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

/// The list, what is free around the answer, the button between the cards, what is free on both sides of it and inside a
/// card with its frame, and the room for a number in the list.
const SIDE: f32 = 316.;
const PAD: f32 = 16.;
const TURN: f32 = 36.;
const GAP: f32 = 10.;
const CARD: f32 = 15.;
const VALUE: f32 = 100.;

const LINES: &str = "复制的有好几行，这里只能贴一行";

/// What the window needs of the computer.
#[derive(Clone)]
pub struct Tools {
    /// What is at an address, on the thread that asks.
    pub get: Get,
    /// Seconds since 1970.
    pub now: Rc<dyn Fn() -> i64>,
    /// A time by the person's clock.
    pub clock: Rc<dyn Fn(i64) -> String>,
    /// Brings FinalTools' input window up. Whether it could.
    pub summon: Rc<dyn Fn() -> bool>,
    /// The program was updated or removed.
    pub stale: Rc<dyn Fn() -> bool>,
}

pub struct Board {
    folder: Folder,
    tools: Tools,
    pub chosen: Chosen,
    pub book: Book,
    pub amount: Entity<Field>,
    pub search: Entity<Field>,
    pub from: Money,
    pub to: Money,
    /// The list is for the second of the two.
    pub into: bool,
    /// The two before what is in the box named others: they are back when that comes to nothing.
    before: (Money, Money),
    /// What was in the box.
    text: String,
    /// What was typed is no question: what is said of it.
    pub wrong: Option<String>,
    many: f64,
    /// Where the line is, and which of its rates the pointer is on.
    drawn: Bounds<Pixels>,
    marked: Option<usize>,
    /// What was done, and whether it went wrong.
    pub said: Option<(SharedString, bool)>,
    unsaid: Task<()>,
    flags: Vec<(Money, Arc<Image>)>,
    scroll: ScrollHandle,
    /// The panel finds the window as long as this is here.
    pub listening: Option<Listening>,
    _kept: Vec<Subscription>,
    _tick: Task<()>,
}

impl Board {
    pub fn new(
        folder: Folder,
        own: Option<&str>,
        tools: Tools,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Board {
        let chosen = folder.chosen().unwrap_or(Chosen::new(own));
        let book = Book::from_json(&folder.fetched());
        let amount = cx.new(|cx| Field::new("100", "1", 26., theme::field, cx));
        let search = cx.new(|cx| Field::new("", "搜索货币或加密货币", 13., theme::field, cx));
        let kept = vec![
            cx.subscribe_in(&amount, window, Self::amount_said),
            cx.subscribe_in(&search, window, Self::search_said),
            cx.observe_window_activation(window, |board, window, cx| {
                if window.is_window_active() {
                    board.reload(cx);
                }
            }),
        ];
        let tick = cx.spawn_in(window, async move |board, cx| loop {
            cx.background_executor().timer(TICK).await;
            let tick = |b: &mut Board, w: &mut Window, cx: &mut Context<Board>| b.tick(w, cx);
            if board.update_in(cx, tick).is_err() {
                return;
            }
        });
        let (to, from) = (chosen.common[0], chosen.common[1]);
        let focus = amount.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        let mut board = Board {
            folder,
            tools,
            chosen,
            book,
            amount,
            search,
            from,
            to,
            into: true,
            before: (from, to),
            text: String::new(),
            wrong: None,
            many: 100.,
            drawn: Bounds::default(),
            marked: None,
            said: None,
            unsaid: Task::ready(()),
            flags: Vec::new(),
            scroll: ScrollHandle::new(),
            listening: None,
            _kept: kept,
            _tick: tick,
        };
        board.fetch_due(cx);
        board
    }

    /// What the panel left: a question, or none.
    pub fn take_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((text, dark)) = self.folder.take_ask() {
            theme::set_dark(dark);
            if !text.trim().is_empty() {
                self.ask(&text, cx);
            }
        }
        let focus = self.amount.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.reload(cx);
    }

    /// As if it was typed. What the two cards say themselves is not in the box, too.
    pub fn ask(&mut self, text: &str, cx: &mut Context<Self>) {
        self.read(text);
        let text = match self.wrong {
            Some(_) => text.into(),
            None => exact(self.many),
        };
        self.amount.update(cx, |f, cx| f.set(&text, cx));
        self.settle();
        self.fetch_due(cx);
    }

    /// The two are what the person wants, whatever is typed next.
    fn settle(&mut self) {
        self.before = (self.from, self.to);
        self.text.clear();
    }

    fn read(&mut self, text: &str) {
        // A letter is taken away again.
        let back = self.text.starts_with(text) && !text.is_empty();
        self.text = text.into();
        self.wrong = None;
        match read(text, self.chosen.common[0]) {
            Typed::Nothing => self.many = 1.,
            Typed::Unclear(part) => {
                self.wrong = Some(unclear(&part));
                (self.from, self.to) = self.before;
            }
            Typed::Asked(asked) => {
                self.many = asked.amount.unwrap_or(1.);
                if asked.unfinished {
                    self.wrong = Some(UNFINISHED.into());
                }
                let Some(from) = asked.from.first().copied() else {
                    // Another amount of the same, unless what named them is just being taken away.
                    match back {
                        true => (self.from, self.to) = self.before,
                        false => self.before = (self.from, self.to),
                    }
                    return;
                };
                self.from = from;
                let to = asked.to.iter().copied().find(|m| *m != from);
                // The other of the two stays, unless it is this one now.
                self.to = to.unwrap_or(match self.before {
                    (_, to) if to != from => to,
                    (other, _) if other != from => other,
                    _ => self.chosen.common[usize::from(self.chosen.common[0] == from)],
                });
            }
        }
    }

    /// The panel may have changed what is chosen, and time went by.
    fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some(chosen) = self.folder.chosen() {
            self.chosen = chosen;
        }
        self.fetch_due(cx);
        cx.notify();
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let active = window.is_window_active();
        if !active && (self.tools.stale)() {
            self.close(window);
            return;
        }
        let at = self.book.prices.as_ref().map_or(0, |p| p.at);
        // The network may be there again.
        if active || !(0..IDLE).contains(&((self.tools.now)() - at)) {
            self.book.forgive();
            self.fetch_due(cx);
        }
        cx.notify();
    }

    fn fetch_due(&mut self, cx: &mut Context<Self>) {
        let now = (self.tools.now)();
        let mut asks = self.book.due(now);
        // The list has the days of the last month.
        let past = [self.chosen.span, Span::Month];
        asks.extend(past.into_iter().find_map(|s| self.book.past_due(s, now)));
        self.fetch(asks, cx);
    }

    fn fetch(&mut self, asks: impl IntoIterator<Item = Ask>, cx: &mut Context<Self>) {
        for ask in asks {
            let url = ask.url((self.tools.now)());
            let get = self.tools.get.clone();
            let body = cx.background_executor().spawn(async move { get(&url) });
            cx.spawn(async move |board, cx| {
                let body = body.await;
                let _ = board.update(cx, |board, cx| board.answered(ask, body, cx));
            })
            .detach();
        }
    }

    fn answered(&mut self, ask: Ask, body: Option<Vec<u8>>, cx: &mut Context<Self>) {
        let now = (self.tools.now)();
        let came = self.book.answered(ask, body.as_deref(), now);
        self.fetch(came.next, cx);
        // Prices come every minute, and are kept as the window closes.
        if came.new && !matches!(ask, Ask::Prices(_)) {
            self.folder.keep_fetched(&self.book.to_json());
        }
        self.fetch_due(cx);
        cx.notify();
    }

    fn renew(&mut self, cx: &mut Context<Self>) {
        let asks = self.book.renew();
        self.fetch(asks, cx);
        self.fetch_due(cx);
        cx.notify();
    }

    fn say(&mut self, text: impl Into<SharedString>, wrong: bool, cx: &mut Context<Self>) {
        self.said = Some((text.into(), wrong));
        self.unsaid = cx.spawn(async move |board, cx| {
            cx.background_executor().timer(SAID).await;
            let _ = board.update(cx, |board, cx| {
                board.said = None;
                cx.notify();
            });
        });
        cx.notify();
    }

    /// Changes what is chosen, where the panel may have changed it meanwhile. Whether that is kept.
    fn choose(&mut self, cx: &mut Context<Self>, how: impl FnOnce(&mut Chosen)) -> bool {
        let mut chosen = self.folder.chosen().unwrap_or(self.chosen.clone());
        how(&mut chosen);
        let kept = self.folder.keep_chosen(&chosen);
        if !kept {
            self.say("没能记住这次的改动", true, cx);
        }
        self.chosen = chosen;
        self.fetch_due(cx);
        cx.notify();
        kept
    }

    fn amount_said(
        &mut self,
        field: &Entity<Field>,
        said: &Said,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match said {
            Said::Changed => {
                let text = field.read(cx).text().to_owned();
                self.read(&text);
                self.marked = None;
                self.fetch_due(cx);
            }
            Said::Enter => self.copy(cx),
            Said::Up => self.step(-1, cx),
            Said::Down => self.step(1, cx),
            Said::Tab => {
                let focus = self.search.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            }
            Said::Lines => self.say(LINES, true, cx),
            Said::Escape | Said::Space => {}
        }
        cx.notify();
    }

    fn search_said(
        &mut self,
        _: &Entity<Field>,
        said: &Said,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let done = match said {
            Said::Changed => {
                self.scroll.set_offset(Default::default());
                false
            }
            Said::Enter => {
                let first = self.listed(cx).first().copied();
                if let Some(first) = first.filter(|_| self.searching(cx)) {
                    self.take(first, cx);
                }
                first.is_some()
            }
            Said::Escape | Said::Tab => true,
            Said::Lines => {
                self.say(LINES, true, cx);
                false
            }
            Said::Up | Said::Down | Said::Space => false,
        };
        if done {
            if *said != Said::Tab {
                self.search.update(cx, |f, cx| f.set("", cx));
            }
            let focus = self.amount.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    fn searching(&self, cx: &Context<Self>) -> bool {
        !self.search.read(cx).text().trim().is_empty()
    }

    /// Those in common use, or all that are looked for: the ones that begin with it before the ones that have it in them.
    pub fn listed(&self, cx: &Context<Self>) -> Vec<Money> {
        let text = plain(self.search.read(cx).text().trim());
        if text.is_empty() {
            return self.chosen.common.clone();
        }
        let place = |m: &Money| {
            let names = [plain(m.name), m.code.to_lowercase()];
            let names = names.iter().map(String::as_str);
            let mut names = names.chain(m.also.split_whitespace());
            match names.clone().any(|n| n.starts_with(&text)) {
                true => 0,
                false if names.any(|n| n.contains(&text)) => 1,
                false => 2,
            }
        };
        let mut found: Vec<Money> = all().filter(|m| place(m) < 2).collect();
        found.sort_by_key(place);
        found
    }

    /// The next one of the list, as it is to be seen, for the side that has the frame.
    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let listed = self.listed(cx);
        let (now, other) = match self.into {
            true => (self.to, self.from),
            false => (self.from, self.to),
        };
        if listed.iter().all(|m| *m == other) {
            return;
        }
        let count = listed.len() as isize;
        let at = listed.iter().position(|m| *m == now);
        let mut at = at.map_or(if by > 0 { -1 } else { count }, |at| at as isize);
        loop {
            at = (at + by).rem_euclid(count);
            if listed[at as usize] != other {
                break;
            }
        }
        self.scroll.scroll_to_item(at as usize);
        self.take(listed[at as usize], cx);
    }

    /// This one is on the side that has the frame.
    pub fn take(&mut self, money: Money, cx: &mut Context<Self>) {
        let (own, other) = match self.into {
            true => (&mut self.to, &mut self.from),
            false => (&mut self.from, &mut self.to),
        };
        if *other == money {
            std::mem::swap(own, other);
        } else {
            *own = money;
        }
        self.said_by_cards(cx);
    }

    fn turn(&mut self, cx: &mut Context<Self>) {
        std::mem::swap(&mut self.from, &mut self.to);
        self.said_by_cards(cx);
    }

    /// The two are other ones than what was typed: the box has the amount alone.
    fn said_by_cards(&mut self, cx: &mut Context<Self>) {
        self.marked = None;
        self.settle();
        if self.wrong.is_none() {
            let many = exact(self.many);
            if self.amount.read(cx).text() != many {
                self.amount.update(cx, |f, cx| f.set(&many, cx));
            }
        }
        self.fetch_due(cx);
        cx.notify();
    }

    pub fn pair(&self) -> Option<Pair> {
        Some(Pair {
            amount: self.many,
            from: self.from,
            to: self.to,
            rate: self.book.rate(self.from, self.to)?,
        })
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let Some(pair) = self.pair().filter(|_| self.wrong.is_none()) else {
            return;
        };
        let result = pair.comes_to();
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(result.clone()));
        self.say(format!("已复制 {result}（{}）", pair.to.name), false, cx);
    }

    /// From now on the panel opens, not this.
    fn back_to_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The next time it would be the window again.
        if !self.choose(cx, |c| c.window = false) {
            return;
        }
        if (self.tools.summon)() {
            self.close(window);
        } else {
            let text = "下次打开就是小面板。没能叫出 FinalTools，请按它的快捷键";
            self.say(text, true, cx);
        }
    }

    /// The last thing that is done.
    pub fn put_away(&mut self) {
        self.listening = None;
        self.folder.keep_fetched(&self.book.to_json());
    }

    fn close(&mut self, window: &mut Window) {
        self.put_away();
        window.remove_window();
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if !k.modifiers.control || k.modifiers.alt || k.modifiers.shift {
            return;
        }
        match k.key.as_str() {
            "s" => self.turn(cx),
            "r" => self.renew(cx),
            "o" => self.back_to_panel(window, cx),
            "w" => self.close(window),
            "c" => self.copy(cx),
            "f" => {
                let focus = self.search.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn flag(&mut self, of: Money, high: f32) -> Div {
        let known = self.flags.iter().find(|(m, _)| *m == of);
        let picture = known.map(|(_, i)| i.clone()).or_else(|| {
            let image = Image::from_bytes(ImageFormat::Png, flag(of)?.to_vec());
            let image = Arc::new(image);
            self.flags.push((of, image.clone()));
            Some(image)
        });
        let wide = high / 3. * 4.;
        div()
            .flex_none()
            .w(px(wide))
            .h(px(high))
            .flex()
            .justify_center()
            .when_some(picture, |d, p| {
                let wide = if of.is_coin() { high } else { wide };
                d.child(img(p).w(px(wide)).h(px(high)))
            })
    }

    fn trend(&self) -> Result<Trend, String> {
        let trend = self.book.trend(self.chosen.span, self.from, self.to);
        trend.map_err(|why| why.says("按 Ctrl+R "))
    }

    fn row(&mut self, at: usize, money: Money, cx: &mut Context<Self>) -> Stateful<Div> {
        let own = self.chosen.common[0];
        let common = self.chosen.common.contains(&money);
        let looked_at = if self.into { self.to } else { self.from };
        let value = match self.book.rate(self.from, money) {
            _ if self.wrong.is_some() => String::new(),
            _ if money == self.from => grouped(&exact(self.many)),
            Some(rate) => {
                let (amount, from, to) = (self.many, self.from, money);
                let pair = Pair {
                    amount,
                    from,
                    to,
                    rate,
                };
                grouped(&pair.comes_to())
            }
            None => "—".into(),
        };
        let size = fitting(&value, VALUE, 14.);
        let coin = self.book.prices.as_ref().and_then(|p| p.coin(money));
        let changed = coin.and_then(|c| c.change).map(change);
        // How it went in the person's own money, of which there is nothing to say itself.
        let days = self.book.trend(Span::Month, money, own);
        let days = days.ok().filter(|_| money != own);
        let days = days.map_or(Vec::new(), |t| t.rates());
        let button = |id: &'static str, label: &'static str| {
            div()
                .id((id, at))
                .w(px(24.))
                .h(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .bg(theme::card())
                .border_1()
                .border_color(theme::line())
                .text_size(px(13.))
                .hover(|d| d.border_color(theme::accent()))
                .child(label)
        };
        let act = |board: Money, how: fn(&mut Chosen, Money)| {
            cx.listener(move |b: &mut Board, _: &gpui::ClickEvent, _, cx| {
                cx.stop_propagation();
                b.choose(cx, |c| how(c, board));
            })
        };
        let add = act(money, Chosen::add);
        let first = act(money, Chosen::put_first);
        let remove = act(money, Chosen::remove);
        let spare = self.chosen.common.len() > MIN_COMMON;
        let room = self.chosen.common.len() < MAX_COMMON;
        let buttons = div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(4.))
            .when(common, |d| {
                d.invisible()
                    .group_hover("row", |d| d.visible())
                    .when(money != own, |d| {
                        d.child(button("first", "↑").on_click(first))
                    })
                    .when(spare, |d| d.child(button("remove", "×").on_click(remove)))
            })
            .when(!common && room, |d| {
                d.child(button("add", "＋").on_click(add))
            });
        let middle = div()
            .relative()
            .flex_none()
            .w(px(56.))
            .h(px(24.))
            .when(common, |d| {
                let line = line::small(days).size_full();
                d.child(
                    div()
                        .size_full()
                        .group_hover("row", |d| d.invisible())
                        .child(line),
                )
            })
            .child(buttons);
        div()
            .id(("money", at))
            .group("row")
            .flex_none()
            .h(px(48.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(7.))
            .cursor_pointer()
            .when(money == looked_at, |d| d.bg(theme::chosen()))
            .when(money != looked_at, |d| d.hover(|d| d.bg(theme::hover())))
            .child(self.flag(money, 21.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_size(px(14.)).truncate().child(money.name))
                    .child(faint(money.code)),
            )
            .child(middle)
            .child(
                div()
                    .flex_none()
                    .w(px(VALUE))
                    .text_right()
                    .child(div().text_size(px(size)).truncate().child(value))
                    .when_some(changed, |d, c| d.child(faint(c))),
            )
            .on_click(cx.listener(move |board, _, window, cx| {
                board.take(money, cx);
                let focus = board.amount.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            }))
    }

    fn side(&mut self, cx: &mut Context<Self>) -> Div {
        let listed = self.listed(cx);
        let none = listed.is_empty();
        let rows: Vec<_> = listed
            .into_iter()
            .enumerate()
            .map(|(at, money)| self.row(at, money, cx))
            .collect();
        let search = div()
            .flex_none()
            .h(px(32.))
            .mx(px(10.))
            .px(px(10.))
            .rounded(px(7.))
            .border_1()
            .border_color(theme::line())
            .bg(theme::card())
            .child(self.search.clone());
        div()
            .flex_none()
            .w(px(SIDE))
            .h_full()
            .pt(px(12.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .bg(theme::side())
            .border_r_1()
            .border_color(theme::line())
            .child(search)
            .when(!self.searching(cx), |d| {
                let own = self.chosen.common[0].name;
                let says = format!("小线：对{own}近 30 天，部分币近 7 天");
                d.child(faint(says).flex_none().px(px(16.)))
            })
            .child(
                div()
                    .id("list")
                    .flex_1()
                    .min_h_0()
                    .px(px(6.))
                    .pb(px(8.))
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows)
                    .when(none, |d| {
                        d.child(faint("没有找到，可以打代码或名称").px(px(10.)))
                    }),
            )
    }

    /// One of the two, with this much room for a number.
    fn card(&mut self, into: bool, room: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let money = if into { self.to } else { self.from };
        let framed = self.into == into;
        let inside: AnyElement = if into {
            let result = match (self.pair(), &self.wrong) {
                (Some(pair), None) => grouped(&pair.comes_to()),
                _ => "—".into(),
            };
            let size = fitting(&result, room, 26.);
            div()
                .id("result")
                .h(px(38.))
                .flex()
                .items_center()
                .cursor_pointer()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(size))
                        .line_height(px(38.))
                        .child(result),
                )
                .into_any_element()
        } else {
            div()
                .h(px(38.))
                .child(self.amount.clone())
                .into_any_element()
        };
        div()
            .id(if into { "into" } else { "from" })
            .flex_1()
            .min_w_0()
            .p(px(CARD - 1.))
            .rounded(px(10.))
            .border_1()
            .border_color(match framed {
                true => theme::accent(),
                false => theme::line(),
            })
            .bg(theme::card())
            .child(
                div()
                    .mb(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(self.flag(money, 18.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(14.))
                            .child(money.name),
                    )
                    .child(faint(money.code).flex_none())
                    .when(into, |d| {
                        let copy = small_button("copy", "复制");
                        // The two cards are of one height.
                        d.child(
                            copy.ml_auto()
                                .my(px(-5.))
                                .on_click(cx.listener(|b, _, _, cx| b.copy(cx))),
                        )
                    }),
            )
            .child(inside)
            .on_click(cx.listener(move |board, _, _, cx| {
                board.into = into;
                cx.notify();
            }))
    }

    fn past(&mut self, cx: &mut Context<Self>) -> Div {
        let trend = self.trend();
        let spans = Span::ALL.map(|span| {
            let on = span == self.chosen.span;
            div()
                .id(span.id())
                .px(px(10.))
                .h(px(24.))
                .flex()
                .items_center()
                .rounded(px(5.))
                .text_size(px(12.))
                .cursor_pointer()
                .when(on, |d| d.bg(theme::chosen()))
                .when(!on, |d| d.hover(|d| d.bg(theme::hover())))
                .child(span.name())
                .on_click(cx.listener(move |board, _, _, cx| {
                    board.marked = None;
                    board.book.forgive();
                    board.choose(cx, |c| c.span = span);
                }))
        });
        let marked = trend.as_ref().ok().and_then(|t| {
            let (when, rate) = t.points.get(self.marked?)?;
            let rate = grouped(&short(*rate, 5));
            let (from, to) = (self.from.name, self.to.name);
            Some(format!("{when}　1 {from} = {rate} {to}"))
        });
        let says = match (&trend, marked) {
            (_, Some(marked)) => marked,
            (Ok(trend), None) => trend.standing(),
            (Err(why), None) => why.clone(),
        };
        let head = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(14.))
                    .child(says),
            )
            .children(spans);
        let chart = div().relative().flex_1().min_h(px(120.));
        let (chart, foot) = match trend {
            Ok(trend) => {
                let (rates, mean) = (trend.rates(), trend.mean);
                let me = cx.entity();
                let average = format!("虚线是平均 {}", grouped(&short(mean, 5)));
                let note = match trend.note() {
                    "" => average,
                    note => format!("{note} · {average}"),
                };
                let foot = div()
                    .flex()
                    .justify_between()
                    .child(faint(trend.points[0].0.clone()))
                    .child(faint(note))
                    .child(faint(trend.points[trend.points.len() - 1].0.clone()));
                let marked = self.marked;
                let count = rates.len();
                let line = line::large(rates, mean, marked, move |bounds, cx| {
                    me.update(cx, |board, _| board.drawn = bounds);
                });
                let chart = chart
                    .id("chart")
                    .on_mouse_move(cx.listener(move |board, e: &MouseMoveEvent, _, cx| {
                        let at = line::nearest(count, board.drawn, e.position.x);
                        if board.marked != Some(at) {
                            board.marked = Some(at);
                            cx.notify();
                        }
                    }))
                    .on_hover(cx.listener(|board, on: &bool, _, cx| {
                        if !on {
                            board.marked = None;
                            cx.notify();
                        }
                    }))
                    .child(line.size_full());
                (chart, Some(foot))
            }
            Err(_) => (chart.id("chart"), None),
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(head)
            .child(chart)
            .children(foot)
    }

    fn foot(&self, cx: &mut Context<Self>) -> Div {
        let (said, wrong) = match &self.said {
            Some((said, wrong)) => (said.clone(), *wrong),
            None => (
                "回车复制 · ↑↓ 换一种 · 也可以直接打 0.5 btc 日元".into(),
                false,
            ),
        };
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                faint(said)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(wrong, |d| d.text_color(theme::danger())),
            )
            .child(
                small_button("renew", "更新　Ctrl+R")
                    .on_click(cx.listener(|b, _, _, cx| b.renew(cx))),
            )
            .child(
                small_button("panel", "改用小面板　Ctrl+O")
                    .on_click(cx.listener(|b, _, window, cx| b.back_to_panel(window, cx))),
            )
    }
}

/// The size of the letters with which a number is seen whole in this much room: one that is cut off is another number.
fn fitting(number: &str, room: f32, most: f32) -> f32 {
    /// How wide a digit is, of letters of size one. Commas are narrower.
    const DIGIT: f32 = 0.57;
    (room / (number.chars().count() as f32 * DIGIT)).clamp(8., most)
}

fn faint(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(17.))
        .text_color(theme::faint())
        .child(text.into())
}

fn small_button(id: &'static str, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .h(px(28.))
        .px(px(10.))
        .flex()
        .items_center()
        .rounded(px(6.))
        .border_1()
        .border_color(theme::line())
        .bg(theme::card())
        .text_size(px(12.))
        .cursor_pointer()
        .hover(|d| d.border_color(theme::accent()))
        .child(label)
}

impl Render for Board {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let beside = SIDE + 2. * PAD + TURN + 2. * GAP;
        let room = (f32::from(window.viewport_size().width) - beside) / 2. - 2. * CARD;
        let coins = self.from.is_coin() || self.to.is_coin();
        let state = {
            let clock = self.tools.clock.clone();
            let pair = self.pair().map(|p| (p.from, p.to));
            self.book.state(pair.as_slice(), coins, true, &*clock)
        };
        let under = match (&self.wrong, self.pair()) {
            (Some(wrong), _) => wrong.clone(),
            (None, Some(pair)) => format!("{} · {state}", pair.at_rate()),
            (None, None) => state,
        };
        let turn = div()
            .id("turn")
            .flex_none()
            .size(px(TURN))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(theme::line())
            .bg(theme::card())
            .text_size(px(17.))
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .hover(|d| d.border_color(theme::accent()))
            .child("⇄")
            .on_click(cx.listener(|board, _, _, cx| board.turn(cx)));
        let cards = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(GAP))
            .child(self.card(false, room, cx))
            .child(turn)
            .child(self.card(true, room, cx));
        let answer = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .p(px(PAD))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(cards)
            .child(faint(under).flex_none())
            .child(self.past(cx))
            .child(self.foot(cx));
        div()
            .size_full()
            .flex()
            .font_family("Microsoft YaHei UI")
            .line_height(px(20.))
            .bg(theme::paper())
            .text_color(theme::text())
            .on_key_down(cx.listener(Self::key))
            .child(self.side(cx))
            .child(answer)
    }
}
