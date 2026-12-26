//! The release program run by FinalTools' own host (`ft-plugin-run`). Anthropic is stood in for by an answer made here, and
//! the Gemini app is not touched, but by the test that is run by hand.
#![cfg(windows)]

use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::{HttpOutcome, SaveOutcome};
use ft_plugin_guest::core::ui::{Event, Kind, Tree};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};

fn tree(actions: &[Action]) -> &Tree {
    let ui = |a: &&Action| matches!(a, Action::Ui(_));
    let Some(Action::Ui(tree)) = actions.iter().rfind(ui) else {
        panic!("no tree")
    };
    tree
}

/// The first of the actions.
fn enter() -> Event {
    let (id, action) = ("do".into(), "ask".into());
    Event::Acted { id, action }
}

#[test]
fn it_asks_shows_the_answer_and_remembers_the_key() {
    let exe = build("gemini");
    println!("program: {} KB", exe.metadata().unwrap().len() / 1024);
    let began = Instant::now();
    let (mut run, actions) = Run::open(&exe, Record::Empty);
    println!("first tree after {} ms", began.elapsed().as_millis());
    assert!(tree(&actions).find("who").is_some());

    let mut record = Vec::new();
    let events = [
        Event::Chosen {
            id: "who".into(),
            option: "claude".into(),
        },
        Event::Acted {
            id: "do".into(),
            action: "way".into(),
        },
        Event::Submitted {
            id: "key".into(),
            value: "sk-ant-abcdefgh".into(),
        },
    ];
    for event in events {
        for action in run.tell(|h| h.event(event)) {
            if let Action::Save { request, bytes } = action {
                record = bytes;
                run.tell(|h| h.saved(request, SaveOutcome::Saved));
            }
        }
    }
    run.tell(|h| h.close());

    let actions = run.tell(|h| h.open(Some(Record::Data(record))));
    let opened = tree(&actions);
    assert!(opened.find("model").is_some() && opened.find("key").is_none());
    assert!(
        matches!(opened.find("does").map(|n| &n.kind), Some(Kind::Text { text, .. }) if text.contains("在这里回答"))
    );
    run.tell(|h| h.input("天为什么蓝"));
    let entered = Event::Entered {
        text: "天为什么蓝".into(),
    };
    let actions = run.tell(|h| h.event(entered));
    assert!(!actions.iter().any(|a| matches!(a, Action::Http { .. })));
    let actions = run.tell(|h| h.event(enter()));
    let request = actions.iter().find_map(|a| match a {
        Action::Http {
            request, target, ..
        } => {
            assert_eq!(target.host, "api.anthropic.com");
            Some(*request)
        }
        _ => None,
    });
    let body = r#"{"stop_reason":"end_turn","content":[{"type":"text","text":"因为**散射**"}]}"#;
    let outcome = HttpOutcome::Response {
        status: 200,
        headers: vec![],
    };
    let actions = run.tell(|h| h.http(request.expect("it asks"), outcome, body.into()));
    let answer = tree(&actions).find("a.0").map(|n| &n.kind);
    assert!(matches!(answer, Some(Kind::Document { text }) if text == "因为**散射**"));
    println!("private memory: {} KB", run.memory() >> 10);

    // The host finishes each input without a new tree. Its actions and model picker still work.
    assert!(run.tell(|h| h.input("晚霞")).is_empty());
    let Some(Kind::Select {
        options, chosen, ..
    }) = tree(&actions).find("model").map(|n| &n.kind)
    else {
        panic!("no model picker")
    };
    let model = &options.iter().find(|o| o.id != *chosen).unwrap().id;
    let change = Event::Chosen {
        id: "model".into(),
        option: model.clone(),
    };
    let changed = run.tell(|h| h.event(change));
    let save = changed.iter().find_map(|a| match a {
        Action::Save { request, .. } => Some(*request),
        _ => None,
    });
    let saved = run.tell(|h| h.saved(save.unwrap(), SaveOutcome::Saved));
    assert!(tree(&saved).acts("do", "ask"));
    assert!(run.tell(|h| h.input("晚霞呢")).is_empty());
    let asking = run.tell(|h| h.event(enter()));
    let body = asking.iter().find_map(|a| match a {
        Action::Http { body, .. } => Some(body),
        _ => None,
    });
    let body: serde_json::Value = serde_json::from_slice(body.unwrap()).unwrap();
    assert_eq!(body["model"], *model);
    assert_eq!(body["messages"][2]["content"], "晚霞呢");
    assert!(tree(&asking).acts("do", "stop"));
    run.tell(|h| h.close());
    run.quit();
}

/// The whole way, with the Gemini app of this computer and the account signed in there.
#[test]
#[ignore = "sends a question to the Gemini app"]
fn a_question_reaches_the_app() {
    let exe = build("gemini");
    let (mut run, actions) = Run::open(&exe, Record::Empty);
    let does = tree(&actions).find("does").map(|n| &n.kind);
    let sends = matches!(does, Some(Kind::Text { text, .. }) if text.contains("并发送"));
    assert!(sends, "without the app it would go to the browser");
    let began = Instant::now();
    let question = "测试：请只回复“收到”";
    run.tell(|h| h.input(question));
    let immediate = run.tell(|h| h.event(enter()));
    // The panel closes for the browser as well, but there is nothing to stop then.
    let mut sending = false;
    let mut finished = |action: &Action| {
        if let Action::Ui(tree) = action {
            sending |= tree.find("state").is_some();
            for id in ["state", "failed"] {
                if let Some(Kind::Text { text, .. }) = tree.find(id).map(|n| &n.kind) {
                    println!("{} ms: {text}", began.elapsed().as_millis());
                }
            }
        }
        let failed = matches!(action, Action::Ui(tree) if tree.find("failed").is_some());
        failed || matches!(action, Action::Close)
    };
    let done = immediate
        .into_iter()
        .find(&mut finished)
        .unwrap_or_else(|| run.wait(Duration::from_secs(60), finished));
    assert_eq!((done, sending), (Action::Close, true));
    println!("sent after {} ms", began.elapsed().as_millis());
    run.quit();
}
