//! The release program run by FinalTools' own host (`ft-plugin-run`), with an answer made up here.
#![cfg(windows)]

use currency::money::CURRENCIES;
use ft_plugin_guest::core::protocol::{HttpOutcome, RequestId, SaveOutcome};
use ft_plugin_guest::core::ui::{Kind, Tree};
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

fn asked(actions: &[Action]) -> Option<RequestId> {
    actions.iter().find_map(|a| match a {
        Action::Http { request, .. } => Some(*request),
        _ => None,
    })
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
    let request = asked(&actions).expect("it asks for the rates");
    let ok = || HttpOutcome::Response {
        status: 200,
        headers: Vec::new(),
    };
    let actions = run.tell(|h| h.http(request, ok(), rates(24..=24)));
    let save = actions.iter().find_map(|a| match a {
        Action::Save { request, bytes } => Some((*request, bytes.clone())),
        _ => None,
    });
    let (request, _) = save.expect("the rates are kept");
    run.tell(|h| h.saved(request, SaveOutcome::Saved));
    let actions = run.tell(|h| h.input("100 usd jpy"));
    assert_eq!(answer(&actions), "100 美元 = 250 日元");
    // As many rates as in the 90 days, which are the most that come at once.
    let request = asked(&actions).expect("it asks for the past");
    let actions = run.tell(|h| h.http(request, ok(), rates(1..=90)));
    assert!(actions.iter().any(|a| matches!(a, Action::Picture(_))));
    let save = actions.iter().find_map(|a| match a {
        Action::Save { request, bytes } => Some((*request, bytes.clone())),
        _ => None,
    });
    let (request, saved) = save.expect("the past is kept");
    run.tell(|h| h.saved(request, SaveOutcome::Saved));
    let memory = run.memory();
    assert!(memory < 10 << 20, "{memory} bytes");
    run.tell(|h| h.close());

    let kept = Record::Data(saved);
    let actions = run.tell(|h| h.open(Some(kept)));
    assert_eq!(asked(&actions), None);
    let actions = run.tell(|h| h.input("2 usd eur"));
    assert_eq!(answer(&actions), "2 美元 = 5.00 欧元");
    assert_eq!(asked(&actions), None, "the past was kept, too");
    run.tell(|h| h.close());
    run.quit();
}
