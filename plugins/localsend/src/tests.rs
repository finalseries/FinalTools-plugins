//! Two of them on this computer, that send to each other over real connections. The panel is worked as a person would.

use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use ft_plugin_guest::core::ui::{DroppedFile, Event, Kind, Tree};

use crate::client::{Address, Client, Load};
use crate::desktop::Answer;
use crate::http::encode;
use crate::hub::{Hub, Listen, Stage};
use crate::proto::{Accepted, FileInfo, Offer, MAX_MESSAGE};
use crate::settings::{Settings, Store, Trusted};
use crate::testing::{lock, until, Folder, Person};
use crate::tls::{hex, Identity};

/// One computer.
struct Side {
    hub: Arc<Hub>,
    person: Arc<Person>,
    folder: Folder,
}

impl Side {
    /// Whose person answers so.
    fn new(alias: &str, answer: Option<Answer>) -> Side {
        let folder = Folder::new();
        let (own, to) = (folder.0.join("own"), folder.0.join("收到"));
        std::fs::create_dir(&own).unwrap();
        let store = Store::new(own);
        store.keep(&Settings {
            alias: alias.into(),
            folder: Some(to),
            ..Settings::default()
        });
        let person = Arc::new(Person::default());
        *lock(&person.answer) = answer;
        let hub = Hub::new(store, Box::new(person.clone()), Listen::HERE);
        Side {
            hub,
            person,
            folder,
        }
    }

    fn port(&self) -> u16 {
        self.hub.info().unwrap().port
    }

    fn at(&self) -> Address {
        Address {
            ip: Ipv4Addr::LOCALHOST.into(),
            port: self.port(),
            secure: true,
        }
    }

    fn file(&self, name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path = self.folder.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn got(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.folder.0.join("收到").join(name)).ok()
    }

    fn drop(&self, paths: &[&Path]) {
        let count = self.hub.state().view.items.len();
        let file = |path: &&Path| {
            let about = serde_json::json!({
                "file": 1,
                "name": path.file_name().unwrap().to_str().unwrap(),
                "size": 1,
                "path": path,
            });
            serde_json::from_value::<DroppedFile>(about).unwrap()
        };
        self.hub.event(Event::Dropped {
            id: "drop".into(),
            files: paths.iter().map(file).collect(),
        });
        until("the files are chosen", || {
            let state = self.hub.state();
            !state.view.reading && state.view.items.len() > count
        });
    }

    /// Finds the other by its address, and presses its row.
    fn send_to(&self, other: &Side) {
        let (ip, port) = (other.at().ip, other.port());
        assert!(self.hub.meet(ip, port));
        let own = other.hub.identity().unwrap().fingerprint();
        let row = {
            let state = self.hub.state();
            let device = state.devices.iter().find(|d| d.fingerprint == own);
            format!("d{}", device.unwrap().id)
        };
        self.hub.event(Event::RowClicked {
            list: "devices".into(),
            row,
        });
    }

    fn click(&self, id: &str) {
        self.hub.event(Event::Clicked { id: id.into() });
    }

    /// The newest transfer's.
    fn stage(&self) -> Option<Stage> {
        Some(self.hub.state().transfers.first()?.stage.clone())
    }

    fn over(&self) -> Stage {
        until("a transfer is over", || {
            self.stage().is_some_and(|s| s.over())
        });
        self.stage().unwrap()
    }

    fn tree(&self) -> Tree {
        let tree = crate::panel::draw(&self.hub.state());
        tree.check().unwrap();
        tree
    }

    fn row(&self, id: &str) -> Vec<ft_plugin_guest::core::ui::ListRow> {
        match self.tree().find(id).map(|n| n.kind.clone()) {
            Some(Kind::List { rows }) => rows,
            other => panic!("{other:?}"),
        }
    }
}

impl Drop for Side {
    fn drop(&mut self) {
        self.hub.quit();
    }
}

fn failed(why: &str) -> Stage {
    Stage::Failed(why.into())
}

/// Something of so many bytes in which no part is like another.
fn bytes(count: usize) -> Vec<u8> {
    (0..count)
        .map(|i| (i ^ (i >> 8) ^ (i >> 16)) as u8)
        .collect()
}

