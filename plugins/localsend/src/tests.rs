//! Two of them on this computer, that send to each other over real connections. The panel is worked as a person would, and
//! instead of the windows there is what they are told and what they say.

use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use ft_plugin_guest::core::ui::{Event, Kind, ListRow, Tree};

use crate::client::{Address, Client, Load};
use crate::desk::{About, Question};
use crate::http::encode;
use crate::hub::{Cargo, Device, Hub, Listen, Stage, Transfer};
use crate::proto::{Accepted, FileInfo, Offer, MAX_MESSAGE};
use crate::scene::{Act, Answer, Board, Face, Look, Meeting, PeerState, Scene};
use crate::settings::{Settings, Store};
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

    /// As it would be shown now.
    fn scene(&self) -> Scene {
        crate::desk::scene(&self.hub.state())
    }

    fn board(&self) -> Board {
        self.scene().board.unwrap()
    }

    fn picks(&self) -> Arc<Vec<crate::scene::Pick>> {
        self.hub.state().picks().all
    }

    /// Carries these to the window, which is there or opens.
    fn drop(&self, paths: &[&Path]) {
        if self.scene().board.is_none() {
            self.hub.open_window();
        }
        let before = self.hub.state().picks().count;
        let paths = paths.iter().map(|p| p.to_path_buf()).collect();
        self.hub.act(Act::Take(paths));
        until("the files are chosen", || {
            let state = self.hub.state();
            let reading = crate::desk::scene(&state).board.unwrap().reading;
            !reading && state.picks().count != before
        });
    }

    /// Finds the other by its address. Its number.
    fn finds(&self, other: &Side) -> u64 {
        assert!(self.hub.meet(other.at().ip, other.port()));
        let own = other.hub.identity().unwrap().fingerprint();
        let state = self.hub.state();
        let device = state.devices.iter().find(|d| d.fingerprint == own);
        device.unwrap().id
    }

    /// Finds the other, and presses it in the window.
    fn send_to(&self, other: &Side) {
        self.hub.act(Act::Send(self.finds(other)));
    }

    /// What the window says of its only device.
    fn peer(&self) -> PeerState {
        self.board().peers[0].state.clone()
    }

    fn newest(&self) -> u64 {
        self.hub.state().transfers[0].id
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

    fn rows(&self) -> Vec<ListRow> {
        match self.tree().find("rows").map(|n| n.kind.clone()) {
            Some(Kind::List { rows }) => rows,
            other => panic!("{other:?}"),
        }
    }

    fn row(&self, id: &str) {
        self.hub.event(Event::RowClicked {
            list: "rows".into(),
            row: id.into(),
        });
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
    let picks = a.picks();
    let about = |at: usize| (picks[at].name.as_str(), picks[at].size, picks[at].files);
    assert_eq!(about(0), ("一 二.bin", 3_000_001, None));
    assert_eq!(about(1), ("相册", 6, Some(2)));
    a.send_to(&b);
    assert_eq!((a.over(), b.over()), (Stage::Done, Stage::Done));
    assert_eq!(b.got("一 二.bin").unwrap(), large);
    assert_eq!(b.got("相册 (2)/春/花.jpg").unwrap(), b"flower");
    assert_eq!(b.got("相册 (2)/空.txt").unwrap(), b"");
    assert_eq!(b.got("相册/旧.txt").unwrap(), b"old");
    let at = b.folder.0.join("收到").join("一 二.bin");
    assert_eq!(at.metadata().unwrap().modified().unwrap(), long_ago);
    let asked = lock(&b.person.asked)[0].clone();
    assert_eq!((asked.0.as_str(), asked.1, asked.2.len()), ("甲", 3, 3));
    until("a card", || !lock(&b.person.came).is_empty());
    let first = lock(&b.person.came)[0].clone();
    assert!(first.starts_with(b.folder.0.join("收到")), "{first:?}");
    assert_eq!(a.peer(), PeerState::Done);
    // Again: nothing that is there is written over.
    a.hub.act(Act::Clear);
    assert_eq!(a.peer(), PeerState::Idle);
    a.drop(&[&one]);
    a.send_to(&b);
    until("a second one", || b.hub.state().transfers.len() == 2);
    assert_eq!((a.over(), b.over()), (Stage::Done, Stage::Done));
    assert_eq!(b.got("一 二 (2).bin").unwrap(), large);
}

#[test]
fn text_is_shown_and_not_stored() {
    let (a, b) = (Side::new("甲", None), Side::new("乙", None));
    a.hub.open_window();
    a.hub.act(Act::Words(" 你好\n世界 ".into()));
    a.send_to(&b);
    assert_eq!(a.over(), Stage::Done);
    until("a message", || lock(&b.person.messages).len() == 1);
    let said = ("甲".to_string(), " 你好\n世界 ".to_string());
    assert_eq!(lock(&b.person.messages)[0], said);
    assert!(lock(&b.person.asked).is_empty());
    assert!(!b.folder.0.join("收到").exists());
    // What was sent stands until there is something else to send.
    assert_eq!(a.peer(), PeerState::Done);
    a.hub.act(Act::Words("别的".into()));
    assert_eq!(a.peer(), PeerState::Idle);
    // One that is too long for a message comes as a file.
    let long = "长".repeat(MAX_MESSAGE);
    *lock(&b.person.answer) = Some(Answer::Yes);
    a.hub.act(Act::Words(long.clone()));
    a.send_to(&b);
    until("a file", || !b.hub.state().transfers.is_empty());
    assert_eq!((a.over(), b.over()), (Stage::Done, Stage::Done));
    let at = b.hub.state().transfers[0].at.clone().unwrap();
    assert_eq!(std::fs::read_to_string(at).unwrap(), long);
    // The files go before the text.
    let file = a.file("a.txt", b"a");
    a.drop(&[&file]);
    a.send_to(&b);
    until("the file", || b.got("a.txt").is_some());
}

#[test]
fn texts_that_nobody_reads_do_not_fill_the_screen() {
    let (a, b) = (Side::new("甲", None), Side::new("乙", None));
    b.person.reads_later.store(true, Ordering::Relaxed);
    a.hub.open_window();
    a.hub.act(Act::Words("在吗".into()));
    for _ in 0..3 {
        a.send_to(&b);
        assert_eq!(a.over(), Stage::Done);
    }
    a.send_to(&b);
    assert_eq!(a.over(), failed("对方正忙着和别的设备传，稍后再试"));
    let cards = b.scene().cards;
    assert_eq!(cards.len(), 3);
    b.hub.act(Act::Dismiss(cards[0].id));
    a.send_to(&b);
    assert_eq!(a.over(), Stage::Done);
}

#[test]
fn a_no_is_a_no_and_a_yes_can_be_for_always() {
    let (a, b) = (Side::new("甲", None), Side::new("乙", Some(Answer::No)));
    let file = a.file("a.txt", b"a");
    a.drop(&[&file]);
    a.send_to(&b);
    assert_eq!(a.over(), failed("对方没有接收"));
    assert!(b.hub.state().transfers.is_empty());
    until("no card", || b.scene().is_empty());
    let PeerState::Failed { id, short, .. } = a.peer() else {
        panic!("{:?}", a.peer());
    };
    assert_eq!(short, "没有接收 · 重试");
    *lock(&b.person.answer) = Some(Answer::Always);
    a.hub.act(Act::Again(id));
    assert_eq!((a.over(), b.over()), (Stage::Done, Stage::Done));
    assert_eq!(a.hub.state().transfers.len(), 1);
    // Nobody is asked any more, and it is kept.
    *lock(&b.person.answer) = Some(Answer::No);
    a.send_to(&b);
    until("a second one", || b.hub.state().transfers.len() == 2);
    assert_eq!((a.over(), b.over()), (Stage::Done, Stage::Done));
    assert_eq!(lock(&b.person.asked).len(), 2);
    assert_eq!(b.hub.store.settings().unwrap().trusted.len(), 1);
    b.hub.open_window();
    let friend = b.board().trusted[0].clone();
    assert_eq!(friend.alias, "甲");
    b.hub.act(Act::Forget(friend.fingerprint));
    assert!(b.hub.store.settings().unwrap().trusted.is_empty());
    a.send_to(&b);
    until("a no", || a.stage() == Some(failed("对方没有接收")));
}

#[test]
fn a_card_does_not_say_yes_by_itself() {
    let b = Side::new("乙", None);
    let question = Question {
        names: vec!["a.txt".into()],
        size: 1,
    };
    let ask = |secure, gone: &mut dyn FnMut() -> bool| {
        let (answer, _) = b.hub.ask("丙", Look::Phone, secure, question.clone(), gone);
        answer
    };
    // Put away, it stays; and when nobody waits any more, that is a no.
    let mut waited = 0;
    let answer = ask(true, &mut || {
        let cards = b.scene().cards;
        assert!(matches!(cards[0].face, Face::Ask { .. }));
        b.hub.act(Act::Dismiss(cards[0].id));
        waited += 1;
        waited > 3
    });
    assert_eq!((answer, b.scene().cards.len()), (Answer::No, 0));
    // The windows are gone.
    let answer = ask(true, &mut || {
        b.hub.front_gone();
        false
    });
    assert_eq!(answer, Answer::No);
    // One that has not shown who it is has to ask each time.
    *lock(&b.person.answer) = Some(Answer::Always);
    assert_eq!(ask(true, &mut || false), Answer::Always);
    assert_eq!(ask(false, &mut || false), Answer::Yes);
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
    assert_eq!(a.peer(), PeerState::Waiting(a.newest()));
    a.hub.act(Act::Cancel(a.newest()));
    assert_eq!((a.over(), a.peer()), (Stage::Cancelled, PeerState::Idle));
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
    b.hub.act(Act::Cancel(b.newest()));
    assert_eq!(b.stage(), Some(Stage::Cancelled));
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
    let small = a.file("small.txt", b"a");
    a.drop(&[&small, &file]);
    a.send_to(&b);
    until("some of it is there", || {
        let state = b.hub.state();
        let first = state.transfers.first();
        first.is_some_and(|t| t.moved.load(Ordering::Relaxed) > 1 << 20)
    });
    assert!(matches!(a.peer(), PeerState::Moving { at: (2, 2), .. }));
    let card = b.scene().cards.remove(0);
    let Face::Coming { transfer, what, .. } = card.face else {
        panic!("{card:?}");
    };
    assert_eq!(what, "2 个文件");
    b.hub.act(Act::Cancel(transfer));
    assert_eq!(b.stage(), Some(Stage::Cancelled));
    assert!(matches!(a.over(), Stage::Failed(_)));
    until("nothing of it is left", || {
        std::fs::read_dir(b.folder.0.join("收到")).unwrap().count() == 1
    });
    // What is there already does not go again.
    until("only the other is left", || {
        let state = a.hub.state();
        let Some((_, Cargo::Files(left))) = &state.transfers[0].job else {
            return false;
        };
        left.len() == 1 && left[0].name == "large.bin"
    });
    let PeerState::Failed { short, .. } = a.peer() else {
        panic!("{:?}", a.peer());
    };
    assert_eq!(short, "1 个失败 · 重试");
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
    // Once it is as it was, only that one goes.
    std::fs::write(&one, "one").unwrap();
    let PeerState::Failed { id, short, .. } = a.peer() else {
        panic!("{:?}", a.peer());
    };
    assert_eq!(short, "1 个失败 · 重试");
    a.hub.act(Act::Again(id));
    until("the other", || a.peer() == PeerState::Done);
    assert_eq!(b.over(), Stage::Done);
    assert_eq!(b.got("1.txt").unwrap(), b"one");
    assert_eq!(b.got("2 (2).txt"), None);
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
    // With no window it is not there at all then.
    b.hub.act(Act::Receive(false));
    assert!(b.hub.info().is_none());
    assert!(!b.hub.store.settings().unwrap().receive);
    b.hub.open_window();
    assert!(b.hub.info().is_some());
    b.hub.act(Act::Closed);
    assert!(b.hub.info().is_none());
    b.hub.act(Act::Receive(true));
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
fn what_is_typed_goes_from_the_panel() {
    let (a, b) = (Side::new("甲", None), Side::new("乙", None));
    // The window is the first there is as long as nothing is typed.
    assert_eq!(a.rows()[0].id, "window");
    assert!(a.tree().find("none").is_some());
    let row = format!("d{}", a.finds(&b));
    let titles = |rows: Vec<ListRow>| rows.into_iter().map(|r| r.title).collect::<Vec<_>>();
    assert_eq!(titles(a.rows()), ["打开互传窗口", "乙"]);
    a.hub.typed("你好".into());
    assert_eq!(titles(a.rows()), ["发给「乙」", "打开互传窗口"]);
    // By Enter, which is the first action.
    let Some(Kind::Actions { actions }) = a.tree().find("actions").map(|n| n.kind.clone()) else {
        panic!();
    };
    assert_eq!(actions[0].id, row);
    a.hub.event(Event::Acted {
        id: "actions".into(),
        action: row.clone(),
    });
    assert_eq!(a.over(), Stage::Done);
    assert_eq!(a.rows()[0].right, "已发送");
    until("a message", || lock(&b.person.messages).len() == 1);
    // Once more does nothing, and another text is another one.
    a.row(&row);
    assert_eq!(a.hub.state().transfers.len(), 1);
    a.hub.typed("你好吗".into());
    assert_eq!(a.rows()[0].right, "");
    assert!(a.scene().board.is_none());
    // It goes with the person to the window.
    a.row("window");
    let board = a.board();
    assert_eq!(board.words.1, "你好吗");
    a.send_to(&b);
    until("another", || lock(&b.person.messages).len() == 2);
    assert_eq!(lock(&b.person.messages)[1].1, "你好吗");
    // A device alone has nothing to be sent.
    a.hub.act(Act::Closed);
    a.hub.typed(String::new());
    a.row(&row);
    assert_eq!(a.hub.state().transfers.len(), 2);
    assert!(a.scene().board.is_some());
}

/// One of these is in the list, though nothing listens there.
fn device(state: &mut crate::hub::State, alias: &str, last: u8, secure: bool) -> Device {
    let device = Device {
        id: state.number(),
        alias: alias.into(),
        model: "iPhone".into(),
        look: Look::Phone,
        at: Address {
            ip: Ipv4Addr::new(192, 168, 1, last).into(),
            port: 1,
            secure,
        },
        fingerprint: format!("{alias}{last}"),
    };
    state.devices.push(device.clone());
    device
}

#[test]
fn every_state_of_the_panel_can_be_shown() {
    let a = Side::new("甲", None);
    let stages = [
        (Stage::Waiting, "等待接收…"),
        (Stage::Moving, "50%"),
        (Stage::Pin(true), "需要 PIN"),
        (Stage::Done, "已发送"),
        (Stage::Cancelled, ""),
        (failed("对方没有接收"), "没有接收 · 重试"),
        (failed("连接断了"), "没有发送 · 重试"),
    ];
    a.hub.typed("x".into());
    a.hub.change(|state| {
        state.deaf = true;
        state.view.note = Some("说明".into());
        for (at, (stage, _)) in stages.iter().enumerate() {
            let to = device(
                state,
                "很长的名字".repeat(8).as_str(),
                at as u8,
                at % 2 == 0,
            );
            let mut transfer = Transfer::new(true, "丙", "文字".into(), 2);
            transfer.moved.store(1, Ordering::Relaxed);
            transfer.stage = stage.clone();
            transfer.batch = state.view.batch;
            transfer.job = Some((to, Cargo::Text("x".into())));
            state.add(transfer);
        }
    });
    let rows = a.rows();
    let right: Vec<_> = rows.iter().map(|r| r.right.as_str()).collect();
    let wanted: Vec<_> = stages.iter().map(|(_, right)| *right).collect();
    assert_eq!(right[..7], wanted);
    assert_eq!(rows[1].subtitle, "未加密 · iPhone");
    assert_eq!(rows[2].subtitle, "iPhone");
    // The list is short, and the window has them all.
    a.hub.change(|state| {
        for last in 20..40 {
            device(state, "乙", last, true);
        }
    });
    assert_eq!(a.rows().len(), 9);
    a.hub.open_window();
    assert_eq!(a.board().peers.len(), 27);
}

#[test]
fn the_window_says_what_there_is() {
    let (a, b) = (Side::new("甲", None), Side::new("乙", None));
    a.hub.open_window();
    let first = a.board().raised;
    a.hub.open_window();
    assert!(a.board().raised > first);
    // By an address.
    a.hub.act(Act::Meet("书房".into()));
    assert!(matches!(a.board().meeting, Meeting::Failed(_)));
    let at = format!("127.0.0.1：{}", b.port());
    a.hub.act(Act::Meet(at));
    until("the device is there", || {
        matches!(a.board().meeting, Meeting::Met(_))
    });
    assert_eq!(a.board().peers[0].name, "乙");
    // Nothing is chosen: nothing is sent.
    a.hub.act(Act::Send(a.board().peers[0].id));
    assert!(a.hub.state().transfers.is_empty());
    let many: Vec<_> = (0..60)
        .map(|i| a.file(&format!("多/{i}.txt"), b"x"))
        .collect();
    a.drop(&[many[0].parent().unwrap(), &many[1]]);
    // One that is in the folder already is not there twice.
    let picks = a.picks();
    assert_eq!((picks.len(), picks[0].files), (1, Some(60)));
    a.hub.act(Act::Remove(picks[0].id));
    assert!(a.picks().is_empty());
    a.drop(&[&many[0], &many[1]]);
    // There is an end to what can go at once.
    a.hub.change(|state| {
        for _ in 0..20 {
            state.add(Transfer::new(true, "丙", "a.txt".into(), 1));
        }
    });
    a.hub.act(Act::Send(a.board().peers[0].id));
    assert_eq!(a.hub.state().transfers.len(), 20);
    let note = a.board().note.unwrap();
    assert!(note.starts_with("同时最多传"), "{note}");
    // The settings.
    a.hub.act(Act::Name("  客厅 ".into()));
    a.hub.act(Act::Folder(Some(a.folder.0.clone())));
    let board = a.board();
    assert_eq!((board.alias.as_str(), board.usual), ("客厅", false));
    assert_eq!(board.note, None);
    let kept = a.hub.store.settings().unwrap();
    assert_eq!(kept.folder, Some(a.folder.0.clone()));
    a.hub.act(Act::Folder(None));
    assert!(a.board().usual);
}

#[test]
fn what_is_on_its_way_goes_on_without_the_window() {
    let (a, b) = (Side::new("甲", None), Side::new("乙", None));
    let file = a.file("a.txt", b"a");
    a.drop(&[&file]);
    a.send_to(&b);
    until("a question", || !lock(&b.person.asked).is_empty());
    a.hub.act(Act::Closed);
    assert!(a.scene().is_empty());
    let card = b.scene().cards[0].id;
    b.hub.act(Act::Answer(card, Answer::Yes));
    assert_eq!(a.over(), Stage::Done);
    // Nobody saw it at the device, so there is a card.
    until("a card", || {
        let cards = a.scene().cards;
        matches!(
            cards.first().map(|c| &c.face),
            Some(Face::Over { out: true, .. })
        )
    });
    // The next window begins with nothing.
    a.hub.open_window();
    assert!(a.picks().is_empty());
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
    assert!(a.rows()[1].subtitle.starts_with("未加密"));
    // Of the two files it wants only the first.
    let (one, two) = (a.file("1.txt", b"one"), a.file("2.txt", b"two!"));
    a.drop(&[&one, &two]);
    let peer = a.board().peers.remove(0);
    assert_eq!((peer.name.as_str(), peer.secure), ("旧平板", false));
    a.hub.act(Act::Send(peer.id));
    let id = a.newest();
    let pin = |value: &str| Act::Pin(id, value.into());
    until("a PIN", || a.stage() == Some(Stage::Pin(false)));
    // Nothing yet.
    a.hub.act(pin(" "));
    assert_eq!(a.stage(), Some(Stage::Pin(false)));
    a.hub.act(pin("1"));
    until("another PIN", || {
        a.peer() == PeerState::Pin { id, wrong: true }
    });
    a.hub.act(pin("12 34"));
    assert_eq!(a.over(), Stage::Done);
    let state = a.hub.state();
    assert_eq!((state.transfers.len(), state.transfers[0].total), (1, 3));
    drop(state);
    let last = lock(&asked).last().unwrap().clone();
    let path = "/api/localsend/v2/upload?sessionId=s&fileId=0&token=t";
    assert_eq!(last, (path.to_string(), 3));
    // One file alone is not the second, which it answers for: nothing is sent, and it does not count as done.
    a.hub.change(|state| {
        let job = state.transfers[0].job.as_mut().unwrap();
        job.1 = Cargo::Files(Arc::default());
        state.transfers[0].stage = Stage::Pin(false);
    });
    a.hub.act(pin("12 34"));
    assert_eq!(a.over(), failed("对方的回应不对，没有传任何文件"));
    assert!(lock(&asked)
        .last()
        .unwrap()
        .0
        .contains("/cancel?sessionId=s"));
    // While nobody looks there is nowhere to ask for it.
    a.hub.act(Act::Closed);
    a.hub.typed("你好".into());
    a.hub.event(Event::RowClicked {
        list: "rows".into(),
        row: format!("d{}", peer.id),
    });
    until("it failed", || a.stage().unwrap().over());
    assert_eq!(a.stage(), Some(failed("对方要 PIN，请重新发送一次")));
}

#[test]
fn what_is_left_out_of_a_folder_is_said() {
    let a = Side::new("甲", None);
    let deep = format!("夹/{}b.txt", "a/".repeat(30));
    a.file(&deep, b"b");
    a.file("夹/a.txt", b"a");
    a.drop(&[&a.folder.0.join("夹")]);
    assert_eq!(a.picks()[0].files, Some(1));
    let note = a.board().note.unwrap();
    assert!(note.starts_with("有 1 项没有加进来"), "{note}");
}

#[test]
fn a_choice_made_for_an_earlier_window_is_not_taken() {
    let a = Side::new("甲", None);
    let file = a.file("a.txt", b"a");
    a.hub.open_window();
    let threads = Arc::strong_count(&a.hub);
    a.hub.act(Act::Take(vec![file.clone()]));
    // It may have been read before this, or is after it.
    a.hub.act(Act::Closed);
    a.hub.open_window();
    // Each thread that works on it has it.
    until("the choice is dealt with", || {
        Arc::strong_count(&a.hub) == threads
    });
    assert!(!a.board().reading);
    a.drop(&[&file]);
    assert_eq!(a.picks().len(), 1);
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
#[ignore = "writes the panel the store's picture is taken of"]
fn store_shots() {
    use ft_plugin_guest::core::protocol::FromPlugin;
    use ft_plugin_run::shots::Shots;
    let Some(mut shots) = Shots::of("localsend") else {
        return;
    };
    let a = Side::new("书房的电脑", None);
    a.hub.change(|state| {
        for (alias, model, last) in [("我的手机", "iPhone", 23), ("MacBook", "macOS", 42)] {
            device(state, alias, last, true);
            state.devices.last_mut().unwrap().model = model.into();
        }
    });
    let text = "晚上七点，老地方见";
    a.hub.typed(text.into());
    let tree = a.tree();
    shots.take([(FromPlugin::Ui { tree }, vec![])]);
    shots.save("panel", text);
}

#[test]
fn a_new_device_takes_the_place_of_one_that_is_gone() {
    let (a, b) = (Side::new("甲", None), Side::new("乙", None));
    a.hub.change(|state| {
        for last in 0..100 {
            device(state, "旧", last, true);
        }
    });
    assert!(a.hub.meet(b.at().ip, b.port()));
    let state = a.hub.state();
    assert_eq!(state.devices.len(), 100);
    assert_eq!(state.devices.last().unwrap().alias, "乙");
}

#[test]
fn a_text_outlives_the_windows() {
    let b = Side::new("乙", None);
    b.person.reads_later.store(true, Ordering::Relaxed);
    let text = |b: &Side, text: &str| {
        let about = About::Text(text.into());
        b.hub
            .change(|state| state.put("丙", Look::Phone, true, about));
    };
    text(&b, "一");
    assert_eq!(b.scene().cards.len(), 1);
    // They are not started again at once, which might go on for ever.
    b.hub.front_gone();
    assert!(b.scene().is_empty());
    // It is there again with the next one, and with the window.
    text(&b, "二");
    assert_eq!(b.scene().cards.len(), 2);
    b.hub.front_gone();
    b.hub.open_window();
    assert_eq!(b.scene().cards.len(), 2);
}

#[test]
fn a_device_stays_while_something_is_on_its_way_to_it() {
    let (a, b) = (Side::new("甲", None), Side::new("乙", None));
    let file = a.file("a.txt", b"a");
    a.drop(&[&file]);
    a.send_to(&b);
    until("a question", || !lock(&b.person.asked).is_empty());
    let id = a.board().peers[0].id;
    // Of many it is the one that was not heard of for the longest time.
    a.hub.change(|state| {
        state.heard.clear();
        for last in 0..99 {
            device(state, "旧", last, true);
        }
    });
    let c = Side::new("丙", None);
    a.finds(&c);
    assert_eq!(a.board().peers.len(), 100);
    assert!(a.board().peers.iter().any(|p| p.id == id));
    // Nor does a search that it does not answer take it away.
    a.hub.act(Act::Look);
    until("the search is over", || !a.board().looking);
    let state = a.board().peers.into_iter().find(|p| p.id == id);
    assert_eq!(state.unwrap().state, PeerState::Waiting(a.newest()));
    a.hub.act(Act::Cancel(a.newest()));
}

#[test]
fn how_it_went_is_told_where_it_is_not_seen() {
    let (a, b) = (Side::new("甲", None), Side::new("乙", None));
    let file = a.file("a.txt", b"a");
    a.drop(&[&file]);
    a.send_to(&b);
    until("a question", || !lock(&b.person.asked).is_empty());
    // At the device is what is chosen now.
    a.hub.act(Act::Clear);
    a.hub.act(Act::Words("别的".into()));
    b.hub.act(Act::Answer(b.scene().cards[0].id, Answer::Yes));
    assert_eq!(a.over(), Stage::Done);
    assert_eq!(a.peer(), PeerState::Idle);
    let out = |c: &crate::scene::Card| matches!(c.face, Face::Over { out: true, .. });
    until("a card", || a.scene().cards.iter().any(out));
}

#[test]
fn what_is_chosen_twice_is_no_other_choice() {
    let (a, b) = (Side::new("甲", None), Side::new("乙", Some(Answer::Yes)));
    let file = a.file("a.txt", b"a");
    a.drop(&[&file]);
    a.send_to(&b);
    assert_eq!(a.over(), Stage::Done);
    let threads = Arc::strong_count(&a.hub);
    a.hub.act(Act::Take(vec![file]));
    until("it is read", || {
        !a.board().reading && Arc::strong_count(&a.hub) <= threads
    });
    assert_eq!((a.picks().len(), a.peer()), (1, PeerState::Done));
}

#[test]
fn only_the_last_address_is_answered() {
    let (a, b) = (Side::new("甲", None), Side::new("乙", None));
    // One that takes the connection and says nothing.
    let mute = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = mute.local_addr().unwrap().port();
    a.hub.open_window();
    a.hub.act(Act::Meet(format!("127.0.0.1:{port}")));
    let (first, _) = mute.accept().unwrap();
    a.hub.act(Act::Closed);
    a.hub.open_window();
    a.hub.act(Act::Meet(format!("127.0.0.1:{}", b.port())));
    let met = || matches!(a.board().meeting, Meeting::Met(_));
    until("the device is there", met);
    let threads = Arc::strong_count(&a.hub);
    drop((first, mute));
    until("the other is given up", || {
        Arc::strong_count(&a.hub) < threads
    });
    assert!(met());
}
