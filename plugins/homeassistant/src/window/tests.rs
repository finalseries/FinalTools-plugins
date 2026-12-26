//! A person at a window that is not on the screen, with the Home Assistant of the tests behind it.

use std::cell::{Cell, RefCell};

use gpui::{
    point, ClipboardItem, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext,
};
use serde_json::json;

use super::board::{At, Sure};
use super::*;
use crate::address::Address;
use crate::house::{House, CODE, MADE};
use crate::kept::tests::Temporary;
use crate::kept::Key;
use crate::link::tests::{furnished, quick, until};
use crate::link::View;
use crate::login::tests::{back, visit};
use crate::login::Seen;

#[derive(Clone, Default)]
struct Fake {
    seen: Vec<Seen>,
    /// The house whose page the browser shows, where the person signs in at once.
    house: Option<House>,
    browsed: Rc<RefCell<Vec<String>>>,
    summoned: Rc<Cell<u32>>,
}

impl Fake {
    fn open<'a>(
        &self,
        folder: &Temporary,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Board>, &'a mut VisualTestContext) {
        let own = self.clone();
        let (seen, summoned) = (self.seen.clone(), self.summoned.clone());
        let tools = Tools {
            find: Arc::new(move || seen.clone()),
            browse: Rc::new(move |page| {
                own.browsed.borrow_mut().push(page.into());
                if let Some(house) = &own.house {
                    let back = back(house, page, CODE);
                    std::thread::spawn(move || visit(&back));
                }
                true
            }),
            summon: Rc::new(move || {
                summoned.set(summoned.get() + 1);
                true
            }),
            stale: Rc::new(|| false),
            patience: quick(),
        };
        let folder = folder.0.clone();
        let (board, cx) = cx.add_window_view(|window, cx| Board::new(folder, tools, window, cx));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (board, cx)
    }
}

/// Until the view is so, and the window shows it.
fn wait(board: &Entity<Board>, cx: &mut VisualTestContext, what: impl Fn(&View) -> bool) {
    let link = board.update(cx, |b, _| b.link.clone().expect("signed in"));
    until(&link, what);
    board.update(cx, |b, cx| b.renewed(cx));
    cx.run_until_parked();
}

fn done(board: &Entity<Board>, cx: &mut VisualTestContext) {
    wait(board, cx, |v| v.busy.is_empty() && !v.thinking);
}

/// The house of the tests with more in it, and who has signed in there.
fn at_home() -> (House, Temporary) {
    let (house, folder) = (furnished(), Temporary::new());
    folder.0.keep_account(&house.account());
    house.set(
        "light.dim",
        "on",
        json!({"friendly_name": "台灯", "brightness": 255, "supported_color_modes": ["brightness"]}),
    );
    house.set("sensor.hidden", "1", json!({"friendly_name": "藏着的"}));
    let hidden = json!({"ei": "sensor.hidden", "hb": true});
    house.state().entities.as_array_mut().unwrap().push(hidden);
    (house, folder)
}

fn ready(board: &Entity<Board>, cx: &mut VisualTestContext) {
    wait(board, cx, |v| v.known && v.home.areas.len() == 1);
}

fn services(house: &House) -> Vec<String> {
    let state = house.state();
    let of = |c: &serde_json::Value| format!("{} {}", c["service"], c["target"]["entity_id"]);
    state.calls.iter().map(of).collect()
}

