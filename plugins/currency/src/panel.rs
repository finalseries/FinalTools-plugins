//! The panel in a FinalTools that has no place for a window of the plug-in's own. A person comes with one question, what that much money is in theirs, and with something else to go back to. So
//! the box is the only thing to fill in, the currency wanted is not asked for but known, and the answer is one sentence on
//! top, which says how the question was read, too. Enter copies it. Under it is whether that is much or little these days,
//! and then the same amount in everything else in common use, currencies and coins: one that is clicked is the answer.
//!
//! Large panels are 592 pixels tall. Tests also cover the original height of 528 pixels.
//! Older hosts scroll the panel.
//!
//! Who wants to know how it went rather than what it is in everything else has the line large in the place of those: it is
//! the same panel, and Ctrl+O changes between the two.

use ft_plugin_guest::core::protocol::{
    FromPlugin, HttpOutcome, Level, Method, PictureId, RequestId,
};
use ft_plugin_guest::core::ui::{
    Action, Event, Kind, ListRow, Node, Picture, RowButton, Spot, TextStyle, Tree, MAX_OPTIONS,
    MAX_SPOTS,
};
use ft_plugin_guest::Remote;
use lang::{tr, trf, Lang, Text};
use shown_pictures::Pictures;

use crate::book::{change, Ask, Book, NoTrend, Trend};
use crate::chart;
use crate::flags::{flag, ORDER, PLUS};
use crate::history::{day_says, Span};
use crate::kept::{Chosen, Folder, MAX_COMMON, MIN_COMMON};
use crate::money::{all, by_code};
use crate::rates::{exact, grouped, price, short};
use crate::typed::{read, Asked, Money, Typed};

/// Seconds a source has to answer before the next is asked.
pub const WAIT: u32 = 8;
/// The host ends a plug-in that sends more than 64 pictures, so the flags take turns in this many places.
const FLAG_PLACES: usize = 60;
const CHART: PictureId = PictureId(100);
/// One that is never sent: the place is kept for the line that is on its way.
const NO_CHART: PictureId = PictureId(101);
/// What the rows without money have.
const SIGNS: [(PictureId, &[u8]); 2] = [(PictureId(102), PLUS), (PictureId(103), ORDER)];
/// Lists beside each other.
const COLUMNS: usize = 3;

pub const EXAMPLES: Text = Text::new(
    "打金额和货币就会换算，例如 100 usd、1.5万日元、0.5 btc",
    "Type an amount and a currency, such as 100 usd, 1.5k yen, or 0.5 btc",
);
const TRY: Text = Text::new(
    "试试 100 usd、1.5万日元、0.5 btc",
    "Try 100 usd, 1.5k yen, or 0.5 btc",
);
pub const UNFINISHED: Text = Text::new(
    "逗号后面要有三位数字，写完才能复制",
    "Finish the three digits after the comma to copy the result",
);
pub const NOT_KEPT: Text = Text::new(
    "没能记住这次的改动，关掉面板后会还原",
    "Couldn’t save this change. It’ll be undone when you close the panel",
);
pub const NOT_COPIED: Text = Text::new("没能复制，请再试一次", "Couldn’t copy. Try again");
pub const NO_RATE: Text = Text::new("没有这种货币的汇率", "No rate for this currency");
pub const CACHE_FAILED: Text = Text::new("最新数据未能缓存", "Couldn’t save the latest data");
/// Of the line, which is then of the days there were before.
pub const STALE: Text = Text::new(
    "走势未更新，显示上次的历史数据",
    "Trend not updated. Showing earlier data",
);

/// What the panel needs of the computer.
pub trait Desktop {
    fn copy(&self, text: &str) -> bool;
    /// Seconds since 1970.
    fn now(&self) -> i64;
    /// The code of the currency of the person's region.
    fn currency(&self) -> Option<String>;
    /// A time by the person's clock.
    fn clock(&self, at: i64) -> String;
}

/// This much of one currency, in another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pair {
    pub amount: f64,
    pub from: Money,
    pub to: Money,
    pub rate: f64,
}

impl Pair {
    /// Of one it is the rate, which has more digits than a price.
    pub fn comes_to(&self) -> String {
        match self.amount == 1.0 {
            true => short(self.rate, 5),
            false => price(self.amount * self.rate, self.to),
        }
    }

    pub fn sentence(&self) -> String {
        let amount = grouped(&exact(self.amount));
        let result = grouped(&self.comes_to());
        let (from, to) = (self.from.of(&amount), self.to.of(&result));
        format!("{amount} {from} = {result} {to}")
    }

