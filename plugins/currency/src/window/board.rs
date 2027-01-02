//! What is in the window. FinalTools has the box and the keyboard, so what the two are comes of what is typed there, and of
//! what was pressed since: one that is pressed in the list takes the place of the one of the two that has the frame, until
//! other currencies are typed.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use ft_plugin_guest::core::protocol::{FromPlugin, HttpOutcome, Method, RequestId};
use ft_plugin_guest::core::ui::{Event, Kind, Node, Tree};
use ft_plugin_guest::Remote;
use gpui::prelude::*;
use gpui::{
    div, img, px, Bounds, ClickEvent, Context, Div, FontWeight, Image, ImageFormat, MouseDownEvent,
    MouseMoveEvent, Pixels, ScrollHandle, SharedString, Stateful, Task, Window,
};
use lang::{tr, trf, Lang, Text};
use own_window::hosted::{Stand, LARGE};

use super::{line, theme};
use crate::book::{change, Ask, Book, Kind as Of, NoTrend, Trend};
use crate::flags::flag;
use crate::history::{day_says, Span};
use crate::kept::{Chosen, Folder, MAX_COMMON, MIN_COMMON};
use crate::money::all;
use crate::panel::{
    added, unclear, was, Desktop, Pair, CACHE_FAILED, EXAMPLES, NOT_COPIED, NOT_KEPT, NO_RATE,
    STALE, UNFINISHED, WAIT,
};
use crate::rates::{exact, grouped, short};
use crate::typed::{plain, read, Money, Typed};

/// How often it looks whether something is old.
const TICK: Duration = Duration::from_secs(60);
/// How long what was done is said.
const SAID: Duration = Duration::from_secs(3);
/// How much it is of until an amount is typed.
const MANY: f64 = 100.;

/// How wide the list is. The names are longer in English.
fn side() -> f32 {
    match lang::current() {
        Lang::Zh => 316.,
        Lang::En => 348.,
    }
}

/// What is free around everything, the button between the cards, what is free on both sides of it and inside a
/// card, and the room for a number in the list.
const PAD: f32 = 16.;
const TURN: f32 = 36.;
const GAP: f32 = 10.;
const CARD: f32 = 16.;
const VALUE: f32 = 100.;
/// The letters of the two amounts.
const AMOUNT: f32 = 30.;

/// What the window begins with.
pub struct Begin {
    pub folder: Folder,
    pub desktop: Box<dyn Desktop>,
    pub remote: Remote,
    /// What a version that did not have a folder gave FinalTools to keep.
    pub record: Option<Vec<u8>>,
}

/// What was done, which is put into words as it is drawn: the language may be another one by then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Said {
    Copied(Pair),
    Added(Money),
    /// It went wrong.
    Not(Text),
}

impl Said {
    pub fn words(self) -> String {
        match self {
            Said::Copied(pair) => pair.copied(),
            Said::Added(money) => added(money),
            Said::Not(why) => why.into(),
        }
    }
}

const FULL: Text = Text::new(
    "常用货币已经放满了，先移除一种",
    "Favorites are full. Remove one first",
);

/// The currencies that were typed: from which into which. Several for an unfinished word.
type Named = (Vec<Money>, Vec<Money>);

pub struct Board {
    remote: Remote,
    desktop: Box<dyn Desktop>,
    folder: Folder,
    /// Its place in FinalTools' panel.
    stand: Option<Stand>,
    pub chosen: Chosen,
    pub book: Book,
    cache_failed: bool,
    /// The requests that are out.
    asked: Vec<(RequestId, Ask)>,
    /// What is in FinalTools' box, and the currencies in it.
    text: String,
    named: Named,
    /// The two that were chosen by pressing, and whether they still count over what is typed: until other currencies are.
    settled: Option<((Money, Money), bool)>,
    pub from: Money,
    pub to: Money,
    many: f64,
    /// What was typed is no question: the part of it that says nothing.
    pub wrong: Option<String>,
    /// More of the amount is to come, so that nothing is copied yet.
    unfinished: bool,
    /// The second of the two has the frame.
    pub into: bool,
    /// The list is there to be changed, with what was in the box as that began: what is typed since is looked for.
    pub editing: Option<String>,
    /// The one of that list the keys are for.
    at: Option<Money>,
    /// Where the line is, which of its rates the pointer is on, and which was pressed.
    drawn: Bounds<Pixels>,
    hover: Option<usize>,
    pub pinned: Option<usize>,
    pub said: Option<Said>,
    unsaid: Task<()>,
    flags: Vec<(Money, Arc<Image>)>,
    scroll: ScrollHandle,
    _tick: Task<()>,
}

