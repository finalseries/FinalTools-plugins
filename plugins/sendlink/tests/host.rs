//! The release program run by FinalTools' own host (`ft-plugin-run`), as far as it goes without the site: no pass is given
//! here, and without one nothing is sent anywhere.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use ft_plugin_guest::core::protocol::{AccountState, PassOutcome};
use ft_plugin_guest::core::ui::{Event, Kind, Tree};
use ft_plugin_run::host::{Action, Dropped, Record};
use ft_plugin_run::{build, Run};

/// The program, built once per test run.
fn program() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| build("sendlink"))
}

const LONG: Duration = Duration::from_secs(60);

/// What it may have for itself while nothing goes on.
const IDLE: u64 = 10 << 20;

/// Whether the ticket says this in its large words.
fn says(action: &Action, words: &str) -> bool {
    let Action::Ui(tree) = action else {
        return false;
    };
    matches!(tree.find("title").map(|n| &n.kind), Some(Kind::Text { text, .. }) if text == words)
}

/// The first tree with these large words, among `seen` or to come.
fn until(run: &mut Run, seen: Vec<Action>, words: &str) -> Tree {
    let found = seen.into_iter().find(|a| says(a, words));
    match found.unwrap_or_else(|| run.wait(LONG, |a| says(a, words))) {
        Action::Ui(tree) => tree,
        other => panic!("{other:?}"),
    }
}

fn press(run: &mut Run) -> Vec<Action> {
    run.tell(|h| h.event(Event::Clicked { id: "main".into() }))
}

#[test]
fn it_signs_in_takes_files_and_asks_before_it_uses_the_account() {
    let mut run = Run::start(program(), |_| ());
    let seen = run.tell(|h| {
        h.account(AccountState::Out);
        h.open(Some(Record::Empty));
    });
    until(&mut run, seen, "登录就能发");
    let seen = press(&mut run);
    assert!(seen.iter().any(|a| matches!(a, Action::SignIn)));
    let seen = run.tell(|h| h.account(AccountState::Waiting));
    until(&mut run, seen, "去浏览器里按「允许」");
    let seen = run.tell(|h| h.account(AccountState::Ask));
    until(&mut run, seen, "把文件放上来");

    let file = std::env::temp_dir().join(format!("sendlink-host-{}.txt", std::process::id()));
    std::fs::write(&file, "one").unwrap();
    let dropped = Dropped {
        name: "one.txt".into(),
        size: 3,
        path: file.clone(),
    };
    let seen = run.tell(|h| h.drop_files("files", vec![dropped]));
    until(&mut run, seen, "1 个文件");
    let asked = |a: &Action| match a {
        Action::Pass { request, ask } => Some((*request, *ask)),
        _ => None,
    };
    let seen = press(&mut run);
    let (request, ask) = seen.iter().find_map(asked).expect("a pass is asked for");
    assert!(ask, "the person pressed the button");
    let mut seen = run.tell(|h| h.passed(request, PassOutcome::Declined, vec![]));
    let refused = |a: &Action| {
        let Action::Ui(tree) = a else { return false };
        let note = tree.find("note").map(|n| &n.kind);
        matches!(note, Some(Kind::Text { text, .. }) if text.contains("你没有允许"))
    };
    if !seen.iter().any(refused) {
        seen.push(run.wait(LONG, refused));
    }
    assert!(!seen.iter().any(|a| asked(a).is_some()), "asked once");

    run.tell(|h| h.close());
    std::thread::sleep(Duration::from_secs(1));
    let used = run.memory();
    println!("waiting: {} KiB", used >> 10);
    assert!(used < IDLE);
    run.quit();
    std::fs::remove_file(file).unwrap();
}
