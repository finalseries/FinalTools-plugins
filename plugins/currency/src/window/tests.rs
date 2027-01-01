//! A person at a window that is not on the screen, with FinalTools played here.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use ft_plugin_guest::core::protocol::{FromPlugin, HttpOutcome};
use ft_plugin_guest::core::ui::Event;
use ft_plugin_guest::{sent, Remote};
use gpui::{point, px, Entity, Modifiers, TestAppContext, VisualTestContext};

use super::board::Said;
use super::{Begin, Board};
use crate::book::Book;
use crate::history::Span;
use crate::kept::tests::Temporary;
use crate::kept::Chosen;
use crate::market::tests::body as coins;
use crate::money::by_code;
use crate::panel::{unclear, Desktop, UNFINISHED};
use crate::rates::tests::body as rates;

mod look;

const NOW: i64 = 1_798_160_460;

/// The computer the window is on.
#[derive(Clone)]
struct Fake {
    now: Rc<Cell<i64>>,
    online: Rc<Cell<bool>>,
    copied: Rc<RefCell<Vec<String>>>,
    copies: Rc<Cell<bool>>,
    region: Option<&'static str>,
}

impl Desktop for Fake {
    fn copy(&self, text: &str) -> bool {
        self.copied.borrow_mut().push(text.into());
        self.copies.get()
    }

    fn now(&self) -> i64 {
        self.now.get()
    }

    fn currency(&self) -> Option<String> {
        self.region.map(Into::into)
    }

    fn clock(&self, _: i64) -> String {
        "09:01".into()
    }
}

impl Fake {
    fn new() -> Fake {
        sent();
        Fake {
            now: Rc::new(Cell::new(NOW)),
            online: Rc::new(Cell::new(true)),
            copied: Rc::default(),
            copies: Rc::new(Cell::new(true)),
            region: None,
        }
    }

    fn begin(&self, folder: &Temporary, record: Option<Vec<u8>>) -> Begin {
        Begin {
            folder: folder.0.clone(),
            desktop: Box::new(self.clone()),
            remote: Remote::default(),
            record,
        }
    }

    /// Without an answer from the network yet.
    fn begun<'a>(
        &self,
        folder: &Temporary,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Board>, &'a mut VisualTestContext) {
        let begin = self.begin(folder, None);
        let (board, cx) = cx.add_window_view(|_, cx| Board::new(begin, None, cx));
        cx.run_until_parked();
        (board, cx)
    }

    fn open<'a>(
        &self,
        folder: &Temporary,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Board>, &'a mut VisualTestContext) {
        let (board, cx) = self.begun(folder, cx);
        self.serve(&board, cx);
        (board, cx)
    }

    /// Answers all that it wants to have from the network. How often it asked.
    fn serve(&self, board: &Entity<Board>, cx: &mut VisualTestContext) -> usize {
        let mut count = 0;
        loop {
            let asked: Vec<_> = sent().into_iter().filter_map(|(m, _)| wants(m)).collect();
            if asked.is_empty() {
                return count;
            }
            for (request, url) in asked {
                count += 1;
                let (outcome, body) = match self.online.get() {
                    true => (ok(), answer(&url)),
                    false => (missing(), Vec::new()),
                };
                board.update(cx, |b, cx| b.answered(request, &outcome, &body, cx));
            }
            cx.run_until_parked();
        }
    }
}

fn wants(message: FromPlugin) -> Option<(ft_plugin_guest::core::protocol::RequestId, String)> {
    match message {
        FromPlugin::Http { request, url, .. } => Some((request, url)),
        _ => None,
    }
}

fn ok() -> HttpOutcome {
    HttpOutcome::Response {
        status: 200,
        headers: Vec::new(),
    }
}

fn missing() -> HttpOutcome {
    HttpOutcome::Response {
        status: 503,
        headers: Vec::new(),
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
        Some(wrong) => unclear(wrong),
        None => b.pair().map_or(String::new(), |p| p.sentence()),
    })
}