/// No number twice in a process: an answer to the last window is none to this one.
fn request() -> RequestId {
    static LAST: AtomicU32 = AtomicU32::new(0);
    RequestId(LAST.fetch_add(1, Ordering::Relaxed) + 1)
}

impl Board {
    pub fn new(begin: Begin, stand: Option<Stand>, cx: &mut Context<Self>) -> Board {
        let Begin {
            folder,
            desktop,
            remote,
            record,
        } = begin;
        let (chosen, done) = folder.begin(record.as_deref(), desktop.currency().as_deref());
        if done {
            remote.save(request(), &[]);
        }
        let book = Book::from_json(&folder.fetched());
        let tick = cx.spawn(async move |board, cx| loop {
            cx.background_executor().timer(TICK).await;
            if board.update(cx, Self::tick).is_err() {
                return;
            }
        });
        let (from, to) = chosen.start();
        let mut board = Board {
            remote,
            desktop,
            folder,
            stand,
            chosen,
            book,
            cache_failed: false,
            asked: Vec::new(),
            text: String::new(),
            named: Named::default(),
            settled: None,
            from,
            to,
            many: MANY,
            wrong: None,
            unfinished: false,
            into: true,
            editing: None,
            at: None,
            drawn: Bounds::default(),
            hover: None,
            pinned: None,
            said: None,
            unsaid: Task::ready(()),
            flags: Vec::new(),
            scroll: ScrollHandle::new(),
            _tick: tick,
        };
        board.fetch_due();
        board
    }

    /// Tells FinalTools that this window is the panel, and that Esc is for it while the list is changed. Whether it has a
    /// place there.
    pub fn stand(&self) -> bool {
        let Some(stand) = &self.stand else {
            return false;
        };
        let kind = Kind::Window {
            window: stand.handle(),
            height: LARGE.1 as u32,
            back: self.editing.is_some(),
            keys: false,
            action: None,
        };
        let id = "window".into();
        self.remote.ui(Tree {
            root: Node { id, kind },
        });
        true
    }

    /// The last thing that is done. Prices come every minute, and are kept only now.
    pub fn close(&mut self) {
        self.folder.keep_fetched(&self.book);
    }

    /// `text` is in FinalTools' box now.
    pub fn typed(&mut self, text: &str, cx: &mut Context<Self>) {
        self.text = text.into();
        match &self.editing {
            Some(_) => {
                self.at = None;
                self.scroll.set_offset(Default::default());
            }
            None => self.read(),
        }
        self.fetch_due();
        cx.notify();
    }

    /// Works out what is asked: the currencies that are typed, and those there were for the ones that are not.
    fn read(&mut self) {
        (self.wrong, self.unfinished, self.many) = (None, false, MANY);
        let mut named = Named::default();
        match read(&self.text, self.chosen.common[0]) {
            Typed::Nothing => {}
            Typed::Unclear(part) => self.wrong = Some(part),
            Typed::Asked(asked) => {
                let none = if asked.from.is_empty() { MANY } else { 1. };
                self.many = asked.amount.unwrap_or(none);
                self.unfinished = asked.unfinished;
                named = (asked.from, asked.to);
            }
        }
        if named != self.named {
            // What an unfinished word stands for is in the list, to be chosen from.
            self.into = named.0.len() < 2 || named.1.len() > 1;
            self.named = named;
            if let Some((_, over)) = &mut self.settled {
                *over = false;
            }
            self.scroll.set_offset(Default::default());
        }
        let two = self.two();
        if two != (self.from, self.to) {
            (self.from, self.to) = two;
            (self.hover, self.pinned) = (None, None);
        }
    }

    fn two(&self) -> (Money, Money) {
        let common = &self.chosen.common;
        let before = match &self.settled {
            Some((two, true)) => return *two,
            Some((two, _)) => Some(*two),
            None => None,
        };
        let (from, to) = &self.named;
        let not_to = from.iter().find(|m| to.first() != Some(m));
        let Some(from) = not_to.or(from.first()).copied() else {
            return before.unwrap_or(self.chosen.start());
        };
        // One that is typed goes into the person's own.
        let before = before.unwrap_or((common[1], common[0]));
        // Into itself is into nothing.
        let others = to.iter().chain([&before.1, &before.0]).chain(common);
        let to = others.copied().find(|m| *m != from);
        (from, to.unwrap_or(before.1))
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        // The network may be there again.
        self.book.forgive();
        self.fetch_due();
        cx.notify();
    }