    /// The other way round for one of a currency, whose rate the sentence is already.
    pub fn at_rate(&self) -> String {
        let (from, rate, to) = self.one();
        one_is(from, &rate, to)
    }

    /// The same where there is less room. The names are longer in English, which has the codes instead.
    fn at_rate_briefly(&self) -> String {
        let (from, rate, to) = self.one();
        match lang::current() {
            Lang::Zh => one_is(from, &rate, to),
            Lang::En => format!("1 {} = {rate} {}", from.code, to.code),
        }
    }

    fn one(&self) -> (Money, String, Money) {
        let (from, to, rate) = match self.amount == 1.0 {
            true => (self.to, self.from, 1.0 / self.rate),
            false => (self.from, self.to, self.rate),
        };
        (from, grouped(&short(rate, 5)), to)
    }

    /// What is said once the result was copied.
    pub fn copied(&self) -> String {
        let (result, name) = (self.comes_to(), self.to.name);
        trf!("已复制 {result}（{name}）", "Copied {result} ({name})")
    }
}

fn one_is(from: Money, rate: &str, to: Money) -> String {
    format!("1 {} = {rate} {}", from.of("1"), to.of(rate))
}

/// What the rate was on a day, or so many hours ago.
pub fn was(when: &str, rate: f64, from: Money, to: Money) -> String {
    let (when, rate) = (day_says(when), one_is(from, &grouped(&short(rate, 5)), to));
    trf!("{when}　{rate}", "{when}: {rate}")
}

/// What is said of one that was put into common use.
pub fn added(money: Money) -> String {
    trf!("{}已加入常用货币", "Added {} to Favorites", money.name)
}

/// From which currencies into which.
#[derive(Clone, Debug)]
struct Instead {
    from: Vec<Money>,
    to: Vec<Money>,
    /// The side that has the ones in common use, where nobody named others.
    common: Option<Side>,
}

#[derive(Clone, Copy, Debug)]
enum Side {
    From,
    To,
}

impl Instead {
    /// The ones in common use are these. The answer stays the one it is.
    fn follow(&mut self, common: &[Money]) {
        let (list, other) = match self.common {
            Some(Side::From) => (&mut self.from, &self.to),
            Some(Side::To) => (&mut self.to, &self.from),
            None => return,
        };
        list.truncate(1);
        for money in common {
            if !list.contains(money) && !other.contains(money) {
                list.push(money);
            }
        }
    }
}

pub struct Panel {
    remote: Remote,
    desktop: Box<dyn Desktop>,
    folder: Folder,
    open: bool,
    chosen: Chosen,
    book: Book,
    cache_failed: bool,
    /// The number of the last request made.
    last: u32,
    /// The requests that are out.
    asked: Vec<(RequestId, Ask)>,
    text: String,
    /// What is asked in place of what was typed, after that was turned round or another answer chosen. Until something else is
    /// typed.
    instead: Option<Instead>,
    /// What there was before it was turned round, to be turned back to.
    back: Option<Option<Instead>>,
    /// The common currencies are shown to be put in order, not what was typed.
    sorting: bool,
    /// The rate of the large line that was pressed.
    marked: Option<usize>,
    /// From which currencies into which it is, the answer's first; some may have no rate.
    sides: (Vec<Money>, Vec<Money>),
    pairs: Vec<Pair>,
    /// There are coins among what was asked, with a price or without.
    coins: bool,
    /// More of the amount is to come, so that nothing is copied yet.
    unfinished: bool,
    /// Whether each of the pairs has another currency to go from, not to.
    is_from: bool,
    pictures: Pictures,
    /// Which currency's flag is in each place.
    flags: Vec<Money>,
    /// What there is a picture of: the rates, the one that is marked and whether it is large.
    charted: (Vec<f64>, Option<usize>, bool),
    drawn: Option<Tree>,
}

impl Panel {
    pub fn new(remote: Remote, desktop: Box<dyn Desktop>, folder: Folder) -> Panel {
        Panel {
            remote,
            desktop,
            folder,
            open: false,
            chosen: Chosen::new(None),
            book: Book::default(),
            cache_failed: false,
            last: 0,
            asked: Vec::new(),
            text: String::new(),
            instead: None,
            back: None,
            sorting: false,
            marked: None,
            sides: Default::default(),
            pairs: Vec::new(),
            coins: false,
            unfinished: false,
            is_from: false,
            pictures: Pictures::default(),
            flags: Vec::new(),
            charted: Default::default(),
            drawn: None,
        }
    }