/// What is in FinalTools' box now.
fn write(text: &str, board: &Entity<Board>, cx: &mut VisualTestContext) {
    board.update(cx, |b, cx| b.typed(text, cx));
    cx.run_until_parked();
}

/// Keys FinalTools' box has no use for, such as `ctrl-s`.
fn press(keys: &str, board: &Entity<Board>, cx: &mut VisualTestContext) {
    for key in keys.split(' ') {
        let (ctrl, key) = match key.strip_prefix("ctrl-") {
            Some(key) => (true, key),
            None => (false, key),
        };
        let event = Event::Key {
            key: key.into(),
            ctrl,
            alt: false,
            shift: false,
            win: false,
            held: false,
        };
        board.update(cx, |b, cx| b.event(&event, cx));
        cx.run_until_parked();
    }
}

fn take(board: &Entity<Board>, cx: &mut VisualTestContext, into: bool, code: &str) {
    board.update(cx, |b, cx| {
        b.into = into;
        b.take(by_code(code).unwrap(), cx);
    });
    cx.run_until_parked();
}

fn codes(board: &Entity<Board>, cx: &mut VisualTestContext) -> Vec<&'static str> {
    board.update(cx, |b, _| b.listed().into_iter().map(|m| m.code).collect())
}

fn common(folder: &Temporary) -> Vec<&'static str> {
    let chosen = folder.0.chosen().unwrap();
    chosen.common.iter().map(|m| m.code).collect()
}

fn said(board: &Entity<Board>, cx: &mut VisualTestContext) -> (String, bool) {
    let said = board.update(cx, |b, _| b.said);
    said.map_or_else(Default::default, |said| {
        (said.words(), matches!(said, Said::Not(_)))
    })
}

#[gpui::test]
fn it_answers_what_is_typed(cx: &mut TestAppContext) {
    let (fake, folder) = (Fake::new(), Temporary::new());
    let (board, cx) = fake.begun(&folder, cx);
    assert_eq!(fake.serve(&board, cx), 3, "each once");
    assert_eq!(answered(&board, cx), "100 美元 = 669.73 人民币");
    for (typed, says) in [
        ("1.5万日元", "15,000 日元 = 620.81 人民币"),
        ("0.5 btc usd", "0.5 比特币 = 25,000.00 美元"),
        ("20", "20 美元 = 133.95 人民币"),
        ("usd", "1 美元 = 6.6973 人民币"),
        ("cny", "1 人民币 = 0.14931 美元"),
        ("(100+20)*3 usd", "360 美元 = 2,411.03 人民币"),
        ("100 usd usd", "100 美元 = 669.73 人民币"),
        ("香蕉", "看不懂「香蕉」"),
        ("", "100 美元 = 669.73 人民币"),
    ] {
        write(typed, &board, cx);
        assert_eq!(answered(&board, cx), says, "{typed}");
    }
    assert_eq!(fake.serve(&board, cx), 0, "nothing for a letter");
}

#[gpui::test]
fn enter_copies_the_answer_and_nothing_that_is_not_clear(cx: &mut TestAppContext) {
    let (fake, folder) = (Fake::new(), Temporary::new());
    let (board, cx) = fake.open(&folder, cx);
    write("15000 jpy", &board, cx);
    press("enter", &board, cx);
    assert_eq!(*fake.copied.borrow(), ["620.81"]);
    assert_eq!(said(&board, cx), ("已复制 620.81（人民币）".into(), false));
    cx.executor().advance_clock(Duration::from_secs(4));
    cx.run_until_parked();
    assert_eq!(said(&board, cx).0, "", "only for a moment");
    for (typed, under) in [("香蕉", "看不懂「香蕉」"), ("1,5", UNFINISHED.s())] {
        write(typed, &board, cx);
        press("enter", &board, cx);
        assert!(board.update(cx, |b, _| b.under()).starts_with(under));
    }
    assert_eq!(fake.copied.borrow().len(), 1);
    fake.copies.set(false);
    write("5 usd", &board, cx);
    press("enter", &board, cx);
    assert!(said(&board, cx).1, "it is said that it could not");
}

