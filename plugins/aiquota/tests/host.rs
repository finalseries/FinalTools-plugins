//! The release program run by FinalTools' own host (`ft-plugin-run`), with programs that say what the services' would.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use ft_plugin_guest::core::settings::{Kind as Row, Page, Value};
use ft_plugin_guest::core::ui::{Dial, Event, Kind, Tree};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};

/// The program, built once per test run.
fn program() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| build("aiquota"))
}

const LONG: Duration = Duration::from_secs(60);

/// What it may have for itself while nothing goes on.
const IDLE: u64 = 10 << 20;

/// The environment is the whole process's.
static ALONE: Mutex<()> = Mutex::new(());

fn texts(action: &Action) -> Vec<String> {
    match action {
        Action::Gauges(gauges) => gauges.iter().map(|(g, _)| g.text.clone()).collect(),
        _ => Vec::new(),
    }
}

/// The dials of the last panel that was sent.
fn dials(seen: &[Action]) -> Vec<Dial> {
    let tree = seen.iter().rev().find_map(|a| match a {
        Action::Ui(tree) => Some(tree),
        _ => None,
    });
    let of = |tree: &Tree| match &tree.find("dials")?.kind {
        Kind::Dials { dials, .. } => Some(dials.clone()),
        _ => None,
    };
    tree.and_then(of).unwrap_or_default()
}

