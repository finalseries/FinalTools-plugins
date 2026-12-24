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

#[test]
fn it_converts_keeps_the_rates_and_ends() {
    let exe = build("currency");
    let (mut run, actions) = Run::open(&exe, Record::Empty);
    let request = asked(&actions).expect("it asks for the rates");
    let rate =
        |c: &str| format!(r#"{{"date":"2026-12-24","base":"USD","quote":"{c}","rate":2.5}}"#);
    let all: Vec<String> = CURRENCIES.iter().map(|c| rate(c.code)).collect();
    let body = format!("[{}]", all.join(",")).into_bytes();
    let ok = HttpOutcome::Response {
        status: 200,
        headers: Vec::new(),
    };
    let actions = run.tell(|h| h.http(request, ok, body));
    let save = actions.iter().find_map(|a| match a {
        Action::Save { request, bytes } => Some((*request, bytes.clone())),
        _ => None,
    });
    let (request, saved) = save.expect("the rates are kept");
    run.tell(|h| h.saved(request, SaveOutcome::Saved));
    let actions = run.tell(|h| h.input("100 usd jpy"));
    assert_eq!(answer(&actions), "100 美元 = 250 日元");
    let memory = run.memory();
    assert!(memory < 10 << 20, "{memory} bytes");
    run.tell(|h| h.close());

    let kept = Record::Data(saved);
    let actions = run.tell(|h| h.open(Some(kept)));
    assert_eq!(asked(&actions), None);
    let actions = run.tell(|h| h.input("2 usd eur"));
    assert_eq!(answer(&actions), "2 美元 = 5.00 欧元");
    run.tell(|h| h.close());
    run.quit();
}
