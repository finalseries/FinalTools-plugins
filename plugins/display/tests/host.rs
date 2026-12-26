//! The release program run by FinalTools' own host (`ft-plugin-run`). It reads the monitors there are and changes none.
#![cfg(windows)]

use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::SaveOutcome;
use ft_plugin_guest::core::ui::{Event, Kind, Node, Tree};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};

fn label(tree: &Tree) -> Option<&str> {
    match &tree.find("apply")?.kind {
        Kind::Button { label, .. } => Some(label),
        _ => None,
    }
}

fn needs_change(node: &Node) -> bool {
    match &node.kind {
        Kind::Slider {
            value,
            enabled: true,
            ..
        } => *value != 31,
        Kind::Row { children } | Kind::Column { children } => children.iter().any(needs_change),
        _ => false,
    }
}

/// With monitors that answer or without one (GitHub's machines): it shows its panel, hears what is typed, keeps a name for
/// a monitor, is opened again, and ends by itself.
#[test]
fn it_opens_and_ends() {
    let exe = build("display");
    let began = Instant::now();
    let (mut run, actions) = Run::open(&exe, Record::Empty);
    println!("first tree after {} ms", began.elapsed().as_millis());
    let Some(Action::Ui(first)) = actions.last() else {
        panic!("{actions:?}")
    };
    let mut tree = first.clone();
    // One that is at 31% already has no button for it.
    let by = Instant::now() + Duration::from_secs(3);
    while label(&tree).is_none() && Instant::now() < by {
        for action in run.tell(|h| h.input("31")) {
            if let Action::Ui(newer) = action {
                tree = newer;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("{tree:?}");
    assert!(
        !needs_change(&tree.root) || label(&tree).is_some(),
        "{tree:?}"
    );
    if let Some(label) = label(&tree) {
        assert!(label.ends_with("设为 31%"), "{label}");
    }
    for action in run.tell(|h| h.input("")) {
        if let Action::Ui(newer) = action {
            tree = newer;
        }
    }
    let clicked = |id: &str| Event::Clicked { id: id.into() };
    let can_name = if tree.find("more").is_some() {
        let details = run.tell(|h| h.event(clicked("more")));
        let Some(Action::Ui(detail)) = details.last() else {
            panic!("{details:?}")
        };
        assert!(detail.find("return").is_some(), "{detail:?}");
        detail.find("alias").is_some()
    } else {
        assert!(
            matches!(tree.find("state").map(|n| &n.kind), Some(Kind::Text { text, .. }) if text == "没有找到显示器"),
            "{tree:?}"
        );
        false
    };
    if can_name {
        let naming = run.tell(|h| h.event(clicked("alias")));
        let Some(Action::Ui(edit)) = naming.last() else {
            panic!("{naming:?}")
        };
        let field = edit.find("alias").unwrap();
        assert!(matches!(field.kind, Kind::TextField { .. }), "{edit:?}");
        let id = field.id.clone();
        let value = "书桌屏".to_string();
        let done = run.tell(|h| h.event(Event::Submitted { id, value }));
        let [Action::Save { request, bytes }, Action::Ui(tree)] = &done[..] else {
            panic!("{done:?}")
        };
        assert!(format!("{tree:?}").contains("书桌屏"), "{tree:?}");
        run.tell(|h| h.saved(*request, SaveOutcome::Saved));
        run.tell(|h| h.close());
        let record = Record::Data(bytes.clone());
        let again = run.tell(|h| h.open(Some(record)));
        let named = |a: &Action| matches!(a, Action::Ui(t) if format!("{t:?}").contains("书桌屏"));
        if !again.iter().any(named) {
            run.wait(Duration::from_secs(3), named);
        }
    }
    for _ in 0..20 {
        run.tell(|h| h.close());
        let again = run.tell(|h| h.open(Some(Record::Empty)));
        assert!(matches!(again.last(), Some(Action::Ui(_))), "{again:?}");
    }
    println!("{} KiB of its own", run.memory() / 1024);
    run.tell(|h| h.close());
    run.quit();
}
