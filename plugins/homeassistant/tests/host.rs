//! The release program run by FinalTools' own host (`ft-plugin-run`), with the Home Assistant of the tests.
#![cfg(windows)]

mod house;

use std::time::{Duration, Instant};

use ft_plugin_guest::core::ui::{Event, Tree};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};
use homeassistant::kept::Folder;
use house::furnished;
use serde_json::json;

const LONG: Duration = Duration::from_secs(15);

fn trees(actions: &[Action]) -> impl DoubleEndedIterator<Item = &Tree> {
    actions.iter().filter_map(|a| match a {
        Action::Ui(tree) => Some(tree),
        _ => None,
    })
}

fn has(actions: &[Action], text: &str) -> bool {
    let tree = trees(actions).next_back();
    tree.is_some_and(|t| serde_json::to_string(t).unwrap().contains(text))
}

fn act(action: &str) -> Event {
    Event::Acted {
        id: "actions".into(),
        action: action.into(),
    }
}

#[test]
fn it_turns_a_light_on_and_ends() {
    let exe = build("homeassistant");
    let house = furnished();
    let account = house.account();
    let mut run = Run::start(&exe, |path| {
        assert!(Folder::new(path).keep_account(&account));
    });
    let began = Instant::now();
    let actions = run.tell(|h| h.open(Some(Record::Empty)));
    println!("the panel was there after {:?}", began.elapsed());
    if !has(&actions, "客厅") {
        run.wait(LONG, |a| has(std::slice::from_ref(a), "客厅"));
    }
    let actions = run.tell(|h| h.input("电视灯带"));
    assert!(has(&actions, "开 客厅电视灯带"));
    // The panel goes at once, and what was pressed is done all the same.
    run.tell(|h| h.event(act("first")));
    let memory = run.memory();
    assert!(memory < 16 << 20, "{memory} bytes");
    run.tell(|h| h.close());
    let call = house.state().calls[0].clone();
    assert_eq!(
        (&call["service"], &call["target"]["entity_id"]),
        (&json!("turn_on"), &json!("light.tv"))
    );
    run.quit_and(|folder| {
        let kept = std::fs::read_dir(folder).unwrap();
        let kept: Vec<_> = kept.map(|f| f.unwrap().file_name()).collect();
        assert_eq!(kept, ["account.bin"], "and nothing is left over");
    });
}

#[test]
fn who_has_no_account_is_asked_to_sign_in() {
    let (mut run, actions) = Run::open(&build("homeassistant"), Record::Empty);
    assert!(has(&actions, "连接你的 Home Assistant"));
    run.tell(|h| h.close());
    run.quit();
}

/// Ends the window that works in this folder, and no other.
fn end_window(folder: &str) {
    let all = "Get-CimInstance Win32_Process -Filter \"Name='homeassistant-plugin.exe'\"";
    // The whole argument, which has quotes around it when there is a space in it. FinalTools' program comes after it.
    let quoted = folder.replace('\'', "''");
    let is = |arg: String| format!("$_.CommandLine.Contains('--window {arg} ')");
    let own = format!("{} -or {}", is(quoted.clone()), is(format!("\"{quoted}\"")));
    let script = format!(
        "$own = @({all} | Where-Object {{ {own} }}); \
         if ($own.Count -eq 1) {{ Stop-Process -Id $own[0].ProcessId }}; $own.Count"
    );
    let mut shell = std::process::Command::new("powershell");
    let out = shell.args(["-NoProfile", "-Command", &script]).output();
    let count = String::from_utf8(out.unwrap().stdout).unwrap();
    assert_eq!(
        count.trim(),
        "1",
        "one window for all the times it was asked for"
    );
}

#[test]
#[ignore = "a window comes up on the screen"]
fn the_panel_gives_way_to_the_window() {
    let exe = build("homeassistant");
    let account = furnished().account();
    let mut folder = String::new();
    let mut run = Run::start(&exe, |path| {
        folder = path.to_str().unwrap().into();
        assert!(Folder::new(path).keep_account(&account));
    });
    let gone = |a: &Action| matches!(a, Action::Close);
    run.tell(|h| h.open(Some(Record::Empty)));
    run.tell(|h| h.input("灯"));
    let began = Instant::now();
    run.tell(|h| h.event(act("window")));
    run.wait(LONG, gone);
    println!("the window was there after {:?}", began.elapsed());
    // From now on it is what opens.
    let began = Instant::now();
    run.tell(|h| h.open(Some(Record::Empty)));
    run.tell(|h| h.input("空调"));
    run.wait(LONG, gone);
    println!("and again after {:?}", began.elapsed());
    end_window(&folder);
    run.quit();
}

/// For looking at the window, and for its pictures in the store: its folder is in `FT_HOUSE`, and it is there for as many
/// seconds as `FT_HOUSE_FOR` says.
#[test]
#[ignore = "waits for somebody to look at it"]
fn a_house_to_look_at() {
    let folder = std::env::var_os("FT_HOUSE").expect("FT_HOUSE is a folder");
    let long = std::env::var("FT_HOUSE_FOR")
        .ok()
        .and_then(|s| s.parse().ok());
    let house = furnished();
    assert!(Folder::new(folder.as_ref()).keep_account(&house.account()));
    println!("{}", house.address);
    std::thread::sleep(Duration::from_secs(long.unwrap_or(60)));
    println!("{:#?}", house.state().calls);
}