#[gpui::test]
fn the_list_and_the_keys_change_the_two(cx: &mut TestAppContext) {
    let (fake, folder) = (Fake::new(), Temporary::new());
    let (board, cx) = fake.open(&folder, cx);
    press("down", &board, cx);
    assert_eq!(
        answered(&board, cx),
        "100 美元 = 1,000.00 欧元",
        "not itself"
    );
    press("up up", &board, cx);
    assert_eq!(
        answered(&board, cx),
        "100 美元 = 10.00 瑞波币",
        "round the end"
    );
    press("ctrl-s", &board, cx);
    assert_eq!(answered(&board, cx), "100 瑞波币 = 1,000.00 美元");
    press("tab down", &board, cx);
    assert_eq!(
        board.update(cx, |b, _| (b.from.code, b.to.code, b.into)),
        ("CNY", "USD", false),
        "the other side"
    );
    take(&board, cx, true, "CNY");
    assert_eq!(
        board.update(cx, |b, _| (b.from.code, b.to.code)),
        ("USD", "CNY"),
        "they change places"
    );
}

#[gpui::test]
fn what_was_pressed_counts_until_other_currencies_are_typed(cx: &mut TestAppContext) {
    let (fake, folder) = (Fake::new(), Temporary::new());
    let (board, cx) = fake.open(&folder, cx);
    write("100 usd jpy", &board, cx);
    take(&board, cx, true, "ETH");
    assert_eq!(answered(&board, cx), "100 美元 = 0.05 以太坊");
    write("200 usd jpy", &board, cx);
    assert_eq!(
        answered(&board, cx),
        "200 美元 = 0.1 以太坊",
        "another amount"
    );
    write("200 usd cny", &board, cx);
    assert_eq!(answered(&board, cx), "200 美元 = 1,339.46 人民币");
    write("200 btc", &board, cx);
    assert_eq!(
        answered(&board, cx),
        "200 比特币 = 5,000.0000 以太坊",
        "the side that is not typed"
    );
    write("", &board, cx);
    assert_eq!(answered(&board, cx), "100 美元 = 0.05 以太坊");
    // Typed once more after another pair, it is as it is typed.
    write("100 usd cny", &board, cx);
    press("ctrl-s", &board, cx);
    assert!(answered(&board, cx).starts_with("100 人民币 = "));
    write("100 usd thb", &board, cx);
    write("100 usd cny", &board, cx);
    assert_eq!(answered(&board, cx), "100 美元 = 669.73 人民币");
}

#[gpui::test]
fn an_unfinished_word_is_there_to_choose_from(cx: &mut TestAppContext) {
    let (fake, folder) = (Fake::new(), Temporary::new());
    let (board, cx) = fake.open(&folder, cx);
    write("100 澳", &board, cx);
    let listed = codes(&board, cx);
    assert_eq!(listed[..3], ["AUD", "MOP", "CNY"], "{listed:?}");
    assert!(answered(&board, cx).starts_with("100 澳元 = "));
    press("down", &board, cx);
    assert!(answered(&board, cx).starts_with("100 澳门元 = "));
    assert_eq!(codes(&board, cx), listed, "they stay where they are");
    write("100 usd 澳", &board, cx);
    assert_eq!(answered(&board, cx), "100 美元 = 1,000.00 澳元");
    write("100", &board, cx);
    let left = codes(&board, cx);
    assert_eq!(left[..2], ["MOP", "CNY"], "the one that was chosen stays");
}

