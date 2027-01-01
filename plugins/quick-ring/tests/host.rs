//! The release program run by FinalTools' own host (`ft-plugin-run`): what is put on the ring stays there, its settings are what
//! FinalTools takes, and what it opens stays when it ends.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use ft_plugin_guest::core::settings::{Kind as Set, Page, Value};
use ft_plugin_guest::core::ui::{Event, Kind, ListRow};
use ft_plugin_run::host::{Action, Dropped, Record};
use ft_plugin_run::{build, Run};
use ring_link::{Offer, Provides};

/// The program, built once per test run.
fn program() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| build("quick-ring"))
}

/// A folder that goes with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let name = format!("quick-ring-host-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir(&path).unwrap();
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Without the hotkey: a FinalTools this computer has in use may have it.
fn open() -> Run {
    let without = |data: &Path| {
        std::fs::write(data.join("settings.json"), "{\"launch\": false}").unwrap();
    };
    Run::start(program(), without)
}

fn rows(seen: &[Action], id: &str) -> Vec<ListRow> {
    let tree = seen.iter().rev().find_map(|a| match a {
        Action::Ui(tree) => Some(tree),
        _ => None,
    });
    match tree.expect("a panel").find(id).map(|n| &n.kind) {
        Some(Kind::List { rows }) => rows.clone(),
        _ => Vec::new(),
    }
}

fn page(seen: &[Action]) -> &Page {
    let page = seen.iter().rev().find_map(|a| match a {
        Action::Settings { page, .. } => Some(&**page),
        _ => None,
    });
    page.expect("the settings")
}

#[test]
fn what_is_put_on_the_ring_is_there() {
    let folder = Folder::new("items");
    let mut run = open();
    let quiet = run.memory();
    let began = Instant::now();
    let seen = run.tell(|h| h.open(Some(Record::Empty)));
    println!("open after {} ms", began.elapsed().as_millis());
    assert!(rows(&seen, "items").is_empty());

    let game = folder.0.join("Dota 2.url");
    std::fs::write(&game, "[InternetShortcut]\nURL=steam://rungameid/570\n").unwrap();
    let dropped = Dropped {
        name: "Dota 2.url".into(),
        size: 10,
        path: game,
    };
    // It may have been drawn after it was heard.
    run.tell(|h| h.drop_files("drop", vec![dropped]));
    let on_it = |a: &Action| match a {
        Action::Ui(_) => rows(std::slice::from_ref(a), "items").len() == 1,
        _ => false,
    };
    run.tell(|h| h.input("a name that nothing has"));
    run.tell(|h| h.input(""));
    let there = run.wait(Duration::from_secs(20), on_it);
    let row = rows(&[there], "items").remove(0);
    assert_eq!((row.title.as_str(), row.right.as_str()), ("Dota 2", "往上"));
    assert!(row.icon.is_some());

    let seen = run.tell(|h| h.open_settings(1, None));
    let settings = page(&seen);
    assert_eq!(settings.images.len(), 1);
    assert!(settings.row("to0").is_some() && settings.row("way0").is_some());
    println!(
        "{} KB at first, {} KB after",
        quiet >> 10,
        run.memory() >> 10
    );
    assert!(run.memory() < 40 << 20);
    run.tell(|h| h.close_settings());

    let pressed = Event::RowButton {
        list: "items".into(),
        row: row.id,
        button: "remove".into(),
    };
    run.tell(|h| h.event(pressed));
    let seen = run.tell(|h| h.open_settings(2, None));
    assert!(page(&seen).row("to0").is_none());
    run.quit();
}

/// Stands in for 格式转换.
struct Converts;

impl Provides for Converts {
    fn offers(&self, _: &[PathBuf]) -> Vec<Offer> {
        Vec::new()
    }

    fn takes(&self, _: Vec<PathBuf>, _: u8, _: (i32, i32)) -> bool {
        false
    }
}

#[test]
fn it_says_whether_there_is_something_for_files() {
    if std::env::var_os("CI").is_none() {
        return println!("not beside a FinalTools that is in use: set CI to try it");
    }
    let mut run = open();
    let mut says = |number| {
        let seen = run.tell(|h| h.open_settings(number, None));
        let said = match &page(&seen).row("convert").unwrap().kind {
            Set::Info { value, .. } => value.clone(),
            other => panic!("{other:?}"),
        };
        run.tell(|h| h.close_settings());
        said
    };
    assert_eq!(says(1), "没有接上");
    assert!(ring_link::is_here());
    let served = ring_link::serve(ring_link::CONVERT, Converts).unwrap();
    assert_eq!(says(2), "已接上");
    drop(served);
    run.tell(|h| h.open_settings(3, None));
    let seen = run.tell(|h| assert!(h.set("launch", Value::On(true)).is_none()));
    let on = &page(&seen).row("launch").unwrap().kind;
    assert!(matches!(on, Set::Switch { on: true }), "{on:?}");
    run.quit();
}

/// How it opens things: another process of it, which ends when that is done.
#[test]
fn what_it_opens_is_opened() {
    let folder = Folder::new("opens");
    let made = folder.0.join("made.txt");
    let script = folder.0.join("写一个.cmd");
    std::fs::write(&script, "@echo off\r\necho %CD%> made.txt\r\n").unwrap();
    let ended = Command::new(program()).arg("--open").arg(&script).status();
    assert_eq!(ended.unwrap().code(), Some(0));
    let until = Instant::now() + Duration::from_secs(20);
    while std::fs::read(&made).map_or(0, |t| t.len()) == 0 {
        assert!(Instant::now() < until, "it was not opened");
        std::thread::sleep(Duration::from_millis(50));
    }
    let none = folder.0.join("none.exe");
    let ended = Command::new(program()).arg("--open").arg(none).status();
    assert_eq!(ended.unwrap().code(), Some(2));
}
