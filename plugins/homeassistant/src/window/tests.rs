//! A person at the window in FinalTools' panel, which is not on the screen, with the Home Assistant of the tests behind it.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::FromPlugin;
use ft_plugin_guest::core::ui::{Event, Kind as Component, Tree};
use ft_plugin_guest::sent;
use gpui::{point, px, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};
use serde_json::json;

use super::board::{At, Layer, Sure};
use super::view::Moves;
use super::*;
use crate::address::Address;
use crate::house::{House, MADE, REFRESH};
use crate::kept::tests::Temporary;
use crate::kept::Key;
use crate::link::tests::{furnished, quick, until};
use crate::link::{Status, View};
use crate::login::Seen;
use crate::sign_in::tests::{until as until_signed, ways};

/// The number FinalTools knows the window by.
const WINDOW: u64 = 7;

struct Test<'a> {
    board: Entity<Board>,
    cx: &'a mut VisualTestContext,
    /// Whether Enter is let go of.
    let_go: Arc<AtomicBool>,
    browsed: Arc<Mutex<Vec<String>>>,
    /// What FinalTools shows.
    tree: Option<Tree>,
}

/// Opens the panel. `house` is there around, and signs in whoever comes by the browser.
fn open<'a>(folder: &Temporary, house: Option<&House>, cx: &'a mut TestAppContext) -> Test<'a> {
    cx.executor().allow_parking();
    let seen = house.map(|h| Seen {
        name: "我的家".into(),
        address: h.address.clone(),
    });
    let (ways, browsed) = ways(seen.into_iter().collect(), house.cloned());
    let let_go = Arc::new(AtomicBool::new(true));
    let own = let_go.clone();
    let line = folder.0.account();
    let begin = Begin {
        folder: folder.0.clone(),
        remote: ft_plugin_guest::Host::default().remote(),
        tools: Tools {
            ways,
            let_go: Arc::new(move || own.clone()),
            patience: quick(),
        },
        line: line.map(|account| Line::new(account, quick(), Bell::default())),
    };
    let place = Place {
        window: Some(WINDOW),
        stand: None,
    };
    let (board, cx) = cx.add_window_view(|_, cx| Board::new(begin, place, cx));
    cx.simulate_resize(gpui::size(px(980.), px(592.)));
    cx.run_until_parked();
    Test {
        board,
        cx,
        let_go,
        browsed,
        tree: None,
    }
}

