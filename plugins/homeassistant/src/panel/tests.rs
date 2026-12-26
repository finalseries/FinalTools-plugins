//! A person at the panel, with the Home Assistant of the tests behind it.

use std::sync::mpsc::{channel, Receiver};

use ft_plugin_guest::sent;
use serde_json::json;

use super::*;
use crate::house::House;
use crate::kept::tests::Temporary;
use crate::kept::Key;
use crate::link::tests::{furnished, quick, until};
use crate::login::Seen;
use crate::sign_in::tests::ways;

struct Fake {
    ways: Ways,
    wake: Sender<()>,
    let_go: Arc<AtomicBool>,
}

fn fake() -> Box<Fake> {
    Box::new(Fake {
        ways: ways(Vec::new(), None).0,
        wake: channel().0,
        let_go: Arc::new(AtomicBool::new(true)),
    })
}

impl Desktop for Fake {
    fn ways(&self) -> Ways {
        self.ways.clone()
    }
    fn wake(&self) -> Sender<()> {
        self.wake.clone()
    }
    fn let_go(&self) -> Arc<AtomicBool> {
        self.let_go.clone()
    }
    fn link(&self, account: Account) -> Link {
        let wake = self.wake.clone();
        Link::new(account, quick(), move || {
            let _ = wake.send(());
        })
    }
}

struct Test {
    panel: Panel,
    let_go: Arc<AtomicBool>,
    house: House,
    folder: Temporary,
}

impl Test {
    fn new() -> Test {
        let (house, folder) = (furnished(), Temporary::new());
        folder.0.keep_account(&house.account());
        house.set(
            "climate.ac",
            "cool",
            json!({"friendly_name": "空调", "supported_features": 385, "temperature": 24,
                "hvac_modes": ["off", "cool"], "min_temp": 16, "max_temp": 30}),
        );
        house.set(
            "light.dim",
            "on",
            json!({"friendly_name": "台灯", "brightness": 255, "supported_color_modes": ["brightness"]}),
        );
        let remote = ft_plugin_guest::Host::default().remote();
        let desktop = fake();
        let let_go = desktop.let_go.clone();
        let panel = Panel::new(remote, desktop, folder.0.clone());
        let mut test = Test {
            panel,
            let_go,
            house,
            folder,
        };
        test.wait(|v| v.known && v.home.areas.len() == 1);
        test
    }

    /// Until the view is so, and the panel shows it.
    fn wait(&mut self, what: impl Fn(&View) -> bool) {
        until(self.panel.link.as_ref().unwrap(), what);
        self.panel.renewed();
    }

    /// The last tree, which FinalTools would take, as the texts in it.
    fn seen(&mut self) -> String {
        let tree = self.panel.drawn.clone().unwrap();
        tree.check().unwrap();
        for (message, payload) in sent() {
            message.check(payload.len()).unwrap();
        }
        serde_json::to_string(&tree).unwrap()
    }

    fn act(&mut self, action: &str) {
        self.panel.event(Event::Acted {
            id: "actions".into(),
            action: action.into(),
        });
    }

    fn calls(&self) -> Vec<String> {
        let state = self.house.state();
        let calls = state.calls.iter().map(|c| match c["service"].as_str() {
            Some(service) => format!(
                "{service} {} {}",
                c["target"]["entity_id"], c["service_data"]
            ),
            None => c["text"].to_string(),
        });
        calls.collect()
    }

    fn done(&mut self) {
        self.wait(|v| v.busy.is_empty() && !v.thinking);
    }
}