#[gpui::test]
fn what_is_in_common_use_is_changed_in_the_list(cx: &mut TestAppContext) {
    let (fake, folder) = (Fake::new(), Temporary::new());
    let (board, cx) = fake.open(&folder, cx);
    write("7 thb", &board, cx);
    assert_eq!(codes(&board, cx)[..2], ["THB", "CNY"]);
    press("ctrl-d", &board, cx);
    assert_eq!(common(&folder).last(), Some(&"THB"));
    assert_eq!(said(&board, cx), ("泰铢已加入常用货币".into(), false));
    assert_eq!(codes(&board, cx).len(), 13, "once");
    press("ctrl-d", &board, cx);
    assert_eq!(common(&folder).len(), 13, "there is nothing to add");

    press("ctrl-e", &board, cx);
    assert!(codes(&board, cx).len() > 150, "all there are");
    write("狗", &board, cx);
    assert_eq!(codes(&board, cx), ["DOGE"]);
    assert!(answered(&board, cx).starts_with("7 泰铢 = "), "as it was");
    press("down enter", &board, cx);
    assert_eq!(common(&folder).last(), Some(&"DOGE"));
    press("enter", &board, cx);
    assert_eq!(common(&folder)[0], "DOGE", "now it is in front");
    press("ctrl-d", &board, cx);
    assert!(!common(&folder).contains(&"DOGE"));
    press("ctrl-d", &board, cx);
    assert!(!common(&folder).contains(&"DOGE"), "to take out is no more");
    write("xyz", &board, cx);
    press("down enter ctrl-d", &board, cx);
    assert_eq!(common(&folder).len(), 13);
    write("", &board, cx);
    press("escape", &board, cx);
    assert!(board.update(cx, |b, _| b.editing.is_none()));
    assert_eq!(answered(&board, cx), "100 美元 = 669.73 人民币");
}

#[gpui::test]
fn of_two_the_one_with_the_frame_comes_into_common_use(cx: &mut TestAppContext) {
    for (keys, code) in [("ctrl-d", "SEK"), ("tab ctrl-d", "NOK")] {
        let (fake, folder) = (Fake::new(), Temporary::new());
        let (board, cx) = fake.open(&folder, cx);
        write("7 nok sek", &board, cx);
        press(keys, &board, cx);
        assert_eq!(common(&folder).len(), 13);
        assert_eq!(common(&folder).last(), Some(&code));
    }
}

#[gpui::test]
fn the_first_in_common_use_is_what_is_gone_to(cx: &mut TestAppContext) {
    let (fake, folder) = (Fake::new(), Temporary::new());
    let (board, cx) = fake.open(&folder, cx);
    write("5 btc", &board, cx);
    let jpy = by_code("JPY").unwrap();
    press("ctrl-e down down down down enter ctrl-e", &board, cx);
    assert_eq!(common(&folder)[0], jpy.code);
    assert!(answered(&board, cx).ends_with(" 日元"));
}

#[gpui::test]
fn a_day_of_the_line_is_told_and_marked(cx: &mut TestAppContext) {
    let (fake, folder) = (Fake::new(), Temporary::new());
    let (board, cx) = fake.open(&folder, cx);
    let says = |cx: &mut VisualTestContext| board.update(cx, |b, _| b.past_says());
    let stands = says(cx);
    assert!(stands.contains("比平均高"), "{stands}");
    let size = cx.update(|window, _| window.viewport_size());
    // The left end of the line, whose height is somewhere below the middle.
    let place = point(px(320. + 40.), size.height * 0.65);
    cx.simulate_mouse_move(place, None, Modifiers::default());
    let day = says(cx);
    assert!(
        day.starts_with("2026-12-0") && day.contains("1 美元 = 6.5"),
        "{day}"
    );
    cx.simulate_click(place, Modifiers::default());
    let away = point(px(20.), px(20.));
    cx.simulate_mouse_move(away, None, Modifiers::default());
    assert_eq!(says(cx), day, "it stays");
    let front = |(m, _): &(FromPlugin, Vec<u8>)| matches!(m, FromPlugin::Front);
    assert!(sent().iter().any(front), "FinalTools has the keyboard");
    cx.simulate_click(place, Modifiers::default());
    cx.simulate_mouse_move(away, None, Modifiers::default());
    assert_eq!(says(cx), stands, "pressed again it is let go of");
    press("ctrl-t", &board, cx);
    fake.serve(&board, cx);
    assert_eq!(folder.0.chosen().unwrap().span, Span::Quarter);
}

