//! The panel. A person comes with one question, what that much money is in theirs, and with something else to go back to. So
//! the box is the only thing to fill in, the currency wanted is not asked for but known, and the answer is one sentence on
//! top, which says how the question was read, too. Enter copies it. The other currencies in common use follow, for a look.
//! Where there is only one answer, the room under it is for the next question: whether that is much or little these days.
//!
//! All of it is to be seen at once. The host gives a panel 352 of height; the tests hold what is shown most to that.

use ft_plugin_guest::core::protocol::{
    FromPlugin, HttpOutcome, Level, Method, PictureId, RequestId,
};
use ft_plugin_guest::core::ui::{
    Action, Event, Kind, ListRow, Node, Picture, RowButton, TextStyle, Tree,
};
use ft_plugin_guest::Remote;
use serde_json::{json, Value};

use crate::chart;
use crate::flags::FLAGS;
use crate::history::{History, Span};
use crate::money::{by_code, COMMON, CURRENCIES};
use crate::rates::{exact, grouped, price, short, Rates, Source};
use crate::typed::{read, Asked, Money, Typed};

/// Rates fetched longer ago than this, in seconds, are fetched again. They change once a day, some hours apart.
const OLD: i64 = 6 * 3600;
/// The same for the rates of the past, which only get one more a day.
const OLD_HISTORY: i64 = 12 * 3600;
/// Seconds a source has to answer before the next is asked.
const WAIT: u32 = 8;
/// The host ends a plug-in that sends more than 64 pictures, so the flags take turns in this many places.
const FLAG_PLACES: usize = 60;
const CHART: PictureId = PictureId(100);
/// More in common use would be no choice any more.
const MAX_COMMON: usize = 20;
/// With one there would be nothing to go to.
const MIN_COMMON: usize = 2;

const EXAMPLES: &str = "打金额和货币就会换算，例如 100 usd、1.5万日元、100 usd jpy";
const TRY: &str = "试试 100 usd、1.5万日元";
const NOT_A_BANKS: &str = "银行和刷卡的价格会不同";
const UNFINISHED: &str = "逗号后面要有三位数字，写完才能复制";

/// What the panel needs of the computer.
pub trait Desktop {
    fn copy(&self, text: &str) -> bool;
    /// Seconds since 1970.
    fn now(&self) -> i64;
    /// The code of the currency of the person's region.
    fn currency(&self) -> Option<String>;
}

/// This much of one currency, in another.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pair {
    amount: f64,
    from: Money,
    to: Money,
    rate: f64,
}

impl Pair {
    /// Of one it is the rate, which has more digits than a price.
    fn comes_to(&self) -> String {
        match self.amount == 1.0 {
            true => short(self.rate, 5),
            false => price(self.amount * self.rate, self.to),
        }
    }

    fn sentence(&self) -> String {
        let amount = grouped(&exact(self.amount));
        let result = grouped(&self.comes_to());
        format!("{amount} {} = {result} {}", self.from.name, self.to.name)
    }

    /// The other way round for one of a currency, whose rate the sentence is already.
    fn at_rate(&self) -> String {
        let (from, to, rate) = match self.amount == 1.0 {
            true => (self.to, self.from, 1.0 / self.rate),
            false => (self.from, self.to, self.rate),
        };
        let rate = grouped(&short(rate, 5));
        format!("1 {} = {rate} {}", from.name, to.name)
    }
}