#[test]
fn a_device_is_typed_and_enter_turns_it_on() {
    let mut t = Test::new();
    t.panel.typed("客厅");
    let seen = t.seen();
    assert!(seen.contains("开 客厅主灯") && seen.contains("让 Home Assistant 执行「客厅」"));
    t.act("first");
    t.done();
    assert_eq!(t.calls(), [r#"turn_on "light.main" {}"#]);
}

#[test]
fn enter_that_opens_the_panel_does_only_what_is_surely_meant() {
    for (text, calls) in [
        ("客厅主灯", 1),
        ("客廳主燈", 1),
        ("主灯", 1),
        ("灯", 0),
        ("大门", 0),
    ] {
        let mut t = Test::new();
        t.panel.typed(text);
        t.panel.event(Event::Entered { text: text.into() });
        t.done();
        assert_eq!(t.calls().len(), calls, "{text}");
    }
}

#[test]
fn direct_entry_uses_the_unique_exact_match_even_when_it_ranks_second() {
    let mut t = Test::new();
    t.house
        .set("light.main", "off", json!({"friendly_name": "主灯"}));
    t.house
        .set("switch.main", "off", json!({"friendly_name": "客厅主灯"}));
    let text = "客厅主灯";
    t.wait(|v| {
        let found = v.home.find(text, &[], false);
        found.len() == 2 && found[0].name() == "主灯"
    });
    t.panel.event(Event::Entered { text: text.into() });
    t.done();
    assert_eq!(t.calls(), [r#"turn_on "switch.main" {}"#]);
}

#[test]
fn a_lock_is_opened_by_two_presses_and_not_by_a_key_held_down() {
    let mut t = Test::new();
    t.let_go.store(false, Ordering::Relaxed);
    t.panel.typed("大门");
    t.act("first");
    assert!(t.seen().contains("要开锁「大门」吗？"));
    t.act("sure");
    t.done();
    assert_eq!(t.calls(), [""; 0], "at once is no second press");
    // Pressed again and again for longer than that it is none either.
    let end = Instant::now() + TWICE * 2;
    while Instant::now() < end {
        t.act("sure");
        std::thread::sleep(Duration::from_millis(30));
    }
    t.done();
    // However long the keyboard takes to repeat a key.
    std::thread::sleep(TWICE);
    t.act("sure");
    t.done();
    assert_eq!(t.calls(), [""; 0]);
    t.let_go.store(true, Ordering::Relaxed);
    std::thread::sleep(TWICE);
    t.act("sure");
    t.done();
    assert_eq!(t.calls(), [r#"unlock "lock.door" {}"#]);
    // Another text is another question.
    t.act("first");
    t.panel.typed("大");
    std::thread::sleep(TWICE);
    t.act("sure");
    assert_eq!(t.calls().len(), 1);
}

#[test]
fn a_page_sets_what_a_device_has() {
    let mut t = Test::new();
    t.panel.typed("台灯");
    let button = |row: &str, button: &str| Event::RowButton {
        list: "list".into(),
        row: row.into(),
        button: button.into(),
    };
    t.panel.event(button("light.dim", "more"));
    assert!(t.seen().contains(r#""value":100"#));
    let slid = |done| Event::Slid {
        id: "brightness".into(),
        value: 40,
        done,
    };
    t.panel.event(slid(false));
    t.panel.event(slid(true));
    // It stays where the person left it, though the light has not said so yet.
    t.done();
    assert!(t.seen().contains(r#""value":40"#));
    t.panel.typed("空调");
    t.panel.event(button("climate.ac", "warmer"));
    t.panel.event(button("climate.ac", "more"));
    let option = "off".into();
    t.panel.event(Event::Chosen {
        id: "mode".into(),
        option,
    });
    let on = false;
    t.panel.event(Event::Switched {
        id: "press".into(),
        on,
    });
    t.done();
    t.seen();
    let calls = [
        r#"turn_on "light.dim" {"brightness_pct":40}"#,
        r#"set_temperature "climate.ac" {"temperature":24.5}"#,
        r#"set_hvac_mode "climate.ac" {"hvac_mode":"off"}"#,
        r#"turn_off "climate.ac" {}"#,
    ];
    assert_eq!(t.calls(), calls);
}

#[test]
fn favourites_are_first_and_kept() {
    let mut t = Test::new();
    assert!(
        t.seen().contains("客厅"),
        "with none there is the first area"
    );
    assert_eq!(t.panel.rows.len(), 1);
    let more = Event::RowButton {
        list: "list".into(),
        row: "light.main".into(),
        button: "more".into(),
    };
    t.panel.event(more);
    let on = true;
    t.panel.event(Event::Switched {
        id: "favorite".into(),
        on,
    });
    assert_eq!(t.folder.0.chosen().favorites, ["light.main"]);
    t.act("back");
    assert!(t.seen().contains(r#""chosen":"favorites""#));
    let option = "nowhere".into();
    t.panel.event(Event::Chosen {
        id: "from".into(),
        option,
    });
    assert_eq!(t.panel.rows.len(), 3);
}

#[test]
fn an_area_stays_the_chosen_one_when_the_others_change() {
    let mut t = Test::new();
    let area = |id: &str| json!({"area_id": id, "name": id});
    let have = |t: &mut Test, ids: &[&str]| {
        t.house.state().areas = ids.iter().map(|id| area(id)).collect();
        t.house.tell(json!({"event_type": "area_registry_updated"}));
        let ids: Vec<String> = ids.iter().map(|id| id.to_string()).collect();
        t.wait(|v| v.home.areas.iter().map(|a| &a.id).eq(&ids));
    };
    have(&mut t, &["bath", "living", "attic"]);
    t.panel.event(Event::Chosen {
        id: "from".into(),
        option: "area-1".into(),
    });
    assert_eq!(t.panel.rows.len(), 1);
    have(&mut t, &["living", "attic"]);
    assert!(t.seen().contains(r#""chosen":"area-0""#));
    assert_eq!(t.panel.rows.len(), 1);
    have(&mut t, &["attic"]);
    assert_eq!(t.panel.rows.len(), 0, "it is gone, and the first is there");
}

/// FinalTools lets go of the pictures that a tree does not show.
#[test]
fn no_icon_is_blank_after_a_word_that_found_nothing() {
    let mut t = Test::new();
    let mut screen = shown_pictures::Screen::default();
    screen.take(&sent());
    let mut count = |text: &str| {
        t.panel.typed(text);
        screen.take(&sent());
        assert!(screen.blank().is_empty(), "{text}");
        screen.pictures().count()
    };
    let (all, few) = (count("灯"), count("灯灯灯"));
    assert!(few < all, "some are let go of on the way");
    assert_eq!(count("灯"), all);
}

#[test]
fn a_sentence_goes_to_assist_and_a_refusal_is_shown() {
    let mut t = Test::new();
    t.panel.typed("把灯都关了");
    let Ui::Actions { actions } = &t
        .panel
        .drawn
        .as_ref()
        .unwrap()
        .find("actions")
        .unwrap()
        .kind
    else {
        panic!("missing actions")
    };
    assert_eq!(actions[0].id, ASSIST);
    assert_eq!(actions[0].shortcut, "ctrl+j");
    t.act("assist");
    t.wait(|v| !v.thinking);
    assert!(t.seen().contains("Assist：已打开客厅灯"));
    assert_eq!(t.calls(), [r#""把灯都关了""#]);
    t.house.state().refuses = Some("a\tb".into());
    t.panel.typed("客厅主灯");
    t.act("first");
    t.done();
    assert!(t.seen().contains("没有执行，a b"));
}

/// A panel for who has no account, on a computer with this house around it.
fn nobody(house: &House, folder: &Temporary) -> (Panel, Receiver<()>) {
    let seen = Seen {
        name: "我的家".into(),
        address: house.address.clone(),
    };
    let (wake, woken) = channel();
    let fake = Fake {
        ways: ways(vec![seen], Some(house.clone())).0,
        wake,
        let_go: Arc::new(AtomicBool::new(true)),
    };
    let remote = ft_plugin_guest::Host::default().remote();
    let mut panel = Panel::new(remote, Box::new(fake), folder.0.clone());
    panel.draw();
    (panel, woken)
}

/// Goes on as the thread that draws does, until the tree has this.
fn until_seen(panel: &mut Panel, woken: &Receiver<()>, text: &str) {
    loop {
        let tree = panel.drawn.as_ref().unwrap();
        tree.check().unwrap();
        if serde_json::to_string(tree).unwrap().contains(text) {
            return;
        }
        let wait = Duration::from_secs(10);
        woken.recv_timeout(wait).expect("it does not come to that");
        panel.renewed();
    }
}

#[test]
fn who_is_not_signed_in_does_it_from_the_panel() {
    let (house, folder) = (furnished(), Temporary::new());
    let (mut panel, woken) = nobody(&house, &folder);
    until_seen(&mut panel, &woken, "我的家");
    panel.event(Event::RowClicked {
        list: "houses".into(),
        row: "house-0".into(),
    });
    until_seen(&mut panel, &woken, "主灯");
    assert!(folder.0.account().unwrap().address == house.address);
}

#[test]
fn what_opened_the_panel_is_not_done_in_a_house_that_is_signed_in_to_later() {
    let (house, folder) = (furnished(), Temporary::new());
    let (mut panel, woken) = nobody(&house, &folder);
    panel.event(Event::Entered {
        text: "客厅主灯".into(),
    });
    until_seen(&mut panel, &woken, "我的家");
    panel.event(Event::RowClicked {
        list: "houses".into(),
        row: "house-0".into(),
    });
    until_seen(&mut panel, &woken, "主灯");
    std::thread::sleep(Duration::from_millis(100));
    assert!(house.state().calls.is_empty());
}

#[test]
fn without_a_browser_the_address_is_there_to_be_copied() {
    let (house, folder) = (furnished(), Temporary::new());
    let (wake, woken) = channel();
    let mut ways = ways(Vec::new(), None).0;
    ways.browse = Arc::new(|_| false);
    let fake = Fake {
        ways,
        wake,
        let_go: Arc::new(AtomicBool::new(true)),
    };
    let remote = ft_plugin_guest::Host::default().remote();
    let mut panel = Panel::new(remote, Box::new(fake), folder.0.clone());
    panel.draw();
    panel.event(Event::Submitted {
        id: "address".into(),
        value: house.address.to_string(),
    });
    until_seen(&mut panel, &woken, "没能打开浏览器");
    let tree = panel.drawn.as_ref().unwrap();
    let page = tree.find("page").map(|n| n.kind.clone());
    assert!(matches!(page, Some(Ui::TextField { value, .. }) if value.starts_with("http")));
}

#[test]
fn a_token_is_pasted_where_nobody_can_read_it() {
    let (house, folder) = (furnished(), Temporary::new());
    let made = "a-token-the-person-made";
    house.state().made = Some(made.into());
    let (mut panel, woken) = nobody(&house, &folder);
    panel.act("token");
    panel.draw();
    until_seen(&mut panel, &woken, r#""masked":true"#);
    for (id, value) in [
        ("address", house.address.to_string()),
        ("token", made.into()),
    ] {
        panel.event(Event::Changed {
            id: id.into(),
            value,
        });
    }
    panel.event(Event::Acted {
        id: "actions".into(),
        action: "sign-in".into(),
    });
    until_seen(&mut panel, &woken, "主灯");
    assert!(folder.0.account().unwrap().key == Key::Made(made.into()));
    for (message, _) in sent() {
        assert!(!serde_json::to_string(&message).unwrap().contains(made));
    }
}

#[test]
fn a_connection_that_is_lost_is_told_and_what_was_known_stays() {
    let mut t = Test::new();
    t.house.state().signed_out = true;
    t.house.hang_up();
    t.wait(|v| v.status == Status::Not(Trouble::SignedOut));
    assert!(t.seen().contains("重新登录"));
}

#[test]
fn what_is_long_or_odd_is_cut() {
    assert_eq!(cut("a\nb", 9), "a b");
    assert_eq!(cut("一二三四", 3), "一二…");
    let long = format!("sensor.{}", "x".repeat(200));
    assert!(is_id(&row_id(&long)) && row_id("light.a") == "light.a");
}

#[test]
#[ignore = "writes the panels of the store's pictures: tools/shots.ps1"]
fn store_shots() {
    let Some(mut shots) = ft_plugin_run::shots::Shots::of("homeassistant") else {
        return;
    };
    let (house, folder) = (crate::house::furnished(), Temporary::new());
    folder.0.keep_account(&house.account());
    let remote = ft_plugin_guest::Host::default().remote();
    let mut panel = Panel::new(remote, fake(), folder.0.clone());
    until(panel.link.as_ref().unwrap(), |v| {
        v.known && v.home.areas.len() == 4
    });
    let mut shoot = |panel: &mut Panel, name: &str, text: &str| {
        panel.typed(text);
        shots.take(sent());
        shots.save(name, text);
    };
    shoot(&mut panel, "room", "");
    shoot(&mut panel, "find", "灯");
    panel.typed("空调");
    panel.act_on("climate.living", "more");
    panel.draw();
    shots.take(sent());
    shots.save("one", "空调");
}