#[gpui::test]
fn prices_come_again_while_it_is_open(cx: &mut TestAppContext) {
    let (fake, folder) = (Fake::new(), Temporary::new());
    let (board, cx) = fake.open(&folder, cx);
    let minute = |fake: &Fake, cx: &mut VisualTestContext| {
        fake.now.set(fake.now.get() + 60);
        cx.executor().advance_clock(Duration::from_secs(60));
        cx.run_until_parked();
        fake.serve(&board, cx)
    };
    assert_eq!(minute(&fake, cx), 1);
    // Without the network both sources are tried once a minute, and what there was stays.
    fake.online.set(false);
    assert_eq!(minute(&fake, cx), 2);
    write("1 btc usd", &board, cx);
    assert_eq!(answered(&board, cx), "1 比特币 = 50,000 美元");
    assert_eq!(fake.serve(&board, cx), 0, "not at each letter");
    assert!(board
        .update(cx, |b, _| b.under())
        .contains("加密货币没能更新"));
    fake.online.set(true);
    press("ctrl-r", &board, cx);
    assert_eq!(fake.serve(&board, cx), 2);
}

#[gpui::test]
fn what_was_fetched_and_chosen_is_there_again(cx: &mut TestAppContext) {
    let (fake, folder) = (Fake::new(), Temporary::new());
    let (board, cx) = fake.open(&folder, cx);
    board.update(cx, |b, _| b.close());
    let kept = Book::from_json(&folder.0.fetched());
    assert!(kept.prices.is_some() && kept.rates.is_some());
    let app = &mut cx.cx.clone();
    fake.online.set(false);
    let (board, cx) = fake.begun(&folder, app);
    assert_eq!(answered(&board, cx), "100 美元 = 669.73 人民币");
    assert_eq!(fake.serve(&board, cx), 0, "nothing is old");
}