pub struct Panel {
    remote: Remote,
    desktop: Box<dyn Desktop>,
    open: bool,
    /// Whether the host keeps what is saved.
    keeps: bool,
    /// The currencies in common use. The first is the person's own.
    common: Vec<Money>,
    rates: Option<Rates>,
    /// The number of the last request made.
    last: u32,
    /// The request that is out, and whom it asks.
    asked: Option<(RequestId, Source)>,
    /// No source had an answer the last time.
    failed: bool,
    /// What the rates were, for the spans that were looked at.
    past: [Option<History>; Span::ALL.len()],
    span: Span,
    /// The request for rates of the past that is out.
    asked_past: Option<(RequestId, Span)>,
    /// There was no answer to the last one.
    failed_past: bool,
    text: String,
    /// The question is turned round: into the currency typed, not from it. Until something else is typed.
    turned: bool,
    /// One of the pairs, looked at alone. Until something else is typed.
    alone: Option<(Money, Money)>,
    /// The common currencies are shown to be put in order, not what was typed.
    sorting: bool,
    pairs: Vec<Pair>,
    /// More of the amount is to come, so that nothing is copied yet.
    unfinished: bool,
    /// Whether each of the pairs has another currency to go from, not to.
    is_from: bool,
    /// Which currency's flag the host has in each place.
    flags: Vec<Money>,
    /// The rates the host has a picture of.
    charted: Vec<f64>,
    drawn: Option<Tree>,
}

impl Panel {
    pub fn new(remote: Remote, desktop: Box<dyn Desktop>) -> Panel {
        Panel {
            remote,
            desktop,
            open: false,
            keeps: false,
            common: Vec::new(),
            rates: None,
            last: 0,
            asked: None,
            failed: false,
            past: Default::default(),
            span: Span::Month,
            asked_past: None,
            failed_past: false,
            text: String::new(),
            turned: false,
            alone: None,
            sorting: false,
            pairs: Vec::new(),
            unfinished: false,
            is_from: false,
            flags: Vec::new(),
            charted: Vec::new(),
            drawn: None,
        }
    }

    /// `kept` is what was saved, if anything was. `keeps` says whether more will be.
    pub fn open(&mut self, kept: Option<&[u8]>, keeps: bool) {
        let kept: Value = kept
            .and_then(|k| serde_json::from_slice(k).ok())
            .unwrap_or_default();
        self.keeps = keeps;
        self.rates = Rates::from_json(&kept["rates"]).or(self.rates.take());
        for (span, past) in Span::ALL.iter().zip(&mut self.past) {
            *past = History::from_json(&kept["past"][span.id()]).or(past.take());
        }
        let span = kept["span"].as_str().and_then(Span::of_id);
        self.span = span.unwrap_or(self.span);
        let common = kept["common"].as_array().map(|c| {
            let codes = c.iter().filter_map(Value::as_str);
            unique(codes.filter_map(by_code))
        });
        self.common = common.filter(|c| c.len() >= MIN_COMMON).unwrap_or_else(|| {
            let own = self.desktop.currency();
            let own = own.iter().map(String::as_str);
            unique(own.chain(COMMON).filter_map(by_code))
        });
        self.open = true;
        self.text.clear();
        self.sorting = false;
        self.turned = false;
        self.alone = None;
        self.asked = None;
        self.failed = false;
        self.asked_past = None;
        self.failed_past = false;
        // The host begins without pictures.
        self.flags.clear();
        self.charted.clear();
        self.drawn = None;
        self.fetch_if_old();
        self.draw();
    }

    /// Nothing is drawn from here on: the next tree would be the next panel's.
    pub fn close(&mut self) {
        self.open = false;
        self.asked = None;
        self.asked_past = None;
    }

    pub fn typed(&mut self, text: &str) {
        self.text = text.into();
        self.sorting = false;
        self.turned = false;
        self.alone = None;
        // Without the network it would be asked at each letter.
        if !self.failed {
            self.fetch_if_old();
        }
        self.draw();
    }

    fn fetch_if_old(&mut self) {
        let age = self.rates.as_ref().map(|r| self.desktop.now() - r.at);
        // A time to come is one of a clock that was wrong.
        if !age.is_some_and(|a| (0..OLD).contains(&a)) {
            self.fetch(Source::ALL[0]);
        }
    }

    fn fetch(&mut self, from: Source) {
        if self.asked.is_some() {
            return;
        }
        let request = self.get(from.url().into());
        self.asked = Some((request, from));
    }

    /// The rates of the past are only fetched to be looked at.
    fn fetch_past_if_old(&mut self) {
        let past = &self.past[self.span as usize];
        let age = past.as_ref().map(|p| self.desktop.now() - p.at);
        let good = age.is_some_and(|a| (0..OLD_HISTORY).contains(&a));
        if !good && !self.failed_past && self.asked_past.is_none() {
            let request = self.get(self.span.url(self.desktop.now()));
            self.asked_past = Some((request, self.span));
        }
    }