    /// `record` is what a version that did not have a folder gave FinalTools to keep.
    pub fn open(&mut self, record: Option<&[u8]>) {
        let own = self.desktop.currency();
        let (chosen, done) = self.folder.begin(record, own.as_deref());
        self.chosen = chosen;
        if done {
            let request = self.request();
            self.remote.save(request, &[]);
        }
        self.book = Book::from_json(&self.folder.fetched());
        self.cache_failed = false;
        self.open = true;
        self.text.clear();
        self.sorting = false;
        (self.instead, self.back) = (None, None);
        self.asked.clear();
        // The host begins without pictures.
        self.pictures = Pictures::default();
        self.flags.clear();
        self.charted = Default::default();
        for (picture, png) in SIGNS {
            self.pictures.put(&self.remote, picture, png);
        }
        self.drawn = None;
        self.marked = None;
        self.fetch_if_old();
        self.draw();
    }

    /// The texts are in another language from here on.
    pub fn language(&mut self) {
        self.draw();
    }

    /// Nothing is drawn from here on: the next tree would be the next panel's.
    pub fn close(&mut self) {
        self.open = false;
        self.asked.clear();
    }

    pub fn typed(&mut self, text: &str) {
        self.text = text.into();
        self.sorting = false;
        (self.instead, self.back) = (None, None);
        self.fetch_if_old();
        self.draw();
    }

    fn fetch_if_old(&mut self) {
        let asks = self.book.due(self.desktop.now());
        self.fetch(asks);
    }

