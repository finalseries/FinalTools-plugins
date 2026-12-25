//! The release program run by FinalTools' own host (`ft-plugin-run`), and on the other side the same code in this process, with
//! a person who answers as told: what is sent from the panel arrives, and what is sent to it is there without a panel.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use ft_plugin_guest::core::ui::{Event, Kind, ListRow, Tree};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};
use localsend::desktop::Answer;
use localsend::hub::{Cargo, Hub, Item, Listen, Stage};
use localsend::settings::{Settings, Store, Trusted};
use localsend::testing::{lock, until, Folder, Person};

/// The program, built once per test run.
fn program() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| build("localsend"))
}

const LONG: Duration = Duration::from_secs(60);

/// What it may have for itself while nothing goes on.
const IDLE: u64 = 10 << 20;

/// The first tree that is as asked: among `seen`, what the plug-in did while it was told something, or to come.
fn tree(run: &mut Run, seen: Vec<Action>, wanted: impl Fn(&Tree) -> bool) -> Tree {
    let wanted = |a: &Action| matches!(a, Action::Ui(tree) if wanted(tree));
    let action = seen.into_iter().find(|a| wanted(a));
    match action.unwrap_or_else(|| run.wait(LONG, wanted)) {
        Action::Ui(tree) => tree,
        other => panic!("{other:?}"),
    }
}

fn rows<'a>(tree: &'a Tree, id: &str) -> &'a [ListRow] {
    match tree.find(id).map(|n| &n.kind) {
        Some(Kind::List { rows }) => rows,
        _ => &[],
    }
}

#[test]
fn text_and_files_go_both_ways() {
    let folder = Folder::new();
    let own = folder.0.join("own");
    std::fs::create_dir(&own).unwrap();
    let store = Store::new(own);
    store.keep(&Settings {
        alias: "那台".into(),
        ..Settings::default()
    });
    let person = Arc::new(Person::default());
    *lock(&person.answer) = Some(Answer::Yes);
    let there = Hub::new(store, Box::new(person.clone()), Listen::HERE);
    let known = Trusted {
        fingerprint: there.identity().unwrap().fingerprint(),
        alias: "那台".into(),
    };
    let to = folder.0.join("收到");
    let settings = Settings {
        alias: "这台".into(),
        folder: Some(to.clone()),
        trusted: vec![known],
        only_here: true,
        ..Settings::default()
    };
    let mut run = Run::start(program(), |own| {
        assert!(Store::new(own.into()).keep(&settings));
    });

    run.tell(|h| h.open(Some(Record::Empty)));
    let port = there.info().unwrap().port;
    let seen = run.tell(|h| {
        h.event(Event::Submitted {
            id: "address".into(),
            value: format!("127.0.0.1:{port}"),
        });
    });
    let is = |r: &ListRow| r.title == "那台";
    let found = tree(&mut run, seen, |t| rows(t, "devices").iter().any(is));
    let row = rows(&found, "devices").iter().find(|r| is(r)).unwrap();
    let row = row.id.clone();
    run.tell(|h| h.input("你好"));
    let seen = run.tell(|h| {
        let list = "devices".into();
        h.event(Event::RowClicked { list, row });
    });
    tree(&mut run, seen, |t| {
        rows(t, "past").iter().any(|r| r.subtitle == "已发送")
    });
    until("the text", || !lock(&person.messages).is_empty());
    let said = ("这台".to_string(), "你好".to_string());
    assert_eq!(lock(&person.messages)[0], said);

    // The other way.
    let device = there.state().devices[0].clone();
    assert_eq!(device.alias, "这台");
    let bytes: Vec<u8> = (0..20_000_000u32).map(|i| (i ^ (i >> 8)) as u8).collect();
    let path = folder.0.join("a.bin");
    std::fs::write(&path, &bytes).unwrap();
    let item = Item {
        size: bytes.len() as u64,
        path,
        name: "夹/a.bin".into(),
    };
    there.send(device, Cargo::Files(Arc::new(vec![item])), None);
    let first = || there.state().transfers[0].stage.clone();
    until("the file", || first().over());
    assert_eq!(first(), Stage::Done);
    assert_eq!(std::fs::read(to.join("夹").join("a.bin")).unwrap(), bytes);
    run.quit();
    there.quit();
}

#[test]
fn it_is_small_while_it_waits_and_does_nothing_before_the_first_use() {
    let settings = Settings {
        only_here: true,
        ..Settings::default()
    };
    let run = Run::start(program(), |own| {
        assert!(Store::new(own.into()).keep(&settings));
    });
    std::thread::sleep(Duration::from_secs(1));
    let used = run.memory();
    println!("waiting: {} KiB", used >> 10);
    assert!(used < IDLE);
    run.quit_and(|own| assert!(own.join("identity.bin").exists()));

    let run = Run::start(program(), |_| ());
    std::thread::sleep(Duration::from_millis(300));
    println!("not used yet: {} KiB", run.memory() >> 10);
    run.quit_and(|own| assert_eq!(std::fs::read_dir(own).unwrap().count(), 0));
}
