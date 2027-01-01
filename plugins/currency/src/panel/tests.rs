use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::*;
use crate::kept::tests::Temporary;
use crate::market::{tests::body as coins, Market};
use crate::money::{COINS, CURRENCIES};
use crate::rates::tests::body;
use crate::rates::Source;
use ft_plugin_guest::{sent, Host};
use serde_json::{json, Value};

#[derive(Clone, Default)]
struct Fake {
    copied: Rc<RefCell<Vec<String>>>,
    now: Rc<Cell<i64>>,
    region: Option<&'static str>,
    broken: bool,
}

impl Desktop for Fake {
    fn copy(&self, text: &str) -> bool {
        self.copied.borrow_mut().push(text.into());
        !self.broken
    }

    fn now(&self) -> i64 {
        NOW + self.now.get()
    }

    fn currency(&self) -> Option<String> {
        self.region.map(Into::into)
    }

    fn clock(&self, at: i64) -> String {
        format!("[{}]", at - NOW)
    }
}

/// A panel and the folder it keeps things in.
struct Own {
    panel: Panel,
    folder: Temporary,
}

impl std::ops::Deref for Own {
    type Target = Panel;
    fn deref(&self) -> &Panel {
        &self.panel
    }
}

impl std::ops::DerefMut for Own {
    fn deref_mut(&mut self) -> &mut Panel {
        &mut self.panel
    }
}

const DAY: &str = "2026-12-24";
/// Ten in the morning of that day.
const NOW: i64 = 1_798_106_400;
const OK: HttpOutcome = HttpOutcome::Response {
    status: 200,
    headers: Vec::new(),
};

fn rates() -> Vec<u8> {
    let rates = [
        ("CNY", 6.6973),
        ("EUR", 0.93563),
        ("JPY", 161.82),
        ("HKD", 7.8419),
        ("GBP", 0.78262),
        ("TWD", 33.088),
        ("THB", 34.04),
    ];
    body(&rates, DAY)
}

fn prices() -> Vec<u8> {
    coins(&[
        ("BTC", 49326.0),
        ("ETH", 1560.12),
        ("SOL", 61.27),
        ("BNB", 463.31),
        ("XRP", 0.81),
    ])
}

/// Answers what is asked for with today's rates, the prices and the rates of the past, until nothing is.
fn answer_all(panel: &mut Panel) -> Sent {
    let mut all = look();
    while !all.asked.is_empty() {
        for (request, url) in std::mem::take(&mut all.asked) {
            let body = match url.as_str() {
                url if url.contains("coingecko") => prices(),
                url if url.contains("from=") => past(),
                _ => rates(),
            };
            panel.answered(request, &OK, &body);
            let mut sent = look();
            all.tree = sent.tree.or(all.tree);
            all.asked.append(&mut sent.asked);
            all.pictures.append(&mut sent.pictures);
        }
    }
    all
}

/// What the plug-in sent since the last look.
#[derive(Default)]
struct Sent {
    tree: Option<Tree>,
    notices: Vec<String>,
    asked: Vec<(RequestId, String)>,
    saved: Vec<Vec<u8>>,
    pictures: Vec<u32>,
}

fn look() -> Sent {
    let mut all = Sent::default();
    for (message, payload) in sent() {
        assert_eq!(message.check(payload.len()), Ok(()));
        match message {
            FromPlugin::Ui { tree } => all.tree = Some(tree),
            FromPlugin::Notify { text, .. } => all.notices.push(text),
            FromPlugin::Http { request, url, .. } => all.asked.push((request, url)),
            FromPlugin::Save { .. } => all.saved.push(payload),
            FromPlugin::Picture { picture } => {
                assert!(payload.starts_with(b"\x89PNG"));
                all.pictures.push(picture.0);
            }
            other => panic!("{other:?}"),
        }
    }
    all
}

/// What the host makes of it, as in `wanted_height` of its `plugin_panel.rs`.
fn height(tree: &Tree) -> f32 {
    fn of(node: &Node) -> f32 {
        match &node.kind {
            Kind::Column { children } => {
                let all = children.iter().map(of).filter(|h| *h > 0.0);
                all.map(|h| h + 8.0).sum::<f32>() - 8.0
            }
            Kind::Row { children } => children.iter().map(of).fold(0.0, f32::max),
            Kind::Text { style, .. } => match style {
                TextStyle::Body => 20.0,
                TextStyle::Title => 24.0,
                TextStyle::Display => 42.0,
                TextStyle::Hint => 17.0,
            },
            Kind::Icon { .. } => 24.0,
            Kind::Button { .. } | Kind::Choice { .. } | Kind::Select { .. } => 28.0,
            Kind::List { rows } => rows.len().clamp(1, 6) as f32 * 44.0 + 2.0,
            Kind::Picture { caption, large, .. } => {
                let line = if caption.is_empty() { 0.0 } else { 4.0 + 17.0 };
                line + if *large { 300.0 } else { 160.0 }
            }
            Kind::Progress { .. } => 6.0,
            Kind::Actions { .. } => 0.0,
            other => panic!("{other:?}"),
        }
    }
    24.0 + of(&tree.root) + tree.actions().map_or(0.0, |_| 44.0)
}
/// The most the host gives a panel before it scrolls.
const ROOM: f32 = 528.0;

/// Rates of 30 days, up to the one of today.
fn past() -> Vec<u8> {
    let mut all = Vec::new();
    for day in 0..30 {
        let date = match day {
            0..=5 => format!("2026-11-{}", day + 25),
            _ => format!("2026-12-{:02}", day - 5),
        };
        let wave = (f64::from(day) * 0.55).sin() * 0.012 + f64::from(day - 29) * 0.0009;
        let rates = [("CNY", 6.6973), ("JPY", 161.82), ("EUR", 0.93563)];
        for (at, (code, rate)) in rates.into_iter().enumerate() {
            let rate = rate * (1.0 - wave * (at as f64 + 1.0));
            all.push(json!({ "date": date, "base": "USD", "quote": code, "rate": rate }));
        }
        let rate = (1.0 + wave * 9.0) / 49326.0;
        all.push(json!({ "date": date, "base": "USD", "quote": "BTC", "rate": rate }));
    }
    Value::from(all).to_string().into_bytes()
}

fn said(tree: &Tree, id: &str) -> String {
    match tree.find(id).map(|n| &n.kind) {
        Some(Kind::Text { text, .. }) => text.clone(),
        None => String::new(),
        other => panic!("{other:?}"),
    }
}

fn rows<'a>(tree: &'a Tree, id: &str) -> &'a [ListRow] {
    match tree.find(id).map(|n| &n.kind) {
        Some(Kind::List { rows }) => rows,
        None => &[],
        other => panic!("{other:?}"),
    }
}