#[test]
fn files_and_folders_arrive_as_they_were() {
    let (a, b) = (Side::new("甲", None), Side::new("乙", Some(Answer::Yes)));
    let large = bytes(3_000_001);
    let one = a.file("一 二.bin", &large);
    a.file("相册/春/花.jpg", b"flower");
    a.file("相册/空.txt", b"");
    a.file("别的/花.jpg", b"other");
    let long_ago = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    let file = std::fs::File::options().write(true).open(&one).unwrap();
    file.set_modified(long_ago).unwrap();
    drop(file);
    // A folder of this name is there already.
    b.file("收到/相册/旧.txt", b"old");
    a.drop(&[&one, &a.folder.0.join("相册")]);
    assert_eq!(a.row("items").len(), 3);
    a.send_to(&b);
    assert_eq!((a.over(), b.over()), (Stage::Done, Stage::Done));
    assert_eq!(b.got("一 二.bin").unwrap(), large);
    assert_eq!(b.got("相册 (2)/春/花.jpg").unwrap(), b"flower");
    assert_eq!(b.got("相册 (2)/空.txt").unwrap(), b"");
    assert_eq!(b.got("相册/旧.txt").unwrap(), b"old");
    let at = b.folder.0.join("收到").join("一 二.bin");
    assert_eq!(at.metadata().unwrap().modified().unwrap(), long_ago);
    let asked = lock(&b.person.asked)[0].clone();
    assert_eq!((asked.who.as_str(), asked.files.len()), ("甲", 3));
    assert!(asked.known);
    assert_eq!(asked.size, 3_000_007);
    until("a note", || lock(&b.person.arrived).len() == 1);
    until("the folder", || lock(&b.person.revealed).len() == 1);
    // Again: nothing that is there is written over.
    a.click("clear");
    a.drop(&[&one]);
    a.send_to(&b);
    until("a second one", || b.hub.state().transfers.len() == 2);
    assert_eq!((a.over(), b.over()), (Stage::Done, Stage::Done));
    assert_eq!(b.got("一 二 (2).bin").unwrap(), large);
    assert_eq!(b.row("past").len(), 2);
}

#[test]
fn text_is_shown_and_not_stored() {
    let (a, b) = (Side::new("甲", None), Side::new("乙", None));
    // The files wait while there is text.
    let file = a.file("a.txt", b"a");
    a.drop(&[&file]);
    a.hub.typed(" 你好\n世界 ".into());
    a.tree();
    a.send_to(&b);
    assert_eq!((a.over(), b.over()), (Stage::Done, Stage::Done));
    until("a message", || lock(&b.person.messages).len() == 1);
    let said = ("甲".to_string(), " 你好\n世界 ".to_string());
    assert_eq!(lock(&b.person.messages)[0], said);
    until("a copy", || lock(&b.person.copied).len() == 1);
    assert!(lock(&b.person.asked).is_empty());
    assert!(!b.folder.0.join("收到").exists());
    assert_eq!(b.row("past")[0].buttons.len(), 1);
    // One that is too long for a message comes as a file.
    let long = "长".repeat(MAX_MESSAGE);
    *lock(&b.person.answer) = Some(Answer::Yes);
    a.hub.typed(long.clone());
    a.tree();
    a.send_to(&b);
    until("a file", || b.hub.state().transfers.len() == 2);
    assert_eq!((a.over(), b.over()), (Stage::Done, Stage::Done));
    let at = b.hub.state().transfers[0].at.clone().unwrap();
    assert_eq!(std::fs::read_to_string(at).unwrap(), long);
}

#[test]
fn a_no_is_a_no_and_a_yes_can_be_for_always() {
    let (a, b) = (Side::new("甲", None), Side::new("乙", Some(Answer::No)));
    let file = a.file("a.txt", b"a");
    a.drop(&[&file]);
    a.send_to(&b);
    assert_eq!(a.over(), failed("对方没有接收"));
    assert!(b.hub.state().transfers.is_empty());
    *lock(&b.person.answer) = Some(Answer::Always);
    let row = a.row("past")[0].id.clone();
    let again = Event::RowButton {
        list: "past".into(),
        row,
        button: "again".into(),
    };
    a.hub.event(again);
    assert_eq!((a.over(), b.over()), (Stage::Done, Stage::Done));
    assert_eq!(a.hub.state().transfers.len(), 1);
    // Nobody is asked any more, and it is kept.
    *lock(&b.person.answer) = Some(Answer::No);
    a.send_to(&b);
    until("a second one", || b.hub.state().transfers.len() == 2);
    assert_eq!((a.over(), b.over()), (Stage::Done, Stage::Done));
    assert_eq!(lock(&b.person.asked).len(), 2);
    assert_eq!(b.hub.store.settings().unwrap().trusted.len(), 1);
    b.click("settings");
    let remove = Event::RowButton {
        list: "trusted".into(),
        row: b.row("trusted")[0].id.clone(),
        button: "remove".into(),
    };
    b.hub.event(remove);
    assert!(b.hub.store.settings().unwrap().trusted.is_empty());
    a.send_to(&b);
    until("a no", || a.stage() == Some(failed("对方没有接收")));
}

