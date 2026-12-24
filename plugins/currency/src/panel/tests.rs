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
            other => panic!("{other:?}"),
        }
    }
    all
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
    assert_eq!(said(&tree, "rate"), "1 美元 = 6.6973 人民币");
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
        said(&tree, "state"),
        "2026-12-24 参考汇率 · Frankfurter · 银行和刷卡的价格会不同"
    );
    assert_eq!(labels(&tree), ["复制 669.73", "调整常用货币", "更新汇率"]);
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
        "1 人民币 = 0.14931 美元",
        "the other way round"
    );
    assert_eq!(titles(&tree)[0], "1 欧元 = 7.1581 人民币");
    assert_eq!(said(&tree, "examples"), EXAMPLES);

    let tree = typed(&mut panel, "100");
    assert_eq!(said(&tree, "answer"), "100 美元 = 669.73 人民币");
    assert_eq!(
        titles(&tree)[..2],
        ["100 欧元 = 715.81 人民币", "100 日元 = 4.14 人民币"]
    );
    assert_eq!(rows(&tree, "others")[1].right, "JPY");
    assert_eq!(said(&tree, "examples"), "");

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
        let state = said(&typed(&mut panel, text), "state");
        state.split(" 参考汇率").next().unwrap().to_string()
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
        labels(&typed(&mut panel, "5 泰铢"))[1],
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
    let state = said(&sent.tree.unwrap(), "state");
    assert_eq!(state, "正在更新，先用 2026-12-24 的参考汇率");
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

#[test]
#[ignore = "writes the panels of the store's pictures: tools/shots.ps1"]
fn store_shots() {
    let Some(mut shots) = ft_plugin_run::shots::Shots::of("currency") else {
        return;
    };
    let mut panel = ready(&Fake::default());
    for (name, text) in [("amount", "100 usd"), ("today", "")] {
        panel.typed(text);
        shots.take(sent());
        shots.save(name, text);
    }
    panel.typed("");
    panel.event(Event::Acted {
        id: "actions".into(),
        action: "sort".into(),
    });
    shots.take(sent());
    shots.save("common", "");
}