/// The other answers, line after line, without the ways to more. The lists they are in are of one height.
fn others(tree: &Tree) -> Vec<ListRow> {
    let lists: Vec<&[ListRow]> = (0..COLUMNS)
        .map(|at| rows(tree, &format!("others{at}")))
        .collect();
    let longest = lists.iter().map(|l| l.len()).max().unwrap();
    let lines = (0..longest).flat_map(|line| lists.iter().filter_map(move |l| l.get(line)));
    assert!(lists.iter().all(|l| l.len() == longest));
    let is_money = |r: &&ListRow| r.id != MORE && r.id != ORDER_ROW;
    lines.filter(is_money).cloned().collect()
}

fn titles(tree: &Tree) -> Vec<String> {
    others(tree).into_iter().map(|r| r.title).collect()
}

fn labels(tree: &Tree) -> Vec<&str> {
    let (_, actions) = tree.actions().unwrap();
    actions.iter().map(|a| a.label.as_str()).collect()
}

fn act(panel: &mut Panel, action: &str) -> Sent {
    let (id, action) = ("actions".into(), action.into());
    panel.event(Event::Acted { id, action });
    look()
}

fn press(panel: &mut Panel, row: &str, button: &str) -> Sent {
    let (list, row, button) = ("common".into(), row.into(), button.into());
    panel.event(Event::RowButton { list, row, button });
    look()
}

fn new(fake: &Fake) -> Own {
    let folder = Temporary::new();
    let desktop = Box::new(fake.clone());
    let panel = Panel::new(Host::default().remote(), desktop, folder.0.clone());
    Own { panel, folder }
}

#[test]
fn a_failed_cache_write_is_visible_until_the_next_success() {
    let mut panel = new(&Fake::default());
    let cache = panel.folder.0.path().join("fetched.json");
    std::fs::create_dir(&cache).unwrap();
    panel.open(None);
    let tree = answer_all(&mut panel).tree.unwrap();
    assert!(tree.find("answer").is_some());
    assert!(said(&tree, "rate").contains("未能缓存"));

    std::fs::remove_dir(&cache).unwrap();
    panel.event(Event::Acted {
        id: "actions".into(),
        action: "fetch".into(),
    });
    let tree = answer_all(&mut panel).tree.unwrap();
    assert!(cache.is_file());
    assert!(!said(&tree, "rate").contains("未能缓存"));
}

#[test]
fn a_failed_chart_never_reuses_the_previous_picture() {
    let mut panel = new(&Fake::default());
    let mut trend = Trend {
        points: vec![("Mon".into(), 1.), ("Tue".into(), 2.)],
        mean: 1.5,
        kind: crate::book::Kind::Days,
    };
    assert_eq!(panel.chart(&trend), Some(CHART));
    let previous = panel.charted.clone();
    trend.points.pop();
    assert_eq!(panel.chart(&trend), None);
    assert_eq!(panel.charted, previous);
}

/// One with today's rates and prices, and those of the last days.
fn ready(fake: &Fake) -> Own {
    let mut panel = new(fake);
    panel.open(None);
    answer_all(&mut panel);
    panel
}

fn typed(panel: &mut Panel, text: &str) -> Tree {
    panel.typed(text);
    look().tree.expect("a tree")
}

fn click(panel: &mut Panel, id: &str) -> Tree {
    panel.event(Event::Clicked { id: id.into() });
    look().tree.expect("a tree")
}

fn choose(panel: &mut Panel, id: &str, option: &str) -> Sent {
    let (id, option) = (id.into(), option.into());
    panel.event(Event::Chosen { id, option });
    look()
}

/// A press on one of the other answers.
fn pick(panel: &mut Panel, code: &str) -> Tree {
    let list = (0..COLUMNS).map(|at| format!("others{at}")).find(|l| {
        rows(panel.drawn.as_ref().unwrap(), l)
            .iter()
            .any(|r| r.id == code)
    });
    let (list, row) = (list.expect("a row"), code.into());
    panel.event(Event::RowClicked { list, row });
    look().tree.expect("a tree")
}

#[test]
fn everything_is_there_at_once_and_enter_copies_the_answer() {
    let fake = Fake::default();
    let mut panel = ready(&fake);
    let tree = typed(&mut panel, "100 usd");
    assert_eq!(said(&tree, "answer"), "100 美元 = 669.73 人民币");
    assert_eq!(
        said(&tree, "rate"),
        "1 美元 = 6.6973 人民币 · 2026-12-24 参考汇率，银行和刷卡的价格会不同 · 加密货币 [0]（CoinGecko）"
    );
    assert_eq!(
        titles(&tree),
        [
            "93.56 欧元",
            "16,182 日元",
            "784.19 港币",
            "78.26 英镑",
            "3,308.80 新台币",
            "0.00202733 比特币",
            "0.0640976 以太坊",
            "1.6321 Solana",
            "0.215838 币安币",
            "123.46 瑞波币",
        ]
    );
    let all = others(&tree);
    assert_eq!(
        (&*all[0].subtitle, &*all[0].right),
        ("1 美元 = 0.93563 欧元", "EUR")
    );
    assert_eq!(
        (&*all[5].subtitle, &*all[5].right),
        ("1 BTC = 49,326 美元", "▲2.0%")
    );
    assert!(said(&tree, "trend").ends_with(" · 虚线是平均"));
    assert!(tree.find("chart").is_some());
    assert!(height(&tree) <= ROOM, "{}", height(&tree));
    assert_eq!(
        labels(&tree),
        [
            "复制 669.73",
            "对调两种货币",
            "放大走势",
            "调整常用货币",
            "更新汇率"
        ]
    );
    assert_eq!(act(&mut panel, "copy").notices, ["已复制 669.73（人民币）"]);
    let tree = pick(&mut panel, "TWD");
    assert_eq!(said(&tree, "answer"), "100 美元 = 3,308.80 新台币");
    assert_eq!(others(&tree)[4].id, "CNY", "they change places");
    assert_eq!(
        act(&mut panel, "copy").notices,
        ["已复制 3308.80（新台币）"]
    );
    assert_eq!(
        *fake.copied.borrow(),
        ["669.73", "3308.80"],
        "as a program reads it"
    );

    // It only opened the panel.
    panel.event(Event::Entered {
        text: "100 usd".into(),
    });
    assert!(look().notices.is_empty());
    panel.desktop = Box::new(Fake {
        broken: true,
        ..fake
    });
    assert_eq!(act(&mut panel, "copy").notices, ["没能复制，请再试一次"]);
}