#[test]
fn a_question_goes_when_the_sender_does() {
    let (a, b) = (Side::new("甲", None), Side::new("乙", None));
    let file = a.file("a.txt", b"a");
    a.drop(&[&file]);
    a.send_to(&b);
    until("a question", || lock(&b.person.asked).len() == 1);
    // There is room for one at a time.
    let c = Side::new("丙", None);
    c.drop(&[&file]);
    c.send_to(&b);
    assert_eq!(c.over(), failed("对方正忙着和别的设备传，稍后再试"));
    assert_eq!(a.stage(), Some(Stage::Waiting));
    let id = a.hub.state().transfers[0].id;
    a.click(&format!("stop{id}"));
    assert_eq!(a.over(), failed("已取消"));
    until("no question", || b.person.left.load(Ordering::Relaxed));
    *lock(&b.person.answer) = Some(Answer::Yes);
    until("room again", || {
        matches!(b.hub.state().slot, crate::server::Slot::Free)
    });
    a.send_to(&b);
    assert_eq!((a.over(), b.over()), (Stage::Done, Stage::Done));
}

/// What a program sends that is not this one.
struct Raw {
    client: Client,
    identity: Identity,
}

impl Raw {
    fn new(to: &Side) -> Raw {
        let identity = Identity::new().unwrap();
        let client = Client::new(&identity, to.at(), None, Arc::default());
        Raw { client, identity }
    }

    fn ask(&mut self, path: &str, body: &[u8]) -> (u16, Vec<u8>) {
        let answer = self.client.ask(path, Load::Json(body), None).unwrap();
        (answer.status, answer.body)
    }

    fn offer(&mut self, files: &[(&str, u64, Option<String>)]) -> Vec<u8> {
        let of = |(name, size, sha256): &(&str, u64, Option<String>)| {
            let file = FileInfo {
                id: (*name).into(),
                file_name: (*name).into(),
                size: *size,
                file_type: "text/plain".into(),
                sha256: sha256.clone(),
                preview: None,
                metadata: None,
            };
            ((*name).to_string(), file)
        };
        let info = serde_json::json!({
            "alias": "别的程序",
            "version": "2.0",
            "fingerprint": self.identity.fingerprint(),
            "port": 9,
            "protocol": "https",
        });
        let offer = Offer {
            info: serde_json::from_value(info).unwrap(),
            files: files.iter().map(of).collect(),
        };
        serde_json::to_vec(&offer).unwrap()
    }

    fn accepted(&mut self, files: &[(&str, u64, Option<String>)]) -> Accepted {
        let offer = self.offer(files);
        let (status, body) = self.ask("prepare-upload", &offer);
        assert_eq!(status, 200);
        serde_json::from_slice(&body).unwrap()
    }
}

fn upload(accepted: &Accepted, file: &str) -> String {
    let token = &accepted.files[file];
    let session = &accepted.session_id;
    format!(
        "upload?sessionId={session}&fileId={}&token={token}",
        encode(file)
    )
}