    fn get(&mut self, url: String) -> RequestId {
        let request = self.request();
        let ask = FromPlugin::Http {
            request,
            method: Method::Get,
            url,
            headers: Vec::new(),
            wait: Some(WAIT),
            after: None,
        };
        self.remote.send(&ask, &[]);
        request
    }

    fn request(&mut self) -> RequestId {
        self.last += 1;
        RequestId(self.last)
    }

    pub fn answered(&mut self, request: RequestId, outcome: &HttpOutcome, body: &[u8]) {
        if let Some((_, span)) = self.asked_past.take_if(|(r, _)| *r == request) {
            let past = match outcome {
                HttpOutcome::Response { status: 200, .. } => {
                    History::read(body, self.desktop.now())
                }
                _ => None,
            };
            // Another may be looked at by now, which was not asked for yet.
            self.failed_past = past.is_none() && span == self.span;
            if past.is_some() {
                self.past[span as usize] = past;
                self.save();
            }
            self.draw();
            return;
        }
        let Some((_, source)) = self.asked.take_if(|(r, _)| *r == request) else {
            return;
        };
        let found = match outcome {
            HttpOutcome::Response { status: 200, .. } => {
                Rates::read(source, body, self.desktop.now())
            }
            _ => None,
        };
        match (found, source.next()) {
            (Some(rates), _) => {
                self.failed = false;
                // The second source may be a day behind what the first one gave.
                let newer = |old: &Rates| rates.newest() >= old.newest();
                if self.rates.as_ref().is_none_or(newer) {
                    self.rates = Some(rates);
                } else if let Some(old) = &mut self.rates {
                    old.at = rates.at;
                }
                self.save();
            }
            (None, Some(next)) => self.fetch(next),
            (None, None) => self.failed = true,
        }
        self.draw();
    }

    fn save(&mut self) {
        if self.keeps {
            let common: Vec<&str> = self.common.iter().map(|c| c.code).collect();
            let rates = self.rates.as_ref().map(Rates::to_json);
            let past = Span::ALL.iter().zip(&self.past);
            let past: Value = past
                .filter_map(|(span, p)| Some((span.id(), p.as_ref()?.to_json())))
                .collect();
            let span = self.span.id();
            let record = json!({ "common": common, "rates": rates, "span": span, "past": past });
            let record = record.to_string();
            let request = self.request();
            self.remote.save(request, record.as_bytes());
        }
    }

    pub fn event(&mut self, event: Event) {
        match event {
            Event::Acted { action, .. } => match action.as_str() {
                "copy" => self.copy(0),
                "add" => self.add(),
                "sort" => self.sorting = true,
                "done" => self.sorting = false,
                "fetch" => {
                    self.failed_past = false;
                    self.fetch(Source::ALL[0]);
                }
                other => self.pressed(other),
            },
            Event::Clicked { id } => self.pressed(&id),
            Event::Chosen { id, option } if id == "span" => {
                if let Some(span) = Span::of_id(&option) {
                    self.span = span;
                    self.failed_past = false;
                    self.save();
                }
            }
            Event::Chosen { id, option } if id == "more" => {
                if let Some(money) = by_code(&option).filter(|m| !self.common.contains(m)) {
                    self.add_one(money);
                }
            }
            Event::RowClicked { list, row } if list == "others" => {
                let is = |p: &Pair| self.row_of(p).code == row;
                if let Some(at) = self.pairs.iter().position(is) {
                    self.copy(at);
                }
            }
            Event::RowClicked { list, row } if list == "common" => self.put_first(&row),
            Event::RowButton { row, button, .. } if button == "first" => self.put_first(&row),
            Event::RowButton { row, button, .. } if button == "remove" => self.remove(&row),
            // `Entered` comes only as the panel opens with text after the keyword. The person has not seen the answer yet.
            _ => {}
        }
        self.draw();
    }