impl Test<'_> {
    /// As the program does with what FinalTools says.
    fn tell(&mut self, how: impl FnOnce(&mut Board, &mut gpui::Context<Board>)) {
        self.board.update(self.cx, |board, cx| {
            how(board, cx);
            board.tell();
        });
        self.cx.run_until_parked();
    }

    fn typed(&mut self, text: &str) {
        self.tell(|board, cx| board.typed(text, cx));
    }

    fn event(&mut self, event: Event) {
        self.tell(|board, cx| board.event(event, cx));
    }

    /// Keys as FinalTools tells them, one after the other: `ctrl-j` with Ctrl.
    fn keys(&mut self, keys: &str) {
        for name in keys.split(' ') {
            let (ctrl, key) = match name.strip_prefix("ctrl-") {
                Some(key) => (true, key),
                None => (false, name),
            };
            self.event(Event::Key {
                key: key.into(),
                ctrl,
                alt: false,
                shift: false,
                win: false,
                held: false,
            });
        }
    }

    /// Until the view is so, and the window shows it.
    fn wait(&mut self, what: impl Fn(&View) -> bool) {
        let link = self.read(|b| b.link.clone().expect("signed in"));
        until(&link, what);
        self.tell(Board::renewed);
    }

    fn done(&mut self) {
        self.wait(|v| v.busy.is_empty() && !v.thinking);
    }

    fn ready(&mut self) {
        self.wait(|v| v.known && v.home.areas.len() == 1);
    }

    fn read<T>(&mut self, what: impl FnOnce(&mut Board) -> T) -> T {
        self.board.update(self.cx, |board, _| what(board))
    }

    fn picked(&mut self) -> String {
        self.read(|b| b.picked.clone().unwrap_or_default())
    }

    /// Where the person is, and what is there in the order of the keys.
    fn shown(&mut self) -> (At, Vec<String>) {
        self.read(|b| {
            let link = b.link.clone().unwrap();
            let view = link.view();
            let lay = b.lay(&view.home);
            let all = lay.used.into_iter().chain(lay.read).flatten();
            (b.now(&view.home), all.collect())
        })
    }

    /// The last tree FinalTools was told, which it would take.
    fn tree(&mut self) -> Tree {
        for (message, payload) in sent() {
            message.check(payload.len()).unwrap();
            if let FromPlugin::Ui { tree } = message {
                self.tree = Some(tree);
            }
        }
        self.tree.clone().expect("a tree")
    }

    /// Whether Esc is for the window, and no other key but what the box leaves.
    fn has_back(&mut self) -> bool {
        match self.tree().root.kind {
            Component::Window {
                window: WINDOW,
                back,
                keys: false,
                ..
            } => back,
            other => panic!("{other:?}"),
        }
    }

    /// Presses the middle of something that is drawn.
    fn click(&mut self, name: &'static str) {
        let bounds = self.cx.debug_bounds(name);
        let bounds = bounds.unwrap_or_else(|| panic!("{name} is not there"));
        // Some of it is there only under the pointer.
        let none = Modifiers::none();
        self.cx.simulate_mouse_move(bounds.center(), None, none);
        self.cx.run_until_parked();
        self.cx.simulate_click(bounds.center(), none);
        self.cx.run_until_parked();
    }

    /// What has come and gone is where it will stay.
    fn rest(&mut self) {
        std::thread::sleep(Duration::from_millis(230));
        self.tell(|_, cx| cx.notify());
        self.tell(|_, cx| cx.notify());
    }

    /// The question is there for long enough.
    fn think(&mut self) {
        let long_ago = Instant::now() - Duration::from_secs(5);
        self.read(|b| b.sure.as_mut().unwrap().since = long_ago);
    }

    fn sure(&mut self) -> Option<Sure> {
        self.read(|b| b.sure.as_ref().map(|s| s.what.clone()))
    }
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

fn services(house: &House) -> Vec<String> {
    let state = house.state();
    let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_owned();
    let of = |c: &serde_json::Value| {
        let entity = text(&c["target"]["entity_id"]);
        format!("{} {entity}", text(&c["service"]))
    };
    state.calls.iter().map(of).collect()
}

#[gpui::test]
fn the_window_is_the_whole_panel(cx: &mut TestAppContext) {
    let (_house, folder) = at_home();
    let mut t = open(&folder, None, cx);
    // It is there before the house is.
    assert!(!t.has_back());
    let tree = t.tree();
    tree.check().unwrap();
    assert!(matches!(
        tree.root.kind,
        Component::Window { height: 592, .. }
    ));
    t.ready();
    assert!(!t.has_back(), "Esc closes the panel");
    t.typed("客厅");
    assert!(
        !t.has_back(),
        "and so with words, which are FinalTools' own"
    );
    t.keys("down");
    t.done();
    assert!(sent().is_empty(), "nothing is told twice");
}

#[gpui::test]
fn one_enter_opens_the_panel_and_turns_the_light_on(cx: &mut TestAppContext) {
    for (text, calls) in [
        ("客厅主灯", 1),
        ("客廳主燈", 1),
        ("主灯", 1),
        // There are two, which are shown first.
        ("灯", 0),
        // This lets somebody in.
        ("大门", 0),
    ] {
        let (house, folder) = at_home();
        let mut t = open(&folder, None, cx);
        // As FinalTools tells it, which may be before anything is known of the house.
        t.typed(text);
        t.event(Event::Entered { text: text.into() });
        t.ready();
        t.done();
        assert_eq!(services(&house).len(), calls, "{text}");
        assert_eq!(t.sure().is_some(), text == "大门");
        // It is done once, whatever else is heard of the house.
        t.tell(Board::renewed);
        t.done();
        assert_eq!(services(&house).len(), calls, "{text}");
        // The next Enter is for the first, which is seen by now.
        if text == "灯" {
            t.keys("enter");
            t.done();
            assert_eq!(services(&house).len(), 1);
        }
    }
}