#[test]
fn a_damaged_file_may_come_again_and_a_wrong_one_is_not_kept() {
    let b = Side::new("乙", Some(Answer::Yes));
    let sum = hex(ring::digest::digest(&ring::digest::SHA256, b"right").as_ref());
    let mut raw = Raw::new(&b);
    let accepted = raw.accepted(&[("a.txt", 5, Some(sum)), ("b.txt", 5, None)]);
    let a = upload(&accepted, "a.txt");
    assert_eq!(raw.ask(&a, b"wrong").0, 422);
    assert_eq!(b.got("a.txt"), None);
    assert_eq!(raw.ask(&a, b"right").0, 200);
    // Each comes once, with its own token, to its own session.
    assert_eq!(raw.ask(&a, b"right").0, 403);
    let other = a.replace("a.txt", "b.txt");
    let mut raw = Raw::new(&b);
    assert_eq!(raw.ask(&other, b"right").0, 403);
    let mut raw = Raw::new(&b);
    let of_none = upload(&accepted, "b.txt").replace(&accepted.session_id, "x");
    assert_eq!(raw.ask(&of_none, b"right").0, 403);
    let mut raw = Raw::new(&b);
    assert_eq!(raw.ask(&upload(&accepted, "b.txt"), b"longer").0, 500);
    assert_eq!(b.over(), failed("2 个里有 1 个没有收到"));
    let there = std::fs::read_dir(b.folder.0.join("收到")).unwrap();
    assert_eq!(there.count(), 1);
    // The session is over.
    let mut raw = Raw::new(&b);
    assert_eq!(raw.ask(&a, b"right").0, 403);
}

#[test]
fn names_cannot_lead_out_of_the_folder() {
    let b = Side::new("乙", Some(Answer::Yes));
    let mut raw = Raw::new(&b);
    let bad = ["../../out.txt", "C:\\out.txt", "a/../../CON.txt"];
    let files: Vec<_> = bad.iter().map(|name| (*name, 1, None)).collect();
    let accepted = raw.accepted(&files);
    for name in bad {
        assert_eq!(raw.ask(&upload(&accepted, name), b"x").0, 200, "{name}");
    }
    assert_eq!(b.over(), Stage::Done);
    let names = |path: &Path| -> Vec<String> {
        let all = std::fs::read_dir(path).unwrap().flatten();
        all.map(|e| e.file_name().into_string().unwrap()).collect()
    };
    let mut there = names(&b.folder.0);
    there.sort();
    assert_eq!(there, ["own", "收到"]);
    assert!(names(&b.folder.0.join("收到")).len() >= 2);
}

#[test]
fn who_says_to_be_another_is_not_believed() {
    let b = Side::new("乙", Some(Answer::Yes));
    let (mut raw, other) = (Raw::new(&b), Identity::new().unwrap());
    let own = raw.identity.fingerprint();
    let offer = raw.offer(&[("a.txt", 1, None)]);
    let offer = String::from_utf8(offer).unwrap();
    let lie = offer.replace(&own, &other.fingerprint());
    assert_eq!(raw.ask("prepare-upload", lie.as_bytes()).0, 403);
    assert!(lock(&b.person.asked).is_empty());
    // Nor is one in the list that only says that it is there.
    let info = serde_json::json!({
        "alias": "假的", "version": "2.1", "fingerprint": other.fingerprint(),
        "port": 9, "protocol": "https",
    });
    let (status, _) = raw.ask("register", info.to_string().as_bytes());
    assert_eq!(status, 200);
    assert!(b.hub.state().devices.is_empty());
    let mut true_one = info.clone();
    true_one["fingerprint"] = own.clone().into();
    raw.ask("register", true_one.to_string().as_bytes());
    assert_eq!(b.hub.state().devices[0].fingerprint, own);
    assert_eq!(raw.ask("prepare-upload", b"{").0, 400);
    assert_eq!(Raw::new(&b).ask("else", b"").0, 404);
}

#[test]
fn a_transfer_can_be_cancelled_from_either_side() {
    let b = Side::new("乙", Some(Answer::Yes));
    let mut raw = Raw::new(&b);
    let accepted = raw.accepted(&[("a.txt", 1, None)]);
    // Another session's name does nothing.
    raw.ask("cancel?sessionId=x", b"");
    assert_eq!(b.stage(), Some(Stage::Moving));
    raw.ask(&format!("cancel?sessionId={}", accepted.session_id), b"");
    assert_eq!(b.stage(), Some(failed("对方取消了")));
    assert_eq!(raw.ask(&upload(&accepted, "a.txt"), b"x").0, 403);
    let mut raw = Raw::new(&b);
    let accepted = raw.accepted(&[("a.txt", 1, None)]);
    b.tree();
    let id = b.hub.state().transfers[0].id;
    b.click(&format!("stop{id}"));
    assert_eq!(b.stage(), Some(failed("已取消")));
    assert_eq!(raw.ask(&upload(&accepted, "a.txt"), b"x").0, 403);
}