    /// What there is a button for and keys, too.
    fn pressed(&mut self, what: &str) {
        match (what, &mut self.alone) {
            ("turn", Some((from, to))) => std::mem::swap(from, to),
            ("turn", None) => self.turned = !self.turned,
            ("trend", _) => self.alone = self.pairs.first().map(|p| (p.from, p.to)),
            ("back", _) => self.alone = None,
            _ => {}
        }
    }

    fn copy(&self, at: usize) {
        let Some(pair) = self.pairs.get(at).filter(|_| !self.unfinished) else {
            return;
        };
        let result = pair.comes_to();
        if self.desktop.copy(&result) {
            let text = format!("已复制 {result}（{}）", pair.to.name);
            self.remote.notify(&text, Level::Info);
        } else {
            self.remote.notify("没能复制，请再试一次", Level::Error);
        }
    }

    fn put_first(&mut self, code: &str) {
        if let Some(at) = self.common.iter().position(|c| c.code == code) {
            if at > 0 {
                self.common[..=at].rotate_right(1);
                self.save();
            }
        }
    }

    fn remove(&mut self, code: &str) {
        if self.common.len() > MIN_COMMON {
            self.common.retain(|c| c.code != code);
            self.save();
        }
    }

    /// The first currency on the panel that is not in common use.
    fn new_one(&self) -> Option<Money> {
        let mut shown = self.pairs.iter().flat_map(|p| [p.from, p.to]);
        let new = shown.find(|c| !self.common.contains(c));
        new.filter(|_| self.common.len() < MAX_COMMON)
    }

    fn add(&mut self) {
        if let Some(new) = self.new_one() {
            self.add_one(new);
        }
    }

    fn add_one(&mut self, new: Money) {
        if self.common.len() < MAX_COMMON {
            self.common.push(new);
            self.save();
            let text = format!("{}已加入常用货币", new.name);
            self.remote.notify(&text, Level::Info);
        }
    }

