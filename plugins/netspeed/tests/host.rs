//! The release program run by FinalTools' own host (`ft-plugin-run`).
#![cfg(windows)]

use std::time::{Duration, Instant};

use ft_plugin_guest::core::ui::{Event, Kind, Tree};
use ft_plugin_run::host::{Action, Host, Record};
use ft_plugin_run::{build, Run};

/// The dial can be pressed and the line checked, and there are the results before when `past` says so.
fn dial(tree: &Tree, past: bool) {
    let has = ["go", "line", "past"].map(|spot| tree.has_spot("dial", spot));
    assert_eq!(has, [true, true, past], "{tree:?}");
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

/// Checks the line to what is typed, and how many devices there are on the way.
fn check(run: &mut Run, text: &str) -> usize {
    let text = text.into();
    let actions = run.tell(|h| h.event(Event::Entered { text }));
    assert!(shown(&actions).has_spot("dial", "halt"));
    let began = Instant::now();
    let mut pictures = 0;
    let end = run.wait(Duration::from_secs(60), |action| {
        pictures += u32::from(is_picture(action));
        // Only pictures come while it runs.
        matches!(action, Action::Ui(_))
    });
    let took = began.elapsed().as_millis();
    println!("{pictures} pictures in {took} ms");
    let end = [end];
    assert!(shown(&end).has_spot("dial", "again"), "{end:?}");
    let actions = run.tell(|h| press(h, "hops"));
    let tree = shown(&actions);
    let devices = (0..).take_while(|n| tree.has_spot("dial", &format!("hop-{n}")));
    devices.count()
}

/// The way to this computer itself, which has one device and needs no internet.
#[test]
fn it_checks_a_line() {
    let exe = build("netspeed");
    let (mut run, _) = Run::open(&exe, Record::Empty);
    assert_eq!(check(&mut run, "127.0.0.1"), 1);
    run.tell(|h| press(h, "shut"));
    // Closed in the middle of one, it still ends in time.
    run.tell(|h| press(h, "again"));
    std::thread::sleep(Duration::from_millis(700));
    run.quit();
}

/// It sends some hundred small questions.
#[test]
#[ignore = "it needs the internet"]
fn it_checks_the_line_to_a_server() {
    let exe = build("netspeed");
    let (mut run, _) = Run::open(&exe, Record::Empty);
    for host in ["speed.cloudflare.com", "github.com"] {
        let devices = check(&mut run, host);
        println!("{host}: {devices} devices");
        assert!(devices > 1);
        run.tell(|h| press(h, "shut"));
    }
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