#[test]
fn the_receiver_can_stop_what_comes_in_the_middle() {
    let (a, b) = (Side::new("甲", None), Side::new("乙", Some(Answer::Yes)));
    let file = a.folder.0.join("large.bin");
    // Large enough not to be over at once, and it takes no room.
    std::fs::File::create(&file)
        .unwrap()
        .set_len(4 << 30)
        .unwrap();
    a.drop(&[&file]);
    a.send_to(&b);
    until("some of it is there", || {
        let state = b.hub.state();
        let first = state.transfers.first();
        first.is_some_and(|t| t.moved.load(Ordering::Relaxed) > 1 << 20)
    });
    a.tree();
    b.tree();
    let id = b.hub.state().transfers[0].id;
    b.click(&format!("stop{id}"));
    assert_eq!(b.stage(), Some(failed("已取消")));
    assert!(matches!(a.over(), Stage::Failed(_)));
    until("nothing of it is left", || {
        std::fs::read_dir(b.folder.0.join("收到")).unwrap().count() == 0
    });
}

#[test]
fn a_file_that_changed_is_not_sent() {
    let (a, b) = (Side::new("甲", None), Side::new("乙", Some(Answer::Yes)));
    let (one, two) = (a.file("1.txt", b"one"), a.file("2.txt", b"two"));
    a.drop(&[&one, &two]);
    std::fs::write(&one, "longer").unwrap();
    a.send_to(&b);
    assert_eq!(a.over(), failed("有 1 个文件没有传过去，其余的传完了"));
    assert_eq!(b.got("2.txt").unwrap(), b"two");
    assert_eq!(b.got("1.txt"), None);
    // The other does not wait for what does not come.
    assert_eq!(b.over(), failed("对方取消了"));
    a.click("clear");
    a.drop(&[&one]);
    a.send_to(&b);
    assert_eq!(a.over(), Stage::Done);
    assert_eq!(b.got("1.txt").unwrap(), b"longer");
}

#[test]
fn nothing_is_taken_when_that_is_off() {
    let (a, b) = (Side::new("甲", None), Side::new("乙", Some(Answer::Yes)));
    let file = a.file("a.txt", b"a");
    a.drop(&[&file]);
    b.hub.state().settings.receive = false;
    a.send_to(&b);
    assert_eq!(a.over(), failed("对方没有接收"));
    assert!(lock(&b.person.asked).is_empty());
    // With no panel it is not there at all then.
    let off = |on| Event::Switched {
        id: "receive".into(),
        on,
    };
    b.hub.event(off(false));
    assert!(b.hub.info().is_none());
    assert!(!b.hub.store.settings().unwrap().receive);
    b.hub.event(off(true));
    assert!(b.hub.info().is_some());
}

#[test]
fn before_the_first_use_it_is_not_there() {
    let folder = Folder::new();
    let person = Arc::new(Person::default());
    let hub = Hub::new(Store::new(folder.0.clone()), Box::new(person), Listen::HERE);
    assert!(hub.info().is_none());
    assert_eq!(std::fs::read_dir(&folder.0).unwrap().count(), 0);
}