#[gpui::test]
fn enter_takes_the_first_or_the_one_the_keys_are_at(cx: &mut TestAppContext) {
    let (house, folder) = at_home();
    // Keep the first snapshot from arriving before the early Enter.
    let loading = house.state();
    let mut t = open(&folder, None, cx);
    // Too early to see what is found: only what is surely meant.
    t.typed("灯");
    t.keys("enter");
    drop(loading);
    t.ready();
    t.done();
    assert!(services(&house).is_empty());
    let (_, found) = t.shown();
    assert_eq!(found, ["light.dim", "light.main"]);
    t.keys("enter");
    t.done();
    t.keys("down enter");
    t.done();
    assert_eq!(
        services(&house),
        ["turn_off light.dim", "turn_on light.main"]
    );
    // A key right after what was typed is for that.
    t.board.update(t.cx, |board, cx| {
        board.typed("主灯", cx);
        let key = "enter".into();
        let (ctrl, alt, shift, win, held) = Default::default();
        board.event(
            Event::Key {
                key,
                ctrl,
                alt,
                shift,
                win,
                held,
            },
            cx,
        );
    });
    t.done();
    assert_eq!(services(&house).len(), 3);
    assert!(services(&house)[2].ends_with("light.main"));
}

#[gpui::test]
fn a_lock_is_opened_by_two_presses(cx: &mut TestAppContext) {
    let (house, folder) = at_home();
    let mut t = open(&folder, None, cx);
    t.ready();
    t.typed("大门");
    t.let_go.store(false, Ordering::Relaxed);
    t.keys("enter enter");
    assert!(t.sure().is_some(), "at once is no second press");
    assert!(t.has_back() && t.cx.debug_bounds("sure").is_some());
    t.think();
    t.keys("enter");
    assert!(t.sure().is_some(), "nor is a key that is held down");
    t.let_go.store(true, Ordering::Relaxed);
    t.keys("enter");
    assert!(t.sure().is_some(), "which has to be let go of for a while");
    t.done();
    assert!(services(&house).is_empty());
    t.keys("escape");
    assert!(t.sure().is_none() && !t.has_back());
    // Another text is another question.
    t.keys("enter");
    t.typed("大");
    assert!(t.sure().is_none());
    // By the pointer.
    t.typed("大门");
    t.click("row-lock.door");
    t.rest();
    t.click("sure");
    assert!(t.sure().is_some(), "a double click");
    t.think();
    t.click("not");
    assert!(t.sure().is_none());
    t.rest();
    assert!(services(&house).is_empty());
    t.keys("enter");
    t.think();
    t.keys("enter");
    t.done();
    assert_eq!(services(&house), ["unlock lock.door"]);
}

#[gpui::test]
fn a_garage_is_asked_for_on_its_page_too(cx: &mut TestAppContext) {
    let (house, folder) = at_home();
    let garage =
        json!({"friendly_name": "车库门", "device_class": "garage", "supported_features": 11});
    house.set("cover.garage", "closed", garage);
    let mut t = open(&folder, None, cx);
    t.ready();
    t.typed("车库");
    t.keys("tab");
    t.rest();
    t.click("open-cover.garage");
    assert!(matches!(t.sure(), Some(Sure::Call(call)) if call.service == "open_cover"));
    t.done();
    assert!(services(&house).is_empty());
    t.keys("escape");
    let layer = t.read(|b| b.layer());
    assert_eq!(layer, Some(Layer::One), "back to where it was asked");
}

#[gpui::test]
fn escape_goes_back_one_step_at_a_time(cx: &mut TestAppContext) {
    let (_house, folder) = at_home();
    let mut t = open(&folder, None, cx);
    t.ready();
    let layer = |t: &mut Test| {
        let layer = t.read(|b| b.layer());
        assert_eq!(t.has_back(), layer.is_some(), "FinalTools knows of it");
        layer
    };
    assert_eq!(layer(&mut t), None);
    // Into another place, a device there, all of it, and what it asks.
    t.keys("down");
    assert_eq!(layer(&mut t), Some(Layer::Place));
    assert_eq!(t.shown().0, At::Nowhere);
    t.keys("right right");
    assert_eq!(t.picked(), "lock.door");
    t.keys("tab");
    assert_eq!(layer(&mut t), Some(Layer::One));
    t.keys("enter");
    assert_eq!(layer(&mut t), Some(Layer::Sure));
    t.keys("escape");
    assert_eq!(layer(&mut t), Some(Layer::One));
    // Backspace on the empty box is the same.
    t.keys("backspace");
    assert_eq!(layer(&mut t), Some(Layer::Place));
    assert_eq!(t.picked(), "lock.door", "the keys are where they were");
    t.click("menu");
    assert_eq!(layer(&mut t), Some(Layer::Menu));
    t.keys("escape");
    assert_eq!(layer(&mut t), Some(Layer::Place));
    t.keys("escape");
    assert_eq!(layer(&mut t), None);
    assert_eq!(t.shown().0, At::Area("living".into()));
}