    fn fetch_due(&mut self) {
        let now = self.desktop.now();
        let mut asks = self.book.due(now);
        // The list has the days of the last month.
        let past = [self.chosen.span, Span::Month];
        asks.extend(past.into_iter().find_map(|s| self.book.past_due(s, now)));
        self.fetch(asks);
    }

    fn fetch(&mut self, asks: impl IntoIterator<Item = Ask>) {
        for ask in asks {
            let request = request();
            let get = FromPlugin::Http {
                request,
                method: Method::Get,
                url: ask.url(self.desktop.now()),
                headers: Vec::new(),
                wait: Some(WAIT),
                after: None,
            };
            self.remote.send(&get, &[]);
            self.asked.push((request, ask));
        }
    }

    pub fn answered(
        &mut self,
        request: RequestId,
        outcome: &HttpOutcome,
        body: &[u8],
        cx: &mut Context<Self>,
    ) {
        let Some(at) = self.asked.iter().position(|(r, _)| *r == request) else {
            return;
        };
        let (_, ask) = self.asked.remove(at);
        let good = matches!(outcome, HttpOutcome::Response { status: 200, .. });
        let came = self
            .book
            .answered(ask, good.then_some(body), self.desktop.now());
        self.fetch(came.next);
        if came.new && !matches!(ask, Ask::Prices(_)) {
            self.cache_failed = !self.folder.keep_fetched(&self.book);
            // The line may have other days now.
            (self.hover, self.pinned) = (None, None);
        }
        self.fetch_due();
        cx.notify();
    }

    fn renew(&mut self, cx: &mut Context<Self>) {
        let asks = self.book.renew();
        self.fetch(asks);
        self.fetch_due();
        cx.notify();
    }

    fn say(&mut self, said: Said, cx: &mut Context<Self>) {
        self.said = Some(said);
        self.unsaid = cx.spawn(async move |board, cx| {
            cx.background_executor().timer(SAID).await;
            let _ = board.update(cx, |board, cx| {
                board.said = None;
                cx.notify();
            });
        });
        cx.notify();
    }

    fn choose(&mut self, how: impl FnOnce(&mut Chosen), cx: &mut Context<Self>) {
        how(&mut self.chosen);
        if !self.folder.keep_chosen(&self.chosen) {
            self.say(Said::Not(NOT_KEPT), cx);
        }
        // The first is what is gone to by itself.
        if self.settled.is_none() {
            (self.from, self.to) = self.two();
            (self.hover, self.pinned) = (None, None);
        }
        self.fetch_due();
        cx.notify();
    }

    fn span(&mut self, span: Span, cx: &mut Context<Self>) {
        (self.hover, self.pinned) = (None, None);
        self.book.retry_past(span);
        self.choose(|c| c.span = span, cx);
    }

    /// A key FinalTools' box had no use for.
    pub fn event(&mut self, event: &Event, cx: &mut Context<Self>) {
        let Event::Key {
            key,
            ctrl,
            alt,
            shift,
            win,
            held,
        } = event
        else {
            return;
        };
        if *alt || *shift || *win {
            return;
        }
        match (ctrl, key.as_str()) {
            (false, "up") => self.step(-1, cx),
            (false, "down") => self.step(1, cx),
            _ if *held => return,
            (false, "enter") => match self.editing {
                Some(_) => self.change_one(false, cx),
                None => self.copy(cx),
            },
            (false, "tab") if self.editing.is_none() => self.into = !self.into,
            (false, "escape" | "backspace") if self.editing.is_some() => self.edit(cx),
            (true, "s") => self.turn(cx),
            (true, "r") => self.renew(cx),
            (true, "e") => self.edit(cx),
            (true, "d") => self.change_one(true, cx),
            (true, "t") => {
                let now = Span::ALL.iter().position(|s| *s == self.chosen.span);
                let next = (now.unwrap_or(0) + 1) % Span::ALL.len();
                self.span(Span::ALL[next], cx);
            }
            _ => return,
        }
        cx.notify();
    }

