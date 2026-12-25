//! A person at a window that is not on the screen.

use std::cell::Cell;
use std::time::Duration;

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::board::{Board, Tools};
use super::*;
use crate::history::Span;
use crate::kept::tests::Temporary;
use crate::kept::Chosen;
use crate::market::tests::body as coins;
use crate::money::by_code;
use crate::rates::tests::body as rates;

const NOW: i64 = 1_798_160_460;

/// The computer the window is on.
#[derive(Clone)]
struct Fake {
    now: Rc<Cell<i64>>,
    /// The addresses that were asked, and whether there is an answer.
    asked: Arc<Mutex<Vec<String>>>,
    online: Arc<Mutex<bool>>,
    summoned: Rc<Cell<u32>>,
    summons: Rc<Cell<bool>>,
    stale: Rc<Cell<bool>>,
}

impl Fake {
    fn new() -> Fake {
        Fake {
            now: Rc::new(Cell::new(NOW)),
            asked: Default::default(),
            online: Arc::new(Mutex::new(true)),
            summoned: Default::default(),
            summons: Rc::new(Cell::new(true)),
            stale: Default::default(),
        }
    }

    fn tools(&self) -> Tools {
        let (asked, online) = (self.asked.clone(), self.online.clone());
        let (now, summoned) = (self.now.clone(), self.summoned.clone());
        let (summons, stale) = (self.summons.clone(), self.stale.clone());
        Tools {
            get: Arc::new(move |url| {
                asked.lock().unwrap().push(url.into());
                online.lock().unwrap().then(|| answer(url))
            }),
            now: Rc::new(move || now.get()),
            clock: Rc::new(|_| "09:01".into()),
            summon: Rc::new(move || {
                summoned.set(summoned.get() + 1);
                summons.get()
            }),
            stale: Rc::new(move || stale.get()),
        }
    }

    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.asked.lock().unwrap())
    }

    fn open<'a>(
        &self,
        folder: &Temporary,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Board>, &'a mut VisualTestContext) {
        let (tools, folder) = (self.tools(), folder.0.clone());
        let (board, cx) =
            cx.add_window_view(|window, cx| Board::new(folder, None, tools, window, cx));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (board, cx)
    }
}

fn answer(url: &str) -> Vec<u8> {
    if url.contains("coingecko") {
        return coins(&[("BTC", 50_000.0), ("ETH", 2_000.0)]);
    }
    if !url.contains("from=") {
        return rates(&[("CNY", 6.6973), ("JPY", 161.82)], "2026-12-24");
    }
    let days = (1..=24).flat_map(|day| {
        [("CNY", 6.5 + f64::from(day) * 0.01), ("JPY", 160.0)].map(|(code, rate)| {
            serde_json::json!({
                "date": format!("2026-12-{day:02}"), "base": "USD", "quote": code, "rate": rate,
            })
        })
    });
    serde_json::Value::from(days.collect::<Vec<_>>())
        .to_string()
        .into_bytes()
}

fn answered(board: &Entity<Board>, cx: &mut VisualTestContext) -> String {
    board.update(cx, |b, _| match &b.wrong {
        Some(wrong) => wrong.clone(),
        None => b.pair().map_or(String::new(), |p| p.sentence()),
    })
}

fn boxed(board: &Entity<Board>, cx: &mut VisualTestContext) -> String {
    board.update(cx, |b, cx| b.amount.read(cx).text().to_owned())
}

/// Types over what is in the box.
fn write(text: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(text);
    cx.run_until_parked();
}

fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|c| c.text())
}