#[test]
fn every_state_of_the_panel_can_be_shown() {
    let (a, b) = (Side::new("甲", None), Side::new("乙", None));
    a.tree();
    assert!(a.tree().find("none").is_some());
    let field = |id: &str, value: &str| Event::Submitted {
        id: id.into(),
        value: value.into(),
    };
    a.hub.event(field("address", "书房"));
    assert!(a.tree().find("note").is_some());
    a.hub
        .event(field("address", &format!("127.0.0.1：{}", b.port())));
    until("the device is there", || !a.hub.state().devices.is_empty());
    assert_eq!(a.row("devices")[0].title, "乙");
    assert!(a.row("devices")[0].buttons.is_empty());
    a.hub.event(Event::RowClicked {
        list: "devices".into(),
        row: a.row("devices")[0].id.clone(),
    });
    assert!(a.hub.state().transfers.is_empty());
    assert!(a.tree().find("note").is_some());
    let many: Vec<_> = (0..60)
        .map(|i| a.file(&format!("多/{i}.txt"), b"x"))
        .collect();
    a.drop(&[many[0].parent().unwrap()]);
    assert_eq!(a.row("items").len(), 50);
    a.hub.event(Event::RowButton {
        list: "items".into(),
        row: "i0".into(),
        button: "remove".into(),
    });
    assert_eq!(a.hub.state().view.items.len(), 59);
    let device = a.hub.state().devices[0].clone();
    a.hub.change(|state| {
        for stage in [Stage::Waiting, Stage::Pin(false), Stage::Pin(true)] {
            let mut transfer = crate::hub::Transfer::new(true, "丙", "a.txt".into(), 1);
            transfer.stage = stage;
            transfer.job = Some((device.clone(), crate::hub::Cargo::Text("x".into())));
            state.add(transfer);
        }
        state.view.deaf = true;
        state.view.looking = true;
        state.view.reading = true;
    });
    // The oldest first, and what is typed for one never goes to another.
    let ids: Vec<u64> = a.hub.state().transfers.iter().map(|t| t.id).collect();
    let field = |id: u64| format!("pin{id}");
    assert!(a.tree().find(&field(ids[0])).is_none());
    assert!(a.tree().find(&field(ids[1])).is_some());
    a.hub.event(Event::Changed {
        id: field(ids[1]),
        value: "12".into(),
    });
    a.click(&format!("go{}", ids[0]));
    assert_eq!(a.hub.state().transfers[0].stage, Stage::Pin(true));
    a.click(&format!("stop{}", ids[1]));
    let shown = a.tree().find(&field(ids[0])).unwrap().kind.clone();
    assert!(matches!(shown, Kind::TextField { value, .. } if value.is_empty()));
    a.click(&format!("stop{}", ids[0]));
    assert!(a.tree().find(&field(ids[0])).is_none());
    // Each that is on its way can be stopped.
    a.hub.change(|state| {
        for _ in 0..5 {
            state.add(crate::hub::Transfer::new(true, "丙", "a.txt".into(), 1));
        }
    });
    let more = a.row("more");
    assert_eq!(more.len(), 2);
    a.hub.event(Event::RowButton {
        list: "more".into(),
        row: more[0].id.clone(),
        button: "stop".into(),
    });
    assert_eq!(a.row("more").len(), 1);
    // There is an end to it, before any would not be shown.
    a.hub.change(|state| {
        for _ in 0..15 {
            state.add(crate::hub::Transfer::new(true, "丙", "a.txt".into(), 1));
        }
        state.view.note = None;
        state.view.items = Arc::new(vec![crate::hub::Item {
            path: "a.txt".into(),
            name: "a.txt".into(),
            size: 1,
        }]);
    });
    let count = a.hub.state().transfers.len();
    a.hub.event(Event::RowClicked {
        list: "devices".into(),
        row: a.row("devices")[0].id.clone(),
    });
    assert_eq!(a.hub.state().transfers.len(), count);
    let note = a.hub.state().view.note.clone().unwrap();
    assert!(note.starts_with("同时最多传"), "{note}");
    assert_eq!(a.row("more").len(), 16);
    a.click("settings");
    a.tree();
    a.hub.state().settings.trusted.push(Trusted {
        fingerprint: "AB".repeat(32),
        alias: "手机".into(),
    });
    a.tree();
    a.hub.event(Event::Changed {
        id: "name".into(),
        value: "  客厅 ".into(),
    });
    *lock(&a.person.folder) = Some(a.folder.0.clone());
    a.click("to-change");
    until("a folder", || {
        a.hub.state().settings.folder == Some(a.folder.0.clone())
    });
    a.click("back");
    let kept = a.hub.store.settings().unwrap();
    assert_eq!(
        (kept.alias.as_str(), kept.folder),
        ("客厅", Some(a.folder.0.clone()))
    );
}

/// Each request's address, and how many bytes came with it.
type Asked = Arc<std::sync::Mutex<Vec<(String, usize)>>>;