    /// The list is there to be changed, or no more.
    fn edit(&mut self, cx: &mut Context<Self>) {
        self.editing = match self.editing.take() {
            Some(_) => {
                self.read();
                self.fetch_due();
                None
            }
            None => Some(self.text.clone()),
        };
        self.at = None;
        self.scroll.set_offset(Default::default());
        self.stand();
        cx.notify();
    }

    /// Puts the one the keys are for into common use, or in front of the others there; or, to `take` it out, that. Without
    /// the list it is the one that is looked at.
    fn change_one(&mut self, take: bool, cx: &mut Context<Self>) {
        let own = &self.chosen.common;
        let one = match self.editing {
            Some(_) => self.at,
            None => {
                let (first, other) = self.framed();
                [first, other].into_iter().find(|m| !own.contains(m))
            }
        };
        let Some(one) = one else {
            return;
        };
        match own.contains(&one) {
            // It is not there to be taken out.
            false if take && self.editing.is_some() => {}
            false => self.add(one, cx),
            true if take => self.choose(|c| c.remove(one), cx),
            true => self.choose(|c| c.put_first(one), cx),
        }
    }

    fn add(&mut self, money: Money, cx: &mut Context<Self>) {
        if self.chosen.common.len() >= MAX_COMMON {
            return self.say(Said::Not(FULL), cx);
        }
        self.say(Said::Added(money), cx);
        self.choose(|c| c.add(money), cx);
    }

    /// What is typed to look for, while the list is changed.
    fn sought(&self) -> Option<String> {
        let before = self.editing.as_ref()?;
        let text = plain(self.text.trim());
        (self.text != *before && !text.is_empty()).then_some(text)
    }

    /// Those in the list, in their order.
    pub fn listed(&self) -> Vec<Money> {
        let common = &self.chosen.common;
        if let Some(text) = self.sought() {
            // The ones that begin with it before the ones that have it in them.
            let place = |m: &Money| {
                let [zh, en] = m.name.both().map(plain);
                let names = [zh, en, m.code.to_lowercase()];
                let names = names.iter().map(String::as_str);
                let names = names.chain(m.also.split_whitespace());
                let mut names = names.chain(m.places.split(", ").filter(|p| !p.is_empty()));
                match names.clone().any(|n| n.starts_with(&text)) {
                    true => 0,
                    false if names.any(|n| n.contains(&text)) => 1,
                    false => 2,
                }
            };
            let mut found: Vec<Money> = all().filter(|m| place(m) < 2).collect();
            found.sort_by_key(place);
            return found;
        }
        if self.editing.is_some() {
            let others = all().filter(|m| !common.contains(m));
            return common.iter().copied().chain(others).collect();
        }
        // What was typed first, where it stands for several or is not among the others.
        let (from, to) = &self.named;
        let mut listed: Vec<Money> = Vec::new();
        for (side, several) in [(from, from.len() > 1), (to, to.len() > 1)] {
            let of = side.iter().filter(|m| several || !common.contains(m));
            listed.extend(of);
        }
        let two = [self.from, self.to];
        listed.extend(two.iter().filter(|m| !common.contains(m)));
        listed.extend(common);
        let mut seen = Vec::new();
        listed.retain(|m| !seen.contains(m) && (seen.push(*m), true).1);
        listed
    }

    /// The one that is looked at of the two, and the other.
    fn framed(&self) -> (Money, Money) {
        match self.into {
            true => (self.to, self.from),
            false => (self.from, self.to),
        }
    }

