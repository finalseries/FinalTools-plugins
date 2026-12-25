//! The release program run by FinalTools' own host (`ft-plugin-run`), and on the other side the same code in this process, with
//! a person who answers as told: what is typed in the panel arrives, and what is sent to it is there without a panel.
#![cfg(windows)]

use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::ui::{Event, Kind, ListRow, Tree};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};
use localsend::front::WINDOW;
use localsend::hub::{Cargo, Hub, Item, Listen, Stage};
use localsend::scene::{Answer, Card, Face, Look, Scene, Show};
use localsend::settings::{Settings, Store, Trusted};
use localsend::testing::{lock, until, Folder, Person};

/// The program, built once per test run.
fn program() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| build("localsend"))
}

/// Those that start the program do so one after the other: what is counted and measured is their own.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    lock(&ONE)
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

fn rows(tree: &Tree) -> &[ListRow] {
    match tree.find("rows").map(|n| &n.kind) {
        Some(Kind::List { rows }) => rows,
        _ => &[],
    }
}

fn click(run: &mut Run, row: &str) -> Vec<Action> {
    let (list, row) = ("rows".into(), row.into());
    run.tell(|h| h.event(Event::RowClicked { list, row }))
}

#[test]
fn text_and_files_go_both_ways() {
    let _alone = alone();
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
    // One that is free now.
    let port = {
        let any = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        any.local_addr().unwrap().port()
    };
    let settings = Settings {
        alias: "这台".into(),
        folder: Some(to.clone()),
        trusted: vec![known],
        only_here: Some(port),
        ..Settings::default()
    };
    let mut run = Run::start(program(), |own| {
        assert!(Store::new(own.into()).keep(&settings));
    });

    // Asked who it is, it knows who asks.
    let here = Ipv4Addr::LOCALHOST.into();
    until("it listens", || there.meet(here, port));
    let seen = run.tell(|h| h.open(Some(Record::Empty)));
    let is = |r: &ListRow| r.title == "那台";
    let found = tree(&mut run, seen, |t| rows(t).iter().any(is));
    let row = rows(&found).iter().find(|r| is(r)).unwrap().id.clone();
    run.tell(|h| h.input("你好"));
    let seen = click(&mut run, &row);
    tree(&mut run, seen, |t| {
        rows(t).iter().any(|r| r.right == "已发送")
    });
    until("the text", || !lock(&person.messages).is_empty());
    let said = ("这台".to_string(), "你好".to_string());
    assert_eq!(lock(&person.messages)[0], said);
    run.tell(|h| h.close());

    // The other way, without a panel. A card comes up at the corner of the screen.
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
    there.send(device, Cargo::Files(Arc::new(vec![item])), 0, None);
    let first = || there.state().transfers[0].stage.clone();
    until("the file", || first().over());
    assert_eq!(first(), Stage::Done);
    assert_eq!(std::fs::read(to.join("夹").join("a.bin")).unwrap(), bytes);
    run.quit();
    there.quit();
}

#[test]
fn it_is_small_while_it_waits_and_does_nothing_before_the_first_use() {
    let _alone = alone();
    let settings = Settings {
        only_here: Some(0),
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

/// The other process closes the windows by saying no more.
#[test]
fn the_windows_end_with_what_is_said_to_them() {
    let _alone = alone();
    use std::io::Write;
    use std::process::{Command, Stdio};
    let card = Card {
        id: 1,
        who: "丙".into(),
        look: Look::Phone,
        secure: true,
        face: Face::Text("晚上七点".into()),
    };
    let scene = Scene {
        cards: vec![card],
        ..Scene::default()
    };
    let show = serde_json::to_string(&Show::Scene(Box::new(scene))).unwrap();
    let mut window = Command::new(program())
        .arg(WINDOW)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut to = window.stdin.take().unwrap();
    writeln!(to, "{show}").unwrap();
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(window.try_wait().unwrap(), None);
    drop(to);
    // The windows are gone at once; what draws them may take its time to let the process go.
    let by = Instant::now() + LONG;
    while window.try_wait().unwrap().is_none() {
        assert!(Instant::now() < by, "it goes on");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The processes of this program that were started by `parent`: those with windows, or the others.
fn started_by(parent: u32, windows: bool) -> Vec<u32> {
    let exe = program().display().to_string();
    let exe = exe.replace('/', "\\").replace('\'', "''");
    let like = if windows { "-like" } else { "-notlike" };
    let script = format!(
        "$ErrorActionPreference = 'Stop'; \
         Get-CimInstance Win32_Process -Filter 'ParentProcessId = {parent}' | Where-Object {{ \
         $_.ExecutablePath -eq '{exe}' -and $_.CommandLine {like} '*--window*' }} | \
         ForEach-Object {{ $_.ProcessId }}"
    );
    let mut shell = std::process::Command::new("powershell");
    let out = shell.args(["-NoProfile", "-Command", &script]).output();
    let out = out.unwrap();
    // Without an answer it is not known that there are none.
    assert!(out.status.success(), "{out:?}");
    let ids = String::from_utf8(out.stdout).unwrap();
    ids.split_whitespace().map(|i| i.parse().unwrap()).collect()
}

#[test]
#[ignore = "a window comes up on the screen"]
fn the_window_comes_and_goes_with_the_plug_in() {
    let _alone = alone();
    let settings = Settings {
        only_here: Some(0),
        ..Settings::default()
    };
    let mut run = Run::start(program(), |own| {
        assert!(Store::new(own.into()).keep(&settings));
    });
    let own = started_by(std::process::id(), false);
    let [own] = own[..] else { panic!("{own:?}") };
    let windows = || started_by(own, true).len();
    for _ in 0..2 {
        run.tell(|h| h.open(Some(Record::Empty)));
        let began = Instant::now();
        let seen = click(&mut run, "window");
        // The panel closes itself once the window is there, which the second time it is already.
        if !seen.iter().any(|a| matches!(a, Action::Close)) {
            run.wait(LONG, |a| matches!(a, Action::Close));
        }
        println!("the window was there after {:?}", began.elapsed());
        assert_eq!(windows(), 1);
    }
    let used = run.memory();
    println!("beside the window: {} KiB", used >> 10);
    assert!(used < IDLE);
    run.quit();
    until("the window is gone", || windows() == 0);
}