/// Presses the middle of something that is drawn.
fn click(name: &'static str, cx: &mut VisualTestContext) {
    let bounds = cx.debug_bounds(name);
    let bounds = bounds.unwrap_or_else(|| panic!("{name} is not there"));
    // Some of it is there only under the pointer.
    cx.simulate_mouse_move(bounds.center(), None, Modifiers::none());
    cx.run_until_parked();
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn a_person_signs_in_with_the_browser(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (house, folder) = (furnished(), Temporary::new());
    let (name, address) = ("家".into(), house.address.clone());
    let fake = Fake {
        seen: vec![Seen { name, address }],
        house: Some(house.clone()),
        ..Fake::default()
    };
    let (board, cx) = fake.open(&folder, cx);
    let seen = board.update(cx, |b, _| b.sign_in.seen.clone().unwrap());
    assert_eq!(seen, fake.seen);
    let address = seen[0].address.clone();
    board.update_in(cx, |b, w, cx| b.sign_in_to(address, w, cx));
    cx.run_until_parked();
    assert_eq!(fake.browsed.borrow().len(), 1);
    ready(&board, cx);
    let client = crate::login::tests::of(&fake.browsed.borrow()[0], "client_id").unwrap();
    assert_eq!(
        folder.0.account(),
        Some(crate::kept::Account {
            address: house.address.clone(),
            key: Key::Refresh {
                token: crate::house::REFRESH.into(),
                client,
            },
        })
    );
    // And out again.
    board.update(cx, |b, _| b.sure = Some((Sure::SignOut, long_ago())));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(folder.0.account().is_none() && house.state().signed_out);
    assert!(board.update(cx, |b, _| b.link.is_none()));
}

fn long_ago() -> std::time::Instant {
    std::time::Instant::now() - std::time::Duration::from_secs(5)
}

#[gpui::test]
fn a_token_is_taken_from_the_clipboard(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (house, folder) = (furnished(), Temporary::new());
    let (board, cx) = Fake::default().open(&folder, cx);
    let wrong = |board: &Entity<Board>, cx: &mut VisualTestContext| {
        board.update_in(cx, |b, w, cx| b.with_token(w, cx));
        cx.run_until_parked();
        board.update(cx, |b, _| b.sign_in.wrong.clone().unwrap_or_default())
    };
    assert!(wrong(&board, cx).contains("看不懂这个地址"));
    cx.simulate_input(&house.address.to_string());
    cx.write_to_clipboard(ClipboardItem::new_string("短".into()));
    assert!(wrong(&board, cx).contains("剪贴板里没有令牌"));
    cx.write_to_clipboard(ClipboardItem::new_string("x".repeat(180)));
    assert!(wrong(&board, cx).contains("没有接受"));
    assert!(folder.0.account().is_none());
    let made = MADE.replace(' ', "-");
    house.state().made = Some(made.clone());
    cx.write_to_clipboard(ClipboardItem::new_string(format!("{made}\r\n")));
    assert_eq!(wrong(&board, cx), "");
    ready(&board, cx);
    assert!(folder.0.account().unwrap().key == Key::Made(made));
}

#[gpui::test]
fn an_address_nobody_is_at_is_told(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let folder = Temporary::new();
    let (board, cx) = Fake::default().open(&folder, cx);
    let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = Address::read(&gone.local_addr().unwrap().to_string()).unwrap();
    drop(gone);
    cx.simulate_input(&address.to_string());
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    board.update(cx, |b, _| {
        assert!(b.sign_in.wrong.is_some() && b.sign_in.waits.is_none());
    });
}

#[gpui::test]
fn the_house_is_shown_and_used(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (house, folder) = at_home();
    let (board, cx) = Fake::default().open(&folder, cx);
    ready(&board, cx);
    let shown = |board: &Entity<Board>, cx: &mut VisualTestContext| {
        board.update(cx, |b, _| {
            let link = b.link.clone().unwrap();
            let view = link.view();
            let now = b.now(&view.home);
            let all = b.within(&view.home, &now);
            (now, all.iter().map(|e| e.id.clone()).collect::<Vec<_>>())
        })
    };
    let living = At::Area("living".into());
    assert_eq!(shown(&board, cx), (living, vec!["light.main".into()]));
    click("switch-light.main", cx);
    done(&board, cx);
    assert_eq!(services(&house), [r#""turn_on" "light.main""#]);
    // What is offline is folded.
    house.set(
        "light.main",
        "unavailable",
        json!({"friendly_name": "客厅主灯"}),
    );
    wait(&board, cx, |v| {
        !v.home.get("light.main").unwrap().is_there()
    });
    assert!(cx.debug_bounds("star-light.main").is_none());
    click("offline", cx);
    assert!(cx.debug_bounds("star-light.main").is_some());
    // The next place has what nobody put anywhere.
    cx.simulate_keystrokes("down");
    let nowhere = vec!["light.dim".to_string(), "lock.door".into()];
    assert_eq!(shown(&board, cx), (At::Nowhere, nowhere));
    click("star-light.dim", cx);
    assert_eq!(folder.0.chosen().favorites, ["light.dim"]);
    cx.simulate_keystrokes("up up");
    assert_eq!(shown(&board, cx), (At::Favorites, vec!["light.dim".into()]));
    cx.simulate_keystrokes("up");
    let (at, all) = shown(&board, cx);
    assert_eq!((at, all.len()), (At::All, 3), "round the end");
    click("aside", cx);
    board.update(cx, |b, _| assert_eq!(b.rows.len(), 4));
    cx.simulate_input("藏着");
    board.update(cx, |b, _| assert_eq!(b.rows, ["sensor.hidden"]));
}

#[gpui::test]
fn a_slider_is_set_where_it_is_let_go(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (house, folder) = at_home();
    let (board, cx) = Fake::default().open(&folder, cx);
    ready(&board, cx);
    board.update(cx, |b, cx| b.go(At::Nowhere, cx));
    cx.run_until_parked();
    let track = cx.debug_bounds("brightness-light.dim").unwrap();
    let at = |part: f32| point(track.left() + track.size.width * part, track.center().y);
    cx.simulate_mouse_down(at(0.9), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(at(0.5), MouseButton::Left, Modifiers::none());
    assert!(services(&house).is_empty(), "not on the way");
    let outside = point(at(0.25).x, track.bottom() + px(90.));
    // The last move was before that.
    cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::none());
    done(&board, cx);
    let data = house.state().calls[0]["service_data"].clone();
    assert_eq!(data, json!({"brightness_pct": 25}));
    // It stays there until the light says how it is.
    board.update(cx, |b, _| {
        let link = b.link.clone().unwrap();
        let view = link.view();
        let dials = view.dials(view.home.get("light.dim").unwrap());
        assert_eq!(dials[0].value, 25);
    });
}

#[gpui::test]
fn a_lock_is_opened_by_two_presses(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (house, folder) = at_home();
    let (board, cx) = Fake::default().open(&folder, cx);
    ready(&board, cx);
    cx.simulate_input("大门");
    cx.simulate_keystrokes("enter enter");
    assert!(
        board.update(cx, |b, _| b.sure.is_some()),
        "one key held down"
    );
    let held = gpui::KeyDownEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap(),
        is_held: true,
        prefer_character_input: false,
    };
    board.update(cx, |b, _| b.sure.as_mut().unwrap().1 = long_ago());
    cx.simulate_event(held);
    assert!(
        board.update(cx, |b, _| b.sure.is_some()),
        "however long it is held"
    );
    cx.simulate_keystrokes("escape");
    assert!(board.update(cx, |b, _| b.sure.is_none()));
    click("press-lock.door", cx);
    board.update(cx, |b, _| b.sure.as_mut().unwrap().1 = long_ago());
    assert!(services(&house).is_empty());
    click("sure", cx);
    done(&board, cx);
    assert_eq!(services(&house), [r#""unlock" "lock.door""#]);
}

#[gpui::test]
fn enter_takes_the_first_of_what_is_shown(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (house, folder) = at_home();
    house.set("switch.lamp", "off", json!({"friendly_name": "台灯插座"}));
    let (board, cx) = Fake::default().open(&folder, cx);
    ready(&board, cx);
    board.update(cx, |b, cx| {
        b.go(At::All, cx);
        b.kind = Some(crate::home::Kind::Switch);
    });
    cx.simulate_keystrokes("enter");
    cx.simulate_input("台灯");
    board.update(cx, |b, _| assert_eq!(b.rows, ["switch.lamp"]));
    cx.simulate_keystrokes("enter");
    done(&board, cx);
    assert_eq!(services(&house), [r#""turn_on" "switch.lamp""#]);
}

#[gpui::test]
fn a_line_is_no_longer_than_it_may_be(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler;
    cx.executor().allow_parking();
    let folder = Temporary::new();
    let (board, cx) = Fake::default().open(&folder, cx);
    let field = board.update(cx, |b, _| b.search.clone());
    let text = |f: &line_field::Field| f.text().to_owned();
    let full = "a".repeat(199);
    field.update_in(cx, |f, w, cx| {
        f.set(&full, cx);
        f.replace_text_in_range(Some(199..199), "", w, cx);
        f.replace_and_mark_text_in_range(None, "你好", None, w, cx);
        // Only the last character of the word is replaced.
        f.replace_text_in_range(Some(200..201), "们", w, cx);
        assert_eq!(text(f), format!("{full}你"));
        // With room for what is there in the end nothing is lost on the way.
        let full = "a".repeat(197);
        f.set(&full, cx);
        f.replace_text_in_range(Some(197..197), "", w, cx);
        f.replace_and_mark_text_in_range(None, "甲乙丙丁", None, w, cx);
        f.replace_text_in_range(Some(197..199), "戊", w, cx);
        assert_eq!(text(f), format!("{full}戊丙丁"));
        // What was there before the word is never cut.
        f.set(&"b".repeat(200), cx);
        f.replace_text_in_range(Some(100..100), "", w, cx);
        f.replace_and_mark_text_in_range(None, "你", None, w, cx);
        f.replace_text_in_range(Some(200..200), "好", w, cx);
        assert_eq!(text(f), "b".repeat(200));
        f.set("ab", cx);
        f.replace_text_in_range(Some(1..1), "", w, cx);
        f.replace_and_mark_text_in_range(None, "你好", None, w, cx);
        f.replace_text_in_range(Some(2..3), "们", w, cx);
        assert_eq!(text(f), "a你们b");
    });
}

#[gpui::test]
fn assist_answers_and_the_panel_takes_over(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (house, folder) = at_home();
    let fake = Fake::default();
    let (board, cx) = fake.open(&folder, cx);
    ready(&board, cx);
    board.update(cx, |b, _| b.sure = Some((Sure::SignOut, long_ago())));
    folder.0.put_ask("打开客厅灯", false);
    board.update_in(cx, |b, w, cx| b.take_ask(w, cx));
    assert!(board.update(cx, |b, _| b.sure.is_none()));
    cx.simulate_keystrokes("ctrl-j");
    done(&board, cx);
    assert_eq!(house.state().calls[0]["text"], "打开客厅灯");
    let said = board.update(cx, |b, _| b.said.clone().unwrap());
    assert_eq!(said, ("Assist：已打开客厅灯".into(), false));
    folder.0.keep_chosen(&crate::kept::Chosen {
        window: true,
        ..Default::default()
    });
    cx.simulate_keystrokes("ctrl-o");
    cx.run_until_parked();
    assert!(!folder.0.chosen().window);
    assert_eq!((fake.summoned.get(), cx.windows().len()), (1, 0));
}

#[gpui::test]
fn a_sign_in_that_is_over_asks_for_another(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (house, folder) = at_home();
    let (board, cx) = Fake::default().open(&folder, cx);
    ready(&board, cx);
    cx.simulate_input("大门");
    cx.simulate_keystrokes("enter");
    assert!(board.update(cx, |b, _| b.sure.is_some()));
    house.state().signed_out = true;
    house.hang_up();
    let over = crate::link::Status::Not(crate::net::Trouble::SignedOut);
    wait(&board, cx, |v| v.status == over);
    board.update(cx, |b, cx| {
        assert!(b.signed_out() && b.sign_in.wrong.is_some());
        assert!(b.sign_in.seen.is_some(), "it looked around");
        assert!(b.sure.is_none(), "the next house may have such a door");
        let address = house.address.to_string();
        assert_eq!(b.sign_in.address.read(cx).text(), address);
    });
}