    /// The next one of the list for the side that has the frame, or for the keys while the list is changed.
    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let listed = self.listed();
        let (now, other) = match self.editing {
            Some(_) => (self.at, None),
            None => (Some(self.framed().0), Some(self.framed().1)),
        };
        if listed.iter().all(|m| Some(*m) == other) {
            return;
        }
        let count = listed.len() as isize;
        let at = listed.iter().position(|m| Some(*m) == now);
        let mut at = at.map_or(if by > 0 { -1 } else { count }, |at| at as isize);
        loop {
            at = (at + by).rem_euclid(count);
            if Some(listed[at as usize]) != other {
                break;
            }
        }
        let next = listed[at as usize];
        match self.editing {
            Some(_) => self.at = Some(next),
            None => self.take(next, cx),
        }
        let at = self.listed().iter().position(|m| *m == next);
        self.scroll.scroll_to_item(at.unwrap_or(0));
        cx.notify();
    }

    /// This one is on the side that has the frame.
    pub fn take(&mut self, money: Money, cx: &mut Context<Self>) {
        let (now, other) = self.framed();
        let new = (money, if other == money { now } else { other });
        self.settle(if self.into { (new.1, new.0) } else { new }, cx);
    }

    fn turn(&mut self, cx: &mut Context<Self>) {
        self.settle((self.to, self.from), cx);
    }

    fn settle(&mut self, two: (Money, Money), cx: &mut Context<Self>) {
        (self.from, self.to) = two;
        self.settled = Some((two, true));
        (self.hover, self.pinned) = (None, None);
        self.fetch_due();
        cx.notify();
    }

    pub fn pair(&self) -> Option<Pair> {
        self.of(self.from, self.to).filter(|_| self.wrong.is_none())
    }

    fn of(&self, from: Money, to: Money) -> Option<Pair> {
        Some(Pair {
            amount: self.many,
            from,
            to,
            rate: self.book.rate(from, to)?,
        })
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let Some(pair) = self.pair().filter(|_| !self.unfinished) else {
            return;
        };
        let result = pair.comes_to();
        match self.desktop.copy(&result) {
            true => self.say(Said::Copied(pair), cx),
            false => self.say(Said::Not(NOT_COPIED), cx),
        }
    }

    fn trend(&self) -> Result<Trend, NoTrend> {
        self.book.trend(self.chosen.span, self.from, self.to)
    }

    /// What is said under the two: how the rate is and of when, or why there is none.
    pub fn under(&self) -> String {
        if let Some(wrong) = &self.wrong {
            return format!("{} · {EXAMPLES}", unclear(wrong));
        }
        if self.unfinished {
            return UNFINISHED.into();
        }
        let coins = self.from.is_coin() || self.to.is_coin();
        let pair = self.pair();
        let two = pair.map(|p| (p.from, p.to));
        let clock = |at| self.desktop.clock(at);
        let mut state = self.book.state(two.as_slice(), coins, true, &clock);
        if self.cache_failed {
            state = format!("{state} · {CACHE_FAILED}");
        }
        match pair {
            Some(pair) => format!("{} · {state}", pair.at_rate()),
            None if self.book.rates.is_some() && !self.book.prices_coming() => {
                format!("{NO_RATE} · {state}")
            }
            None => state,
        }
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

    /// What there is to do with one of the list.
    fn buttons(&self, at: usize, money: Money, cx: &mut Context<Self>) -> Div {
        let button = |id: &'static str,
                      label: &'static str,
                      what: fn(&mut Board, Money, &mut Context<Board>)| {
            div()
                .id((id, at))
                .size(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7.))
                .bg(theme::fill())
                .text_size(px(13.))
                .hover(|d| d.text_color(theme::accent()))
                .child(label)
                .on_click(cx.listener(move |b, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    what(b, money, cx);
                }))
        };
        let common = self.chosen.common.contains(&money);
        let own = self.chosen.common[0] == money;
        let spare = self.chosen.common.len() > MIN_COMMON;
        div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(4.))
            .when(common && !own, |d| {
                d.child(button("first", "↑", |b, m, cx| {
                    b.choose(|c| c.put_first(m), cx)
                }))
            })
            .when(common && spare, |d| {
                d.child(button("remove", "×", |b, m, cx| {
                    b.choose(|c| c.remove(m), cx)
                }))
            })
            .when(!common, |d| {
                d.child(button("add", tr!("＋", "+"), Board::add))
            })
    }

    fn row(&mut self, at: usize, money: Money, cx: &mut Context<Self>) -> Stateful<Div> {
        let editing = self.editing.is_some();
        let own = self.chosen.common[0];
        let common = self.chosen.common.contains(&money);
        let marked = match editing {
            true => self.at == Some(money),
            false => self.framed().0 == money,
        };
        let buttons = self.buttons(at, money, cx);
        let name = div()
            .flex_1()
            .min_w_0()
            .child(div().text_size(px(14.)).truncate().child(money.name.s()))
            .child(soft(match (editing && money == own, self.chosen.outward) {
                (true, true) => trf!("{} · 默认货币", "{} · Default currency", money.code),
                (true, false) => {
                    trf!("{} · 默认换成这种", "{} · Default currency", money.code)
                }
                (false, _) => money.code.into(),
            }));
        let row = div()
            .id(("money", at))
            .group("row")
            .flex_none()
            .h(px(48.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(9.))
            .when(marked, |d| d.bg(theme::chosen()))
            .when(!marked, |d| d.hover(|d| d.bg(theme::fill())))
            .child(self.flag(money, 21.))
            .child(name);
        if editing {
            return row.child(buttons).when(!common, |d| {
                d.cursor_pointer()
                    .on_click(cx.listener(move |b, _, _, cx| b.add(money, cx)))
            });
        }
        // It is all of one amount: in each of them, or of each of them.
        let (from, to) = match self.into {
            true => (self.from, money),
            false => (money, self.to),
        };
        let value = match self.of(from, to) {
            _ if self.wrong.is_some() => String::new(),
            _ if from == to => grouped(&exact(self.many)),
            Some(pair) => grouped(&pair.comes_to()),
            None => "—".into(),
        };
        let size = fitting(&value, VALUE, 14.);
        let coin = self.book.prices.as_ref().and_then(|p| p.coin(money));
        let changed = coin.and_then(|c| c.change).map(change);
        // How it went in the person's own money, of which there is nothing to say itself.
        let days = self.book.trend(Span::Month, money, own);
        let days = days.ok().filter(|_| money != own && common);
        let days = days.map_or(Vec::new(), |t| t.rates());
        let line = div()
            .size_full()
            .when(common, |d| d.group_hover("row", |d| d.invisible()))
            .child(line::small(days).size_full());
        let buttons = buttons.absolute().inset_0().when(common, |d| {
            d.invisible().group_hover("row", |d| d.visible())
        });
        let middle = div()
            .relative()
            .flex_none()
            .w(px(56.))
            .h(px(24.))
            .child(line)
            .child(buttons);
        row.cursor_pointer()
            .child(middle)
            .child(
                div()
                    .flex_none()
                    .w(px(VALUE))
                    .text_right()
                    .child(div().text_size(px(size)).truncate().child(value))
                    .when_some(changed, |d, c| d.child(soft(c))),
            )
            .on_click(cx.listener(move |board, _, _, cx| board.take(money, cx)))
    }

    /// What is above the list: what it is of, what the rest of a row is, and what the button does.
    pub fn heading(&self) -> (String, String, &'static str) {
        let many = grouped(&exact(self.many));
        let own = self.chosen.common[0];
        let common = tr!("常用货币", "Favorites");
        match &self.editing {
            Some(_) => (
                common.into(),
                tr!(
                    "↑ 放最前 · 打字找别的货币",
                    "↑ moves to top · Type to find more"
                )
                .into(),
                tr!("完成", "Done"),
            ),
            None => (
                match self.into {
                    _ if self.wrong.is_some() => common.into(),
                    true => trf!(
                        "{many} {}等于",
                        "{many} {} in Each Currency",
                        self.from.of(&many)
                    ),
                    false => trf!(
                        "{many} 各等于多少{}",
                        "{many} of Each in {}",
                        self.to.of("2")
                    ),
                },
                trf!(
                    zh: ("小线：对{}近 30 天，部分币近 7 天", own.name),
                    en: ("Lines: 30 days in {} (7 for some coins)", own.code)
                ),
                tr!("编辑", "Edit"),
            ),
        }
    }

    fn side(&mut self, cx: &mut Context<Self>) -> Div {
        let listed = self.listed();
        let none = listed.is_empty();
        let rows: Vec<_> = listed
            .into_iter()
            .enumerate()
            .map(|(at, money)| self.row(at, money, cx))
            .collect();
        let (title, under, button) = self.heading();
        let head = div()
            .flex_none()
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(soft(under).truncate()),
            )
            .child(small_button("edit", button).on_click(cx.listener(|b, _, _, cx| b.edit(cx))));
        div()
            .flex_none()
            .w(px(side()))
            .h_full()
            .pt(px(PAD))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(head)
            .child(
                div()
                    .id("list")
                    .flex_1()
                    .min_h_0()
                    .pb(px(12.))
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows)
                    .when(none, |d| {
                        d.child(
                            soft(tr!(
                                "没有找到，可以打代码或名称",
                                "No matches. Try a code or a name"
                            ))
                            .px(px(10.)),
                        )
                    }),
            )
    }

    /// One of the two, with this much room for a number.
    fn card(&mut self, into: bool, room: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let money = if into { self.to } else { self.from };
        let number = match (into, self.pair()) {
            _ if self.wrong.is_some() => "—".into(),
            (false, _) => grouped(&exact(self.many)),
            (true, Some(pair)) => grouped(&pair.comes_to()),
            (true, None) => "—".into(),
        };
        let good = self.pair().is_some() && !self.unfinished;
        let size = fitting(&number, room, AMOUNT);
        div()
            .id(if into { "into" } else { "from" })
            .flex_1()
            .min_w_0()
            .p(px(CARD - 1.))
            .rounded(px(14.))
            .border_1()
            .border_color(match self.into == into {
                true => theme::accent(),
                false => gpui::transparent_black(),
            })
            .bg(theme::raised())
            .cursor_pointer()
            .child(
                div()
                    .mb(px(8.))
                    .h(px(20.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(self.flag(money, 18.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(14.))
                            .child(money.name.s()),
                    )
                    .child(soft(money.code).flex_none())
                    .when(into, |d| {
                        let copy = small_button("copy", tr!("复制", "Copy")).ml_auto();
                        d.child(match good {
                            true => copy.on_click(cx.listener(|b, _, _, cx| {
                                cx.stop_propagation();
                                b.copy(cx);
                            })),
                            false => copy.opacity(0.4),
                        })
                    }),
            )
            .child(
                div()
                    .h(px(42.))
                    .truncate()
                    .text_size(px(size))
                    .line_height(px(42.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(number),
            )
            .on_click(cx.listener(move |board, _, _, cx| {
                board.into = into;
                cx.notify();
            }))
    }

    /// Which day the pointer is on is said in the place of how it went.
    pub fn past_says(&self) -> String {
        let trend = match self.trend() {
            Ok(trend) => trend,
            Err(why) => return why.says().into(),
        };
        let marked = self.hover.or(self.pinned);
        match marked.and_then(|at| trend.points.get(at)) {
            Some((when, rate)) => was(when, *rate, self.from, self.to),
            None => trend.standing(),
        }
    }

    fn spans(&self, cx: &mut Context<Self>) -> Div {
        let spans = Span::ALL.map(|span| {
            let on = span == self.chosen.span;
            div()
                .id(span.id())
                .px(px(10.))
                .h(px(24.))
                .flex()
                .items_center()
                .rounded(px(7.))
                .text_size(px(12.))
                .cursor_pointer()
                .when(on, |d| d.bg(theme::raised()))
                .when(!on, |d| {
                    d.text_color(theme::soft())
                        .hover(|d| d.text_color(theme::text()))
                })
                .child(span.name())
                .on_click(cx.listener(move |board, _, _, cx| board.span(span, cx)))
        });
        div()
            .flex_none()
            .p(px(2.))
            .flex()
            .rounded(px(9.))
            .bg(theme::fill())
            .children(spans)
    }

    fn past(&mut self, cx: &mut Context<Self>) -> Div {
        let head = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(14.))
                    .child(self.past_says()),
            )
            .child(self.spans(cx));
        let chart = div().id("chart").relative().flex_1().min_h(px(90.));
        let all = div().flex_1().min_h_0().flex().flex_col().gap(px(8.));
        let Ok(trend) = self.trend() else {
            return all.child(head).child(chart);
        };
        let (rates, mean) = (trend.rates(), trend.mean);
        let mut note = trf!(
            "虚线是平均 {}",
            "Dashed line: average {}",
            grouped(&short(mean, 5))
        );
        if !trend.note().is_empty() {
            note = format!("{} · {note}", trend.note());
        }
        if self.book.stale_past(self.chosen.span) && matches!(trend.kind, Of::Days | Of::Weeks) {
            note = format!("{note} · {STALE}");
        }
        let foot = div()
            .flex_none()
            .flex()
            .justify_between()
            .child(soft(day_says(&trend.points[0].0)))
            .child(soft(note))
            .child(soft(day_says(&trend.points[trend.points.len() - 1].0)));
        let (me, count) = (cx.entity(), rates.len());
        let marked = self.hover.or(self.pinned);
        let line = line::large(rates, mean, marked, move |bounds, cx| {
            me.update(cx, |board, _| board.drawn = bounds);
        });
        let chart = chart
            .cursor_pointer()
            .on_mouse_move(cx.listener(move |board, e: &MouseMoveEvent, _, cx| {
                let at = Some(line::nearest(count, board.drawn, e.position.x));
                if board.hover != at {
                    board.hover = at;
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|board, on: &bool, _, cx| {
                if !on {
                    board.hover = None;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |board, e: &ClickEvent, _, cx| {
                // The one that is marked is let go of.
                let at = Some(line::nearest(count, board.drawn, e.position().x));
                board.pinned = at.filter(|_| board.pinned != at);
                cx.notify();
            }))
            .child(line.size_full());
        all.child(head).child(chart).child(foot)
    }

    /// What the keys do now.
    pub fn keys(&self) -> &'static str {
        if self.editing.is_some() {
            tr!(
                "↑↓ 选一种 · 回车加入或放最前 · Ctrl+D 移除 · Esc 完成",
                "↑↓ to choose · Enter to add or move to top · Ctrl+D to remove · Esc when done"
            )
        } else if self.text.trim().is_empty() {
            tr!(
                "试试打 100 usd、1.5万日元、0.5 btc · 回车复制 · ↑↓ 换一种 · Tab 换另一边",
                "Try 100 usd, 1.5k yen, or 0.5 btc · Enter to copy · ↑↓ to change · Tab to switch"
            )
        } else {
            tr!(
                "回车复制 · ↑↓ 换一种 · Tab 换另一边 · Ctrl+S 对调",
                "Enter to copy · ↑↓ to change · Tab to switch sides · Ctrl+S to swap"
            )
        }
    }

    fn foot(&self, cx: &mut Context<Self>) -> Div {
        let (said, wrong) = match &self.said {
            Some(said) => (said.words(), matches!(said, Said::Not(_))),
            None => (self.keys().into(), false),
        };
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                soft(said)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(wrong, |d| d.text_color(theme::danger())),
            )
            .child(
                small_button("renew", tr!("更新　Ctrl+R", "Update  Ctrl+R"))
                    .on_click(cx.listener(|b, _, _, cx| b.renew(cx))),
            )
    }

    fn answer(&mut self, wide: f32, cx: &mut Context<Self>) -> Div {
        // Around it, and between it and the list.
        let beside = side() + 3. * PAD + TURN + 2. * GAP;
        let room = (wide - beside) / 2. - 2. * CARD;
        let turn = div()
            .id("turn")
            .flex_none()
            .size(px(TURN))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(theme::fill())
            .text_size(px(17.))
            .cursor_pointer()
            .hover(|d| d.text_color(theme::accent()))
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
        let under = match self.wrong.is_some() || self.unfinished {
            true => soft(self.under()).text_color(theme::danger()),
            false => soft(self.under()),
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .py(px(PAD))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(cards)
            .child(under.flex_none().px(px(2.)))
            .child(self.past(cx))
            .child(self.foot(cx))
    }
}

/// The size of the letters with which a number is seen whole in this much room: one that is cut off is another number.
fn fitting(number: &str, room: f32, most: f32) -> f32 {
    /// How wide a digit is, of letters of size one. Commas are narrower.
    const DIGIT: f32 = 0.6;
    (room / (number.chars().count() as f32 * DIGIT)).clamp(8., most)
}

/// What is not the main thing.
fn soft(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(17.))
        .text_color(theme::soft())
        .child(text.into())
}

fn small_button(id: &'static str, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .h(px(26.))
        .px(px(11.))
        .flex()
        .items_center()
        .rounded_full()
        .bg(theme::fill())
        .text_size(px(12.))
        .cursor_pointer()
        .hover(|d| d.text_color(theme::accent()))
        .child(label)
}

impl Render for Board {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wide = f32::from(window.viewport_size().width);
        let remote = self.remote.clone();
        let all = div()
            .relative()
            .size_full()
            .px(px(PAD))
            .flex()
            .gap(px(PAD))
            .font_family("Microsoft YaHei UI")
            .line_height(px(20.))
            .text_color(theme::text())
            // The keyboard may be with another program, and this window cannot take it.
            .capture_any_mouse_down(move |_: &MouseDownEvent, _, _| remote.front())
            .child(self.side(cx))
            .child(self.answer(wide, cx));
        match &self.stand {
            Some(stand) => stand.comes(all).into_any_element(),
            None => all.into_any_element(),
        }
    }
}
