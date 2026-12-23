//! The release program run by FinalTools' own host (`ft-plugin-run`). It reads the volumes there are and changes none.
#![cfg(windows)]

use std::time::{Duration, Instant};

use ft_plugin_guest::core::ui::{Kind, Node, Tree};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};

fn newest(tree: &mut Tree, actions: Vec<Action>) {
    for action in actions {
        if let Action::Ui(newer) = action {
            *tree = newer;
        }
    }
}

fn has(tree: &Tree, id: &str) -> bool {
    tree.find(id).is_some()
}

/// Types `text` until the panel is as `done` says: what the plug-in's own thread sends comes when it comes.
fn typed(run: &mut Run, tree: &mut Tree, text: &str, done: impl Fn(&Tree) -> bool) {
    let by = Instant::now() + Duration::from_secs(10);
    loop {
        newest(tree, run.tell(|h| h.input(text)));
        if done(tree) {
            return;
        }
        assert!(Instant::now() < by, "{tree:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn looked(tree: &Tree) -> bool {
    let reading = |n: &Node| matches!(&n.kind, Kind::Text { text, .. } if text.starts_with("正在"));
    !tree.find("state").is_some_and(reading)
}

/// With playback devices or without one (GitHub's machines): it shows its panel, hears what is typed, is opened again,
/// and ends by itself.
#[test]
fn it_opens_and_ends() {
    let exe = build("volume");
    let began = Instant::now();
    let (mut run, actions) = Run::open(&exe, Record::Empty);
    println!("first tree after {} ms", began.elapsed().as_millis());
    let Some(Action::Ui(first)) = actions.last() else {
        panic!("{actions:?}")
    };
    let mut tree = first.clone();
    typed(&mut run, &mut tree, "", looked);
    if has(&tree, "under-device") {
        typed(&mut run, &mut tree, "no program is called this", |t| {
            has(t, "none") || has(t, "state")
        });
    }
    for _ in 0..20 {
        run.tell(|h| h.close());
        let actions = run.tell(|h| h.open(Some(Record::Empty)));
        assert!(
            matches!(actions.first(), Some(Action::Ui(_))),
            "{actions:?}"
        );
    }
    println!("private memory: {} KB", run.memory() >> 10);
    run.tell(|h| h.close());
    run.quit();
}
