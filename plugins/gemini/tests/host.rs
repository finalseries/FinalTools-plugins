//! The release program run by FinalTools' own host (`ft-plugin-run`). Anthropic is stood in for by an answer made here, and
//! the Gemini app is not touched, but by the test that is run by hand.
#![cfg(windows)]

use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::{HttpOutcome, SaveOutcome};
use ft_plugin_guest::core::settings::{Page, Value};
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

fn ask(who: &str) -> Event {
    let (id, option) = ("who".into(), who.into());
    Event::Chosen { id, option }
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
    // With a FinalTools without a page for the settings they are in the panel.
    let mut run = Run::start_before_settings(&exe, |_| ());
    let actions = run.tell(|h| h.open(Some(Record::Empty)));
    println!("first tree after {} ms", began.elapsed().as_millis());
    assert!(tree(&actions).find("who").is_some());

    let mut record = Vec::new();
    let events = [
        ask("claude"),
        Event::Acted {
            id: "do".into(),
            action: "settings".into(),
        },
        Event::Chosen {
            id: "way".into(),
            option: "here".into(),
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
        matches!(opened.find("does").map(|n| &n.kind), Some(Kind::Text { text, .. }) if text.contains("API 密钥"))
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
        panic!("no models")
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

/// The last page of the settings that was sent.
fn page(actions: &[Action]) -> &Page {
    let page = actions.iter().rev().find_map(|a| match a {
        Action::Settings { page, .. } => Some(&**page),
        _ => None,
    });
    page.expect("a page")
}

#[test]
fn what_is_set_without_a_panel_is_there_when_it_opens() {
    let mut run = Run::start(&build("gemini"), |_| ());
    let mut record = Vec::new();
    let actions = run.tell(|h| h.open_settings(1, Some(Record::Empty)));
    assert!(page(&actions).row("key.claude").is_some());
    let sets = [
        ("first", Value::Chosen("claude".into())),
        ("way.claude", Value::Chosen("here".into())),
        ("key.claude", Value::Text("sk-ant-abcdefgh".into())),
    ];
    for (id, value) in sets {
        let actions = run.tell(|h| assert_eq!(h.set(id, value), None));
        assert!(page(&actions).trouble.is_none(), "{id}");
        assert!(!actions.iter().any(|a| matches!(a, Action::Ui(_))));
        for action in actions {
            if let Action::Save { request, bytes } = action {
                record = bytes;
                run.tell(|h| h.saved(request, SaveOutcome::Saved));
            }
        }
    }
    let actions = run.tell(|h| h.open(Some(Record::Data(record))));
    let does = tree(&actions).find("does").map(|n| &n.kind);
    assert!(
        matches!(does, Some(Kind::Text { text, .. }) if text.contains("API 密钥")),
        "{does:?}"
    );
    let settings = Event::Acted {
        id: "do".into(),
        action: "settings".into(),
    };
    let actions = run.tell(|h| h.event(settings));
    let shown = tree(&actions);
    assert!(shown.find("apart").is_some() && shown.find("way").is_none());
    run.tell(|h| h.close());
    run.tell(|h| h.close_settings());
    run.quit();
}

/// Regression: the numbers began anew with each page, and the host ends a plug-in that gives one twice.
#[test]
fn a_save_that_is_not_answered_yet_is_not_mixed_up_with_the_next() {
    let mut run = Run::start(&build("gemini"), |_| ());
    for session in 1..4 {
        run.tell(|h| h.open_settings(session, Some(Record::Empty)));
        let first = Value::Chosen("claude".into());
        let actions = run.tell(|h| assert_eq!(h.set("first", first), None));
        assert!(actions.iter().any(|a| matches!(a, Action::Save { .. })));
        run.tell(|h| h.close_settings());
    }
    run.quit();
}

/// The whole way, with the Gemini app of this computer and the account signed in there.
#[test]
#[ignore = "sends a question to the Gemini app"]
fn a_question_reaches_the_app() {
    let exe = build("gemini");
    let (mut run, _) = Run::open(&exe, Record::Empty);
    let actions = run.tell(|h| h.event(ask("gemini")));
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

/// The whole way, with the makers' programs of this computer and the accounts signed in there: FT_ASK_WHO names one.
#[test]
#[ignore = "asks the signed-in programs"]
fn a_program_answers_in_the_panel() {
    let exe = build("gemini");
    let only = std::env::var("FT_ASK_WHO").ok();
    for who in ["claude", "chatgpt", "grok"] {
        if only.as_ref().is_some_and(|only| only != who) {
            continue;
        }
        let (mut run, _) = Run::open(&exe, Record::Empty);
        run.tell(|h| h.event(ask(who)));
        run.tell(|h| h.input("用一句话说明天空为什么是蓝的"));
        // As long as a person looks at it.
        std::thread::sleep(Duration::from_secs(1));
        let began = Instant::now();
        run.tell(|h| h.event(enter()));
        let (mut first, mut trees) = (None, 0);
        let done = run.wait(Duration::from_secs(60), |action| {
            let Action::Ui(tree) = action else {
                return false;
            };
            trees += 1;
            if tree.find("a.0").is_some() {
                first.get_or_insert(began.elapsed());
            }
            tree.find("lost").is_some() || tree.acts("do", "copy")
        });
        let Action::Ui(tree) = done else {
            panic!("no tree")
        };
        let lost = tree.find("lost").map(|n| &n.kind);
        assert!(lost.is_none() && tree.acts("do", "copy"), "{who}: {lost:?}");
        let answer = tree.find("a.0").map(|n| &n.kind);
        println!(
            "{who}: first {first:?}, all {:?}, {trees} trees",
            began.elapsed()
        );
        println!("{answer:?}");
        assert!(matches!(answer, Some(Kind::Document { .. })));
        run.tell(|h| h.close());
        run.quit();
    }
}