#[gpui::test]
fn the_house_is_shown_and_used(cx: &mut TestAppContext) {
    let (house, folder) = at_home();
    let mut t = open(&folder, None, cx);
    t.ready();
    let living = At::Area("living".into());
    assert_eq!(t.shown(), (living, vec!["light.main".into()]));
    t.click("tile-light.main");
    t.done();
    assert_eq!(services(&house), ["turn_on light.main"]);
    // What is offline is folded.
    let light = json!({"friendly_name": "客厅主灯"});
    house.set("light.main", "unavailable", light);
    t.wait(|v| !v.home.get("light.main").unwrap().is_there());
    assert!(t.cx.debug_bounds("tile-light.main").is_none());
    t.click("offline");
    assert!(t.cx.debug_bounds("tile-light.main").is_some());
    // The next place has what nobody put anywhere.
    t.keys("down");
    let nowhere = vec!["light.dim".to_string(), "lock.door".into()];
    assert_eq!(t.shown(), (At::Nowhere, nowhere));
    t.click("star-light.dim");
    assert_eq!(folder.0.chosen().favorites, ["light.dim"]);
    assert!(
        services(&house).len() == 1,
        "a star is no press on what it is on"
    );
    t.keys("up up");
    assert_eq!(t.shown(), (At::Favorites, vec!["light.dim".into()]));
    t.keys("up");
    let (at, all) = t.shown();
    assert_eq!((at, all.len()), (At::All, 3), "round the end");
    t.click("aside");
    assert_eq!(t.read(|b| b.rows.len()), 4);
    t.typed("藏着");
    assert_eq!(t.read(|b| b.rows.clone()), ["sensor.hidden"]);
    // Only what is of the chosen kind is found there.
    house.set("switch.lamp", "off", json!({"friendly_name": "台灯插座"}));
    t.wait(|v| v.home.get("switch.lamp").is_some());
    t.read(|b| b.kind = Some(crate::home::Kind::Switch));
    t.typed("台灯");
    assert_eq!(t.read(|b| b.rows.clone()), ["switch.lamp"]);
    t.keys("enter ctrl-d");
    t.done();
    assert_eq!(services(&house)[1], "turn_on switch.lamp");
    assert_eq!(folder.0.chosen().favorites, ["light.dim", "switch.lamp"]);
}

#[gpui::test]
fn the_picked_light_follows_its_id_when_the_list_changes(cx: &mut TestAppContext) {
    let (house, folder) = at_home();
    house.set("light.main", "off", json!({"friendly_name": "Desk"}));
    house.set("light.dim", "on", json!({"friendly_name": "desk"}));
    house.set("light.a", "unavailable", json!({"friendly_name": "A"}));
    let mut t = open(&folder, None, cx);
    t.ready();
    t.tell(|b, cx| {
        b.go(At::All, cx);
        b.kind = Some(crate::home::Kind::Light);
    });
    assert_eq!(t.shown().1, ["light.dim", "light.main", "light.a"]);
    t.keys("right down");
    assert_eq!(t.picked(), "light.main");

    house.tell(json!({"c": {"light.main": {"+": {"a": {"friendly_name": "Bed"}}}}}));
    t.wait(|v| v.home.get("light.main").unwrap().name() == "Bed");
    assert_eq!(t.shown().1, ["light.main", "light.dim", "light.a"]);
    t.keys("enter");
    t.done();
    assert_eq!(services(&house), ["turn_on light.main"]);

    house.state().states.remove("light.main");
    house.hang_up();
    t.wait(|v| v.status == Status::Ready && v.home.get("light.main").is_none());
    assert_eq!(t.shown().1, ["light.dim", "light.a"]);
    t.keys("enter");
    t.done();
    assert_eq!(services(&house), ["turn_on light.main"]);
}

