//! The release program run by FinalTools' own host (`ft-plugin-run`), with an answer made up here.
#![cfg(windows)]

use std::time::{Duration, Instant};

use currency::money::{COINS, CURRENCIES};
use ft_plugin_guest::core::protocol::{HttpOutcome, RequestId};
use ft_plugin_guest::core::ui::{Event, Kind, Tree};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};

fn answer(actions: &[Action]) -> String {
    let mut trees = actions.iter().filter_map(|a| match a {
        Action::Ui(tree) => Some(tree),
        _ => None,
    });
    let tree: &Tree = trees.next_back().expect("a tree");
    match tree.find("answer").map(|n| &n.kind) {
        Some(Kind::Text { text, .. }) => text.clone(),
        _ => String::new(),
    }
}

/// What it wants to have from the network.
fn asked(actions: &[Action]) -> Vec<(RequestId, String)> {
    let asked = actions.iter().filter_map(|a| match a {
        Action::Http { request, url, .. } => Some((*request, url.clone())),
        _ => None,
    });
    asked.collect()
}

fn ok() -> HttpOutcome {
    HttpOutcome::Response {
        status: 200,
        headers: Vec::new(),
    }
}

/// Answers all it wants, with as many rates of the past as in the 90 days, which are the most that come at once.
fn answered(run: &mut Run, mut actions: Vec<Action>) -> Vec<Action> {
    let mut all = Vec::new();
    loop {
        let asked = asked(&actions);
        all.append(&mut actions);
        if asked.is_empty() {
            return all;
        }
        for (request, url) in asked {
            let body = match url.as_str() {
                url if url.contains("coingecko") => prices(),
                url if url.contains("from=") => rates(1..=90),
                _ => rates(24..=24),
            };
            actions.extend(run.tell(|h| h.http(request, ok(), body)));
        }
    }
}

/// Each with a week of prices, as many as the source has.
fn prices() -> Vec<u8> {
    let week = vec!["49999.123456"; 168].join(",");
    let coins = COINS.iter().map(|c| {
        format!(
            r#"{{"id":"{}","current_price":50000,"price_change_percentage_24h":1.5,"sparkline_in_7d":{{"price":[{week}]}}}}"#,
            c.coin
        )
    });
    format!("[{}]", coins.collect::<Vec<_>>().join(",")).into_bytes()
}

/// All currencies' on some days, as the source writes them.
fn rates(days: std::ops::RangeInclusive<u32>) -> Vec<u8> {
    let mut all = Vec::new();
    for day in days {
        let date = format!("2026-{:02}-{:02}", 9 + day / 31, 1 + day % 31);
        let date = if day == 24 { "2026-12-24" } else { &date };
        for c in &CURRENCIES {
            let code = c.code;
            all.push(format!(
                r#"{{"date":"{date}","base":"USD","quote":"{code}","rate":2.5}}"#
            ));
        }
    }
    format!("[{}]", all.join(",")).into_bytes()
}

#[test]
fn it_converts_keeps_the_rates_and_ends() {
    let exe = build("currency");
    let (mut run, actions) = Run::open(&exe, Record::Empty);
    assert!(!asked(&actions).is_empty(), "it asks for the rates");
    let actions = answered(&mut run, actions);
    assert!(actions.iter().any(|a| matches!(a, Action::Picture(_))));
    let actions = run.tell(|h| h.input("100 usd jpy"));
    assert_eq!(answer(&actions), "100 美元 = 250 日元");
    let actions = run.tell(|h| h.input("0.5 btc cny"));
    assert_eq!(answer(&actions), "0.5 比特币 = 62,500.00 人民币");
    let memory = run.memory();
    assert!(memory < 10 << 20, "{memory} bytes");
    run.tell(|h| h.close());

    let actions = run.tell(|h| h.open(Some(Record::Empty)));
    assert_eq!(asked(&actions), [], "all of it was kept");
    let actions = run.tell(|h| h.input("2 usd eur"));
    assert_eq!(answer(&actions), "2 美元 = 5.00 欧元");
    assert_eq!(asked(&actions), []);
    run.tell(|h| h.close());
    run.quit_and(|folder| {
        let kept = std::fs::read_dir(folder).unwrap();
        let mut kept: Vec<_> = kept.map(|f| f.unwrap().file_name()).collect();
        kept.sort();
        assert_eq!(kept, ["fetched.json"], "and nothing is left over");
    });
}

/// Ends the window that works in this folder, and no other.
fn end_window(folder: &str) {
    let all = "Get-CimInstance Win32_Process -Filter \"Name='currency-plugin.exe'\"";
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
    let limit = Duration::from_secs(15);
    let exe = build("currency");
    let mut folder = String::new();
    let mut run = Run::start(&exe, |path| {
        folder = path.to_str().unwrap().into();
    });
    let actions = run.tell(|h| h.open(Some(Record::Empty)));
    answered(&mut run, actions);
    run.tell(|h| h.input("100 usd jpy"));
    let id = "window".into();
    // The panel closes itself, and the host has nothing more to tell it.
    let began = Instant::now();
    run.tell(|h| h.event(Event::Clicked { id }));
    run.wait(limit, |a| matches!(a, Action::Close));
    println!("the window was there after {:?}", began.elapsed());

    // From now on it is what opens.
    let began = Instant::now();
    let actions = run.tell(|h| h.open(Some(Record::Empty)));
    assert_eq!(asked(&actions), [], "the window does that itself");
    run.tell(|h| h.input("5 eur"));
    run.wait(limit, |a| matches!(a, Action::Close));
    println!("and again after {:?}", began.elapsed());
    end_window(&folder);
    run.quit();
}
