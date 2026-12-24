use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::*;
use crate::rates::tests::body;
use ft_plugin_guest::{sent, Host};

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
        1_000_000 + self.now.get()
    }

    fn currency(&self) -> Option<String> {
        self.region.map(Into::into)
    }
}

const DAY: &str = "2026-12-24";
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
                TextStyle::Hint => 17.0,
            },
            Kind::Icon { .. } => 24.0,
            Kind::Button { .. } | Kind::Choice { .. } | Kind::Select { .. } => 28.0,
            Kind::List { rows } => rows.len().clamp(1, 6) as f32 * 44.0 + 2.0,
            Kind::Picture { .. } => 160.0 + 17.0,
            Kind::Progress { .. } => 6.0,
            Kind::Actions { .. } => 0.0,
            other => panic!("{other:?}"),
        }
    }
    24.0 + of(&tree.root) + tree.actions().map_or(0.0, |_| 44.0)
}
/// The most the host gives a panel before it scrolls.
const ROOM: f32 = 352.0;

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

fn titles(tree: &Tree) -> Vec<&str> {
    rows(tree, "others")
        .iter()
        .map(|r| r.title.as_str())
        .collect()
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

fn new(fake: &Fake) -> Panel {
    Panel::new(Host::default().remote(), Box::new(fake.clone()))
}

/// One with today's rates.
fn ready(fake: &Fake) -> Panel {
    let mut panel = new(fake);
    panel.open(None, true);
    let (request, _) = look().asked.remove(0);
    panel.answered(request, &OK, &rates());
    panel
}

fn typed(panel: &mut Panel, text: &str) -> Tree {
    panel.typed(text);
    look().tree.expect("a tree")
}

#[test]
fn the_answer_comes_first_and_enter_copies_it() {
    let fake = Fake::default();
    let mut panel = ready(&fake);
    look();
    let tree = typed(&mut panel, "100 usd");
    assert_eq!(said(&tree, "answer"), "100 美元 = 669.73 人民币");
    assert_eq!(
        said(&tree, "rate"),
        "1 美元 = 6.6973 人民币 · 2026-12-24 参考汇率，银行和刷卡的价格会不同"
    );
    assert_eq!(
        titles(&tree),
        [
            "93.56 欧元",
            "16,182 日元",
            "784.19 港币",
            "78.26 英镑",
            "3,308.80 新台币"
        ]
    );
    assert_eq!(rows(&tree, "others")[0].subtitle, "1 美元 = 0.93563 欧元");
    assert_eq!(
        labels(&tree),
        [
            "复制 669.73",
            "对调两种货币",
            "看走势",
            "调整常用货币",
            "更新汇率"
        ]
    );
    assert!(height(&tree) <= ROOM, "{}", height(&tree));
    assert_eq!(act(&mut panel, "copy").notices, ["已复制 669.73（人民币）"]);

    panel.event(Event::RowClicked {
        list: "others".into(),
        row: "TWD".into(),
    });
    assert_eq!(look().notices, ["已复制 3308.80（新台币）"]);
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
    let mut panel = ready(&Fake::default());
    let tree = look().tree.unwrap();
    assert_eq!(said(&tree, "answer"), "1 美元 = 6.6973 人民币");
    assert_eq!(
        said(&tree, "rate"),
        format!("1 人民币 = 0.14931 美元 · {TRY} · 2026-12-24 参考汇率")
    );
    assert!(height(&tree) <= ROOM, "{}", height(&tree));
    assert_eq!(titles(&tree)[0], "1 欧元 = 7.1581 人民币");
    let tree = typed(&mut panel, "1 usd");
    let rate = said(&tree, "rate");
    assert!(
        rate.starts_with("1 人民币 = 0.14931 美元 · "),
        "the other way round: {rate}"
    );

    let tree = typed(&mut panel, "100");
    assert_eq!(said(&tree, "answer"), "100 美元 = 669.73 人民币");
    assert_eq!(
        titles(&tree)[..2],
        ["100 欧元 = 715.81 人民币", "100 日元 = 4.14 人民币"]
    );
    assert_eq!(rows(&tree, "others")[1].right, "JPY");

    let tree = typed(&mut panel, "100 人民币");
    assert_eq!(said(&tree, "answer"), "100 人民币 = 14.93 美元");
    let tree = typed(&mut panel, "10000 usd jpy");
    assert_eq!(said(&tree, "answer"), "10,000 美元 = 1,618,200 日元");
    assert!(titles(&tree).is_empty(), "what was asked, and no more");
    let tree = typed(&mut panel, "100 usd eur gbp");
    assert_eq!(titles(&tree), ["78.26 英镑"]);
    let tree = typed(&mut panel, "100 usd usd");
    assert_eq!(said(&tree, "answer"), "100 美元 = 669.73 人民币");
    let tree = typed(&mut panel, "100 u");
    assert_eq!(said(&tree, "answer"), "100 美元 = 669.73 人民币");
    assert!(titles(&tree)[0].ends_with(" 人民币"));
}

#[test]
fn what_is_unclear_is_named_and_nothing_is_copied() {
    let fake = Fake::default();
    let mut panel = ready(&fake);
    look();
    let tree = typed(&mut panel, "100 香蕉");
    assert_eq!(said(&tree, "answer"), "看不懂「香蕉」");
    assert_eq!(said(&tree, "examples"), EXAMPLES);
    assert!(tree.actions().is_none(), "nothing for Enter to do");
    assert!(act(&mut panel, "copy").notices.is_empty());
    assert!(fake.copied.borrow().is_empty());
    typed(&mut panel, &"9".repeat(5000)).check().unwrap();
}

#[test]
fn an_unfinished_amount_is_not_copied() {
    let fake = Fake::default();
    let mut panel = ready(&fake);
    look();
    let tree = typed(&mut panel, "$1,5");
    assert_eq!(said(&tree, "rate"), UNFINISHED);
    let (_, actions) = tree.actions().unwrap();
    assert!(
        actions[0].id == "copy" && !actions[0].enabled,
        "Enter does nothing"
    );
    assert!(act(&mut panel, "copy").notices.is_empty());
    let (list, row) = ("others".into(), rows(&tree, "others")[0].id.clone());
    panel.event(Event::RowClicked { list, row });
    assert!(look().notices.is_empty() && fake.copied.borrow().is_empty());
    let tree = typed(&mut panel, "$1,500");
    assert!(tree.actions().unwrap().1[0].enabled);
}

#[test]
fn the_day_of_the_answer_is_told_from_the_days_of_the_rows() {
    let mut panel = new(&Fake::default());
    panel.open(None, true);
    let mut all: serde_json::Value = serde_json::from_slice(&rates()).unwrap();
    for rate in all.as_array_mut().unwrap() {
        match rate["quote"].as_str().unwrap() {
            "JPY" => rate["date"] = "2026-12-23".into(),
            "THB" => rate["date"] = "2026-12-20".into(),
            _ => {}
        }
    }
    let asked = look().asked[0].0;
    panel.answered(asked, &OK, all.to_string().as_bytes());
    look();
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

#[test]
fn without_a_rate_of_the_own_currency_there_is_a_way_on() {
    let mut panel = new(&Fake::default());
    panel.open(None, true);
    let mut all: serde_json::Value = serde_json::from_slice(&rates()).unwrap();
    all.as_array_mut().unwrap().retain(|r| r["quote"] != "CNY");
    let asked = look().asked[0].0;
    panel.answered(asked, &OK, all.to_string().as_bytes());
    let tree = look().tree.unwrap();
    assert_eq!(said(&tree, "answer"), "没有这种货币的汇率");
    assert_eq!(labels(&tree), ["更新汇率", "调整常用货币"]);
    let tree = act(&mut panel, "sort").tree.unwrap();
    assert_eq!(rows(&tree, "common")[0].id, "CNY");
}

#[test]
fn the_first_currency_is_the_regions_until_another_is_put_there() {
    let fake = Fake {
        region: Some("THB"),
        ..Fake::default()
    };
    let mut panel = ready(&fake);
    look();
    assert_eq!(
        said(&typed(&mut panel, "1000 usd"), "answer"),
        "1,000 美元 = 34,040.00 泰铢"
    );
    let tree = act(&mut panel, "sort").tree.unwrap();
    assert_eq!(rows(&tree, "common").len(), 8);
    assert_eq!(rows(&tree, "common")[0].subtitle, "THB · 默认换成这个");
    assert_eq!(rows(&tree, "common")[0].buttons.len(), 1);
    let sent = press(&mut panel, "TWD", "first");
    assert_eq!(
        rows(&sent.tree.unwrap(), "common")[1].id,
        "THB",
        "the others keep their order"
    );
    for code in ["THB", "CNY", "USD", "EUR", "JPY", "HKD"] {
        press(&mut panel, code, "remove");
    }
    let tree = panel.sorted();
    assert!(rows(&tree, "common")
        .iter()
        .all(|r| r.buttons.iter().all(|b| b.id != "remove")));
    assert!(
        press(&mut panel, "GBP", "remove").saved.is_empty(),
        "two stay"
    );
    let sent = act(&mut panel, "done");
    assert_eq!(
        said(&sent.tree.unwrap(), "answer"),
        "1,000 美元 = 33,088.00 新台币"
    );

    // One that is typed is added, and all of it is there the next time.
    assert_eq!(
        labels(&typed(&mut panel, "5 泰铢"))[3],
        "把泰铢加入常用货币"
    );
    let sent = act(&mut panel, "add");
    assert_eq!(sent.notices, ["泰铢已加入常用货币"]);
    let mut next = new(&fake);
    next.open(Some(&sent.saved[0]), true);
    assert!(look().asked.is_empty(), "the rates are kept, too");
    let codes: Vec<&str> = next.common.iter().map(|c| c.code).collect();
    assert_eq!(codes, ["TWD", "GBP", "THB"]);

    let mut none = new(&Fake {
        region: Some("???"),
        ..Fake::default()
    });
    for kept in [
        &b"no json"[..],
        br#"{"common":["USD"]}"#,
        br#"{"common":["USD","USD"]}"#,
    ] {
        none.open(Some(kept), true);
        assert_eq!(none.common[0].code, "CNY");
    }
}

#[test]
fn rates_are_fetched_when_old_and_from_the_next_source_when_one_fails() {
    let fake = Fake::default();
    let mut panel = new(&fake);
    panel.open(None, true);
    let first = look();
    assert_eq!(said(&first.tree.unwrap(), "state"), "正在取得汇率…");
    assert_eq!(first.asked[0].1, Source::Frankfurter.url());
    panel.typed("100 usd");
    assert!(look().asked.is_empty(), "one at a time");
    panel.answered(first.asked[0].0, &HttpOutcome::Unreachable, &[]);
    let second = look();
    assert_eq!(second.asked[0].1, Source::CurrencyApi.url());
    panel.answered(first.asked[0].0, &OK, &rates());
    assert!(panel.rates.is_none(), "an answer to what is asked no more");
    panel.answered(second.asked[0].0, &OK, b"<html>");
    let tree = look().tree.unwrap();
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
    assert_eq!(sent.saved.len(), 1);
    panel.close();
    panel.typed("nobody sees it");
    assert!(look().tree.is_none());

    // Closed and opened again.
    fake.now.set(OLD - 1);
    panel.open(Some(&sent.saved[0]), true);
    assert!(look().asked.is_empty());
    fake.now.set(OLD);
    panel.open(Some(&sent.saved[0]), true);
    let mut sent = look();
    let state = said(&sent.tree.unwrap(), "rate");
    assert!(state.ends_with(" · 正在更新，先用 2026-12-24 的参考汇率"));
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
    assert_eq!(panel.rates.as_ref().unwrap().newest(), DAY);
    fake.now.set(-5);
    panel.open(None, false);
    let mut sent = look();
    panel.answered(sent.asked.remove(0).0, &OK, &rates());
    assert!(look().saved.is_empty(), "the host keeps nothing");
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

#[test]
fn it_is_turned_round_until_something_else_is_typed() {
    let mut panel = ready(&Fake::default());
    typed(&mut panel, "100 usd");
    let tree = click(&mut panel, "turn");
    assert_eq!(said(&tree, "answer"), "100 人民币 = 14.93 美元");
    let codes = |tree: &Tree| -> Vec<String> {
        rows(tree, "others").iter().map(|r| r.id.clone()).collect()
    };
    assert_eq!(codes(&tree), ["EUR", "JPY", "HKD", "GBP", "TWD"]);
    let tree = act(&mut panel, "turn").tree.unwrap();
    assert_eq!(said(&tree, "answer"), "100 美元 = 669.73 人民币");
    click(&mut panel, "turn");
    let tree = typed(&mut panel, "200 usd");
    assert_eq!(said(&tree, "answer"), "200 美元 = 1,339.46 人民币");

    typed(&mut panel, "100");
    let tree = click(&mut panel, "turn");
    assert_eq!(said(&tree, "answer"), "100 人民币 = 14.93 美元");
    assert_eq!(titles(&tree)[1], "2,416 日元");
    typed(&mut panel, "100 usd jpy");
    let tree = click(&mut panel, "turn");
    assert_eq!(said(&tree, "answer"), "100 日元 = 0.618 美元");
}

#[test]
fn one_answer_alone_has_the_rates_of_the_past() {
    let fake = Fake::default();
    let mut panel = ready(&fake);
    typed(&mut panel, "100 usd");
    look();
    panel.typed("100 usd jpy");
    let mut sent = look();
    let tree = sent.tree.unwrap();
    assert_eq!(said(&tree, "trend"), "正在取得走势…");
    let (request, url) = sent.asked.remove(0);
    assert!(!url.contains("JPY"), "it is told to nobody: {url}");
    panel.answered(request, &OK, &past());
    let sent = look();
    assert_eq!(
        (sent.pictures.as_slice(), sent.saved.len()),
        (&[CHART.0][..], 1)
    );
    let tree = sent.tree.unwrap();
    assert!(
        said(&tree, "trend").contains(" · 最低 "),
        "{}",
        said(&tree, "trend")
    );
    match tree.find("chart").map(|n| &n.kind) {
        Some(Kind::Picture { caption, .. }) => {
            assert!(caption.starts_with("2026-11-25 到 2026-12-24 · 每日参考汇率 · "));
        }
        other => panic!("{other:?}"),
    }
    assert!(height(&tree) <= ROOM, "{}", height(&tree));
    panel.typed("200 usd jpy");
    let sent = look();
    assert!(
        sent.pictures.is_empty() && sent.asked.is_empty(),
        "the same line"
    );

    // The first of a list, and back to it.
    let tree = typed(&mut panel, "100 usd");
    let all = rows(&tree, "others");
    assert!(all.iter().all(|r| r.buttons.is_empty()), "a row is to copy");
    panel.event(Event::Clicked { id: "trend".into() });
    let sent = look();
    assert_eq!(sent.pictures, [CHART.0]);
    let tree = sent.tree.unwrap();
    assert_eq!(said(&tree, "answer"), "100 美元 = 669.73 人民币");
    assert!(titles(&tree).is_empty());
    let tree = click(&mut panel, "turn");
    assert_eq!(said(&tree, "answer"), "100 人民币 = 14.93 美元");
    assert!(tree.find("chart").is_some() && height(&tree) <= ROOM);
    let tree = act(&mut panel, "back").tree.unwrap();
    assert_eq!(titles(&tree).len(), 5);
    let tree = act(&mut panel, "trend").tree.unwrap();
    assert_eq!(said(&tree, "answer"), "100 美元 = 669.73 人民币");
    typed(&mut panel, "");
    let tree = click(&mut panel, "trend");
    assert!(!said(&tree, "rate").contains(TRY), "it was understood");

    // Another span is fetched when it is chosen, and asked for once when there is no answer.
    let mut sent = choose(&mut panel, "span", "year");
    let (request, url) = sent.asked.remove(0);
    assert!(url.ends_with("&group=week"));
    panel.answered(request, &HttpOutcome::Unreachable, &[]);
    let sent = look();
    assert!(sent.asked.is_empty());
    let tree = sent.tree.unwrap();
    assert_eq!(said(&tree, "trend"), "没能取得走势，按 Ctrl+R 再试");
    assert_eq!(act(&mut panel, "fetch").asked.len(), 2);

    let kept = choose(&mut panel, "span", "month").saved.remove(0);
    let mut next = new(&fake);
    next.open(Some(&kept), true);
    next.typed("100 usd jpy");
    let sent = look();
    assert!(sent.asked.is_empty() && sent.tree.unwrap().find("chart").is_some());
    let tree = typed(&mut next, "100 usd thb");
    assert_eq!(said(&tree, "trend"), "这两种货币没有过去的汇率");
}

/// Today's rates without these.
fn rates_without(codes: &[&str]) -> Vec<u8> {
    let mut all: Value = serde_json::from_slice(&rates()).unwrap();
    let there = |r: &Value| !codes.contains(&r["quote"].as_str().unwrap());
    all.as_array_mut().unwrap().retain(there);
    all.to_string().into_bytes()
}

#[test]
fn a_currency_without_a_rate_is_not_turned_to_and_not_stayed_at() {
    let mut panel = new(&Fake::default());
    panel.open(None, true);
    let request = look().asked.remove(0).0;
    panel.answered(request, &OK, &rates_without(&["THB"]));
    let tree = typed(&mut panel, "100 usd thb jpy");
    assert_eq!(said(&tree, "answer"), "100 美元 = 16,182 日元");
    let tree = click(&mut panel, "turn");
    assert_eq!(said(&tree, "answer"), "100 日元 = 0.618 美元");

    typed(&mut panel, "100 usd");
    click(&mut panel, "trend");
    let (request, _) = act(&mut panel, "fetch").asked.remove(0);
    panel.answered(request, &OK, &rates_without(&["CNY"]));
    let tree = look().tree.unwrap();
    assert_eq!(said(&tree, "answer"), "100 美元 = 93.56 欧元");
    assert_eq!(titles(&tree).len(), 4, "the list again");
}

#[test]
fn what_was_kept_for_long_is_not_of_the_last_days() {
    let fake = Fake::default();
    let mut panel = ready(&fake);
    look();
    panel.typed("100 usd jpy");
    let request = look().asked.remove(0).0;
    panel.answered(request, &OK, &past());
    let kept = look().saved.remove(0);

    // Three weeks later there are rates of today, and none of the days since.
    fake.now.set(21 * 24 * 3600);
    panel.open(Some(&kept), true);
    let request = look().asked.remove(0).0;
    let today = String::from_utf8(rates()).unwrap();
    let today = today.replace(DAY, "2027-01-14");
    panel.answered(request, &OK, today.as_bytes());
    look();
    panel.typed("100 usd jpy");
    let request = look().asked.remove(0).0;
    panel.answered(request, &HttpOutcome::Unreachable, &[]);
    let tree = typed(&mut panel, "200 usd jpy");
    match tree.find("chart").map(|n| &n.kind) {
        Some(Kind::Picture { caption, .. }) => {
            assert!(
                caption.starts_with("2026-12-15 到 2027-01-14 · "),
                "{caption}"
            );
        }
        other => panic!("{other:?}"),
    }

    // And three months later.
    let later = today.replace("2027-01-14", "2027-03-14");
    let (request, _) = act(&mut panel, "fetch").asked.remove(0);
    panel.answered(request, &OK, later.as_bytes());
    let request = panel.asked_past.expect("it asks again").0;
    panel.answered(request, &HttpOutcome::Unreachable, &[]);
    let tree = look().tree.unwrap();
    assert_eq!(said(&tree, "trend"), "没能取得走势，按 Ctrl+R 再试");
    assert!(tree.find("chart").is_none());
}

#[test]
fn a_span_that_failed_is_not_the_one_looked_at_by_now() {
    let mut panel = ready(&Fake::default());
    look();
    panel.typed("100 usd jpy");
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
fn where_a_rate_stands_is_said_and_no_more() {
    let says = |rates: &[f64]| standing(rates, rates.iter().sum::<f64>() / rates.len() as f64);
    assert_eq!(
        says(&[1.0, 1.0, 1.3]),
        "接近最高，比平均高 18.2% · 最低 1，最高 1.3"
    );
    assert_eq!(
        says(&[2.0, 2.0, 1.0]),
        "接近最低，比平均低 40.0% · 最低 1，最高 2"
    );
    assert_eq!(says(&[1.0, 3.0, 2.0]), "和平均差不多 · 最低 1，最高 3");
    assert_eq!(says(&[7.8, 7.801, 7.8]), "几乎没变 · 最低 7.8，最高 7.801");
    assert_eq!(says(&[5.0, 5.0]), "几乎没变 · 最低 5，最高 5");
}

#[test]
fn every_row_has_a_flag_and_the_host_gets_no_more_pictures_than_it_takes() {
    let mut panel = new(&Fake::default());
    panel.open(None, true);
    let request = look().asked.remove(0).0;
    panel.answered(request, &OK, &rates());
    let sent = look();
    assert_eq!(sent.pictures.len(), 7, "each once");
    let tree = sent.tree.unwrap();
    assert!(tree.find("from").is_some() && tree.find("to").is_some());
    assert!(rows(&tree, "others").iter().all(|r| r.icon.is_some()));
    assert!(act(&mut panel, "sort").pictures.is_empty());

    let mut places = std::collections::BTreeSet::new();
    for all in CURRENCIES.chunks(9) {
        let codes: Vec<&str> = all.iter().map(|c| c.code).collect();
        panel.typed(&format!("1 {}", codes.join(" ")));
        let sent = look();
        places.extend(sent.pictures);
        // What is in the place of each row is its own flag.
        for row in rows(&sent.tree.unwrap(), "others") {
            let Some(Picture::Sent { picture }) = row.icon else {
                panic!("{row:?}");
            };
            assert_eq!(panel.flags[picture.0 as usize].code, row.id);
        }
    }
    assert!(
        places.iter().all(|p| *p < FLAG_PLACES as u32),
        "taken in turns"
    );
    // Each of them is counted once, though one is in every pair.
    panel.close();
    panel.open(None, true);
    look();
    let many: Vec<&str> = CURRENCIES[..45].iter().map(|c| c.code).collect();
    panel.typed(&many.join(" "));
    let tree = look().tree.unwrap();
    tree.check().unwrap();
    assert_eq!(rows(&tree, "others").len(), 43);
    assert!(rows(&tree, "others").iter().all(|r| r.icon.is_some()));
    panel.close();
    panel.open(None, true);
    assert!(panel.flags.len() <= 8, "the host has none of them any more");
}

#[test]
fn a_currency_is_added_where_the_others_are() {
    let mut panel = ready(&Fake::default());
    look();
    let tree = act(&mut panel, "sort").tree.unwrap();
    match tree.find("more").map(|n| &n.kind) {
        Some(Kind::Select { options, .. }) => {
            assert_eq!(options.len(), CURRENCIES.len() - 7);
            assert_eq!(options[0].label, "KRW 韩元");
        }
        other => panic!("{other:?}"),
    }
    let sent = choose(&mut panel, "more", "KRW");
    assert_eq!(sent.notices, ["韩元已加入常用货币"]);
    assert_eq!(sent.saved.len(), 1);
    assert_eq!(rows(&sent.tree.unwrap(), "common")[7].id, "KRW");
    assert!(choose(&mut panel, "more", "KRW").saved.is_empty());
    for money in &CURRENCIES {
        choose(&mut panel, "more", money.code);
    }
    assert_eq!(panel.common.len(), MAX_COMMON);
    panel.sorted().check().unwrap();
}

#[test]
#[ignore = "writes the panels of the store's pictures: tools/shots.ps1"]
fn store_shots() {
    let Some(mut shots) = ft_plugin_run::shots::Shots::of("currency") else {
        return;
    };
    let mut panel = ready(&Fake::default());
    let mut shoot = |name: &str, text: &str| {
        shots.take(sent());
        shots.save(name, text);
    };
    for (name, text) in [("amount", "100 usd"), ("today", "")] {
        panel.typed(text);
        shoot(name, text);
    }
    panel.typed("5万日元换人民币");
    let (request, _) = panel.asked_past.expect("it asks for the past");
    panel.answered(RequestId(request.0), &OK, &past());
    shoot("trend", "5万日元换人民币");
    panel.typed("");
    panel.event(Event::Acted {
        id: "actions".into(),
        action: "sort".into(),
    });
    shoot("common", "");
}