/// A device without TLS that wants a PIN: its port, and what it was asked.
fn plain() -> (u16, Asked) {
    use crate::http::{Body, Conn, Head};
    use std::io::{BufReader, Write};
    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = Asked::default();
    let told = asked.clone();
    let answer = move |tcp| -> std::io::Result<()> {
        let mut wire = BufReader::new(Conn::Plain(tcp));
        while let Some(head) = Head::read(&mut wire)? {
            let length = head.length()?;
            let body = Body::new(&mut wire, length).all(1 << 20)?;
            let path = head.first[1].clone();
            lock(&told).push((path.clone(), body.len()));
            let (status, said) = if path.ends_with("/register") {
                let info = r#"{"alias":"旧平板","version":"2.0","fingerprint":"any","port":1}"#;
                (200, info)
            } else if path.contains("/prepare-upload") && !path.ends_with("?pin=12%2034") {
                (401, "{}")
            } else if path.contains("/prepare-upload") {
                (200, r#"{"sessionId":"s","files":{"0":"t"}}"#)
            } else {
                (200, "")
            };
            let length = said.len();
            let head = format!("HTTP/1.1 {status} x\r\nContent-Length: {length}\r\n\r\n");
            wire.get_mut().write_all((head + said).as_bytes())?;
        }
        Ok(())
    };
    std::thread::spawn(move || {
        for tcp in listener.incoming() {
            let _ = answer(tcp.unwrap());
        }
    });
    (port, asked)
}

#[test]
fn a_device_without_tls_can_want_a_pin() {
    let a = Side::new("甲", None);
    let (port, asked) = plain();
    let at = std::net::IpAddr::from(Ipv4Addr::LOCALHOST);
    assert!(a.hub.meet(at, port));
    let rows = a.row("devices");
    assert_eq!(rows[0].title, "旧平板");
    assert!(rows[0].subtitle.ends_with("未加密"));
    // Of the two files it wants only the first.
    let (one, two) = (a.file("1.txt", b"one"), a.file("2.txt", b"two!"));
    a.drop(&[&one, &two]);
    a.hub.event(Event::RowClicked {
        list: "devices".into(),
        row: rows[0].id.clone(),
    });
    let id = a.hub.state().transfers.first().unwrap().id;
    let pin = |value: &str| Event::Submitted {
        id: format!("pin{id}"),
        value: value.into(),
    };
    until("a PIN", || a.stage() == Some(Stage::Pin(false)));
    // Nothing yet.
    a.hub.event(pin(" "));
    assert_eq!(a.stage(), Some(Stage::Pin(false)));
    a.hub.event(pin("1"));
    until("another PIN", || a.stage() == Some(Stage::Pin(true)));
    a.hub.event(pin("12 34"));
    assert_eq!(a.over(), Stage::Done);
    let state = a.hub.state();
    assert_eq!((state.transfers.len(), state.transfers[0].total), (1, 3));
    drop(state);
    let last = lock(&asked).last().unwrap().clone();
    let path = "/api/localsend/v2/upload?sessionId=s&fileId=0&token=t";
    assert_eq!(last, (path.to_string(), 3));
    // One file alone is not the second, which it answers for: nothing is sent, and it does not count as done.
    a.click("clear");
    a.hub.change(|state| {
        let job = state.transfers[0].job.as_mut().unwrap();
        job.1 = crate::hub::Cargo::Files(Arc::default());
        state.transfers[0].stage = Stage::Pin(false);
    });
    a.hub.event(pin("12 34"));
    assert_eq!(a.over(), failed("对方的回应不对，没有传任何文件"));
    assert!(lock(&asked)
        .last()
        .unwrap()
        .0
        .contains("/cancel?sessionId=s"));
}

#[test]
fn what_is_left_out_of_a_folder_is_said() {
    let a = Side::new("甲", None);
    let deep = format!("夹/{}b.txt", "a/".repeat(30));
    a.file(&deep, b"b");
    a.file("夹/a.txt", b"a");
    a.drop(&[&a.folder.0.join("夹")]);
    assert_eq!(a.row("items").len(), 1);
    let note = a.hub.state().view.note.clone().unwrap();
    assert!(note.starts_with("有 1 项没有加进来"), "{note}");
}

#[test]
fn a_choice_made_for_an_earlier_panel_is_not_taken() {
    let a = Side::new("甲", None);
    let file = a.file("a.txt", b"a");
    *lock(&a.person.files) = vec![file];
    // The dialog opens, and by the time of its answer the panel is another one.
    let threads = Arc::strong_count(&a.hub);
    let open = lock(&a.person.files);
    a.click("files");
    assert!(Arc::strong_count(&a.hub) > threads);
    a.hub.close();
    drop(open);
    // Each thread that works on it has it.
    until("the choice is dealt with", || {
        Arc::strong_count(&a.hub) == threads
    });
    assert!(a.hub.state().view.items.is_empty());
    a.click("files");
    until("a file", || a.hub.state().view.items.len() == 1);
}

#[test]
fn a_body_nobody_asked_for_is_not_the_next_request() {
    use std::io::{Read, Write};
    let b = Side::new("乙", None);
    let identity = Identity::new().unwrap();
    let config = identity.client(None).unwrap();
    let tcp = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, b.port())).unwrap();
    let name = rustls::pki_types::ServerName::try_from("localhost").unwrap();
    let tls = rustls::ClientConnection::new(config, name).unwrap();
    let mut wire = rustls::StreamOwned::new(tls, tcp);
    let first = "GET /api/localsend/v2/info HTTP/1.1\r\nContent-Length: 5\r\n\r\nhello";
    let last = "GET /api/localsend/v2/info HTTP/1.1\r\nConnection: close\r\n\r\n";
    wire.write_all(format!("{first}{last}").as_bytes()).unwrap();
    let mut said = String::new();
    let _ = wire.read_to_string(&mut said);
    assert_eq!(said.matches("HTTP/1.1 200 OK").count(), 2, "{said}");
}