#[test]
fn what_is_not_said_is_filled_in() {
    let mut panel = new(&Fake::default());
    panel.open(None);
    let tree = answer_all(&mut panel).tree.unwrap();
    assert_eq!(said(&tree, "answer"), "1 美元 = 6.6973 人民币");
    assert_eq!(
        said(&tree, "rate"),
        format!(
            "1 人民币 = 0.14931 美元 · {TRY} · 2026-12-24 参考汇率 · 加密货币 [0]（CoinGecko）"
        )
    );
    assert!(height(&tree) <= ROOM, "{}", height(&tree));
    assert_eq!(titles(&tree)[0], "1 欧元 = 7.1581");
    let bitcoin = &others(&tree)[5];
    assert_eq!(bitcoin.title, "1 比特币 = 330,351");
    assert_eq!(bitcoin.subtitle, "1 BTC = 49,326 美元");
    let tree = typed(&mut panel, "1 usd");
    let rate = said(&tree, "rate");
    assert!(
        rate.starts_with("1 人民币 = 0.14931 美元 · "),
        "the other way round: {rate}"
    );

    let tree = typed(&mut panel, "100");
    assert_eq!(said(&tree, "answer"), "100 美元 = 669.73 人民币");
    assert_eq!(titles(&tree)[..2], ["100 欧元 = 715.81", "100 日元 = 4.14"]);
    assert_eq!(others(&tree)[1].right, "JPY");

    let tree = typed(&mut panel, "100 人民币");
    assert_eq!(said(&tree, "answer"), "100 人民币 = 14.93 美元");
    let tree = typed(&mut panel, "10000 usd jpy");
    assert_eq!(said(&tree, "answer"), "10,000 美元 = 1,618,200 日元");
    assert!(titles(&tree).is_empty(), "what was asked, and no more");
    assert!(!said(&tree, "rate").contains("加密"));
    let tree = typed(&mut panel, "100 usd eur gbp");
    assert_eq!(titles(&tree), ["78.26 英镑"]);
    let tree = typed(&mut panel, "100 usd usd");
    assert_eq!(said(&tree, "answer"), "100 美元 = 669.73 人民币");
    let tree = typed(&mut panel, "100 u");
    assert_eq!(said(&tree, "answer"), "100 美元 = 669.73 人民币");
    assert!(titles(&tree)[0].starts_with("100 "), "one it may be, too");
}

#[test]
fn coins_are_asked_for_as_currencies_are() {
    let mut panel = ready(&Fake::default());
    let tree = typed(&mut panel, "0.5 btc");
    assert_eq!(said(&tree, "answer"), "0.5 比特币 = 165,175.51 人民币");
    let rate = said(&tree, "rate");
    let when = "1 比特币 = 330,351 人民币 · 加密货币 [0]（CoinGecko） · 2026-12-24 参考汇率";
    assert!(rate.starts_with(when), "the coin's own first: {rate}");
    assert!(!said(&tree, "trend").contains("7 天"), "there are its days");
    for (text, answer) in [
        ("2 以太坊 比特币", "2 以太坊 = 0.0632575 比特币"),
        ("btcusdt", "1 比特币 = 4,932.6 泰达币"),
        ("100 美元换 sol", "100 美元 = 1.6321 Solana"),
        ("1000 xrp jpy", "1,000 瑞波币 = 131,074 日元"),
    ] {
        assert_eq!(said(&typed(&mut panel, text), "answer"), answer);
    }
    let tree = typed(&mut panel, "1 bnb");
    assert!(said(&tree, "trend").ends_with("这种币只有近 7 天"));

    // Without prices the currencies are there all the same, and it is said.
    let mut panel = new(&Fake::default());
    panel.open(None);
    for (request, url) in look().asked {
        let body = if url.contains("gecko") {
            vec![]
        } else {
            rates()
        };
        panel.answered(request, &OK, &body);
    }
    let mut sent = look();
    let tree = sent.tree.unwrap();
    assert_eq!(titles(&tree).len(), 5);
    assert!(said(&tree, "rate").ends_with("正在取得加密货币的价格…"));
    sent.asked.retain(|(_, url)| *url == Market::Coinbase.url());
    panel.answered(sent.asked[0].0, &HttpOutcome::Unreachable, &[]);
    let tree = look().tree.unwrap();
    assert!(said(&tree, "rate").ends_with("没能取得加密货币的价格"));
    let tree = choose(&mut panel, "span", "quarter").tree.unwrap();
    assert!(said(&tree, "rate").ends_with("没能取得加密货币的价格"));
    let tree = typed(&mut panel, "1 btc");
    assert_eq!(said(&tree, "answer"), "没有这种货币的汇率");
}

#[test]
fn what_is_unclear_is_named_and_nothing_is_copied() {
    let fake = Fake::default();
    let mut panel = ready(&fake);
    let tree = typed(&mut panel, "100 香蕉");
    assert_eq!(said(&tree, "answer"), "看不懂「香蕉」");
    assert_eq!(said(&tree, "examples"), EXAMPLES.s());
    assert!(tree.actions().is_none(), "nothing for Enter to do");
    assert!(act(&mut panel, "copy").notices.is_empty());
    act(&mut panel, "turn");
    assert!(fake.copied.borrow().is_empty());
    typed(&mut panel, &"9".repeat(5000)).check().unwrap();
}

#[test]
fn an_unfinished_amount_is_not_copied() {
    let fake = Fake::default();
    let mut panel = ready(&fake);
    let tree = typed(&mut panel, "$1,5");
    assert_eq!(said(&tree, "rate"), UNFINISHED.s());
    let (_, actions) = tree.actions().unwrap();
    assert!(
        actions[0].id == "copy" && !actions[0].enabled,
        "Enter does nothing"
    );
    assert!(act(&mut panel, "copy").notices.is_empty());
    assert!(fake.copied.borrow().is_empty());
    let tree = typed(&mut panel, "$1,500");
    assert!(tree.actions().unwrap().1[0].enabled);
}

/// The answers to what is asked as the panel opens, with these rates.
fn answer_first(panel: &mut Panel, rates: &[u8]) {
    for (request, url) in look().asked {
        let prices = url.contains("gecko").then(prices);
        panel.answered(request, &OK, prices.as_deref().unwrap_or(rates));
    }
    answer_all(panel);
}