#[test]
fn it_asks_when_the_person_looks_and_is_small_while_it_waits() {
    let _alone = ALONE.lock().unwrap();
    let exe = program();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let home = std::env::temp_dir().join(format!("aiquota-home-{}-{stamp}", std::process::id()));
    std::fs::create_dir(&home).unwrap();
    let write = |name: &str, lines: &[&str]| {
        let text = format!("@echo off\r\n{}\r\n", lines.join("\r\n"));
        std::fs::write(home.join(name), text).unwrap();
    };
    let usage = r#"echo {"type":"control_response","response":{"subtype":"success","request_id":"2","response":{"rate_limits_available":true,"rate_limits":{"five_hour":{"utilization":10,"resets_at":null},"seven_day":{"utilization":24.4,"resets_at":null}}}}}"#;
    let hello = r#"echo {"type":"control_response","response":{"subtype":"success","request_id":"1","response":{"account":{"email":"a@example.com"}}}}"#;
    write("claude.cmd", &[hello, usage, "set /p x="]);
    // A stand-in with a reset card, which is used here: nobody's real one is near.
    let limits = |left: u32, cards: &str| {
        format!(
            r#"echo {{"id":2,"result":{{"rateLimits":{{"primary":{{"usedPercent":{},"windowDurationMins":10080}}}},"rateLimitResetCredits":{{"availableCount":1,"credits":[{cards}]}}}}}}"#,
            100 - left
        )
    };
    let hi = r#"echo {"id":1,"result":{}}"#;
    let who = r#"echo {"id":"mail","result":{"account":{"email":"b@example.com"}}}"#;
    let card = r#"{"id":"c","status":"available","expiresAt":4102444800}"#;
    let reset = r#"echo {"id":3,"result":{"outcome":"reset"}}"#;
    let wait = r#"findstr "^" >>"%~dp0heard.txt""#;
    let (before, after) = (limits(24, card), limits(100, ""));
    write("codex.cmd", &[hi, &before, who, reset, wait]);
    // Only these are there, wherever the person has the real ones.
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
    let path = std::env::join_paths([home.clone(), system]).unwrap();
    let real = ["PATH", "USERPROFILE", "APPDATA", "LOCALAPPDATA"].map(|n| (n, std::env::var_os(n)));
    std::env::set_var("PATH", path);
    for (name, _) in &real[1..] {
        std::env::set_var(name, &home);
    }
    let run = std::panic::catch_unwind(|| Run::start(exe, |_| ()));
    for (name, value) in real {
        match value {
            Some(value) => std::env::set_var(name, value),
            None => std::env::remove_var(name),
        }
    }
    let mut run = run.unwrap_or_else(|error| std::panic::resume_unwind(error));

    // Its places are there before anybody opened it.
    let first = run.wait(LONG, |a| matches!(a, Action::Gauges(_)));
    assert_eq!(texts(&first).len(), 2);
    std::thread::sleep(Duration::from_secs(1));
    let used = run.memory();
    println!("waiting: {} KiB", used >> 10);
    assert!(used < IDLE);

    let wanted = [
        "Claude 本周剩 76%，5 小时剩 90% · a@example.com",
        "ChatGPT 本周剩 24% · b@example.com",
    ];
    let seen = run.tell(|h| h.shown());
    if !seen.iter().any(|a| texts(a) == wanted) {
        run.wait(LONG, |a| texts(a) == wanted);
    }
    let seen = run.tell(|h| h.open(Some(Record::Empty)));
    let two = dials(&seen);
    let words: Vec<_> = two.iter().map(|d| [&*d.title, &*d.value]).collect();
    assert_eq!(words, [["Claude", "76"], ["ChatGPT", "24"]]);
    assert_eq!(two[1].buttons[0].label, "重置卡 ×1");

    // Two presses use it, and the numbers after that are the new ones.
    let press = |button: &str| Event::RowButton {
        list: "dials".into(),
        row: "codex".into(),
        button: button.into(),
    };
    let seen = run.tell(|h| h.event(press("card")));
    assert_eq!(dials(&seen)[0].title, "使用 1 张重置卡？");
    write("codex.cmd", &[hi, &after, who, reset, wait]);
    let done = |a: &Action| {
        let dials = dials(std::slice::from_ref(a));
        dials.first().is_some_and(|d| d.title == "已经重置")
    };
    let seen = run.tell(|h| h.event(press("use")));
    let last = match seen.into_iter().find(done) {
        Some(last) => last,
        None => run.wait(LONG, done),
    };
    let last = &dials(&[last])[0];
    let lines: Vec<_> = last.lines.iter().map(|l| [&*l.left, &*l.right]).collect();
    assert_eq!(lines, [["本周额度", "100%"], ["重置卡", "没有了"]]);
    let heard = std::fs::read_to_string(home.join("heard.txt")).unwrap();
    let used = heard.matches("rateLimitResetCredit/consume").count();
    assert_eq!((used, heard.contains(r#""creditId":"c""#)), (1, true));
    run.quit();
    std::fs::remove_dir_all(home).unwrap();
}

/// The last page of the settings that was sent.
fn page(seen: &[Action]) -> Option<&Page> {
    seen.iter().rev().find_map(|a| match a {
        Action::Settings { page, .. } => Some(&**page),
        _ => None,
    })
}

fn has(seen: &[Action], id: &str) -> bool {
    let tree = seen.iter().rev().find_map(|a| match a {
        Action::Ui(tree) => Some(tree),
        _ => None,
    });
    tree.is_some_and(|t| t.find(id).is_some())
}

/// As 0.6.0 left it: all that can be looked at without asking anybody.
fn kept(own: &Path) {
    let kept = r#"{"off":["claude","codex","grok","agy"],"remind":{"days":0,"look":"dust"}}"#;
    std::fs::write(own.join("kept.json"), kept).unwrap();
}

#[test]
fn its_settings_are_in_one_place_with_either_finaltools() {
    let _alone = ALONE.lock().unwrap();
    let edit = |id: &str| Event::Clicked { id: id.into() };
    // One that has a page for them, in a process that has no panel.
    let mut run = Run::start(program(), kept);
    let seen = run.tell(|h| h.open_settings(1, Some(Record::Empty)));
    let first = page(&seen).expect("a page");
    assert_eq!(first.row("remind").unwrap().kind, Row::Switch { on: false });
    assert!(!seen.iter().any(|a| matches!(a, Action::Ui(_))));
    let seen = run.tell(|h| assert_eq!(h.set("remind", Value::On(true)), None));
    let on = page(&seen).unwrap();
    assert!(on.trouble.is_none() && !on.row("days").unwrap().off);
    let seen = run.tell(|h| h.open(Some(Record::Empty)));
    assert!(has(&seen, "edit"));
    let seen = run.tell(|h| h.event(edit("edit")));
    assert!(!has(&seen, "remind") && !has(&seen, "add"));
    run.tell(|h| h.close_settings());
    run.quit_and(|own| {
        let kept = std::fs::read_to_string(own.join("kept.json")).unwrap();
        assert!(kept.contains(r#""days": 3"#), "{kept}");
    });
    // One from before: they are where they were.
    let mut run = Run::start_before_settings(program(), kept);
    run.tell(|h| h.open(Some(Record::Empty)));
    let seen = run.tell(|h| h.event(edit("edit")));
    assert!(has(&seen, "remind") && has(&seen, "add"));
    let seen = run.tell(|h| h.event(edit("remind")));
    assert!(has(&seen, "days") && has(&seen, "none"));
    run.quit();
}

/// The person's own programs and plans, of which it prints how much is left. `AIQUOTA_SKIP=claude,grok` leaves some out.
#[test]
#[ignore = "asks the services about the plans of who runs it"]
fn the_real_programs_answer() {
    let _alone = ALONE.lock().unwrap();
    let skip = std::env::var("AIQUOTA_SKIP").unwrap_or_default();
    let skip: Vec<_> = skip.split(',').filter(|s| !s.is_empty()).collect();
    let mut run = Run::start(program(), |own| {
        let kept = format!(r#"{{"off":{skip:?}}}"#);
        std::fs::write(own.join("kept.json"), kept).unwrap();
    });
    let began = std::time::Instant::now();
    let mut seen = run.tell(|h| h.shown());
    let waits =
        |a: &Action| texts(a).is_empty() || texts(a).iter().any(|t| t.contains("正在查询……"));
    if seen.last().is_none_or(waits) {
        seen.push(run.wait(LONG, |a| !waits(a)));
    }
    println!(
        "after {:?}: {:#?}",
        began.elapsed(),
        texts(seen.last().unwrap())
    );
    std::thread::sleep(Duration::from_secs(3));
    println!("waiting: {} KiB", run.memory() >> 10);
    run.quit();
}
