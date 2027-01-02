//! The release program run by FinalTools' own host (`ft-plugin-run`). Nothing of the computer it runs on is changed but that it is
//! kept awake for a moment: no colours, no microphone.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

use ft_plugin_guest::core::settings::Page;
use ft_plugin_guest::core::ui::{Event, Kind, Switch};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};

/// The program, built once per test run.
fn program() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| build("quick-switches"))
}

fn switches(seen: &[Action]) -> Option<Vec<Switch>> {
    let tree = seen.iter().rev().find_map(|a| match a {
        Action::Ui(tree) => Some(tree),
        _ => None,
    })?;
    match &tree.find("switches")?.kind {
        Kind::Switches { switches, .. } => Some(switches.clone()),
        _ => None,
    }
}

fn page(seen: &[Action]) -> Page {
    let page = seen.iter().rev().find_map(|a| match a {
        Action::Settings { page, .. } => Some((**page).clone()),
        _ => None,
    });
    page.expect("the settings")
}

/// The settings are answered after everything that was told before, so the panel was drawn by then.
fn told(run: &mut Run, number: u32, event: Event) -> (Switch, Page) {
    let mut seen = run.tell(|h| h.event(event));
    seen.extend(run.tell(|h| h.open_settings(number, None)));
    run.tell(|h| h.close_settings());
    (switches(&seen).expect("a panel").remove(0), page(&seen))
}

#[test]
fn it_keeps_the_computer_awake_until_it_is_told_otherwise() {
    let mut run = Run::start(program(), |_| {});
    let began = Instant::now();
    let seen = run.tell(|h| h.open(Some(Record::Empty)));
    println!("open after {} ms", began.elapsed().as_millis());
    let first = switches(&seen).expect("the panel is there at once");
    assert_eq!(
        first.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        ["awake", "dark", "mic"]
    );
    assert!(!first[0].on && first.iter().all(|s| s.icon.is_some()));

    let press = |button: &str| Event::RowButton {
        list: "switches".into(),
        row: "awake".into(),
        button: button.into(),
    };
    let (awake, page) = told(&mut run, 1, press("30"));
    assert_eq!(
        (awake.on, awake.value.as_str(), awake.left),
        (true, "30", Some(100))
    );
    assert!(page.row("screen").is_some() && page.row("taskbar").is_some());
    assert!(!told(&mut run, 2, press("30")).0.on);
    println!("{} KB", run.memory() >> 10);
    assert!(run.memory() < 20 << 20);
    run.quit();
}