#[gpui::test]
fn started_keeps_kind_order_and_folds_offline_items(cx: &mut TestAppContext) {
    let (house, folder) = at_home();
    for id in ["scene.b", "script.a", "input_button.a", "automation.a"] {
        house.set(id, "on", json!({}));
    }
    house.set("scene.a", "unavailable", json!({}));
    let mut t = open(&folder, None, cx);
    t.ready();
    t.tell(|b, cx| b.go(At::Started, cx));
    let mut shown = vec!["scene.b", "script.a", "input_button.a", "automation.a"];
    assert_eq!(t.shown().1, shown);
    t.click("offline");
    shown.push("scene.a");
    assert_eq!(t.shown().1, shown);
}

#[gpui::test]
fn the_keys_go_through_the_tiles(cx: &mut TestAppContext) {
    let (house, folder) = at_home();
    for at in 1..=4 {
        let name = json!({"friendly_name": format!("插座{at}")});
        house.set(&format!("switch.s{at}"), "off", name);
    }
    let mut t = open(&folder, None, cx);
    t.wait(|v| v.home.get("switch.s4").is_some() && v.home.areas.len() == 1);
    t.keys("down enter");
    assert_eq!(t.shown().0, At::Nowhere);
    // light.dim s1 s2 / s3 s4 lock.door
    let mut goes = |keys: &str| {
        t.keys(keys);
        t.picked()
    };
    assert_eq!(goes("right"), "switch.s1");
    assert_eq!(goes("down"), "switch.s4");
    assert_eq!(goes("right right"), "lock.door");
    assert_eq!(goes("down"), "lock.door");
    assert_eq!(goes("up"), "switch.s2");
    assert_eq!(goes("left space"), "switch.s1");
    t.done();
    assert_eq!(services(&house), ["turn_on switch.s1"]);
    t.keys("left left");
    assert_eq!(t.picked(), "", "to the places again");
    t.keys("up");
    assert_eq!(t.shown().0, At::Area("living".into()));
}

#[gpui::test]
fn what_is_gone_is_neither_pressed_nor_is_another_one(cx: &mut TestAppContext) {
    let (house, folder) = at_home();
    let mut t = open(&folder, None, cx);
    t.ready();
    t.keys("right");
    let picked = t.picked();
    assert!(!picked.is_empty());
    t.read(|b| b.picked = Some("switch.gone".into()));
    t.keys("enter");
    assert_eq!((t.picked(), services(&house)), (String::new(), vec![]));
    t.typed("灯");
    t.read(|b| b.picked = Some("switch.gone".into()));
    t.keys("enter tab");
    t.done();
    assert_eq!(services(&house).len(), 0);
}

#[gpui::test]
fn a_card_that_goes_cannot_be_pressed(cx: &mut TestAppContext) {
    let (house, folder) = at_home();
    let mut t = open(&folder, None, cx);
    t.ready();
    t.read(|b| b.moves = Moves::new(true));
    t.read(|b| b.open("light.dim", false));
    t.rest();
    let at = t.cx.debug_bounds("switch-light.dim").unwrap().center();
    t.keys("escape");
    assert_eq!(t.read(|b| b.layer()), None);
    t.cx.simulate_click(at, Modifiers::none());
    t.done();
    assert!(services(&house).is_empty());
}

#[gpui::test]
fn no_more_houses_are_gone_through_than_are_shown(cx: &mut TestAppContext) {
    let folder = Temporary::new();
    let mut t = open(&folder, None, cx);
    let seen = |at| Seen {
        name: format!("家{at}"),
        address: Address::read(&format!("192.168.1.{at}")).unwrap(),
    };
    t.read(|b| until_signed(&b.sign_in, |s| s.seen.is_some()));
    t.read(|b| b.sign_in.state().seen = Some((1..=6).map(seen).collect()));
    t.keys("down down down down down down");
    assert_eq!(t.read(|b| b.house), 3);
    assert!(t.cx.debug_bounds("house-3").is_some() && t.cx.debug_bounds("house-4").is_none());
}