#[gpui::test]
fn what_finaltools_kept_for_the_version_before_goes_into_the_folder(cx: &mut TestAppContext) {
    let (fake, folder) = (Fake::new(), Temporary::new());
    let begin = fake.begin(&folder, Some(br#"{"common":["TWD","JPY"]}"#.to_vec()));
    let (board, cx) = cx.add_window_view(|_, cx| Board::new(begin, None, cx));
    assert_eq!(common(&folder)[..2], ["TWD", "JPY"]);
    board.update(cx, |b, _| {
        assert_eq!((b.from.code, b.to.code), ("JPY", "TWD"));
        assert_eq!(b.chosen, Chosen::clone(&folder.0.chosen().unwrap()));
    });
    let let_go =
        |(m, p): &(FromPlugin, Vec<u8>)| matches!(m, FromPlugin::Save { .. }) && p.is_empty();
    assert!(sent().iter().any(let_go));
}

#[gpui::test]
fn without_the_network_it_is_said(cx: &mut TestAppContext) {
    let (fake, folder) = (Fake::new(), Temporary::new());
    fake.online.set(false);
    let (board, cx) = fake.begun(&folder, cx);
    assert!(board.update(cx, |b, _| b.under()).contains("正在取得汇率"));
    fake.serve(&board, cx);
    let under = board.update(cx, |b, _| b.under());
    assert!(under.contains("没能取得汇率，请检查网络后再试"), "{under}");
    press("enter", &board, cx);
    assert!(fake.copied.borrow().is_empty());
    std::fs::remove_dir_all(folder.0.path()).unwrap();
    press("ctrl-t", &board, cx);
    assert!(said(&board, cx).1, "what cannot be kept is said");
}

#[gpui::test]
fn all_of_it_is_in_english_too(cx: &mut TestAppContext) {
    let (fake, folder) = (Fake::new(), Temporary::new());
    // As before there was English, for what follows.
    assert!(folder.0.keep_chosen(&Chosen::new(None)));
    lang::with(lang::Lang::En, || {
        let (board, cx) = fake.begun(&folder, cx);
        let says = |cx: &mut VisualTestContext| {
            let all = board.update(cx, |b, _| {
                let (title, under, button) = b.heading();
                let said = b.said.map(Said::words);
                [
                    vec![title, under, button.into(), b.keys().into()],
                    vec![b.under(), b.past_says(), said.unwrap_or_default()],
                ]
                .concat()
            });
            for text in &all {
                assert!(!lang::has_chinese(text), "{text}");
            }
            all.join("\n")
        };
        assert!(says(cx).contains("Getting rates…"));
        fake.serve(&board, cx);
        assert_eq!(answered(&board, cx), "100 US Dollars = 669.73 Chinese Yuan");
        let all = says(cx);
        assert!(all.contains("100 US Dollars in Each Currency"), "{all}");
        assert!(all.contains("Reference rate for Dec 24, 2026."), "{all}");
        for (typed, answer) in [
            ("1.5万日元", "15,000 Japanese Yen = 620.81 Chinese Yuan"),
            ("1 dollar", "1 US Dollar = 6.6973 Chinese Yuan"),
            ("0.5 btc usd", "0.5 Bitcoin = 25,000.00 US Dollars"),
            (
                "1.5k yen in yuan",
                "1,500 Japanese Yen = 62.08 Chinese Yuan",
            ),
            ("qqq", "Couldn’t understand “qqq”"),
        ] {
            write(typed, &board, cx);
            assert_eq!(answered(&board, cx), answer);
            says(cx);
        }
        write("7 thb", &board, cx);
        for keys in ["enter", "ctrl-d", "ctrl-s", "ctrl-t", "ctrl-e"] {
            press(keys, &board, cx);
            says(cx);
            fake.serve(&board, cx);
            says(cx);
        }
        // What it is called in either language finds it in the list.
        for name in ["狗", "dogec"] {
            write(name, &board, cx);
            assert_eq!(codes(&board, cx), ["DOGE"]);
        }
    });
}

#[gpui::test]
fn who_has_dollars_begins_with_them_in_english(cx: &mut TestAppContext) {
    let two = |board: &Entity<Board>, cx: &mut VisualTestContext| {
        board.update(cx, |b, _| (b.from.code, b.to.code))
    };
    let mut fake = Fake::new();
    fake.region = Some("USD");
    let folder = Temporary::new();
    let (board, cx) = fake.open(&folder, cx);
    assert_eq!(two(&board, cx), ("CNY", "USD"));
    let app = &mut cx.cx.clone();
    lang::with(lang::Lang::En, || {
        let (board, cx) = fake.open(&folder, app);
        assert_eq!(folder.0.chosen(), None, "nothing was chosen yet");
        for (typed, is) in [
            ("", ("USD", "EUR")),
            ("20", ("USD", "EUR")),
            ("20 usd", ("USD", "EUR")),
            ("20 gbp", ("GBP", "USD")),
            ("", ("USD", "EUR")),
        ] {
            write(typed, &board, cx);
            assert_eq!(two(&board, cx), is, "{typed:?}");
        }
        // It stays so once something is kept.
        press("ctrl-t", &board, cx);
        assert_eq!(common(&folder)[..3], ["USD", "EUR", "GBP"]);
        assert_eq!(two(&board, cx), ("USD", "EUR"));
    });
}

#[gpui::test]
fn what_was_done_is_said_in_the_language_there_is_now(cx: &mut TestAppContext) {
    let (fake, folder) = (Fake::new(), Temporary::new());
    let (board, cx) = fake.open(&folder, cx);
    let both = |cx: &mut VisualTestContext| {
        let [zh, en] =
            [lang::Lang::Zh, lang::Lang::En].map(|lang| lang::with(lang, || said(&board, cx)));
        assert_eq!(zh.1, en.1);
        [zh.0, en.0]
    };
    write("1.5万日元", &board, cx);
    press("enter", &board, cx);
    let words = ["已复制 620.81（人民币）", "Copied 620.81 (Chinese Yuan)"];
    assert_eq!(both(cx), words);
    write("7 thb", &board, cx);
    press("ctrl-d", &board, cx);
    let words = ["泰铢已加入常用货币", "Added Thai Baht to Favorites"];
    assert_eq!(both(cx), words);
    std::fs::remove_dir_all(folder.0.path()).unwrap();
    press("ctrl-t", &board, cx);
    assert_eq!(both(cx), crate::panel::NOT_KEPT.both());
}