    fn fetch(&mut self, asks: impl IntoIterator<Item = Ask>) {
        for ask in asks {
            let request = self.request();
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

    fn request(&mut self) -> RequestId {
        self.last += 1;
        RequestId(self.last)
    }

    pub fn answered(&mut self, request: RequestId, outcome: &HttpOutcome, body: &[u8]) {
        let Some(at) = self.asked.iter().position(|(r, _)| *r == request) else {
            return;
        };
        let (_, ask) = self.asked.remove(at);
        let good = matches!(outcome, HttpOutcome::Response { status: 200, .. });
        let body = good.then_some(body);
        let came = self.book.answered(ask, body, self.desktop.now());
        self.fetch(came.next);
        if came.new {
            self.cache_failed = !self.folder.keep_fetched(&self.book);
        }
        self.draw();
    }

    fn choose(&mut self, how: impl FnOnce(&mut Chosen)) {
        let mut chosen = self.chosen.clone();
        how(&mut chosen);
        if !self.folder.keep_chosen(&chosen) {
            self.remote.notify(NOT_KEPT.s(), Level::Warning);
        }
        if self.chosen.common != chosen.common {
            let back = self.back.as_mut().and_then(Option::as_mut);
            for instead in self.instead.as_mut().into_iter().chain(back) {
                instead.follow(&chosen.common);
            }
        }
        self.chosen = chosen;
    }

    pub fn event(&mut self, event: Event) {
        match event {
            Event::Acted { action, .. } => match action.as_str() {
                "copy" => self.copy(),
                "add" => {
                    if let Some(new) = self.new_one() {
                        self.add_one(new);
                    }
                }
                "sort" => self.sorting = true,
                "done" => self.sorting = false,
                "fetch" => {
                    let asks = self.book.renew();
                    self.fetch(asks);
                }
                other => self.pressed(other),
            },
            Event::Clicked { id } => self.pressed(&id),
            Event::Chosen { id, option } if id == "span" => {
                if let Some(span) = Span::of_id(&option) {
                    self.book.retry_past(span);
                    self.choose(|c| c.span = span);
                }
            }
            Event::Chosen { id, option } if id == "other" => self.answer_with(&option),
            Event::SpotClicked { spot, .. } => {
                // The one that is marked is let go of.
                let at = spot.parse().ok();
                self.marked = at.filter(|_| self.marked != at);
            }
            Event::Chosen { id, option } if id == "more" => {
                if let Some(money) = by_code(&option) {
                    self.add_one(money);
                }
            }
            Event::RowClicked { list, row } if list == "common" => self.put_first(&row),
            Event::RowClicked { row, .. } if row == MORE || row == ORDER_ROW => self.sorting = true,
            Event::RowClicked { row, .. } => self.answer_with(&row),
            Event::RowButton { row, button, .. } if button == "first" => self.put_first(&row),
            Event::RowButton { row, button, .. } if button == "remove" => {
                if let Some(money) = by_code(&row) {
                    self.choose(|c| c.remove(money));
                }
            }
            // `Entered` comes only as the panel opens with text after the keyword. The person has not seen the answer yet.
            _ => {}
        }
        self.draw();
    }

    /// What there is a button for and keys, too.
    fn pressed(&mut self, what: &str) {
        match what {
            "turn" => self.turn(),
            "large" => {
                self.choose(|c| c.large = !c.large);
            }
            _ => {}
        }
    }

    fn copy(&self) {
        let Some(pair) = self.pairs.first().filter(|_| !self.unfinished) else {
            return;
        };
        let result = pair.comes_to();
        if self.desktop.copy(&result) {
            self.remote.notify(&pair.copied(), Level::Info);
        } else {
            self.remote.notify(NOT_COPIED.s(), Level::Error);
        }
    }

    fn put_first(&mut self, code: &str) {
        if let Some(money) = by_code(code) {
            self.choose(|c| c.put_first(money));
        }
    }

    /// The first currency on the panel that is not in common use.
    fn new_one(&self) -> Option<Money> {
        let mut shown = self.pairs.iter().flat_map(|p| [p.from, p.to]);
        let new = shown.find(|c| !self.chosen.common.contains(c));
        new.filter(|_| self.chosen.common.len() < MAX_COMMON)
    }

    fn add_one(&mut self, new: Money) {
        if self.chosen.common.contains(&new) || self.chosen.common.len() >= MAX_COMMON {
            return;
        }
        self.choose(|c| c.add(new));
        self.remote.notify(&added(new), Level::Info);
    }

    /// Gives each of the currencies of the next tree, which are `all`, a place with its flag.
    fn place_flags(&mut self, all: impl Iterator<Item = Money>) {
        let mut shown = Vec::new();
        for money in all {
            if !shown.contains(&money) && shown.len() < FLAG_PLACES {
                shown.push(money);
            }
        }
        for money in &shown {
            if self.flags.contains(money) {
                continue;
            }
            let place = if self.flags.len() < FLAG_PLACES {
                self.flags.push(money);
                self.flags.len() - 1
            } else {
                let spare = |m: &Money| !shown.contains(m);
                let slot = self.flags.iter().position(spare);
                let place = slot.expect("shown has at most FLAG_PLACES distinct flags");
                self.flags[place] = money;
                place
            };
            if let Some(png) = flag(money) {
                let picture = PictureId(place as u32);
                self.pictures.put(&self.remote, picture, png);
            }
        }
    }

    fn flag(&self, of: Money) -> Option<Picture> {
        let place = self.flags.iter().position(|m| *m == of)?;
        let picture = PictureId(place as u32);
        Some(Picture::Sent { picture })
    }

    fn draw(&mut self) {
        if !self.open {
            return;
        }
        let tree = if self.sorting {
            self.sorted()
        } else {
            self.answer()
        };
        if self.drawn.as_ref() != Some(&tree) {
            self.pictures.show(&self.remote, tree.clone());
            self.drawn = Some(tree);
        }
    }

    /// The currency a row is about: the one that is not the same in all of them.
    fn row_of(&self, pair: &Pair) -> Money {
        if self.is_from {
            pair.from
        } else {
            pair.to
        }
    }

    /// The side that all in common use are on as long as no currency is typed. The person's own is on the other.
    fn open_side(&self) -> Side {
        match self.chosen.outward {
            true => Side::To,
            false => Side::From,
        }
    }

    /// What is asked now, for the person to change.
    fn asked_now(&self) -> Instead {
        if let Some(instead) = &self.instead {
            return instead.clone();
        }
        let (from, to) = self.sides.clone();
        let common = match read(&self.text, self.chosen.common[0]) {
            Typed::Asked(asked) if asked.from.is_empty() => Some(self.open_side()),
            Typed::Asked(asked) if asked.from.len() == 1 => {
                // Into itself is into nothing.
                let named = asked.to.iter().any(|m| *m != asked.from[0]);
                (!named).then_some(Side::To)
            }
            Typed::Asked(_) => None,
            _ => Some(self.open_side()),
        };
        Instead { from, to, common }
    }

    /// The same question the other way: from what the first answer is in, into what it was from and all in common use. The
    /// second time it is the question before.
    fn turn(&mut self) {
        if let Some(before) = self.back.take() {
            self.instead = before;
            return;
        }
        let Some(first) = self.pairs.first().copied() else {
            return;
        };
        let now = self.asked_now();
        let turned = match now.from.len() == 1 && now.to.len() > 1 {
            true => {
                let mut turned = Instead {
                    from: vec![first.to],
                    to: vec![first.from],
                    common: Some(Side::To),
                };
                turned.follow(&self.chosen.common);
                turned
            }
            false => Instead {
                from: now.to,
                to: now.from,
                common: now.common.map(|side| match side {
                    Side::From => Side::To,
                    Side::To => Side::From,
                }),
            },
        };
        self.back = Some(self.instead.replace(turned));
    }

    /// One of the others is the answer, and the one before is in its place in the list.
    fn answer_with(&mut self, code: &str) {
        let is = |p: &&Pair| self.row_of(p).code == code;
        let Some(new) = self.pairs.iter().find(is).map(|p| self.row_of(p)) else {
            return;
        };
        let mut now = self.asked_now();
        let side = if self.is_from {
            &mut now.from
        } else {
            &mut now.to
        };
        // To the very front: what is there may have no rate yet, and is not to take its place when it has.
        if let Some(at) = side.iter().position(|s| *s == new) {
            side.swap(0, at);
            self.instead = Some(now);
            self.back = None;
        }
    }

    fn convert(&mut self, asked: &Asked) {
        let amount = asked.amount.unwrap_or(1.0);
        self.sides = match &self.instead {
            Some(instead) => (instead.from.clone(), instead.to.clone()),
            None if asked.from.is_empty() && self.chosen.outward => {
                let own = self.chosen.common[0];
                let from = vec![own];
                let asked = Asked {
                    from,
                    ..asked.clone()
                };
                asked.between(&self.chosen.common)
            }
            None => asked.between(&self.chosen.common),
        };
        let (from, to) = &self.sides;
        self.is_from = to.len() == 1 && from.len() != 1;
        self.coins = from.iter().chain(to).any(|m| m.is_coin());
        self.pairs.clear();
        for from in from {
            for to in to {
                if let Some(rate) = self.book.rate(from, to) {
                    self.pairs.push(Pair {
                        amount,
                        from,
                        to,
                        rate,
                    });
                }
            }
        }
    }

    fn state(&self, warn: bool) -> String {
        let pairs: Vec<_> = self.pairs.iter().map(|p| (p.from, p.to)).collect();
        let clock = |at| self.desktop.clock(at);
        let mut state = self.book.state(&pairs, self.coins, warn, &clock);
        if self.cache_failed {
            state = format!("{state} · {CACHE_FAILED}");
        }
        state
    }

    fn answer(&mut self) -> Tree {
        let typed = read(&self.text, self.chosen.common[0]);
        let mut lines = Vec::new();
        self.unfinished = matches!(&typed, Typed::Asked(asked) if asked.unfinished);
        match &typed {
            Typed::Nothing => self.convert(&Asked::default()),
            Typed::Asked(asked) => self.convert(asked),
            Typed::Unclear(_) => {
                self.pairs.clear();
                self.coins = false;
            }
        }
        let shown: Vec<Money> = self.pairs.iter().flat_map(|p| [p.from, p.to]).collect();
        self.place_flags(shown.into_iter());
        if let Some(first) = self.pairs.first().copied() {
            lines.push(self.headline(&first));
            // Nothing was asked yet, so there is room to say how to.
            let hint = matches!(typed, Typed::Nothing) && self.instead.is_none();
            let under = match self.unfinished {
                true => UNFINISHED.into(),
                false if hint => {
                    format!("{} · {TRY} · {}", first.at_rate(), self.state(false))
                }
                false => format!("{} · {}", first.at_rate(), self.state(true)),
            };
            lines.push(text("rate", TextStyle::Hint, &under));
            lines.extend(self.trend(&first));
            lines.extend(match self.chosen.large {
                true => self.other(),
                false => self.others(),
            });
        } else {
            if let Typed::Unclear(part) = &typed {
                lines.push(text("answer", TextStyle::Title, &unclear(part)));
            } else if self.book.rates.is_some() && !self.book.prices_coming() {
                lines.push(text("answer", TextStyle::Title, NO_RATE.s()));
            }
            if !matches!(typed, Typed::Asked(_)) {
                lines.push(text("examples", TextStyle::Hint, EXAMPLES.s()));
            }
            lines.push(text("state", TextStyle::Hint, &self.state(true)));
            if self.book.rates.is_none() && self.book.rates_coming() {
                lines.push(node("coming", Kind::Progress { value: None }));
            }
        }

        // The first is what Enter does: nothing, as long as what was typed is not clear and there are rates.
        let fetch = Action {
            enabled: !(self.book.rates_coming() && self.book.prices_coming()),
            ..action("fetch", tr!("更新汇率", "Update Rates"), "ctrl+r")
        };
        let sort = action("sort", tr!("调整常用货币", "Edit Favorites"), "ctrl+e");
        let large = action("large", self.larger(), "ctrl+o");
        let mut actions = Vec::new();
        if let Some(first) = self.pairs.first() {
            let label = trf!("复制 {}", "Copy {}", grouped(&first.comes_to()));
            actions.push(Action {
                enabled: !self.unfinished,
                ..action("copy", &label, "")
            });
            let turn = tr!("对调两种货币", "Swap Currencies");
            actions.push(action("turn", turn, "ctrl+s"));
            if let Some(new) = self.new_one() {
                let label = trf!("把{}加入常用货币", "Add {} to Favorites", new.name);
                actions.push(action("add", &label, "ctrl+d"));
            }
            actions.extend([large, sort, fetch]);
        } else if self.book.rates.is_none() || !matches!(typed, Typed::Unclear(_)) {
            // There may be no rate of the person's own currency: newer rates or another currency help.
            actions.extend([fetch, sort]);
        }
        if !actions.is_empty() {
            lines.push(node("actions", Kind::Actions { actions }));
        }
        column(lines)
    }

    /// The answer, with the flags of both currencies before it.
    fn headline(&self, pair: &Pair) -> Node {
        let mut line = Vec::new();
        for (id, money) in [("from", pair.from), ("to", pair.to)] {
            if let Some(picture) = self.flag(money) {
                line.push(node(id, Kind::Icon { picture }));
            }
        }
        line.push(text("answer", TextStyle::Title, &pair.sentence()));
        line.push(press("turn", tr!("对调", "Swap")));
        line.push(press("large", self.larger()));
        node("headline", Kind::Row { children: line })
    }

    /// What the button for the large line does.
    fn larger(&self) -> &'static str {
        match self.chosen.large {
            true => tr!("收起走势", "Shrink Trend"),
            false => tr!("放大走势", "Enlarge Trend"),
        }
    }

    /// Where the rate is among those of the last days: what it says of them, and their line.
    fn trend(&mut self, pair: &Pair) -> Vec<Node> {
        let span = self.chosen.span;
        let ask = self.book.past_due(span, self.desktop.now());
        self.fetch(ask);
        let options = Span::ALL.iter().map(|s| button(s.id(), s.name()));
        let choice = Kind::Choice {
            label: String::new(),
            options: options.collect(),
            chosen: span.id().into(),
            enabled: true,
            arrows: false,
        };
        let trend = self.book.trend(span, pair.from, pair.to);
        let large = self.chosen.large;
        let points = trend.as_ref().map_or(0, |t| t.points.len());
        // What is marked is so on this line, not on the next one.
        let same = matches!(&trend, Ok(t) if t.rates() == self.charted.0);
        self.marked = self.marked.filter(|m| large && same && *m < points);
        let mut says = match (&trend, self.marked) {
            (Ok(trend), Some(at)) => {
                let (when, rate) = &trend.points[at];
                was(when, *rate, pair.from, pair.to)
            }
            (Ok(trend), None) => {
                let dashed = tr!("虚线是平均", "Dashed line is the average");
                match trend.note() {
                    "" => format!("{} · {dashed}", trend.standing()),
                    note => format!("{} · {dashed} · {note}", trend.standing()),
                }
            }
            (Err(why), _) => why.says().into(),
        };
        if self.book.stale_past(span)
            && matches!(&trend, Ok(t) if matches!(t.kind, crate::book::Kind::Days | crate::book::Kind::Weeks))
        {
            says = format!("{says} · {STALE}");
        }
        let children = vec![text("trend", TextStyle::Body, &says), node("span", choice)];
        let line = node("past", Kind::Row { children });
        let (picture, spots) = match trend {
            Ok(trend) => {
                let Some(picture) = self.chart(&trend) else {
                    return vec![line];
                };
                (picture, if large { days(points) } else { Vec::new() })
            }
            // What is under it stays where it is.
            Err(NoTrend::Coming) => (NO_CHART, Vec::new()),
            Err(_) => return vec![line],
        };
        let picture = Kind::Picture {
            picture: Picture::Sent { picture },
            caption: match large {
                true => tr!(
                    "点图上的一处，看那一天的汇率",
                    "Click the chart to see the rate for a day"
                )
                .into(),
                false => String::new(),
            },
            large,
            spots,
        };
        vec![line, node("chart", picture)]
    }

    fn chart(&mut self, trend: &Trend) -> Option<PictureId> {
        let shown = (trend.rates(), self.marked, self.chosen.large);
        if self.charted != shown {
            let size = if shown.2 { chart::LARGE } else { chart::SMALL };
            let png = chart::draw(&shown.0, trend.mean, shown.1, size)?;
            self.pictures.put(&self.remote, CHART, png);
            self.charted = shown;
        }
        Some(CHART)
    }

    /// The others under the large line, where there is room for one line of them. They keep their places when another of
    /// them is the answer.
    fn other(&self) -> Option<Node> {
        let now = self.row_of(self.pairs.first()?);
        let mut all: Vec<Money> = self.pairs.iter().map(|p| self.row_of(p)).collect();
        let place = |m: &Money| self.chosen.common.iter().position(|c| c == m);
        all.sort_by_key(|m| place(m).unwrap_or(usize::MAX));
        if let Some(at) = all
            .iter()
            .position(|m| *m == now)
            .filter(|at| *at >= MAX_OPTIONS)
        {
            all.swap(at, MAX_OPTIONS - 1);
        }
        all.truncate(MAX_OPTIONS);
        if all.len() < 2 {
            return None;
        }
        let choice = Kind::Choice {
            label: String::new(),
            options: all.iter().map(|m| button(m.code, m.code)).collect(),
            chosen: now.code.into(),
            enabled: true,
            arrows: false,
        };
        Some(node("other", choice))
    }

    /// The other pairs, a line of them after the other. Where the last line has room there is the way to more, so that the
    /// lists are of one height; it is among the actions, too.
    fn others(&self) -> Option<Node> {
        if self.pairs.len() < 2 {
            return None;
        }
        let mut cells: Vec<ListRow> = self.pairs[1..].iter().map(|p| self.row(p)).collect();
        let room = cells.len().next_multiple_of(COLUMNS) - cells.len();
        let ways = [
            (
                MORE,
                tr!("加一种货币", "Add a Currency"),
                tr!("或加密货币", "or a cryptocurrency"),
            ),
            (
                ORDER_ROW,
                tr!("调整顺序", "Change Order"),
                tr!("哪种放最前", "Choose which comes first"),
            ),
        ];
        for ((id, title, subtitle), (picture, _)) in ways.into_iter().zip(SIGNS).take(room) {
            cells.push(ListRow {
                id: id.into(),
                icon: Some(Picture::Sent { picture }),
                title: title.into(),
                subtitle: subtitle.into(),
                right: String::new(),
                buttons: Vec::new(),
            });
        }
        let mut lists: Vec<Vec<ListRow>> = vec![Vec::new(); COLUMNS];
        for (at, cell) in cells.into_iter().enumerate() {
            lists[at % COLUMNS].push(cell);
        }
        let list = |(at, rows)| node(&format!("others{at}"), Kind::List { rows });
        let children = lists.into_iter().enumerate().map(list).collect();
        Some(node("others", Kind::Row { children }))
    }

    fn row(&self, pair: &Pair) -> ListRow {
        let title = if self.is_from {
            // What it is in is in the sentence on top, and there is no room for it here.
            let amount = grouped(&exact(pair.amount));
            let result = grouped(&pair.comes_to());
            format!("{amount} {} = {result}", pair.from.of(&amount))
        } else {
            let result = grouped(&pair.comes_to());
            format!("{result} {}", pair.to.of(&result))
        };
        let money = self.row_of(pair);
        let coin = self.book.prices.as_ref().and_then(|p| p.coin(money));
        let is_dollars = [pair.from, pair.to].iter().any(|m| m.code == "USD");
        let subtitle = match coin {
            // What a coin costs is said in dollars wherever people speak of it.
            Some(coin) if !(self.is_from && is_dollars) => {
                let price = grouped(&short(coin.price, 5));
                trf!("1 {} = {price} 美元", "1 {} = {price} USD", money.code)
            }
            // The names would not fit beside the many digits.
            _ if pair.from.is_coin() || pair.to.is_coin() => {
                let rate = grouped(&short(pair.rate, 5));
                format!("1 {} = {rate} {}", pair.from.code, pair.to.code)
            }
            _ => pair.at_rate_briefly(),
        };
        let right = coin.and_then(|c| c.change).map(change);
        ListRow {
            id: money.code.into(),
            icon: self.flag(money),
            title,
            subtitle,
            right: right.unwrap_or(money.code.into()),
            buttons: Vec::new(),
        }
    }

    fn sorted(&mut self) -> Tree {
        let common = self.chosen.common.clone();
        self.place_flags(common.iter().copied());
        let some_to_spare = common.len() > MIN_COMMON;
        let outward = self.chosen.outward;
        let row = |(i, c): (usize, &Money)| {
            let mut buttons = Vec::new();
            if i > 0 {
                buttons.push(button("first", tr!("放到最前", "Move to Top")));
            }
            if some_to_spare {
                buttons.push(button("remove", tr!("移除", "Remove")));
            }
            ListRow {
                id: c.code.into(),
                icon: self.flag(c),
                title: c.name.into(),
                subtitle: match i {
                    0 if outward => trf!("{} · 默认货币", "{} · Default currency", c.code),
                    0 => trf!("{} · 默认换成这个", "{} · Default currency", c.code),
                    _ => c.code.into(),
                },
                right: String::new(),
                buttons,
            }
        };
        let rows = common.iter().enumerate().map(row).collect();
        let full = common.len() >= MAX_COMMON;
        let more = Kind::Select {
            label: String::new(),
            options: all()
                .filter(|c| !common.contains(c))
                .map(|c| button(c.code, &format!("{} {}", c.code, c.name)))
                .collect(),
            chosen: String::new(),
            placeholder: if full {
                tr!("已经放满了", "Favorites are full")
            } else {
                tr!("加一种货币或加密货币…", "Add a currency or cryptocurrency…")
            }
            .into(),
            enabled: !full,
        };
        let how = if outward {
            tr!(
                "第一种是默认货币，其余照这个顺序列出",
                "The first one is the default currency. The rest are listed in this order"
            )
        } else {
            tr!(
                "默认换成第一种，其余照这个顺序列出",
                "The first one is the default currency. The rest are listed in this order"
            )
        };
        let children = vec![text("how", TextStyle::Hint, how), node("more", more)];
        let actions = vec![action("done", tr!("完成", "Done"), "ctrl+e")];
        column(vec![
            node("top", Kind::Row { children }),
            node("common", Kind::List { rows }),
            node("actions", Kind::Actions { actions }),
        ])
    }
}

/// The row that leads to more currencies. Codes have large letters.
const MORE: &str = "more";
const ORDER_ROW: &str = "order";

/// Keep both endpoints selectable when there are more rates than strips.
fn days(count: usize) -> Vec<Spot> {
    let strips = count.min(MAX_SPOTS);
    let width = 1.0 / strips.max(1) as f32;
    let strip = |i: usize| {
        let x = i as f32 * width;
        let at = match i {
            0 => 0,
            _ if i + 1 == strips => count - 1,
            _ => chart::nearest(count, x + width / 2.0, chart::LARGE),
        };
        Spot {
            id: at.to_string(),
            x,
            y: 0.0,
            width: ((i + 1) as f32 * width).min(1.0) - x,
            height: 1.0,
            round: false,
        }
    };
    (0..strips).map(strip).collect()
}

/// What is said of a part that is no amount and no currency.
pub fn unclear(part: &str) -> String {
    let part: String = part.chars().take(40).collect();
    match part.as_str() {
        "" => tr!("太长了，看不懂", "That’s too long to read").into(),
        part => trf!("看不懂「{part}」", "Couldn’t understand “{part}”"),
    }
}

fn action(id: &str, label: &str, shortcut: &str) -> Action {
    Action {
        id: id.into(),
        label: label.into(),
        shortcut: shortcut.into(),
        enabled: true,
        danger: false,
    }
}

fn button(id: &str, label: &str) -> RowButton {
    RowButton {
        id: id.into(),
        label: label.into(),
    }
}

fn press(id: &str, label: &str) -> Node {
    node(
        id,
        Kind::Button {
            label: label.into(),
            enabled: true,
            strong: false,
        },
    )
}

fn node(id: &str, kind: Kind) -> Node {
    let id = id.into();
    Node { id, kind }
}

fn text(id: &str, style: TextStyle, text: &str) -> Node {
    let text = text.into();
    node(id, Kind::Text { text, style })
}

fn column(children: Vec<Node>) -> Tree {
    Tree {
        root: node("all", Kind::Column { children }),
    }
}

#[cfg(test)]
mod tests;