/// The panel for the store's pictures: `tools/shots.ps1`.
#[test]
#[ignore = "writes the panels the store's pictures are taken of"]
fn store_shots() {
    use crate::hub::{Cargo, Device, Transfer};
    use ft_plugin_guest::core::protocol::FromPlugin;
    use ft_plugin_run::shots::Shots;
    use std::time::{Duration, Instant};
    let Some(mut shots) = Shots::of("localsend") else {
        return;
    };
    let a = Side::new("书房的电脑", None);
    let mut shoot = |name| {
        let tree = a.tree();
        shots.take([(FromPlugin::Ui { tree }, vec![])]);
        shots.save(name, "");
    };
    let item = |name: &str, size| crate::hub::Item {
        path: name.into(),
        name: name.into(),
        size,
    };
    let items = Arc::new(vec![
        item("海边.jpg", 4_812_000),
        item("日落延时.mp4", 184_300_000),
        item("行程.pdf", 936_000),
    ]);
    let phone = a.hub.change(|state| {
        // Not where this test keeps things.
        state.settings.folder = Some("C:\\Users\\me\\Downloads".into());
        for (alias, model, last) in [
            ("我的手机", "iPhone", 23),
            ("客厅平板", "Pad", 31),
            ("MacBook", "macOS", 42),
        ] {
            let id = state.number();
            let at = Address {
                ip: Ipv4Addr::new(192, 168, 1, last).into(),
                port: 53317,
                secure: true,
            };
            state.devices.push(Device {
                id,
                alias: alias.into(),
                model: model.into(),
                at,
                fingerprint: alias.into(),
            });
        }
        state.view.items = items.clone();
        state.devices[0].clone()
    });
    shoot("send");
    a.hub.change(|state| {
        state.view.items = Arc::default();
        let mut text = Transfer::new(false, "我的手机", "文字".into(), 30);
        text.stage = Stage::Done;
        text.text = Some("晚上七点，老地方见".into());
        state.add(text);
        let mut came = Transfer::new(false, "MacBook", "12 个文件".into(), 58_200_000);
        came.stage = Stage::Done;
        came.at = Some("x".into());
        state.add(came);
        let mut out = Transfer::new(true, "我的手机", "3 个文件".into(), 190_048_000);
        out.stage = Stage::Moving;
        out.job = Some((phone, Cargo::Files(items)));
        out.moved.store(121_600_000, Ordering::Relaxed);
        out.since = Instant::now().checked_sub(Duration::from_secs(3));
        state.add(out);
    });
    shoot("moving");
}

#[test]
fn a_new_device_takes_the_place_of_one_that_is_gone() {
    let (a, b) = (Side::new("甲", None), Side::new("乙", None));
    a.hub.change(|state| {
        for last in 0..100 {
            let id = state.number();
            state.devices.push(crate::hub::Device {
                id,
                alias: "旧".into(),
                model: String::new(),
                at: Address {
                    ip: Ipv4Addr::new(192, 168, 1, last).into(),
                    port: 1,
                    secure: true,
                },
                fingerprint: last.to_string(),
            });
        }
    });
    assert!(a.hub.meet(b.at().ip, b.port()));
    let state = a.hub.state();
    assert_eq!(state.devices.len(), 100);
    assert_eq!(state.devices.last().unwrap().alias, "乙");
}
