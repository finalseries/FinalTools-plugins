//! The release program run by FinalTools' own host (`ft-plugin-run`).
#![cfg(windows)]

use std::time::{Duration, Instant};

use ft_plugin_guest::core::ui::{Event, Kind, Tree};
use ft_plugin_run::host::{Action, Host, Record};
use ft_plugin_run::{build, Run};

/// The dial can be pressed, and the results before when `past` says so.
fn dial(tree: &Tree, past: bool) {
    let has = ["go", "past"].map(|spot| tree.has_spot("dial", spot));
    assert_eq!(has, [true, past], "{tree:?}");
}

fn is_picture(action: &Action) -> bool {
    matches!(action, Action::Picture(_))
}

/// The dial is there with the panel, not after it, unless the computer was too busy to draw it in time.
fn with_its_dial(actions: &[Action], began: Instant) {
    let in_time = began.elapsed() < netspeed::FIRST;
    assert!(is_picture(&actions[0]) || !in_time, "{actions:?}");
}

/// Presses a place on the picture.
fn press(host: &mut Host, spot: &str) {
    let (id, spot) = ("dial".into(), spot.into());
    host.event(Event::SpotClicked { id, spot });
}

fn enter(host: &mut Host) {
    let text = String::new();
    host.event(Event::Entered { text });
}

fn shown(actions: &[Action]) -> &Tree {
    let tree = actions.iter().rev().find_map(|action| match action {
        Action::Ui(tree) => Some(tree),
        _ => None,
    });
    tree.unwrap_or_else(|| panic!("{actions:?}"))
}

/// Opening it and typing begins nothing, and it ends by itself.
#[test]
fn it_opens_and_ends() {
    let exe = build("netspeed");
    let began = Instant::now();
    let (mut run, actions) = Run::open(&exe, Record::Empty);
    println!("first tree after {} ms", began.elapsed().as_millis());
    dial(shown(&actions), false);
    with_its_dial(&actions, began);
    if !actions.iter().any(is_picture) {
        run.wait(Duration::from_secs(20), is_picture);
    }
    assert!(run.tell(|h| h.input("300")).is_empty());
    let kept =
        br#"{"past":[{"at":"12-24 17:30","server":"S","down":271.0,"up":null,"latency":5.0}]}"#;
    for _ in 0..20 {
        run.tell(|h| h.close());
        let began = Instant::now();
        let actions = run.tell(|h| h.open(Some(Record::Data(kept.to_vec()))));
        dial(shown(&actions), true);
        with_its_dial(&actions, began);
        let actions = run.tell(|h| press(h, "past"));
        assert!(shown(&actions).find("past").is_some());
    }
    println!("private memory: {} KB", run.memory() >> 10);
    println!("program: {} KB", exe.metadata().unwrap().len() >> 10);
    run.quit();
}

/// With the real servers: `cargo test -p netspeed --test host -- --ignored --nocapture`. It moves some hundred megabytes.
#[test]
#[ignore = "it needs the internet and moves a lot"]
fn it_tests_the_line() {
    let exe = build("netspeed");
    let (mut run, _) = Run::open(&exe, Record::Empty);
    // One that is stopped at once is not in the way of the next.
    run.tell(|h| press(h, "go"));
    let actions = run.tell(|h| press(h, "go"));
    dial(shown(&actions), false);
    run.tell(enter);
    let began = Instant::now();
    let mut pictures = 0;
    run.wait(Duration::from_secs(60), |action| {
        pictures += u32::from(is_picture(action));
        // Only pictures come while it runs.
        matches!(action, Action::Ui(_))
    });
    println!("{pictures} pictures in {} ms", began.elapsed().as_millis());
    println!("private memory: {} KB", run.memory() >> 10);
    let actions = run.tell(|h| press(h, "past"));
    let past = shown(&actions).find("past").map(|n| &n.kind);
    let Some(Kind::List { rows }) = past else {
        panic!("it did not work: {past:?}")
    };
    println!("{:?}", rows[0]);
    // Closed in the middle of one, it still ends in time.
    let id = "back".into();
    run.tell(|h| h.event(Event::Clicked { id }));
    run.tell(|h| press(h, "go"));
    std::thread::sleep(Duration::from_secs(3));
    run.quit();
}
