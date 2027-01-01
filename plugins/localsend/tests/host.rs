//! The release program run by FinalTools' own host (`ft-plugin-run`), and on the other side the same code in this process, with
//! a person who answers as told: what is sent to it is there without a window, and its panel's window does what FinalTools
//! tells it.
#![cfg(windows)]

use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::settings::{Kind as Row, Page, Value};
use ft_plugin_guest::core::ui::{Event, Kind};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};
use localsend::front::WINDOW;
use localsend::hub::{Cargo, Hub, Item, Listen, Stage};
use localsend::scene::{Card, Face, Look, Scene, Show};
use localsend::settings::{Settings, Store, Trusted};
use localsend::testing::{lock, until, Folder, Person};
use windows::core::w;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GetPropW, GetWindowThreadProcessId, IsWindow, IsWindowVisible, SetWindowPos, ShowWindow,
    SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE,
};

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

#[test]
fn files_come_though_it_was_not_opened() {
    let _alone = alone();
    let folder = Folder::new();
    let own = folder.0.join("own");
    std::fs::create_dir(&own).unwrap();
    let store = Store::new(own);
    store.keep(&Settings {
        alias: "那台".into(),
        ..Settings::default()
    });
    let there = Hub::new(store, Box::new(Arc::new(Person::default())), Listen::HERE);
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
    let run = Run::start(program(), |own| {
        assert!(Store::new(own.into()).keep(&settings));
    });

    // Asked who it is, it knows who asks.
    let here = Ipv4Addr::LOCALHOST.into();
    until("it listens", || there.meet(here, port));
    // A card comes up at the corner of the screen.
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

/// The last page of the settings that was sent.
fn page(seen: &[Action]) -> &Page {
    let page = seen.iter().rev().find_map(|a| match a {
        Action::Settings { page, .. } => Some(&**page),
        _ => None,
    });
    page.expect("a page")
}

#[test]
fn it_is_set_without_its_panel() {
    let _alone = alone();
    let settings = Settings {
        only_here: Some(0),
        ..Settings::default()
    };
    let mut run = Run::start(program(), |own| {
        assert!(Store::new(own.into()).keep(&settings));
    });
    let seen = run.tell(|h| h.open_settings(1, Some(Record::Empty)));
    assert_eq!(
        page(&seen).row("receive").unwrap().kind,
        Row::Switch { on: true }
    );
    let name = Value::Text("书房".into());
    let seen = run.tell(|h| assert_eq!(h.set("name", name), None));
    assert!(page(&seen).trouble.is_none());
    let seen = run.tell(|h| assert_eq!(h.set("receive", Value::On(false)), None));
    let off = Row::Switch { on: false };
    assert_eq!(page(&seen).row("receive").unwrap().kind, off);
    assert!(page(&seen).row("place").unwrap().off);
    run.tell(|h| h.close_settings());
    run.quit_and(|own| {
        let kept = std::fs::read_to_string(own.join("settings.json")).unwrap();
        assert!(kept.contains("书房"), "{kept}");
    });
}

/// Does FinalTools' part until the plug-in names the window that is its panel.
fn panel(run: &mut Run) -> HWND {
    let mut actions = run.tell(|h| h.open(Some(Record::Empty)));
    let by = Instant::now() + LONG;
    loop {
        for action in std::mem::take(&mut actions) {
            if let Action::Ui(tree) = action {
                let Kind::Window { window, back, .. } = tree.root.kind else {
                    panic!("{tree:?}")
                };
                assert!(!back);
                return HWND(window as usize as *mut _);
            }
        }
        assert!(Instant::now() < by, "no panel");
        std::thread::sleep(Duration::from_millis(20));
        // The host looks at what came when it has something to say.
        actions.extend(run.tell(|h| h.theme(false)));
    }
}

/// Shows it as FinalTools does, but where no screen is: a person may be at this one.
fn show(window: HWND) {
    let how = SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW;
    // SAFETY: no pointers.
    unsafe {
        assert!(
            !IsWindowVisible(window).as_bool(),
            "only FinalTools shows it"
        );
        SetWindowPos(window, None, -20_000, -20_000, 980, 592, how).unwrap();
    }
}

/// FinalTools closes the panel.
fn close(run: &mut Run, window: HWND) {
    // SAFETY: no pointers.
    let _ = unsafe { ShowWindow(window, SW_HIDE) };
    run.tell(|h| h.close());
}

fn is_there(window: HWND) -> bool {
    // SAFETY: no pointers.
    unsafe { IsWindow(Some(window)) }.as_bool()
}

#[test]
fn it_is_in_the_panel_and_sends_what_is_typed_there() {
    let _alone = alone();
    let folder = Folder::new();
    let person = Arc::new(Person::default());
    let there = Hub::new(
        Store::new(folder.0.clone()),
        Box::new(person.clone()),
        Listen::HERE,
    );
    there.open_window();
    let port = {
        let any = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        any.local_addr().unwrap().port()
    };
    let settings = Settings {
        alias: "这台".into(),
        only_here: Some(port),
        ..Settings::default()
    };
    let mut run = Run::start(program(), |own| {
        assert!(Store::new(own.into()).keep(&settings));
    });
    let here = Ipv4Addr::LOCALHOST.into();
    // Who is asked knows from then on who asked.
    until("it listens", || there.meet(here, port));

    let began = Instant::now();
    let window = panel(&mut run);
    println!("the panel after {} ms", began.elapsed().as_millis());
    let mut of = 0;
    // SAFETY: the number outlives the call that writes it.
    unsafe { GetWindowThreadProcessId(window, Some(&raw mut of)) };
    assert_eq!(of, run.pid(), "FinalTools takes no other");
    // Files can be dropped on it, though it is never active.
    // SAFETY: the name outlives the call.
    let takes = unsafe { GetPropW(window, w!("OleDropTargetInterface")) };
    assert!(!takes.is_invalid());
    show(window);
    run.tell(|h| h.input("晚上七点"));
    let enter = |run: &mut Run| {
        let key = Event::Key {
            key: "enter".into(),
            ctrl: false,
            alt: false,
            shift: false,
            win: false,
            held: false,
        };
        run.tell(|h| h.event(key));
    };
    enter(&mut run);
    let came = || lock(&person.messages).clone();
    until("the text", || !came().is_empty());
    assert_eq!(came(), [("这台".into(), "晚上七点".into())]);
    println!("open: {} KiB", run.memory() >> 10);

    // Opened again it is the same window, with an empty box.
    close(&mut run, window);
    assert_eq!(panel(&mut run), window);
    show(window);
    enter(&mut run);
    run.tell(|h| h.input("八点"));
    enter(&mut run);
    until("another text", || came().len() == 2);
    assert_eq!(came()[1].1, "八点");

    // What draws goes when nobody comes back.
    close(&mut run, window);
    let by = Instant::now() + LONG;
    while is_there(window) {
        assert!(Instant::now() < by, "it stays");
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_secs(1));
    println!("closed: {} KiB", run.memory() >> 10);

    // It comes again. What is sent to it is in it: nothing is at the corner of the screen.
    let window = panel(&mut run);
    show(window);
    let device = there.state().devices[0].clone();
    there.send(device, Cargo::Text("好".into()), 0, None);
    until("the answer", || there.state().transfers[0].stage.over());
    assert_eq!(there.state().transfers[0].stage, Stage::Done);
    assert!(started_by(run.pid(), true).is_empty());

    // It ends with FinalTools.
    run.quit();
    assert!(!is_there(window));
    there.quit();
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

/// In a FinalTools that has no place for it in its panel.
#[test]
#[ignore = "a window comes up on the screen, and this host has a place for it in its panel"]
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
    let windows = || started_by(own, true);
    let began = Instant::now();
    run.tell(|h| h.open(Some(Record::Empty)));
    until("the window's process", || windows().len() == 1);
    let first = windows()[0];
    println!("the window's process was there after {:?}", began.elapsed());
    // Chosen once more it is the same one. FinalTools says that it is closed first.
    run.tell(|h| h.close());
    run.tell(|h| h.open(Some(Record::Empty)));
    run.tell(|h| h.input("你好"));
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(windows(), [first]);
    let used = run.memory();
    println!("beside the window: {} KiB", used >> 10);
    assert!(used < IDLE);
    // It goes by itself: that is said, and FinalTools hears that nothing is open any more.
    let window = windows()[0].to_string();
    let ended = std::process::Command::new("taskkill")
        .args(["/F", "/PID", &window])
        .output();
    assert!(ended.unwrap().status.success());
    run.wait(LONG, |a| matches!(a, Action::Close));
    run.tell(|h| h.open(Some(Record::Empty)));
    until("another window", || windows().len() == 1);
    run.quit();
    until("the window is gone", || windows().is_empty());
}