#[test]
fn the_day_of_the_answer_is_told_from_the_days_of_the_rows() {
    let mut panel = new(&Fake::default());
    panel.open(None);
    let mut all: Value = serde_json::from_slice(&rates()).unwrap();
    for rate in all.as_array_mut().unwrap() {
        match rate["quote"].as_str().unwrap() {
            "JPY" => rate["date"] = "2026-12-23".into(),
            "THB" => rate["date"] = "2026-12-20".into(),
            _ => {}
        }
    }
    answer_first(&mut panel, all.to_string().as_bytes());
    let mut day = |text| {
        let state = said(&typed(&mut panel, text), "rate");
        let day = state.split_once(" · ").unwrap().1;
        day.split(" 参考汇率").next().unwrap().to_string()
    };
    assert_eq!(day("100 usd"), "2026-12-24（下面最早 2026-12-23）");
    assert_eq!(day("100 usd eur"), "2026-12-24");
    assert_eq!(day("100 usd jpy"), "2026-12-23");
    assert_eq!(day("100 usd jpy eur"), "2026-12-23（下面最新 2026-12-24）");
    assert_eq!(
        day("100 usd jpy thb eur"),
        "2026-12-23（下面的从 2026-12-20 到 2026-12-24）"
    );
}

/// Today's rates without these.
fn rates_without(codes: &[&str]) -> Vec<u8> {
    let mut all: Value = serde_json::from_slice(&rates()).unwrap();
    let there = |r: &Value| !codes.contains(&r["quote"].as_str().unwrap());
    all.as_array_mut().unwrap().retain(there);
    all.to_string().into_bytes()
}

#[test]
fn without_a_rate_of_the_own_currency_there_is_a_way_on() {
    let mut panel = new(&Fake::default());
    panel.open(None);
    answer_first(&mut panel, &rates_without(&["CNY"]));
    let tree = panel.drawn.clone().unwrap();
    assert_eq!(said(&tree, "answer"), "没有这种货币的汇率");
    assert_eq!(labels(&tree), ["更新汇率", "调整常用货币"]);
    let tree = act(&mut panel, "sort").tree.unwrap();
    assert_eq!(rows(&tree, "common")[0].id, "CNY");
}

fn kept(panel: &Own) -> Vec<&'static str> {
    let chosen = panel.folder.0.chosen().expect("something is kept");
    chosen.common.iter().map(|c| c.code).collect()
}

#[test]
fn the_first_currency_is_the_regions_until_another_is_put_there() {
    let fake = Fake {
        region: Some("THB"),
        ..Fake::default()
    };
    let mut panel = ready(&fake);
    assert_eq!(
        said(&typed(&mut panel, "1000 usd"), "answer"),
        "1,000 美元 = 34,040.00 泰铢"
    );
    let tree = act(&mut panel, "sort").tree.unwrap();
    assert_eq!(rows(&tree, "common").len(), 13);
    assert_eq!(rows(&tree, "common")[0].subtitle, "THB · 默认换成这个");
    // Begun in English with dollars, an amount is in the first one and not turned into it.
    panel.chosen.outward = true;
    let outward = panel.sorted();
    assert_eq!(rows(&outward, "common")[0].subtitle, "THB · 默认货币");
    assert!(said(&outward, "how").starts_with("第一种是默认货币"));
    panel.chosen.outward = false;
    assert_eq!(rows(&tree, "common")[0].buttons.len(), 1);
    let sent = press(&mut panel, "TWD", "first");
    assert_eq!(
        rows(&sent.tree.unwrap(), "common")[1].id,
        "THB",
        "the others keep their order"
    );
    for code in [
        "THB", "CNY", "USD", "EUR", "JPY", "HKD", "BTC", "ETH", "SOL", "BNB", "XRP",
    ] {
        press(&mut panel, code, "remove");
    }
    let tree = panel.sorted();
    assert!(rows(&tree, "common")
        .iter()
        .all(|r| r.buttons.iter().all(|b| b.id != "remove")));
    press(&mut panel, "GBP", "remove");
    assert_eq!(kept(&panel), ["TWD", "GBP"], "two stay");
    let sent = act(&mut panel, "done");
    assert_eq!(
        said(&sent.tree.unwrap(), "answer"),
        "1,000 美元 = 33,088.00 新台币"
    );

    // One that is typed is added, and all of it is there the next time.
    let tree = typed(&mut panel, "5 泰铢");
    assert_eq!(labels(&tree)[2], "把泰铢加入常用货币");
    let sent = act(&mut panel, "add");
    assert_eq!(sent.notices, ["泰铢已加入常用货币"]);
    assert_eq!(kept(&panel), ["TWD", "GBP", "THB"]);
    panel.close();
    panel.open(None);
    let asked = look().asked;
    assert!(asked.is_empty(), "the rates are kept, too: {asked:?}");
    assert_eq!(panel.chosen.common[0].code, "TWD");
}

