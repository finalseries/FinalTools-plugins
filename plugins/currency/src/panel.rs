//! The panel. A person comes with one question, what that much money is in theirs, and with something else to go back to. So
//! the box is the only thing to fill in, the currency wanted is not asked for but known, and the answer is one sentence on
//! top, which says how the question was read, too. Enter copies it. The other currencies in common use follow, for a look.

use ft_plugin_guest::core::protocol::{FromPlugin, HttpOutcome, Level, Method, RequestId};
use ft_plugin_guest::core::ui::{Action, Event, Kind, ListRow, Node, RowButton, TextStyle, Tree};
use ft_plugin_guest::Remote;
use serde_json::{json, Value};

use crate::money::{by_code, COMMON};
use crate::rates::{exact, grouped, price, short, Rates, Source};
use crate::typed::{read, Asked, Money, Typed};

/// Rates fetched longer ago than this, in seconds, are fetched again. They change once a day, some hours apart.
const OLD: i64 = 6 * 3600;
/// Seconds a source has to answer before the next is asked.
const WAIT: u32 = 8;
/// More in common use would be no choice any more.
const MAX_COMMON: usize = 20;
/// With one there would be nothing to go to.
const MIN_COMMON: usize = 2;

const EXAMPLES: &str = "打金额和货币就会换算，例如 100 usd、1.5万日元、100 usd jpy";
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
    text: String,
    /// The common currencies are shown to be put in order, not what was typed.
    sorting: bool,
    pairs: Vec<Pair>,
    /// More of the amount is to come, so that nothing is copied yet.
    unfinished: bool,
    /// Whether each of the pairs has another currency to go from, not to.
    is_from: bool,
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
            text: String::new(),
            sorting: false,
            pairs: Vec::new(),
            unfinished: false,
            is_from: false,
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
        self.asked = None;
        self.failed = false;
        self.drawn = None;
        self.fetch_if_old();
        self.draw();
    }

    /// Nothing is drawn from here on: the next tree would be the next panel's.
    pub fn close(&mut self) {
        self.open = false;
        self.asked = None;
    }

    pub fn typed(&mut self, text: &str) {
        self.text = text.into();
        self.sorting = false;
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
        let request = self.request();
        self.asked = Some((request, from));
        let ask = FromPlugin::Http {
            request,
            method: Method::Get,
            url: from.url().into(),
            headers: Vec::new(),
            wait: Some(WAIT),
            after: None,
        };
        self.remote.send(&ask, &[]);
    }

    fn request(&mut self) -> RequestId {
        self.last += 1;
        RequestId(self.last)
    }

    pub fn answered(&mut self, request: RequestId, outcome: &HttpOutcome, body: &[u8]) {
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
            let record = json!({ "common": common, "rates": rates }).to_string();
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
                "fetch" => self.fetch(Source::ALL[0]),
                _ => {}
            },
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
            self.common.push(new);
            self.save();
            let text = format!("{}已加入常用货币", new.name);
            self.remote.notify(&text, Level::Info);
        }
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
        if let Some(first) = self.pairs.first() {
            lines.push(text("answer", TextStyle::Title, &first.sentence()));
            let rate = match self.unfinished {
                true => UNFINISHED.into(),
                false => first.at_rate(),
            };
            lines.push(text("rate", TextStyle::Hint, &rate));
            let rows: Vec<ListRow> = self.pairs[1..].iter().map(|p| self.row(p)).collect();
            if !rows.is_empty() {
                lines.push(node("others", Kind::List { rows }));
            }
        } else if let Typed::Unclear(part) = &typed {
            let part: String = part.chars().take(40).collect();
            let unclear = match part.as_str() {
                "" => "太长了，看不懂".into(),
                part => format!("看不懂「{part}」"),
            };
            lines.push(text("answer", TextStyle::Body, &unclear));
        } else if self.rates.is_some() {
            lines.push(text("answer", TextStyle::Body, "没有这种货币的汇率"));
        }
        if !matches!(typed, Typed::Asked(_)) {
            lines.push(text("examples", TextStyle::Hint, EXAMPLES));
        }
        lines.push(self.state());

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

    fn row(&self, pair: &Pair) -> ListRow {
        let title = if self.is_from {
            pair.sentence()
        } else {
            format!("{} {}", grouped(&pair.comes_to()), pair.to.name)
        };
        let code = self.row_of(pair).code;
        ListRow {
            id: code.into(),
            icon: None,
            title,
            subtitle: pair.at_rate(),
            right: code.into(),
            buttons: Vec::new(),
        }
    }

    /// Of which day the rates are and whether there are newer ones: always one line, in one place.
    fn state(&self) -> Node {
        let Some(rates) = &self.rates else {
            let state = if self.failed {
                "没能取得汇率，请检查网络后再试"
            } else {
                "正在取得汇率…"
            };
            return text("state", TextStyle::Hint, state);
        };
        // A rate is as old as the older of the two it comes of. The answer's is said first, and then where a row's is not it.
        let of = |p: &Pair| rates.day(p.from).min(rates.day(p.to));
        let first = self.pairs.first().and_then(of);
        let first = first.unwrap_or(rates.newest());
        let days = || self.pairs.iter().filter_map(of);
        let day = match (days().min(), days().max()) {
            (Some(from), Some(to)) if from != first && to != first => {
                format!("{first}（下面的从 {from} 到 {to}）")
            }
            (Some(other), _) if other != first => format!("{first}（下面最早 {other}）"),
            (_, Some(other)) if other != first => format!("{first}（下面最新 {other}）"),
            _ => first.into(),
        };
        let source = rates.source.name();
        let state = if self.asked.is_some() {
            format!("正在更新，先用 {day} 的参考汇率")
        } else if self.failed {
            format!("没能更新，用的是 {day} 的参考汇率")
        } else {
            format!("{day} 参考汇率 · {source} · 银行和刷卡的价格会不同")
        };
        text("state", TextStyle::Hint, &state)
    }

    fn sorted(&self) -> Tree {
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
                icon: None,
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
        let how = "要加别的货币，直接打它的名字，例如「泰铢」，再按 Ctrl+D";
        let actions = vec![action("done", "完成", "")];
        column(vec![
            node("common", Kind::List { rows }),
            text("how", TextStyle::Hint, how),
            node("actions", Kind::Actions { actions }),
        ])
    }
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
