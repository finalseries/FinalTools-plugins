//! The release program run by FinalTools' own host (`ft-plugin-run`), with an answer made up here.
#![cfg(windows)]

use std::time::{Duration, Instant};

use currency::money::{COINS, CURRENCIES};
use ft_plugin_guest::core::protocol::{HttpOutcome, RequestId};
use ft_plugin_guest::core::ui::{Event, Kind};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};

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

/// Does FinalTools' part until the plug-in has named the window that is its panel and wants nothing more: which window it is,
/// and how often it asked for something. `named` is the window it has named before: it says so once. Nobody sees the window: it is hidden until FinalTools shows it.
fn go_on(run: &mut Run, mut actions: Vec<Action>, mut named: Option<u64>) -> (u64, usize) {
    let limit = Instant::now() + Duration::from_secs(20);
    let (mut quiet, mut count) = (Instant::now(), 0);
    loop {
        for action in &actions {
            match action {
                Action::Ui(tree) => {
                    let Kind::Window { window, back, .. } = tree.root.kind else {
                        panic!("{tree:?}")
                    };
                    assert!(!back, "Esc closes the panel");
                    named = Some(window);
                }
                Action::Notify { .. } | Action::Close => panic!("{action:?}"),
                _ => {}
            }
        }
        let asked = asked(&actions);
        if !actions.is_empty() {
            quiet = Instant::now();
        }
        actions.clear();
        for (request, url) in asked {
            count += 1;
            let body = match url.as_str() {
                url if url.contains("coingecko") => prices(),
                url if url.contains("from=") => rates(1..=90),
                _ => rates(24..=24),
            };
            actions.extend(run.tell(|h| h.http(request, ok(), body)));
        }
        if let Some(window) = named.filter(|_| quiet.elapsed() > Duration::from_millis(700)) {
            return (window, count);
        }
        assert!(
            Instant::now() < limit,
            "window {named:?}, asked {count}, quiet for {:?}",
            quiet.elapsed()
        );
        std::thread::sleep(Duration::from_millis(20));
        // The host looks at what came when it has something to say.
        actions.extend(run.tell(|h| h.theme(true)));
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

fn key(key: &str, ctrl: bool) -> Event {
    let key = key.into();
    let (alt, shift, win, held) = Default::default();
    Event::Key {
        key,
        ctrl,
        alt,
        shift,
        win,
        held,
    }
}

#[test]
fn its_window_is_the_panel_and_it_ends() {
    let exe = build("currency");
    let (mut run, actions) = Run::open(&exe, Record::Empty);
    let (window, count) = go_on(&mut run, actions, None);
    assert!(window != 0);
    assert_eq!(count, 3, "the rates, the prices and the days, each once");
    // What is pressed here is nothing that copies: the clipboard is the person's at this computer.
    let mut actions = run.tell(|h| h.input("0.5 btc jpy"));
    for (name, ctrl) in [("s", true), ("down", false), ("tab", false), ("t", true)] {
        actions.extend(run.tell(|h| h.event(key(name, ctrl))));
    }
    assert_eq!(
        go_on(&mut run, actions, Some(window)).1,
        1,
        "the days of 90"
    );
    let memory = run.memory();
    assert!(memory < 250 << 20, "{memory} bytes");
    run.tell(|h| h.close());

    let actions = run.tell(|h| h.open(Some(Record::Empty)));
    let (_, count) = go_on(&mut run, actions, None);
    assert_eq!(count, 0, "all of it was kept");
    run.tell(|h| h.close());
    run.quit_and(|folder| {
        let kept = std::fs::read_dir(folder).unwrap();
        let mut kept: Vec<_> = kept.map(|f| f.unwrap().file_name()).collect();
        kept.sort();
        assert_eq!(
            kept,
            ["chosen.json", "fetched.json"],
            "and nothing is left over"
        );
    });
}