#[gpui::test]
fn a_slider_is_set_where_it_is_let_go(cx: &mut TestAppContext) {
    let (house, folder) = at_home();
    let mut t = open(&folder, None, cx);
    t.ready();
    t.read(|b| b.open("light.dim", false));
    t.rest();
    let track = t.cx.debug_bounds("brightness-light.dim").unwrap();
    let at = |part: f32| point(track.left() + track.size.width * part, track.center().y);
    let (left, none) = (MouseButton::Left, Modifiers::none());
    t.tree();
    t.cx.simulate_mouse_down(at(0.9), left, none);
    t.cx.simulate_mouse_move(at(0.5), left, none);
    assert!(services(&house).is_empty(), "not on the way");
    let fronts = sent().into_iter();
    let fronts = fronts.filter(|(m, _)| matches!(m, FromPlugin::Front));
    assert_eq!(fronts.count(), 1, "the keyboard comes with the press");
    let outside = point(at(0.25).x, track.bottom() + px(90.));
    // The last move was before that.
    t.cx.simulate_mouse_up(outside, left, none);
    t.done();
    let data = house.state().calls[0]["service_data"].clone();
    assert_eq!(data, json!({"brightness_pct": 25}));
    // It stays there until the light says how it is, and all of it is still to be seen.
    let value = |b: &mut Board| {
        let link = b.link.clone().unwrap();
        let view = link.view();
        let dials = view.dials(view.home.get("light.dim").unwrap());
        dials[0].value
    };
    assert_eq!(t.read(value), 25);
    assert_eq!(t.read(|b| b.layer()), Some(Layer::One));
    // The keys have nothing to say while the pointer has it.
    t.cx.simulate_mouse_down(at(0.9), left, none);
    t.keys("down down");
    t.cx.simulate_mouse_move(at(0.25), left, none);
    t.cx.simulate_mouse_up(at(0.25), left, none);
    t.done();
    let data = house.state().calls[1]["service_data"].clone();
    assert_eq!(data, json!({"brightness_pct": 25}));
    // The keys set it once, when they rest, or when the page goes.
    t.keys("up up down up escape");
    t.done();
    assert_eq!(house.state().calls.len(), 3);
    let data = house.state().calls[2]["service_data"].clone();
    assert_eq!(data, json!({"brightness_pct": 35}));
}

#[gpui::test]
fn a_sentence_goes_to_assist_and_a_refusal_is_told(cx: &mut TestAppContext) {
    let (house, folder) = at_home();
    let mut t = open(&folder, None, cx);
    t.ready();
    // By its own key where something is found, and by Enter where nothing is.
    t.typed("打开主灯");
    t.keys("enter");
    t.done();
    assert_eq!(house.state().calls[0]["text"], "打开主灯");
    let said = t.read(|b| b.said.clone().unwrap());
    assert!(!said.is_wrong() && said.says() == "Assist：已打开客厅灯");
    t.typed("主灯");
    t.keys("ctrl-j");
    t.done();
    assert_eq!(house.state().calls[1]["text"], "主灯");
    house.state().refuses = Some("Not today".into());
    t.keys("enter");
    t.done();
    let said = t.read(|b| b.said.clone().unwrap());
    assert!(said.is_wrong() && said.says().contains("没有执行，Not today"));
    // Enter that opened the panel gives nobody anything.
    let before = house.state().calls.len();
    let text = "把灯都关了";
    t.typed(text);
    t.event(Event::Entered { text: text.into() });
    t.done();
    assert_eq!(house.state().calls.len(), before);
}

