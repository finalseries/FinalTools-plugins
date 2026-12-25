//! The release program run by FinalTools' own host (`ft-plugin-run`), against a Roon Server that is part of the test: it
//! connects with the record it is given, shows what plays, does what is pressed, and ends by itself. Started without a
//! panel, it has its hotkeys.
#![cfg(windows)]

mod core;

use std::time::{Duration, Instant};

use core::{zone, Core, ID, TOKEN};
use ft_plugin_guest::core::protocol::SaveOutcome;
use ft_plugin_guest::core::ui::{Event, Kind, Tree};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};
use roon::kept::{Kept, Store};
use roon::keys::{Combo, Keys};
use serde_json::json;

/// The text of a component, when it is there and has one.
fn text(tree: &Tree, id: &str) -> Option<String> {
    match &tree.find(id)?.kind {
        Kind::Text { text, .. } => Some(text.clone()),
        _ => None,
    }
}

struct Panel {
    run: Run,
    tree: Tree,
    pictures: usize,
}

impl Panel {
    fn take(&mut self, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Ui(newer) => self.tree = newer,
                Action::Picture { .. } => self.pictures += 1,
                Action::Save { request, .. } => {
                    let more = self.run.tell(|h| h.saved(request, SaveOutcome::Saved));
                    self.take(more);
                }
                _ => {}
            }
        }
    }

    /// Waits until the panel is as `done` says. What is typed in the input window, the same again and again, has the
    /// host look at what the plug-in's own thread sent.
    fn until(&mut self, done: impl Fn(&Panel) -> bool) {
        self.until_typed(done, "");
    }

    fn until_typed(&mut self, done: impl Fn(&Panel) -> bool, typed: &str) {
        let by = Instant::now() + Duration::from_secs(10);
        while !done(self) {
            assert!(Instant::now() < by, "{:?}", self.tree);
            std::thread::sleep(Duration::from_millis(10));
            let actions = self.run.tell(|h| h.input(typed));
            self.take(actions);
        }
    }

    fn click(&mut self, id: &str) {
        assert!(self.tree.find(id).is_some(), "{id} in {:?}", self.tree);
        let event = Event::Clicked { id: id.into() };
        let actions = self.run.tell(|h| h.event(event));
        self.take(actions);
    }
}

#[test]
fn it_plays_and_ends() {
    let exe = build("roon");
    let core = Core::new();
    let kept = Kept {
        server: Some(ID.into()),
        at: Some(core.at()),
        tokens: [(ID.into(), TOKEN.into())].into(),
        output: None,
        ..Kept::default()
    };
    let server = std::thread::spawn(move || {
        let mut song = zone(1, "playing", "歌", 30);
        song["is_seek_allowed"] = json!(true);
        let (mut guest, zones) = core.listener(json!([song]));
        let cover = guest.asked("com.roonlabs.image:1/get_image");
        guest.picture(&cover, include_bytes!("../../../testdata/photo.jpg"));
        let seek = guest.asked("com.roonlabs.transport:2/seek");
        assert_eq!(seek.json()["seconds"], 90);
        guest.complete(&seek, "Success", None);
        let pause = guest.asked("com.roonlabs.transport:2/control");
        assert_eq!(pause.json()["control"], "pause");
        guest.complete(&pause, "Success", None);
        let paused = json!({"zones_changed": [zone(1, "paused", "歌", 30)]});
        guest.go_on(&zones, "Changed", paused);
        let louder = guest.asked("com.roonlabs.transport:2/change_volume");
        assert_eq!(louder.json()["value"], 31.0);
        guest.complete(&louder, "Success", None);
        let louder = json!({"zones_changed": [zone(1, "paused", "歌", 31)]});
        guest.go_on(&zones, "Changed", louder);
        let search = guest.asked("com.roonlabs.browse:1/browse");
        assert_eq!(search.json()["input"], "专辑");
        let list = json!({"title": "Search", "level": 0, "count": 1});
        let found = json!({"action": "list", "list": list});
        guest.complete(&search, "Success", Some(found));
        let load = guest.asked("com.roonlabs.browse:1/load");
        let items = json!([{"title": "一张专辑", "item_key": "1:0", "hint": "list"}]);
        let found = json!({"list": list, "items": items});
        guest.complete(&load, "Success", Some(found));
        assert_eq!(guest.next(), None);
    });
    let began = Instant::now();
    let (run, actions) = Run::open(&exe, Record::Data(kept.write()));
    println!("first tree after {} ms", began.elapsed().as_millis());
    let first = actions.iter().find_map(|a| match a {
        Action::Ui(tree) => Some(tree.clone()),
        _ => None,
    });
    let mut panel = Panel {
        run,
        tree: first.expect("a tree"),
        pictures: 0,
    };
    panel.take(actions);
    panel.until(|p| p.pictures == 1 && p.tree.find("cover").is_some());
    println!("all of it after {} ms", began.elapsed().as_millis());
    assert_eq!(text(&panel.tree, "title").unwrap(), "歌");
    let (id, value, done) = ("seek.1".into(), 90, true);
    let slid = Event::Slid { id, value, done };
    let actions = panel.run.tell(|h| h.event(slid));
    panel.take(actions);
    panel.click("pause.0");
    panel.until(|p| p.tree.find("play.0").is_some());
    panel.click("up.1");
    panel.until(|p| text(&p.tree, "volume.1").unwrap() == "音箱1  31");
    // As typed after the keyword, and then Enter, which is the first of the actions.
    let first = |tree: &Tree| match &tree.find("actions").unwrap().kind {
        Kind::Actions { actions } => actions[0].id.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(first(&panel.tree), "play.0");
    panel.until_typed(|p| first(&p.tree) == "search", "专辑");
    let (id, action) = ("actions".into(), "search".into());
    let enter = Event::Acted { id, action };
    let actions = panel.run.tell(|h| h.event(enter));
    panel.take(actions);
    panel.until_typed(|p| p.tree.find("found").is_some(), "专辑");
    println!("private memory: {} KB", panel.run.memory() >> 10);
    panel.run.tell(|h| h.close());
    panel.run.quit();
    server.join().unwrap();
}

/// Whether this process could have the hotkey, which it gives back at once.
fn free(combo: Combo) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS,
    };
    // SAFETY: no pointers. Both calls are on this thread, to which the hotkey belongs in between.
    unsafe {
        let mods = HOT_KEY_MODIFIERS(combo.mods);
        let got = RegisterHotKey(None, 1, mods, combo.key.into()).is_ok();
        got && UnregisterHotKey(None, 1).is_ok()
    }
}

#[test]
fn its_hotkeys_are_there_from_the_start_and_go_with_it() {
    let exe = build("roon");
    // No keyboard has it.
    let next = "Ctrl+Alt+Shift+Win+F22";
    let combo = Combo::read(next).unwrap();
    let keys = Keys {
        next: next.into(),
        ..Keys::default()
    };
    let kept = Kept {
        keys,
        ..Kept::default()
    };
    assert!(free(combo));
    let mut run = Run::start(&exe, |folder| {
        assert!(Store::new(folder.into()).write(&kept));
    });
    // It has them before it hears of anything. To look any sooner would be to take them from it.
    run.tell(|h| h.theme(false));
    assert!(!free(combo));
    let memory = run.memory() >> 10;
    println!("private memory in the background: {memory} KB");
    assert!(memory < 10 << 10);
    run.quit();
    assert!(free(combo));
}