#[gpui::test]
fn it_answers_as_the_panel_does(cx: &mut TestAppContext) {
    let (fake, folder) = (Fake::new(), Temporary::new());
    let (board, cx) = fake.open(&folder, cx);
    assert_eq!(answered(&board, cx), "100 美元 = 669.73 人民币");
    let asked = fake.asked();
    assert_eq!(asked.len(), 3, "each once: {asked:?}");
    write("1.5万日元", cx);
    assert_eq!(answered(&board, cx), "15,000 日元 = 620.81 人民币");
    assert_eq!(boxed(&board, cx), "1.5万日元", "it stays as it is typed");
    cx.simulate_keystrokes("enter");
    assert_eq!(clipboard(cx).as_deref(), Some("620.81"));
    write("0.5 btc usd", cx);
    assert_eq!(answered(&board, cx), "0.5 比特币 = 25,000.00 美元");
    write("20", cx);
    assert_eq!(answered(&board, cx), "20 比特币 = 1,000,000.00 美元");
    write("香蕉", cx);
    assert_eq!(answered(&board, cx), "看不懂「香蕉」");
    cx.simulate_keystrokes("enter");
    assert_eq!(
        clipboard(cx).as_deref(),
        Some("620.81"),
        "nothing is copied"
    );
    board.update(cx, |b, _| {
        assert_eq!(b.from.code, "BTC", "not the start of 香港")
    });
    write("20 香", cx);
    assert!(answered(&board, cx).starts_with("20 港币 = "));
    cx.simulate_keystrokes("backspace");
    assert_eq!(answered(&board, cx), "20 比特币 = 1,000,000.00 美元");
    write("1,5", cx);
    assert_eq!(answered(&board, cx), crate::panel::UNFINISHED);
    write("", cx);
    cx.simulate_keystrokes("backspace");
    assert_eq!(answered(&board, cx), "1 比特币 = 50,000 美元");
}

#[gpui::test]
fn the_list_and_the_keys_change_the_two(cx: &mut TestAppContext) {
    let (fake, folder) = (Fake::new(), Temporary::new());
    let (board, cx) = fake.open(&folder, cx);
    cx.simulate_keystrokes("down");
    assert_eq!(
        answered(&board, cx),
        "100 美元 = 1,000.00 欧元",
        "not itself"
    );
    cx.simulate_keystrokes("up up");
    assert_eq!(
        answered(&board, cx),
        "100 美元 = 10.00 瑞波币",
        "round the end"
    );
    cx.simulate_keystrokes("ctrl-s");
    assert_eq!(answered(&board, cx), "100 瑞波币 = 1,000.00 美元");
    write("5 日元", cx);
    let take = |board: &Entity<Board>, cx: &mut VisualTestContext, into, code| {
        board.update(cx, |b, cx| {
            b.into = into;
            b.take(by_code(code).unwrap(), cx);
        });
        cx.run_until_parked();
    };
    take(&board, cx, false, "ETH");
    assert_eq!(answered(&board, cx), "5 以太坊 = 10,000.00 美元");
    assert_eq!(boxed(&board, cx), "5", "it does not say something else");
    take(&board, cx, true, "ETH");
    assert_eq!(
        answered(&board, cx),
        "5 美元 = 0.0025 以太坊",
        "they change places"
    );
    cx.simulate_keystrokes("end ctrl-c");
    assert_eq!(clipboard(cx).as_deref(), Some("0.0025"));
}

#[gpui::test]
fn one_is_looked_for_and_added(cx: &mut TestAppContext) {
    let (fake, folder) = (Fake::new(), Temporary::new());
    let (board, cx) = fake.open(&folder, cx);
    cx.simulate_keystrokes("tab");
    cx.simulate_input("狗");
    let codes = |cx: &mut VisualTestContext| {
        board.update(cx, |b, cx| {
            let codes = b.listed(cx).into_iter().map(|m| m.code);
            codes.collect::<Vec<_>>()
        })
    };
    assert_eq!(codes(cx), ["DOGE"]);
    cx.simulate_keystrokes("enter");
    assert_eq!(answered(&board, cx), "100 美元 = 10.00 狗狗币");
    assert_eq!(codes(cx).len(), 12, "the list again");
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("新");
    let found = codes(cx);
    assert!(found[..3] == ["TWD", "SGD", "NZD"], "{found:?}");
    cx.simulate_input("xyz");
    assert!(codes(cx).is_empty());
    cx.simulate_keystrokes("enter escape");
    assert_eq!(codes(cx).len(), 12);
    write("7", cx);
    assert_eq!(boxed(&board, cx), "7", "the amount has the keys again");
}