    /// The picture of a currency's flag, which the host has before the tree that shows it. `all` are all in that tree.
    fn send_flags(&mut self, all: impl Iterator<Item = Money>) {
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
                let Some(place) = self.flags.iter().position(spare) else {
                    return;
                };
                self.flags[place] = money;
                place
            };
            if let Some((_, png)) = FLAGS.iter().find(|(code, _)| *code == money.code) {
                let picture = PictureId(place as u32);
                self.remote.send(&FromPlugin::Picture { picture }, png);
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
            self.remote.ui(tree.clone());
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

    /// The same question the other way: from what the first answer is in.
    fn turn(&self, mut from: Vec<Money>, mut to: Vec<Money>) -> (Vec<Money>, Vec<Money>) {
        // One without a rate is in no answer.
        if let Some(rates) = &self.rates {
            to.retain(|t| from.iter().any(|f| rates.rate(f, t).is_some()));
            from.retain(|f| to.iter().any(|t| rates.rate(f, t).is_some()));
        }
        match (from.as_slice(), to.as_slice()) {
            ([one], [first, _, ..]) => {
                let others = self.common.iter().filter(|m| *m != one && *m != first);
                let to = [*one].into_iter().chain(others.copied()).collect();
                (vec![first], to)
            }
            _ => (to, from),
        }
    }

    /// What was asked, in full. Without a currency it is asked of all in common use, into the person's own.
    fn convert(&mut self, asked: &Asked) {
        let own = self.common[0];
        let amount = asked.amount.unwrap_or(1.0);
        let not = |money: &[Money], but: Money| -> Vec<Money> {
            money.iter().copied().filter(|m| *m != but).collect()
        };
        let all = not(&self.common, own);
        let (from, to) = match (asked.from.as_slice(), asked.to.first()) {
            ([], _) => (all, vec![own]),
            ([one], _) => {
                let to = not(&asked.to, one);
                let to = if to.is_empty() {
                    not(&self.common, one)
                } else {
                    to
                };
                (vec![*one], to)
            }
            // An unfinished word.
            (several, to) => {
                let to = *to.unwrap_or(&own);
                (not(several, to), vec![to])
            }
        };
        // Newer rates may be without one of the two: there is the list again, then.
        if let Some(rates) = &self.rates {
            self.alone = self.alone.filter(|(f, t)| rates.rate(f, t).is_some());
        }
        let (from, to) = match (self.alone, self.turned) {
            (Some((from, to)), _) => (vec![from], vec![to]),
            (None, true) => self.turn(from, to),
            (None, false) => (from, to),
        };
        self.is_from = to.len() == 1 && from.len() != 1;
        self.pairs.clear();
        let Some(rates) = &self.rates else { return };
        for from in &from {
            for to in &to {
                if let Some(rate) = rates.rate(from, to) {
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

    fn answer(&mut self) -> Tree {
        let typed = read(&self.text, self.common[0]);
        let mut lines = Vec::new();
        self.unfinished = matches!(&typed, Typed::Asked(asked) if asked.unfinished);
        match &typed {
            Typed::Nothing => self.convert(&Asked::default()),
            Typed::Asked(asked) => self.convert(asked),
            Typed::Unclear(_) => self.pairs.clear(),
        }
        let shown: Vec<Money> = self.pairs.iter().flat_map(|p| [p.from, p.to]).collect();
        self.send_flags(shown.into_iter());
        if let Some(first) = self.pairs.first().copied() {
            lines.push(self.headline(&first));
            // Nothing was asked yet, so there is room to say how to.
            let hint = matches!(typed, Typed::Nothing) && self.is_current();
            let hint = hint && self.alone.is_none() && !self.turned;
            let under = match self.unfinished {
                true => UNFINISHED.into(),
                false if hint => {
                    format!("{} · {TRY} · {}", first.at_rate(), self.state(false))
                }
                false => format!("{} · {}", first.at_rate(), self.state(true)),
            };
            lines.push(text("rate", TextStyle::Hint, &under));
            let rows: Vec<ListRow> = self.pairs[1..].iter().map(|p| self.row(p)).collect();
            if rows.is_empty() {
                lines.extend(self.trend(&first));
            } else {
                lines.push(node("others", Kind::List { rows }));
            }
        } else {
            if let Typed::Unclear(part) = &typed {
                let part: String = part.chars().take(40).collect();
                let unclear = match part.as_str() {
                    "" => "太长了，看不懂".into(),
                    part => format!("看不懂「{part}」"),
                };
                lines.push(text("answer", TextStyle::Title, &unclear));
            } else if self.rates.is_some() {
                lines.push(text("answer", TextStyle::Title, "没有这种货币的汇率"));
            }
            if !matches!(typed, Typed::Asked(_)) {
                lines.push(text("examples", TextStyle::Hint, EXAMPLES));
            }
            lines.push(text("state", TextStyle::Hint, &self.state(true)));
            if self.rates.is_none() && self.asked.is_some() {
                lines.push(node("coming", Kind::Progress { value: None }));
            }
        }

        // The first is what Enter does: nothing, as long as what was typed is not clear and there are rates.
        let fetch = Action {
            enabled: self.asked.is_none(),
            ..action("fetch", "更新汇率", "ctrl+r")
        };
        let sort = action("sort", "调整常用货币", "ctrl+e");
        let mut actions = Vec::new();
        if let Some(first) = self.pairs.first() {
            let label = format!("复制 {}", grouped(&first.comes_to()));
            actions.push(Action {
                enabled: !self.unfinished,
                ..action("copy", &label, "")
            });
            actions.push(action("turn", "对调两种货币", "ctrl+s"));
            if self.alone.is_some() {
                actions.push(action("back", "返回列表", "ctrl+t"));
            } else if self.pairs.len() > 1 {
                actions.push(action("trend", "看走势", "ctrl+t"));
            }
            if let Some(new) = self.new_one() {
                let label = format!("把{}加入常用货币", new.name);
                actions.push(action("add", &label, "ctrl+d"));
            }
            actions.extend([sort, fetch]);
        } else if self.rates.is_none() || !matches!(typed, Typed::Unclear(_)) {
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
        line.push(press("turn", "对调"));
        if self.alone.is_some() {
            line.push(press("back", "返回"));
        } else if self.pairs.len() > 1 {
            line.push(press("trend", "走势"));
        }
        node("headline", Kind::Row { children: line })
    }

    /// Where the rate is among those of the last days: what it says of them, and their line.
    fn trend(&mut self, pair: &Pair) -> Vec<Node> {
        self.fetch_past_if_old();
        let options = Span::ALL.iter().map(|s| button(s.id(), s.name()));
        let span = Kind::Choice {
            label: String::new(),
            options: options.collect(),
            chosen: self.span.id().into(),
            enabled: true,
        };
        let past = self.past[self.span as usize].as_ref();
        let mut days: Vec<(String, f64)> = past.map_or(Vec::new(), |past| {
            let days = past.rates(pair.from, pair.to).into_iter();
            days.map(|(day, rate)| (day.into(), rate)).collect()
        });
        // The line ends in the rate the answer has, and what was kept for long may begin before the span does.
        let today = self
            .rates
            .as_ref()
            .and_then(|r| r.pair_day(pair.from, pair.to));
        if let Some(today) = today.filter(|_| !days.is_empty()) {
            let first = self.span.first_day(today).unwrap_or_default();
            days.retain(|(day, _)| (first.as_str()..today).contains(&day.as_str()));
            days.push((today.into(), pair.rate));
        }
        let line = |says: &str| {
            let says = text("trend", TextStyle::Body, says);
            let children = vec![says, node("span", span.clone())];
            node("past", Kind::Row { children })
        };
        if days.len() < 2 {
            let says = match (&self.asked_past, self.failed_past) {
                (Some(_), _) => "正在取得走势…",
                (None, true) => "没能取得走势，按 Ctrl+R 再试",
                (None, false) => "这两种货币没有过去的汇率",
            };
            let mut lines = vec![line(says)];
            if self.asked_past.is_some() {
                lines.push(node("coming", Kind::Progress { value: None }));
            }
            return lines;
        }
        let rates: Vec<f64> = days.iter().map(|(_, rate)| *rate).collect();
        let mean = rates.iter().sum::<f64>() / rates.len() as f64;
        let says = standing(&rates, mean);
        if self.charted != rates {
            if let Some(png) = chart::draw(&rates, mean) {
                let picture = CHART;
                self.remote.send(&FromPlugin::Picture { picture }, &png);
            }
            self.charted = rates;
        }
        let (first, last) = (&days[0].0, &days[days.len() - 1].0);
        let each = match self.span {
            Span::Year => "由每周对美元的平均汇率折算",
            _ => "每日参考汇率",
        };
        let mean = grouped(&short(mean, 5));
        let caption = format!("{first} 到 {last} · {each} · 虚线是平均值 {mean}");
        let picture = Kind::Picture {
            picture: Picture::Sent { picture: CHART },
            caption,
            large: false,
        };
        vec![line(&says), node("chart", picture)]
    }

    fn row(&self, pair: &Pair) -> ListRow {
        let title = if self.is_from {
            pair.sentence()
        } else {
            format!("{} {}", grouped(&pair.comes_to()), pair.to.name)
        };
        let money = self.row_of(pair);
        let code = money.code;
        ListRow {
            id: code.into(),
            icon: self.flag(money),
            title,
            subtitle: pair.at_rate(),
            right: code.into(),
            buttons: Vec::new(),
        }
    }

    /// There are rates, none are on the way, and the last request was answered.
    fn is_current(&self) -> bool {
        self.rates.is_some() && self.asked.is_none() && !self.failed
    }

    /// Of which day the rates are and whether there are newer ones. `warn` says what they are not, where there is room.
    fn state(&self, warn: bool) -> String {
        let Some(rates) = &self.rates else {
            let state = match (self.failed, self.asked.is_some()) {
                (true, false) => "没能取得汇率，请检查网络后再试",
                _ => "正在取得汇率…",
            };
            return state.into();
        };
        // A rate is as old as the older of the two it comes of. The answer's is said first, and then where a row's is not it.
        let of = |p: &Pair| rates.pair_day(p.from, p.to);
        let first = self.pairs.first().and_then(of);
        let first = first.unwrap_or(rates.newest());
        let days = || self.pairs.iter().filter_map(of);
        let day = match (days().min(), days().max()) {
            (Some(from), Some(to)) if from != first && to != first => {
                format!("{first}（下面的从 {from} 到 {to}）")
            }
            (Some(other), _) if other != first => format!("{first}（下面最早 {other}）"),
            (_, Some(other)) if other != first => format!("{first}（下面最新 {other}）"),
            _ if warn && self.is_current() => {
                return format!("{first} 参考汇率，{NOT_A_BANKS}");
            }
            _ => first.into(),
        };
        if self.asked.is_some() {
            format!("正在更新，先用 {day} 的参考汇率")
        } else if self.failed {
            format!("没能更新，用的是 {day} 的参考汇率")
        } else {
            format!("{day} 参考汇率")
        }
    }

    fn sorted(&mut self) -> Tree {
        let shown = self.common.clone();
        self.send_flags(shown.into_iter());
        let some_to_spare = self.common.len() > MIN_COMMON;
        let row = |(i, c): (usize, &Money)| {
            let mut buttons = Vec::new();
            if i > 0 {
                buttons.push(button("first", "放到最前"));
            }
            if some_to_spare {
                buttons.push(button("remove", "移除"));
            }
            ListRow {
                id: c.code.into(),
                icon: self.flag(c),
                title: c.name.into(),
                subtitle: match i {
                    0 => format!("{} · 默认换成这个", c.code),
                    _ => c.code.into(),
                },
                right: String::new(),
                buttons,
            }
        };
        let rows = self.common.iter().enumerate().map(row).collect();
        let full = self.common.len() >= MAX_COMMON;
        let others = CURRENCIES.iter().filter(|c| !self.common.contains(c));
        let more = Kind::Select {
            label: String::new(),
            options: others
                .map(|c| button(c.code, &format!("{} {}", c.code, c.name)))
                .collect(),
            chosen: String::new(),
            placeholder: if full {
                "已经放满了"
            } else {
                "加一种货币…"
            }
            .into(),
            enabled: !full,
        };
        let how = "默认换成第一种，其余照这个顺序列出";
        let children = vec![text("how", TextStyle::Hint, how), node("more", more)];
        let actions = vec![action("done", "完成", "ctrl+e")];
        column(vec![
            node("top", Kind::Row { children }),
            node("common", Kind::List { rows }),
            node("actions", Kind::Actions { actions }),
        ])
    }
}

/// Where the last of the rates is among all of them. It says no more than that: what comes next nobody knows.
fn standing(rates: &[f64], mean: f64) -> String {
    let now = rates[rates.len() - 1];
    let low = rates.iter().copied().fold(f64::INFINITY, f64::min);
    let high = rates.iter().copied().fold(0.0, f64::max);
    let number = |n: f64| grouped(&short(n, 5));
    let ends = format!("最低 {}，最高 {}", number(low), number(high));
    if (high - low) / mean < 0.003 {
        return format!("几乎没变 · {ends}");
    }
    let place = match (now - low) / (high - low) {
        p if p >= 0.8 => "接近最高，",
        p if p <= 0.2 => "接近最低，",
        _ => "",
    };
    let away = (now / mean - 1.0) * 100.0;
    let away = match format!("{:.1}", away.abs()).as_str() {
        "0.0" => "和平均差不多".into(),
        part if away > 0.0 => format!("比平均高 {part}%"),
        part => format!("比平均低 {part}%"),
    };
    format!("{place}{away} · {ends}")
}

fn unique(all: impl Iterator<Item = Money>) -> Vec<Money> {
    let mut out = Vec::new();
    for one in all {
        if !out.contains(&one) && out.len() < MAX_COMMON {
            out.push(one);
        }
    }
    out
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
    let label = label.into();
    let (enabled, strong) = (true, false);
    node(
        id,
        Kind::Button {
            label,
            enabled,
            strong,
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