#[gpui::test]
fn a_person_signs_in_with_the_browser_and_out_again(cx: &mut TestAppContext) {
    let (house, folder) = (furnished(), Temporary::new());
    let mut t = open(&folder, Some(&house), cx);
    t.read(|b| until_signed(&b.sign_in, |s| s.seen.is_some()));
    // The Enter that opened the panel is no yes to a browser.
    t.event(Event::Entered {
        text: "客厅灯".into(),
    });
    assert!(t.browsed.lock().unwrap().is_empty());
    t.keys("enter");
    t.read(|b| until_signed(&b.sign_in, |s| s.waits == Default::default()));
    t.tell(Board::signs);
    t.ready();
    let page = t.browsed.lock().unwrap()[0].clone();
    let client = crate::login::tests::of(&page, "client_id").unwrap();
    let key = Key::Refresh {
        token: REFRESH.into(),
        client,
    };
    let address = house.address.clone();
    assert!(folder.0.account() == Some(Account { address, key }));
    // As it is with a FinalTools without a page for the settings.
    t.read(|b| b.apart = false);
    t.click("menu");
    t.rest();
    t.click("sign-out");
    assert_eq!(t.sure(), Some(Sure::SignOut));
    t.think();
    t.keys("enter");
    let end = Instant::now() + Duration::from_secs(10);
    while !house.state().signed_out {
        assert!(Instant::now() < end, "Home Assistant is told");
        t.cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(folder.0.account().is_none() && t.read(|b| b.link.is_none()));
}

#[gpui::test]
fn who_signs_out_in_the_settings_is_out_in_the_panel(cx: &mut TestAppContext) {
    let (house, folder) = (furnished(), Temporary::new());
    folder.0.keep_account(&house.account());
    let mut t = open(&folder, Some(&house), cx);
    t.ready();
    t.click("menu");
    t.rest();
    assert!(t.cx.debug_bounds("browser").is_some());
    assert!(t.cx.debug_bounds("sign-out").is_none(), "that is there");
    assert!(folder.0.forget_account());
    t.tell(Board::signed_off);
    assert!(t.read(|b| b.link.is_none() && b.account.is_none() && !b.menu));
    t.read(|b| until_signed(&b.sign_in, |s| s.seen.is_some()));
}

#[gpui::test]
fn an_address_is_typed_in_finaltools_box(cx: &mut TestAppContext) {
    let (house, folder) = (furnished(), Temporary::new());
    let mut t = open(&folder, None, cx);
    let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let nobody = gone.local_addr().unwrap().to_string();
    drop(gone);
    t.typed(&nobody);
    t.keys("enter");
    t.read(|b| until_signed(&b.sign_in, |s| s.waits == Default::default()));
    assert!(t.read(|b| b.sign_in.state().wrong.is_some()));
    t.typed("我 家");
    assert!(t.read(|b| b.sign_in.state().wrong.is_none()));
    t.keys("enter");
    let wrong = t.read(|b| b.sign_in.state().wrong.unwrap());
    assert!(wrong.contains("看不懂这个地址"));
    // Esc stops the waiting, and not the panel.
    let address = house.address.to_string();
    t.typed(&address);
    t.keys("enter");
    assert!(t.has_back());
    t.keys("escape");
    assert!(!t.has_back() && t.read(|b| !b.sign_in.is_waiting()));
    // What is still in the box once somebody is signed in is nothing to look for, nor is what is left of it.
    let made = MADE.replace(' ', "-");
    house.state().made = Some(made.clone());
    t.read(|b| b.sign_in.with_token(&b.address, &made));
    t.read(|b| until_signed(&b.sign_in, |s| s.waits == Default::default()));
    t.tell(Board::signs);
    t.ready();
    let words = |t: &mut Test| t.read(|b| b.words.clone());
    t.typed(&address[..address.len() - 3]);
    assert_eq!(words(&mut t), "");
    // Written on it is something, and so is what somebody presses Enter for.
    t.typed(&address[..3]);
    t.keys("enter");
    assert_eq!(words(&mut t), address[..3]);
    t.read(|b| b.leftover = (address.clone(), false));
    t.typed(&address[..3]);
    t.typed(&address[..4]);
    assert_eq!(words(&mut t), address[..4]);
    t.typed("灯");
    assert_eq!(words(&mut t), "灯");
}

#[gpui::test]
fn a_token_is_pasted_in_a_field_that_hides_it(cx: &mut TestAppContext) {
    let (house, folder) = (furnished(), Temporary::new());
    let made = MADE.replace(' ', "-");
    house.state().made = Some(made.clone());
    let mut t = open(&folder, None, cx);
    // In FinalTools' box everybody could read it, and once is enough.
    let secret = format!("eyJ{}", "x".repeat(180));
    t.typed(&secret);
    t.keys("enter");
    let wrong = t.read(|b| b.sign_in.state().wrong.unwrap());
    assert!(wrong.contains("像是一个令牌") && !wrong.contains(&secret));
    t.typed(&house.address.to_string());
    t.click("token");
    let tree = t.tree();
    tree.check().unwrap();
    assert!(!tree.is_window());
    let kind = |id: &str| tree.find(id).map(|n| n.kind.clone()).unwrap();
    assert!(matches!(
        kind("address"),
        Component::TextField { value, masked: false, .. } if value == house.address.to_string()
    ));
    assert!(matches!(
        kind("token"),
        Component::TextField { value, masked: true, .. } if value.is_empty()
    ));
    // And back, and there again.
    let act = |action: &str| Event::Acted {
        id: "actions".into(),
        action: action.into(),
    };
    t.event(act("back"));
    assert!(t.tree().is_window());
    t.click("token");
    t.event(Event::Submitted {
        id: "token".into(),
        value: made.clone(),
    });
    t.read(|b| until_signed(&b.sign_in, |s| s.waits == Default::default()));
    assert!(!serde_json::to_string(&t.tree()).unwrap().contains(&made));
    t.tell(Board::signs);
    assert!(t.tree().is_window(), "the house comes in its place");
    t.ready();
    assert!(folder.0.account().unwrap().key == Key::Made(made));
}

#[gpui::test]
fn a_sign_in_that_is_over_asks_for_another(cx: &mut TestAppContext) {
    let (house, folder) = at_home();
    let mut t = open(&folder, None, cx);
    t.ready();
    t.typed("大门");
    t.keys("enter");
    assert!(t.sure().is_some());
    house.state().signed_out = true;
    house.hang_up();
    t.wait(|v| v.status == Status::Not(crate::net::Trouble::SignedOut));
    assert!(t.sure().is_none(), "the next house may have such a door");
    assert!(t.read(|b| b.signed_out() && b.sign_in.state().wrong.is_some()));
    let houses = t.read(|b| b.houses());
    let own: Vec<&Address> = houses.iter().map(|(_, address)| address).collect();
    assert_eq!(own, [&house.address], "the same is offered again");
    t.typed("客厅灯");
    t.read(|b| assert!(b.words == "大门" && b.address == "客厅灯"));
}

#[gpui::test]
fn what_was_set_last_is_done_when_the_panel_closes(cx: &mut TestAppContext) {
    let (house, folder) = at_home();
    let mut t = open(&folder, None, cx);
    t.ready();
    t.typed("台灯");
    t.keys("tab down");
    let link = t.read(Board::close).expect("which is to be waited for");
    until(&link, |v| v.busy.is_empty());
    let data = house.state().calls[0]["service_data"].clone();
    assert_eq!(data, json!({"brightness_pct": 95}));
    sent();
    t.tell(|_, cx| cx.notify());
    assert!(sent().is_empty(), "the next tree would be the next panel's");
}

#[gpui::test]
fn it_is_drawn_in_english_too(cx: &mut TestAppContext) {
    lang::with(lang::Lang::En, || {
        let (house, folder) = at_home();
        house.set("light.main", "on", json!({"friendly_name": "客厅主灯"}));
        let mut t = open(&folder, None, cx);
        t.ready();
        t.wait(|v| v.home.get("light.main").is_some_and(|e| e.is_on()));
        let sums = |t: &mut Test, at: At, brief: bool| {
            t.read(|b| {
                let link = b.link.clone().unwrap();
                let view = link.view();
                let (name, more) = b.sums_up(&view.home, &view.home.overview(), &at, brief);
                (name.to_string(), more)
            })
        };
        let living = || At::Area("living".into());
        assert_eq!(sums(&mut t, living(), true).1, "1 on");
        assert_eq!(sums(&mut t, living(), false).1, "1 light on");
        for at in [
            At::Favorites,
            At::Nowhere,
            At::Started,
            At::Sensors,
            At::All,
        ] {
            assert!(!lang::has_chinese(&sums(&mut t, at.clone(), true).0));
            t.tell(|b, cx| b.go(at, cx));
        }
        t.typed("locks");
        assert_eq!(t.shown().1, ["lock.door"]);
        // The other language is there as soon as it is chosen.
        lang::with(lang::Lang::Zh, || {
            assert_eq!(sums(&mut t, living(), true).1, "1 灯亮");
            t.tell(|_, cx| cx.notify());
        });
    });
}