#[gpui::test]
fn what_the_panel_left_is_asked(cx: &mut TestAppContext) {
    let (fake, folder) = (Fake::new(), Temporary::new());
    let (board, cx) = fake.open(&folder, cx);
    let told = |board: &Entity<Board>, cx: &mut VisualTestContext| {
        board.update_in(cx, |b, window, cx| b.take_ask(window, cx));
        cx.run_until_parked();
    };
    folder.0.put_ask("15000 JPY USD", false);
    told(&board, cx);
    assert_eq!(answered(&board, cx), "15,000 日元 = 92.70 美元");
    assert_eq!(boxed(&board, cx), "15000");
    folder.0.put_ask("", false);
    told(&board, cx);
    told(&board, cx);
    assert_eq!(
        answered(&board, cx),
        "15,000 日元 = 92.70 美元",
        "none is none"
    );

    // The panel changed what is in common use.
    let mut chosen = Chosen::new(None);
    chosen.put_first(by_code("JPY").unwrap());
    chosen.span = Span::Year;
    folder.0.keep_chosen(&chosen);
    told(&board, cx);
    board.update(cx, |b, _| assert_eq!(b.chosen, chosen));
}

#[gpui::test]
fn prices_come_again_while_it_is_open(cx: &mut TestAppContext) {
    let (fake, folder) = (Fake::new(), Temporary::new());
    let (board, cx) = fake.open(&folder, cx);
    fake.asked();
    let minute = |fake: &Fake, cx: &mut VisualTestContext| {
        fake.now.set(fake.now.get() + 60);
        cx.executor().advance_clock(Duration::from_secs(60));
        cx.run_until_parked();
        fake.asked().len()
    };
    assert_eq!(minute(&fake, cx), 1);
    // Without the network both sources are tried once a minute, and what there was stays.
    *fake.online.lock().unwrap() = false;
    assert_eq!(minute(&fake, cx), 2);
    write("1 btc usd", cx);
    assert_eq!(answered(&board, cx), "1 比特币 = 50,000 美元");
    assert!(fake.asked().is_empty(), "not at each letter");
    *fake.online.lock().unwrap() = true;
    assert_eq!(minute(&fake, cx), 1);

    // Nobody looks at it.
    cx.deactivate_window();
    let asked: usize = (0..20).map(|_| minute(&fake, cx)).sum();
    assert!((1..=2).contains(&asked), "{asked}");
    fake.stale.set(true);
    minute(&fake, cx);
    assert!(cx.windows().is_empty(), "its program is another one now");
}

#[gpui::test]
fn it_gives_way_to_the_panel(cx: &mut TestAppContext) {
    let (fake, folder) = (Fake::new(), Temporary::new());
    let mut chosen = Chosen::new(None);
    chosen.window = true;
    folder.0.keep_chosen(&chosen);
    let (board, cx) = fake.open(&folder, cx);
    fake.summons.set(false);
    cx.simulate_keystrokes("ctrl-o");
    assert!(!folder.0.chosen().unwrap().window);
    board.update(cx, |b, _| {
        let (said, wrong) = b.said.clone().unwrap();
        assert!(wrong && said.contains("下次打开就是小面板"), "{said}");
    });
    fake.summons.set(true);
    cx.simulate_keystrokes("ctrl-o");
    cx.run_until_parked();
    assert_eq!(fake.summoned.get(), 2);
    assert!(cx.windows().is_empty());
    let kept = crate::book::Book::from_json(&folder.0.fetched());
    assert!(kept.prices.is_some() && kept.rates.is_some());
}