#[test]
fn what_finaltools_kept_for_the_version_before_goes_into_the_folder() {
    let mut panel = new(&Fake::default());
    panel.open(Some(br#"{"common":["TWD","GBP"],"rates":{}}"#));
    assert_eq!(kept(&panel)[..3], ["TWD", "GBP", "BTC"]);
    let sent = look();
    assert_eq!(sent.saved, [Vec::<u8>::new()], "it is forgotten there");
    // Later than that the folder's is the one that counts.
    panel.open(Some(br#"{"common":["JPY","EUR"]}"#));
    assert_eq!(panel.chosen.common[0].code, "TWD");
    panel.open(Some(b""));
    assert_eq!(look().saved.len(), 1, "of the second alone");
    let mut none = new(&Fake::default());
    none.open(Some(b"no json"));
    assert_eq!(none.chosen.common[0].code, "CNY");
}

#[test]
fn rates_are_fetched_when_old_and_from_the_next_source_when_one_fails() {
    let fake = Fake::default();
    let mut panel = new(&fake);
    panel.open(None);
    let first = look();
    assert!(said(&first.tree.unwrap(), "state").starts_with("正在取得汇率…"));
    assert_eq!(first.asked[0].1, Source::Frankfurter.url());
    assert_eq!(first.asked[1].1, Market::CoinGecko.url());
    panel.answered(first.asked[1].0, &OK, &prices());
    look();
    panel.typed("100 usd");
    // Dollars and coins do without the rates, so there is a line to fetch.
    let past_asked = look().asked;
    let is_past = |url: &str| url.contains("from=");
    assert!(
        past_asked.iter().all(|(_, url)| is_past(url)),
        "each once: {past_asked:?}"
    );
    panel.answered(first.asked[0].0, &HttpOutcome::Unreachable, &[]);
    let second = look();
    assert_eq!(second.asked[0].1, Source::CurrencyApi.url());
    panel.answered(first.asked[0].0, &OK, &rates());
    assert!(
        panel.book.rates.is_none(),
        "an answer to what is asked no more"
    );
    panel.answered(second.asked[0].0, &OK, b"<html>");
    let tree = look().tree.unwrap_or(panel.drawn.clone().unwrap());
    let state = said(&tree, "state") + &said(&tree, "rate");
    assert!(state.contains("加密货币 [0]"), "{state}");
    let tree = typed(&mut panel, "100 usd cny");
    assert_eq!(said(&tree, "state"), "没能取得汇率，请检查网络后再试");
    assert_eq!(labels(&tree)[0], "更新汇率", "what Enter does");
    panel.typed("100 usd j");
    assert!(look().asked.is_empty(), "not at each letter");

    let (request, _) = act(&mut panel, "fetch").asked.remove(0);
    panel.answered(request, &OK, &rates());
    let sent = look();
    assert_eq!(
        said(&sent.tree.unwrap(), "answer"),
        "100 美元 = 16,182 日元"
    );
    for (request, _) in past_asked {
        panel.answered(request, &OK, &past());
    }
    answer_all(&mut panel);
    panel.close();
    panel.typed("nobody sees it");
    assert!(look().tree.is_none());

    // Closed and opened again.
    fake.now.set(crate::book::OLD_PRICES - 1);
    panel.open(None);
    assert!(look().asked.is_empty());
    fake.now.set(crate::book::OLD);
    panel.open(None);
    let mut sent = look();
    let state = said(&sent.tree.unwrap(), "rate");
    assert!(state.contains(" · 正在更新，先用 2026-12-24 的参考汇率"));
    panel.answered(sent.asked.remove(0).0, &HttpOutcome::Unreachable, &[]);
    // The next source is a day behind: what there is stays.
    let old = body(&[], "2026-12-23");
    let old: Value = serde_json::from_slice(&old).unwrap();
    let all = old.as_array().unwrap().iter();
    let usd: serde_json::Map<String, Value> = all
        .map(|r| {
            (
                r["quote"].as_str().unwrap().to_lowercase(),
                r["rate"].clone(),
            )
        })
        .collect();
    let old = json!({ "date": "2026-12-23", "usd": usd }).to_string();
    panel.answered(look().asked.remove(0).0, &OK, old.as_bytes());
    assert_eq!(panel.book.rates.as_ref().unwrap().newest(), DAY);
}

#[test]
fn it_is_turned_round_until_something_else_is_typed() {
    let mut panel = ready(&Fake::default());
    typed(&mut panel, "100 usd");
    let tree = click(&mut panel, "turn");
    assert_eq!(said(&tree, "answer"), "100 人民币 = 14.93 美元");
    let codes = |tree: &Tree| -> Vec<String> { others(tree).into_iter().map(|r| r.id).collect() };
    assert_eq!(codes(&tree)[..5], ["EUR", "JPY", "HKD", "GBP", "TWD"]);
    let tree = act(&mut panel, "turn").tree.unwrap();
    assert_eq!(said(&tree, "answer"), "100 美元 = 669.73 人民币");
    click(&mut panel, "turn");
    let tree = typed(&mut panel, "200 usd");
    assert_eq!(said(&tree, "answer"), "200 美元 = 1,339.46 人民币");
    // From the one that was chosen, not from the first.
    pick(&mut panel, "JPY");
    let tree = click(&mut panel, "turn");
    assert_eq!(said(&tree, "answer"), "200 日元 = 1.24 美元");
    assert_eq!(codes(&tree)[0], "CNY");

    typed(&mut panel, "100");
    let tree = pick(&mut panel, "JPY");
    assert_eq!(said(&tree, "answer"), "100 日元 = 4.14 人民币");
    let tree = click(&mut panel, "turn");
    assert_eq!(said(&tree, "answer"), "100 人民币 = 2,416 日元");
    assert_eq!(titles(&tree)[1], "14.93 美元");
    typed(&mut panel, "100 usd jpy");
    let tree = click(&mut panel, "turn");
    assert_eq!(said(&tree, "answer"), "100 日元 = 0.618 美元");
}

#[test]
fn turned_twice_it_is_the_question_that_was_typed() {
    let mut panel = ready(&Fake::default());
    for text in ["100 usd eur gbp", "100 usd", "100", "100 usd jpy"] {
        let typed = typed(&mut panel, text);
        click(&mut panel, "turn");
        let tree = click(&mut panel, "turn");
        assert_eq!(said(&tree, "answer"), said(&typed, "answer"), "{text}");
        assert_eq!(titles(&tree), titles(&typed), "{text}");
    }
    // One that is chosen in between is a question of its own.
    typed(&mut panel, "100 usd eur gbp");
    click(&mut panel, "turn");
    pick(&mut panel, "JPY");
    let tree = click(&mut panel, "turn");
    assert_eq!(said(&tree, "answer"), "100 日元 = 0.5782 欧元");
}

#[test]
fn the_one_that_was_chosen_stays_when_another_gets_its_price() {
    let mut panel = new(&Fake::default());
    panel.open(None);
    let asked = look().asked;
    panel.answered(asked[0].0, &OK, &rates());
    look();
    let tree = typed(&mut panel, "100 usd btc eur jpy");
    assert_eq!(said(&tree, "answer"), "100 美元 = 93.56 欧元");
    pick(&mut panel, "JPY");
    panel.answered(asked[1].0, &OK, &prices());
    let tree = look().tree.unwrap();
    assert_eq!(said(&tree, "answer"), "100 美元 = 16,182 日元");
    assert_eq!(others(&tree).len(), 2);
}

#[test]
fn what_is_in_common_use_is_in_the_list_after_one_was_chosen_too() {
    let mut panel = ready(&Fake::default());
    typed(&mut panel, "100 usd");
    pick(&mut panel, "JPY");
    let sort = |panel: &mut Panel| {
        press(panel, "EUR", "remove");
        choose(panel, "more", "THB");
        let tree = act(panel, "done").tree.unwrap();
        let codes: Vec<String> = others(&tree).into_iter().map(|r| r.id).collect();
        assert!(codes.contains(&"THB".into()) && !codes.contains(&"EUR".into()));
        tree
    };
    act(&mut panel, "sort");
    let tree = sort(&mut panel);
    assert_eq!(said(&tree, "answer"), "100 美元 = 16,182 日元", "it stays");

    let mut panel = ready(&Fake::default());
    typed(&mut panel, "100 usd");
    click(&mut panel, "turn");
    act(&mut panel, "sort");
    let tree = sort(&mut panel);
    assert_eq!(said(&tree, "answer"), "100 人民币 = 14.93 美元");
    // Those that were named are what they were.
    typed(&mut panel, "100 usd eur gbp");
    pick(&mut panel, "GBP");
    act(&mut panel, "sort");
    choose(&mut panel, "more", "KRW");
    let tree = act(&mut panel, "done").tree.unwrap();
    assert_eq!(titles(&tree), ["93.56 欧元"]);
}

#[test]
fn a_currency_without_a_rate_is_not_turned_to_and_comes_back_with_one() {
    let mut panel = new(&Fake::default());
    panel.open(None);
    answer_first(&mut panel, &rates_without(&["THB"]));
    let tree = typed(&mut panel, "100 usd thb jpy");
    assert_eq!(said(&tree, "answer"), "100 美元 = 16,182 日元");
    let tree = click(&mut panel, "turn");
    assert_eq!(said(&tree, "answer"), "100 日元 = 0.618 美元");

    typed(&mut panel, "100 usd");
    pick(&mut panel, "JPY");
    let (request, _) = act(&mut panel, "fetch").asked.remove(0);
    panel.answered(request, &OK, &rates_without(&["JPY"]));
    let tree = look().tree.unwrap();
    assert!(!titles(&tree).iter().any(|t| t.contains("日元")));
    let (request, _) = act(&mut panel, "fetch").asked.remove(0);
    panel.answered(request, &OK, &rates());
    let tree = look().tree.unwrap();
    assert_eq!(said(&tree, "answer"), "100 美元 = 16,182 日元");
}

#[test]
fn the_line_is_of_the_answer_and_asked_for_once() {
    let fake = Fake::default();
    let mut panel = new(&fake);
    panel.open(None);
    for (request, url) in look().asked {
        let body = if url.contains("gecko") {
            prices()
        } else {
            rates()
        };
        panel.answered(request, &OK, &body);
    }
    let mut sent = look();
    let tree = sent.tree.unwrap();
    assert_eq!(said(&tree, "trend"), "正在取得走势…");
    let place = height(&tree);
    let (request, url) = sent.asked.remove(0);
    assert!(
        sent.asked.is_empty() && !url.contains("CNY"),
        "it is told to nobody: {url}"
    );
    panel.answered(request, &OK, &past());
    let sent = look();
    assert_eq!(sent.pictures, [CHART.0]);
    let tree = sent.tree.unwrap();
    assert!(said(&tree, "trend").contains(" · 最低 "));
    assert_eq!(height(&tree), place, "nothing under it moves");
    panel.typed("200 usd");
    let sent = look();
    assert!(
        sent.pictures.is_empty() && sent.asked.is_empty(),
        "the same line"
    );
    panel.event(Event::RowClicked {
        list: "others0".into(),
        row: "EUR".into(),
    });
    assert_eq!(look().pictures, [CHART.0]);

    // Another span is fetched when it is chosen, and asked for once when there is no answer.
    let mut sent = choose(&mut panel, "span", "year");
    let (request, url) = sent.asked.remove(0);
    assert!(url.ends_with("&group=week"));
    panel.answered(request, &HttpOutcome::Unreachable, &[]);
    let sent = look();
    assert!(sent.asked.is_empty());
    let tree = sent.tree.unwrap();
    assert_eq!(said(&tree, "trend"), "没能取得走势，按 Ctrl+R 再试");
    assert!(tree.find("chart").is_none());
    let mut sent = act(&mut panel, "fetch");
    assert_eq!(sent.asked.len(), 3);
    let (request, _) = sent.asked.pop().unwrap();
    panel.answered(request, &OK, &past());
    let tree = look().tree.unwrap();
    assert!(said(&tree, "trend").ends_with("按每周平均折算"));

    panel.close();
    panel.open(None);
    assert_eq!(panel.chosen.span, Span::Year);
    let tree = typed(&mut panel, "100 usd thb");
    assert_eq!(said(&tree, "trend"), "这两种货币没有过去的汇率");
}

#[test]
fn a_failed_refresh_labels_the_cached_chart() {
    let fake = Fake::default();
    let mut panel = ready(&fake);
    fake.now.set(13 * 3600);
    let sent = act(&mut panel, "fetch");
    let (history, _) = sent
        .asked
        .into_iter()
        .find(|(_, url)| url.contains("from="))
        .unwrap();
    panel.answered(history, &HttpOutcome::Unreachable, &[]);
    let tree = look().tree.unwrap();
    assert!(tree.find("chart").is_some());
    assert!(said(&tree, "trend").contains("走势未更新"));
}

#[test]
fn a_span_that_failed_is_not_the_one_looked_at_by_now() {
    let mut panel = new(&Fake::default());
    panel.open(None);
    let (request, _) = look().asked.remove(0);
    panel.answered(request, &OK, &rates());
    let (month, _) = look().asked.remove(0);
    let sent = choose(&mut panel, "span", "quarter");
    assert!(sent.asked.is_empty(), "one at a time");
    assert_eq!(said(&sent.tree.unwrap(), "trend"), "正在取得走势…");
    panel.answered(month, &HttpOutcome::Unreachable, &[]);
    let mut sent = look();
    assert!(sent.tree.is_none(), "it says the same");
    let (quarter, url) = sent.asked.remove(0);
    assert!(!url.contains("group"));

    // No line can be made of days that are all later than today's rates.
    let later = String::from_utf8(past()).unwrap().replace("2026-", "2027-");
    panel.answered(quarter, &OK, later.as_bytes());
    let tree = look().tree.unwrap();
    assert_eq!(said(&tree, "trend"), "这两种货币没有过去的汇率");
    assert!(tree.find("chart").is_none());
}

#[test]
fn every_row_has_a_flag_and_the_host_gets_no_more_pictures_than_it_takes() {
    let mut panel = new(&Fake::default());
    panel.open(None);
    let sent = answer_all(&mut panel);
    let flags = sent
        .pictures
        .iter()
        .filter(|p| **p < FLAG_PLACES as u32)
        .count();
    assert_eq!(flags, 12, "each once");
    let tree = sent.tree.unwrap();
    assert!(tree.find("from").is_some() && tree.find("to").is_some());
    assert!(others(&tree).iter().all(|r| r.icon.is_some()));
    assert!(act(&mut panel, "sort").pictures.is_empty());

    let mut places = std::collections::BTreeSet::<u32>::new();
    for all in CURRENCIES.chunks(9).chain(COINS.chunks(9)) {
        let codes: Vec<&str> = all.iter().map(|c| c.code).collect();
        panel.typed(&format!("1 {}", codes.join(" ")));
        let sent = look();
        places.extend(sent.pictures.iter().filter(|p| **p < FLAG_PLACES as u32));
        // What is in the place of each row is its own flag.
        for row in others(&sent.tree.unwrap()) {
            let Some(Picture::Sent { picture }) = row.icon else {
                panic!("{row:?}");
            };
            assert_eq!(panel.flags[picture.0 as usize].code, row.id);
        }
    }
    assert!(
        places.len() < COINS.len() + CURRENCIES.len(),
        "taken in turns"
    );
    let own = SIGNS.len() + 1;
    assert!(FLAG_PLACES + own <= 64, "what the host takes of one panel");
    // Each of them is counted once, though one is in every pair.
    panel.close();
    panel.open(None);
    look();
    let many: Vec<&str> = CURRENCIES[..45].iter().map(|c| c.code).collect();
    panel.typed(&many.join(" "));
    let tree = look().tree.unwrap();
    assert_eq!(others(&tree).len(), 43);
    assert!(others(&tree).iter().all(|r| r.icon.is_some()));
    panel.close();
    panel.open(None);
    assert!(
        panel.flags.len() <= 12,
        "the host has none of them any more"
    );
}

/// FinalTools lets go of the pictures that a tree does not show, and `1b` is no question yet.
#[test]
fn no_flag_is_blank_after_a_word_that_was_not_understood() {
    let mut panel = ready(&Fake::default());
    panel.typed("1 btc");
    answer_all(&mut panel);
    // From an empty panel on, with all that is asked for at hand.
    panel.close();
    look();
    let mut screen = shown_pictures::Screen::default();
    panel.open(None);
    let mut count = |text: &str| {
        panel.typed(text);
        screen.take(&sent());
        assert!(screen.blank().is_empty(), "{text}: {:?}", screen.blank());
        screen.pictures().count()
    };
    let (all, few) = (count("1btc"), count("1b"));
    assert!(few < all, "some are let go of on the way");
    for text in ["1bt", "1btc", "1b", "1btc", "", "1btc"] {
        count(text);
    }
    assert_eq!(count("1btc"), all);
}

#[test]
fn a_currency_is_added_where_the_others_are() {
    let mut panel = ready(&Fake::default());
    let list = "others1".into();
    let row = MORE.into();
    panel.event(Event::RowClicked { list, row });
    let tree = look().tree.unwrap();
    match tree.find("more").map(|n| &n.kind) {
        Some(Kind::Select { options, .. }) => {
            assert_eq!(options.len(), CURRENCIES.len() + COINS.len() - 12);
            assert_eq!(options[0].label, "KRW 韩元");
        }
        other => panic!("{other:?}"),
    }
    let sent = choose(&mut panel, "more", "DOGE");
    assert_eq!(sent.notices, ["狗狗币已加入常用货币"]);
    assert_eq!(rows(&sent.tree.unwrap(), "common")[12].id, "DOGE");
    assert_eq!(kept(&panel).len(), 13);
    assert!(choose(&mut panel, "more", "DOGE").notices.is_empty());
    for money in all() {
        choose(&mut panel, "more", money.code);
    }
    assert_eq!(kept(&panel).len(), MAX_COMMON);
    panel.sorted().check().unwrap();
}

/// The large line's picture and what is on it.
fn line(tree: &Tree) -> (bool, &[Spot]) {
    match tree.find("chart").map(|n| &n.kind) {
        Some(Kind::Picture { large, spots, .. }) => (*large, spots),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_line_is_large_in_the_place_of_the_others_and_stays_so() {
    let mut panel = ready(&Fake::default());
    let tree = typed(&mut panel, "100 usd");
    assert_eq!(line(&tree), (false, &[][..]));
    let sent = act(&mut panel, "large");
    assert_eq!(sent.pictures, [CHART.0], "drawn for its place");
    let tree = sent.tree.unwrap();
    assert_eq!(said(&tree, "answer"), "100 美元 = 669.73 人民币");
    assert!(line(&tree).0 && titles(&tree).is_empty());
    assert!(labels(&tree).contains(&"收起走势"));
    assert!(height(&tree) <= ROOM, "{}", height(&tree));

    // The others are one line, in the order they always have.
    let codes = |tree: &Tree| match tree.find("other").map(|n| &n.kind) {
        Some(Kind::Choice {
            options, chosen, ..
        }) => {
            let all: Vec<String> = options.iter().map(|o| o.id.clone()).collect();
            (all, chosen.clone())
        }
        other => panic!("{other:?}"),
    };
    let (all, chosen) = codes(&tree);
    assert_eq!((all.len(), &*chosen), (11, "CNY"));
    let sent = choose(&mut panel, "other", "JPY");
    assert!(sent.pictures.contains(&CHART.0));
    let tree = sent.tree.unwrap();
    assert_eq!(said(&tree, "answer"), "100 美元 = 16,182 日元");
    assert_eq!(codes(&tree), (all, "JPY".into()));

    // With one answer there is nothing to choose from.
    let tree = typed(&mut panel, "100 usd jpy");
    assert!(tree.find("other").is_none() && line(&tree).0);
    panel.close();
    panel.open(None);
    let tree = look().tree.unwrap();
    assert!(line(&tree).0, "the next time, too");
    let tree = click(&mut panel, "large");
    assert!(!line(&tree).0 && !titles(&tree).is_empty());
    assert!(!panel.folder.0.chosen().unwrap().large);
}

#[test]
fn a_press_on_the_large_line_tells_of_that_day() {
    let mut panel = ready(&Fake::default());
    typed(&mut panel, "100 usd");
    let tree = act(&mut panel, "large").tree.unwrap();
    let (whole, spots) = (said(&tree, "trend"), line(&tree).1.to_vec());
    assert_eq!(spots.len(), 30, "one for each day");
    let press = |panel: &mut Panel, spot: &str| {
        let (id, spot) = ("chart".into(), spot.into());
        panel.event(Event::SpotClicked { id, spot });
        look()
    };
    let sent = press(&mut panel, &spots[29].id);
    assert_eq!(sent.pictures, [CHART.0], "it is marked");
    let day = said(&sent.tree.unwrap(), "trend");
    assert!(day.ends_with("1 美元 = 6.6973 人民币"), "{day}");
    let first = said(&press(&mut panel, &spots[0].id).tree.unwrap(), "trend");
    assert!(first != day && first != whole);
    // The same one again lets go of it, and so does another line.
    let tree = press(&mut panel, &spots[0].id).tree.unwrap();
    assert_eq!(said(&tree, "trend"), whole);
    press(&mut panel, &spots[3].id);
    choose(&mut panel, "other", "JPY");
    assert_eq!(panel.marked, None);
    press(&mut panel, "no number");
    press(&mut panel, "4000");
    assert_eq!(panel.marked, None);
}

#[test]
fn the_most_in_common_use_have_room_beside_the_large_line() {
    let mut panel = ready(&Fake::default());
    for money in all() {
        choose(&mut panel, "more", money.code);
    }
    act(&mut panel, "large");
    let codes: Vec<&str> = CURRENCIES[..30].iter().map(|c| c.code).collect();
    let tree = typed(&mut panel, &format!("100 usd {}", codes.join(" ")));
    assert!(height(&tree) <= ROOM, "{}", height(&tree));
}

/// More than a day's strip each, of the 90 days.
#[test]
fn many_days_have_as_many_strips_as_a_picture_may() {
    let all = days(90);
    assert_eq!(all.len(), MAX_SPOTS);
    let at: Vec<usize> = all.iter().map(|s| s.id.parse().unwrap()).collect();
    assert!(at.windows(2).all(|w| w[0] < w[1]));
    assert_eq!((at[0], at[31]), (0, 89));
    assert_eq!(days(168).last().unwrap().id, "167");
    assert!(days(0).is_empty());
}

#[test]
#[ignore = "writes the panels of the store's pictures: tools/shots.ps1"]
fn store_shots() {
    let Some(mut shots) = ft_plugin_run::shots::Shots::of("currency") else {
        return;
    };
    let mut panel = new(&Fake::default());
    panel.desktop = Box::new(Shown);
    panel.open(None);
    let mut shoot = |panel: &mut Panel, name: &str, text: &str| {
        // Each has all its pictures.
        let mut all = Vec::new();
        loop {
            let sent = sent();
            if sent.is_empty() {
                break;
            }
            for (message, payload) in sent {
                if let FromPlugin::Http { request, url, .. } = &message {
                    let body = match url.as_str() {
                        url if url.contains("coingecko") => uneven(prices()),
                        url if url.contains("from=") => past(),
                        _ => rates(),
                    };
                    panel.answered(*request, &OK, &body);
                }
                all.push((message, payload));
            }
        }
        shots.take(all);
        shots.save(name, text);
    };
    shoot(&mut panel, "today", "");
    for (name, text) in [("amount", "100 usd"), ("coins", "0.5 btc")] {
        panel.typed(text);
        shoot(&mut panel, name, text);
    }
    let act = |panel: &mut Panel, action: &str| {
        let (id, action) = ("actions".into(), action.into());
        panel.event(Event::Acted { id, action });
    };
    panel.typed("100 usd");
    act(&mut panel, "large");
    let (id, spot) = ("chart".into(), "20".into());
    panel.event(Event::SpotClicked { id, spot });
    shoot(&mut panel, "trend", "100 usd");
    act(&mut panel, "large");
    panel.typed("");
    act(&mut panel, "sort");
    shoot(&mut panel, "common", "");
}

/// Not all of them went up as much.
fn uneven(prices: Vec<u8>) -> Vec<u8> {
    let mut all: Value = serde_json::from_slice(&prices).unwrap();
    let changes = [1.84, -0.62, 0.02, 0.47, 3.15, -1.28];
    let coins = all.as_array_mut().unwrap().iter_mut();
    for (coin, change) in coins.zip(changes.into_iter().cycle()) {
        coin["price_change_percentage_24h"] = change.into();
    }
    all.to_string().into_bytes()
}

/// The time in the store's pictures.
struct Shown;

impl Desktop for Shown {
    fn copy(&self, _: &str) -> bool {
        true
    }

    fn now(&self) -> i64 {
        1_798_160_460
    }

    fn currency(&self) -> Option<String> {
        None
    }

    fn clock(&self, _: i64) -> String {
        "09:01".into()
    }
}

#[test]
fn all_of_it_is_in_english_too() {
    fn english(tree: &Tree) {
        let all = format!("{tree:?}");
        assert!(!lang::has_chinese(&all), "{all}");
    }
    lang::with(lang::Lang::En, || {
        let fake = Fake {
            region: Some("CNY"),
            ..Fake::default()
        };
        let mut panel = new(&fake);
        panel.open(None);
        english(&look().tree.unwrap());
        let mut panel = ready(&fake);
        let tree = typed(&mut panel, "100 usd");
        assert_eq!(
            said(&tree, "answer"),
            "100 US Dollars = 669.73 Chinese Yuan"
        );
        assert!(said(&tree, "rate").starts_with("1 US Dollar = 6.6973 Chinese Yuan · "));
        // There is less room in a row.
        let one = typed(&mut panel, "1 usd");
        let yen = others(&one).into_iter().find(|r| r.right == "JPY").unwrap();
        assert_eq!(yen.subtitle, "1 JPY = 0.0061797 USD");
        english(&tree);
        for text in ["", "20 jp", "1,5", "香", "0.5 bitcoin", "1 euro to yen"] {
            let tree = typed(&mut panel, text);
            // What was typed is said again as it is.
            if text != "香" {
                english(&tree);
            }
        }
        english(&click(&mut panel, "large"));
        english(&click(&mut panel, "turn"));
        typed(&mut panel, "7 thb");
        let sent = act(&mut panel, "add");
        assert_eq!(sent.notices, ["Added Thai Baht to Favorites"]);
        let sent = act(&mut panel, "copy");
        assert!(sent.notices[0].starts_with("Copied ") && !lang::has_chinese(&sent.notices[0]));
        english(&act(&mut panel, "sort").tree.unwrap());
    });
    // The language changed while it was open.
    let mut panel = ready(&Fake::default());
    lang::with(lang::Lang::En, || {
        panel.language();
        english(&look().tree.unwrap());
    });
}

#[test]
fn who_has_dollars_begins_with_them_in_english() {
    let fake = Fake {
        region: Some("USD"),
        ..Fake::default()
    };
    let mut panel = ready(&fake);
    let answer = said(&typed(&mut panel, "100"), "answer");
    assert!(answer.ends_with(" 美元"), "{answer}");
    lang::with(lang::Lang::En, || {
        let mut panel = ready(&fake);
        let mut answer = |text: &str| said(&typed(&mut panel, text), "answer");
        assert_eq!(answer("100"), "100 US Dollars = 93.56 Euros");
        assert!(answer("100 eur").ends_with(" US Dollars"));
        assert_eq!(panel.folder.0.chosen(), None, "nothing was chosen yet");

        // One that is put first takes the place of them, here as well.
        typed(&mut panel, "100");
        let turned = click(&mut panel, "turn");
        assert!(said(&turned, "answer").starts_with("100 Euros = "));
        press(&mut panel, "GBP", "first");
        let answer = said(&typed(&mut panel, "100"), "answer");
        assert!(answer.starts_with("100 US Dollars = ") && answer.ends_with(" British Pounds"));
        assert_eq!(kept(&panel)[..3], ["GBP", "USD", "EUR"]);
    });
}
