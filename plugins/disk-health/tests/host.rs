//! The release program run by FinalTools' own host (`ft-plugin-run`), with the disks of the computer it is on. It prints no
//! names and no numbers of theirs: what they are is nobody's business, and a computer may have none that can be read.
#![cfg(windows)]

use std::time::{Duration, Instant};

use ft_plugin_guest::core::ui::{Dial, Event, Kind, Tree};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};

/// The first tree that is as asked: among `seen`, or to come.
fn tree(run: &mut Run, seen: Vec<Action>, wanted: impl Fn(&Tree) -> bool) -> Tree {
    let wanted = |a: &Action| matches!(a, Action::Ui(tree) if wanted(tree));
    let action = seen.into_iter().find(|a| wanted(a));
    match action.unwrap_or_else(|| run.wait(Duration::from_secs(60), wanted)) {
        Action::Ui(tree) => tree,
        other => panic!("{other:?}"),
    }
}

fn dials(tree: &Tree) -> &[Dial] {
    match tree.find("disks").map(|n| &n.kind) {
        Some(Kind::Dials { dials, .. }) => dials,
        _ => &[],
    }
}

fn says<'a>(tree: &'a Tree, id: &str) -> &'a str {
    match tree.find(id).map(|n| &n.kind) {
        Some(Kind::Text { text, .. }) => text,
        _ => "",
    }
}

/// Nobody is asked any more, whether it has a card, a small one or a line.
fn done(tree: &Tree) -> bool {
    let busy = |text: &str| ["正在检查", "等待检查"].contains(&text);
    let waits = |d: &Dial| d.pale || busy(&d.label) || busy(&d.value);
    let cards = match tree.find("disks").map(|n| &n.kind) {
        Some(Kind::Dials { dials, rest, .. }) => !dials.iter().chain(rest).any(waits),
        _ => says(tree, "sum") == "没有找到硬盘",
    };
    let lines = match tree.find("more").map(|n| &n.kind) {
        Some(Kind::List { rows }) => !rows.iter().any(|r| busy(&r.right)),
        _ => true,
    };
    cards && lines
}

#[test]
fn the_disks_here_are_asked_and_shown() {
    let exe = build("disk-health");
    let began = Instant::now();
    let (mut run, seen) = Run::open(&exe, Record::Empty);
    let all = tree(&mut run, seen, done);
    println!(
        "{} disks after {} ms",
        dials(&all).len(),
        began.elapsed().as_millis()
    );
    println!("{} KB", run.memory() >> 10);
    for dial in dials(&all) {
        let (id, action) = ("actions".into(), "back".into());
        let back = Event::Acted { id, action };
        let (list, row) = ("disks".into(), dial.id.clone());
        let seen = run.tell(|h| {
            h.event(Event::RowButton {
                list,
                row,
                button: "open".into(),
            })
        });
        let one = tree(&mut run, seen, |t| t.find("verdict").is_some());
        // With a number on its card it was judged, and the other way round.
        let judged = says(&one, "verdict") != "无法判断";
        println!("judged: {judged}, number: {}", !dial.value.is_empty());
        assert!(!judged || !dial.value.is_empty() || says(&one, "verdict") == "尽快备份");
        let seen = run.tell(|h| h.event(back));
        tree(&mut run, seen, |t| !dials(t).is_empty());
    }
    run.tell(|h| h.close());
    let seen = run.tell(|h| h.open(Some(Record::Empty)));
    tree(&mut run, seen, done);
    run.quit();
}
