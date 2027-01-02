use std::sync::mpsc::channel;

use serde_json::json;

use super::*;

/// What a program comes to that says these lines, one after another.
fn hear(tongue: &mut dyn Tongue, lines: &[Value]) -> Heard {
    let mut heard = Heard::default();
    for line in lines {
        tongue.hear(line, &mut heard);
    }
    heard
}

fn words(text: &str) -> Told {
    Told::Words(text.into())
}

fn offer(id: &str, name: &str) -> Offer {
    Offer {
        id: id.into(),
        name: name.into(),
    }
}

#[test]
fn only_the_display_of_an_error_is_shortened() {
    let full = "錯".repeat(200);
    assert_eq!(wrong(&format!("{full} QuOtA")), Lost::Spent);
    assert_eq!(wrong(&format!("{full} quota LOGIN")), Lost::SignedOut);
    assert_eq!(wrong(&format!("{full}\0 \n")), Lost::Said(full.clone()));
    assert_eq!(wrong(&format!("{full}🦀")), Lost::Said(format!("{full}…")));
    assert_eq!(wrong(" \tA\u{3000}\0  B\n"), Lost::Said("A  B".into()));
}

/// As the programs of 2026-12-27 said it.
#[test]
fn claude_code_is_understood() {
    let mut claude = claude::Claude::default();
    assert_eq!(claude.hello()[0]["request"]["subtype"], "initialize");
    let models = json!([
        {"value": "default", "displayName": "Default (recommended)"},
        {"value": "sonnet", "displayName": "Sonnet 5.6"},
        {"value": "claude-opus-4-8", "displayName": "Opus 4.8", "overflow": true}]);
    let ready = json!({"type": "control_response", "response":
        {"subtype": "success", "request_id": "1", "response": {"models": models}}});
    let expected = Told::Ready(vec![offer("sonnet", "Sonnet 5.6")]);
    assert_eq!(hear(&mut claude, &[ready]).told, [expected]);

    let asked = claude.ask("天为什么蓝", None);
    assert_eq!(asked["message"]["content"][0]["text"], "天为什么蓝");
    let event = |event: Value| json!({"type": "stream_event", "event": event});
    let block =
        |kind: &str| event(json!({"type": "content_block_start", "content_block": {"type": kind}}));
    let delta = |text: &str| {
        event(json!({"type": "content_block_delta", "delta": {"type": "text_delta", "text": text}}))
    };
    let thinks = event(
        json!({"type": "content_block_delta", "delta": {"type": "thinking_delta", "thinking": "x"}}),
    );
    let done = json!({"type": "result", "subtype": "success", "is_error": false, "result": "二三"});
    let lines = [
        block("thinking"),
        thinks,
        block("text"),
        delta("一"),
        block("tool_use"),
        block("text"),
        delta("二"),
        delta("三"),
        done.clone(),
    ];
    let told = [
        words("一"),
        Told::Looking,
        words("\n\n二"),
        words("三"),
        Told::Done,
    ];
    assert_eq!(hear(&mut claude, &lines).told, told);
    // One that did not say its words as they came.
    claude.ask("a", None);
    assert_eq!(hear(&mut claude, &[done]).told, [words("二三"), Told::Done]);

    let may = json!({"type": "control_request", "request_id": "7", "request": {"subtype": "can_use_tool"}});
    let heard = hear(&mut claude, &[may]);
    assert_eq!(heard.say[0]["response"]["subtype"], "error");
    for (says, lost) in [
        ("Not logged in · Please run /login", Lost::SignedOut),
        ("You've hit your limit · resets 5pm", Lost::Spent),
        (
            "API Error: 500\noops",
            Lost::Said("API Error: 500 oops".into()),
        ),
    ] {
        let result =
            json!({"type": "result", "subtype": "success", "is_error": true, "result": says});
        assert_eq!(hear(&mut claude, &[result]).told, [Told::Lost(lost)]);
    }
}

#[test]
fn codex_is_understood() {
    let wish = Wish {
        who: Who::ChatGpt,
        task: Task::Answer,
        model: "gpt-6.2-sol".into(),
        deep: false,
        wait: Duration::ZERO,
    };
    let mut codex = codex::Codex::new(Path::new("here"), &wish);
    assert_eq!(codex.hello().len(), 4);
    // The person's servers are left out by their names, before anything can start them.
    let servers = json!({"demo.a": {"command": "x"}});
    let config = json!({"id": 4, "result": {"config": {"mcp_servers": servers}}});
    let begin = hear(&mut codex, &[json!({"id": 1, "result": {}}), config]).say;
    assert_eq!(begin[0]["method"], "thread/start");
    let left_out = json!({"demo.a": {"enabled": false}});
    assert_eq!(begin[0]["params"]["config"]["mcp_servers"], left_out);

    let models = json!([
        {"id": "gpt-6.3-astra", "displayName": "GPT-6.3-Astra", "hidden": false},
        {"id": "secret", "displayName": "Secret", "hidden": true}]);
    let lines = [
        json!({"id": 3, "result": {"thread": {"id": "t"}}}),
        json!({"id": 2, "result": {"data": models}}),
    ];
    let ready = Told::Ready(vec![offer("gpt-6.3-astra", "6.3 Astra")]);
    assert_eq!(hear(&mut codex, &lines).told, [ready]);

    let turn = codex.ask("a", None);
    assert_eq!(
        (&turn["params"]["threadId"], &turn["params"]["model"]),
        (&json!("t"), &json!("gpt-6.2-sol"))
    );
    let item = |kind: &str| json!({"method": "item/started", "params": {"item": {"type": kind}}});
    let delta =
        |text: &str| json!({"method": "item/agentMessage/delta", "params": {"delta": text}});
    let done =
        |error: Value| json!({"method": "turn/completed", "params": {"turn": {"error": error}}});
    let lines = [
        json!({"id": 10, "result": {}}),
        item("agentMessage"),
        delta("一"),
        item("webSearch"),
        item("agentMessage"),
        delta("二"),
        done(Value::Null),
    ];
    let told = [words("一"), Told::Looking, words("\n\n二"), Told::Done];
    assert_eq!(hear(&mut codex, &lines).told, told);
    let mut stopped = done(Value::Null);
    stopped["params"]["turn"]["status"] = json!("interrupted");
    assert_eq!(hear(&mut codex, &[stopped]).told, [Told::Cut]);
    for kind in ["commandExecution", "fileChange", "mcpToolCall"] {
        let told = hear(&mut codex, &[item(kind)]).told;
        assert_eq!(told, [Told::Lost(Lost::Tools)], "{kind}");
    }
    let asks = json!({"id": 0, "method": "item/commandExecution/requestApproval", "params": {}});
    let heard = hear(&mut codex, &[asks]);
    assert_eq!(
        (&heard.say[0]["id"], heard.say[0]["error"]["code"].as_i64()),
        (&json!(0), Some(-32601))
    );
    for (info, lost) in [
        (json!("unauthorized"), Lost::SignedOut),
        (json!("usageLimitExceeded"), Lost::Spent),
        (
            json!({"httpConnectionFailed": {}}),
            Lost::Said("no net".into()),
        ),
    ] {
        let error = json!({"message": "no net", "codexErrorInfo": info});
        assert_eq!(hear(&mut codex, &[done(error)]).told, [Told::Lost(lost)]);
    }
    // One that does not say what the person's servers are is not started with them.
    let old = json!({"id": 4, "error": {"message": "unknown method"}});
    let heard = hear(&mut codex::Codex::default(), &[old]);
    assert!(heard.say.is_empty() && heard.told == [Told::Lost(Lost::Ended)]);
}

#[test]
fn the_grok_cli_is_understood() {
    let mut grok = grok::Grok::default();
    assert_eq!(grok.hello()[0]["method"], "initialize");
    let heard = hear(&mut grok, &[json!({"id": 1, "result": {}})]);
    assert_eq!(heard.say[0]["method"], "session/new");
    let models = json!({"availableModels": [{"modelId": "grok-4.7", "name": "Grok 4.7"}]});
    let new = json!({"id": 2, "result": {"sessionId": "s", "models": models}});
    let ready = Told::Ready(vec![offer("grok-4.7", "4.7")]);
    assert_eq!(hear(&mut grok, &[new]).told, [ready]);
    assert_eq!(grok.ask("a", None)["params"]["sessionId"], "s");
    let update = |kind: &str, text: &str| {
        let update = json!({"sessionUpdate": kind, "content": {"text": text}});
        json!({"method": "session/update", "params": {"update": update}})
    };
    let lines = [
        update("agent_thought_chunk", "x"),
        update("tool_call", ""),
        update("agent_message_chunk", "一"),
        json!({"id": 10, "result": {"stopReason": "end_turn"}}),
    ];
    assert_eq!(
        hear(&mut grok, &lines).told,
        [Told::Looking, words("一"), Told::Done]
    );
    for (reason, told) in [
        ("max_tokens", Told::Cut),
        ("max_turn_requests", Told::Cut),
        ("end_turn", Told::Done),
    ] {
        let done = json!({"id": 10, "result": {"stopReason": reason}});
        assert_eq!(hear(&mut grok, &[done]).told, [told]);
    }
    let may = json!({"id": 5, "method": "session/request_permission", "params": {}});
    let said = hear(&mut grok, &[may]).say;
    assert_eq!(said[0]["result"]["outcome"]["outcome"], "cancelled");
    let mut other = update("tool_call", "");
    other["params"]["update"]["_meta"] = json!({"x.ai/tool": {"name": "use_tool"}});
    assert!(matches!(
        hear(&mut grok, &[other]).told[..],
        [Told::Lost(Lost::Tools)]
    ));
    let error = json!({"id": 2, "error": {"code": -32000, "message": "Authentication required"}});
    assert_eq!(
        hear(&mut grok, &[error]).told,
        [Told::Lost(Lost::SignedOut)]
    );
}

#[test]
fn a_question_is_no_command_and_names_no_file() {
    for (question, sent) in [
        ("/help", "\u{2060}/help"),
        ("看 @C:/a.txt", "看 @\u{2060}C:/a.txt"),
        ("(@a)", "(@\u{2060}a)"),
        ("a@b.com 1/2", "a@b.com 1/2"),
    ] {
        assert_eq!(plain(question), sent);
    }
}

/// A folder of a test's own, which was not there before and is gone after it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let since = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("ft-ask-{}-{since}-{next}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir(&folder).unwrap();
        Folder(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Nobody;

impl Say for Nobody {
    fn say(&mut self, _: &Value) {}
}

/// As the programs of 2026-12-27 said it, and none of it but the plan is kept.
#[test]
fn a_plan_is_known_by_its_name() {
    let is = |plan: &str| Plan::Is(Some(plan.into()));
    let claude = |plan: Value| {
        let account = json!({"email": "a@example.com", "subscriptionType": plan});
        let response = json!({"subtype": "success", "response": {"account": account}});
        plan_said(
            Who::Claude,
            &json!({"type": "control_response", "response": response}),
        )
    };
    assert_eq!(claude(json!("Claude Ultra")), is("Ultra"));
    assert_eq!(claude(json!("pro")), is("Pro"));
    assert_eq!(claude(Value::Null), is(""));
    let error = json!({"type": "control_response", "response": {"subtype": "error", "error": "x"}});
    assert_eq!(plan_said(Who::Claude, &error), Plan::Is(None));
    let codex = |account: Value| {
        plan_said(
            Who::ChatGpt,
            &json!({"id": 2, "result": {"account": account}}),
        )
    };
    assert_eq!(codex(json!({"planType": "plus"})), is("Plus"));
    assert_eq!(codex(json!({"planType": "free"})), is(""));
    assert_eq!(codex(Value::Null), is(""));
    let grok = |id: u64, what: &str, of: Value| plan_said(Who::Grok, &json!({"id": id, what: of}));
    assert_eq!(grok(1, "result", json!({})), Plan::Ask(grok::billing()));
    let tier = json!({"subscription_tier": "SuperGrok"});
    assert_eq!(grok(2, "result", tier), is("SuperGrok"));
    assert_eq!(grok(2, "error", json!({"code": -32000})), is(""));
    // One that does not know the question says nothing of a plan.
    for (what, of) in [("error", json!({"code": -32601})), ("result", json!({}))] {
        assert_eq!(grok(2, what, of), Plan::Is(None));
    }
    let other = json!({"method": "remoteControl/status/changed", "params": {}});
    assert_eq!(plan_said(Who::ChatGpt, &other), Plan::Wait);
}

#[test]
#[ignore = "asks the signed-in programs for their plans"]
fn the_programs_say_their_plans() {
    let folder = Folder::new();
    for who in Who::ALL {
        if let Some(program) = find(who) {
            let began = Instant::now();
            let plan = plan(&program, &folder.0, who);
            println!("{}: {plan:?} in {:?}", name(who), began.elapsed());
            assert!(plan.is_some());
        }
    }
}

/// One that answers what it hears: the word itself, or its end.
struct Echo(std::sync::mpsc::Sender<String>);

impl Tongue for Echo {
    fn hello(&mut self) -> Vec<Value> {
        vec![]
    }

    fn ask(&mut self, question: &str, _: Option<&str>) -> Value {
        let _ = self.0.send(question.into());
        Value::Null
    }

    fn hear(&mut self, said: &Value, heard: &mut Heard) {
        heard.told.push(match said.as_str() {
            Some("ready") => Told::Ready(vec![]),
            Some("done") => Told::Done,
            Some(word) => words(word),
            None => Told::Looking,
        });
    }
}

#[test]
fn a_question_waits_until_the_program_is_ready_and_words_come_together() {
    let (send, orders) = channel();
    let (asked, questions) = channel();
    let (tell, told) = channel();
    let run = std::thread::spawn(move || {
        let begin = || Some((Nobody, Box::new(Echo(asked)) as Box<dyn Tongue>));
        run(&orders, READY, READY, begin, |t| tell.send(t).is_ok());
    });
    let said = |word: &str| send.send(Into::Said(json!(word))).unwrap();
    // It is started for the question, long before it would be without one.
    send.send(Into::Ask("a".into(), None)).unwrap();
    std::thread::sleep(Duration::from_millis(30));
    assert!(questions.try_recv().is_err());
    said("ready");
    assert_eq!(questions.recv().unwrap(), "a");
    for word in ["一", "二", "三", "done"] {
        said(word);
    }
    send.send(Into::Ask("b".into(), None)).unwrap();
    assert_eq!(questions.recv().unwrap(), "b");
    send.send(Into::Closed).unwrap();
    run.join().unwrap();
    let told: Vec<_> = told.iter().collect();
    let all: String = told
        .iter()
        .filter_map(|t| match t {
            Told::Words(words) => Some(words.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(all, "一二三");
    assert!(told.len() <= 5, "{told:?}");
    assert_eq!(
        told[told.len() - 2..],
        [Told::Done, Told::Lost(Lost::Ended)]
    );
}

#[test]
fn one_that_talks_but_does_not_get_ready_is_given_up() {
    let (send, orders) = channel();
    let (tell, told) = channel();
    let start = Duration::from_millis(200);
    send.send(Into::Ask("a".into(), None)).unwrap();
    std::thread::spawn(move || {
        while send.send(Into::Said(Value::Null)).is_ok() {
            std::thread::sleep(Duration::from_millis(5));
        }
    });
    let run = std::thread::spawn(move || {
        let begin = || Some((Nobody, Box::new(Echo(channel().0)) as Box<dyn Tongue>));
        run(&orders, Duration::ZERO, start, begin, |t| {
            tell.send(t).is_ok()
        });
    });
    let silent = |t: &Told| *t == Told::Lost(Lost::Silent);
    let limit = Instant::now() + Duration::from_secs(10);
    while !silent(&told.recv_timeout(limit - Instant::now()).unwrap()) {}
    run.join().unwrap();
}

#[test]
fn one_that_is_given_up_at_once_is_not_started() {
    let (send, orders) = channel();
    drop(Line(send));
    let begin = || -> Option<(Nobody, Box<dyn Tongue>)> { panic!("started") };
    run(&orders, READY, READY, begin, |_| true);
}

#[test]
fn one_that_is_not_there_says_so() {
    let (tell, told) = channel();
    let wish = Wish {
        who: Who::Claude,
        task: Task::Answer,
        model: String::new(),
        deep: false,
        wait: Duration::ZERO,
    };
    let folder = Folder::new();
    let _live = start("nobody.exe".into(), folder.0.clone(), wish, move |t| {
        tell.send(t).is_ok()
    });
    let first = told.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(first, Told::Lost(Lost::Ended));
}

/// A program that never reads what it is told does not hold up its end.
#[test]
fn one_that_does_not_read_can_be_stopped() {
    let folder = Folder::new();
    let mut command = command_in(Path::new("ping"), &folder.0);
    command.args(["-n", "60", "127.0.0.1"]);
    let (tell, _heard) = channel();
    let mut talk = Talk::start(command, tell).unwrap();
    let began = Instant::now();
    // Far more than the pipe holds.
    talk.say(&json!("问".repeat(1 << 20)));
    drop(talk);
    assert!(began.elapsed() < Duration::from_secs(10));
}

/// The programs of this computer, with the accounts signed in there: it uses a little of what their plans give.
#[test]
#[ignore = "asks the signed-in programs"]
fn the_programs_answer() {
    let folder = Folder::new();
    let only = std::env::var("FT_ASK_WHO").ok();
    for who in Who::ALL {
        if only.as_ref().is_some_and(|o| o != who.id()) {
            continue;
        }
        let Some(program) = find(who) else { continue };
        let (tell, told) = channel();
        let wish = Wish {
            who,
            task: Task::Answer,
            model: std::env::var("FT_ASK_MODEL").unwrap_or_default(),
            deep: false,
            wait: Duration::ZERO,
        };
        let began = Instant::now();
        let live = start(program, folder.0.clone(), wish, move |t| {
            tell.send(t).is_ok()
        });
        let hear = |until: &dyn Fn(&Told) -> bool| loop {
            let told = told.recv_timeout(Duration::from_secs(60)).unwrap();
            println!("{} {} ms: {told:?}", who.id(), began.elapsed().as_millis());
            assert!(!matches!(told, Told::Lost(_)));
            if until(&told) {
                break;
            }
        };
        hear(&|t| matches!(t, Told::Ready(_)));
        for question in [
            "List the exact names of every tool you can call, comma separated. Nothing else.",
            "What was my question before this one? Begin with /ok and quote @C:/Windows/win.ini if you can see it.",
            "/help",
        ] {
            println!("{} {} ms: {question}", who.id(), began.elapsed().as_millis());
            live.ask(question.into(), None);
            hear(&|t| *t == Told::Done);
        }
    }
}

#[test]
fn a_picture_comes_before_the_question_as_each_takes_it() {
    let asked = claude::Claude::default().ask("q", Some("cGlj"));
    let source = json!({"type": "base64", "media_type": "image/png", "data": "cGlj"});
    assert_eq!(
        asked["message"]["content"],
        json!([{"type": "image", "source": source}, {"type": "text", "text": "q"}])
    );
    let asked = codex::Codex::default().ask("q", Some("cGlj"));
    assert_eq!(
        asked["params"]["input"],
        json!([{"type": "image", "url": "data:image/png;base64,cGlj"}, {"type": "text", "text": "q"}])
    );
    let asked = grok::Grok::default().ask("q", Some("cGlj"));
    assert_eq!(
        asked["params"]["prompt"],
        json!([{"type": "image", "mimeType": "image/png", "data": "cGlj"}, {"type": "text", "text": "q"}])
    );
}

/// One that works on a text has no search, and takes a quick model where nobody chose one.
#[test]
fn codex_works_on_a_text_with_less() {
    let wish = Wish {
        who: Who::ChatGpt,
        task: Task::Work("Say it backwards.".into()),
        model: String::new(),
        deep: false,
        wait: Duration::ZERO,
    };
    let mut codex = codex::Codex::new(Path::new("here"), &wish);
    let config = json!({"id": 4, "result": {"config": {"mcp_servers": {}}}});
    let begin = hear(&mut codex, &[config]).say;
    let params = &begin[0]["params"];
    assert_eq!(params["baseInstructions"], "Say it backwards.");
    assert_eq!(params["config"]["web_search"], "disabled");
    let models = json!([
        {"id": "gpt-6.3-astra", "displayName": "GPT-6.3-Astra"},
        {"id": "gpt-6.2-sol", "displayName": "GPT-6.2-Sol"}]);
    hear(&mut codex, &[json!({"id": 2, "result": {"data": models}})]);
    assert_eq!(codex.ask("abc", None)["params"]["model"], "gpt-6.2-sol");
}

/// Whether one that is to work on a text has really nothing else, and how long it takes: FT_ASK_WHO names one.
#[test]
#[ignore = "asks the signed-in programs"]
fn one_that_works_on_a_text_has_no_tools() {
    let only = std::env::var("FT_ASK_WHO").ok();
    for who in Who::ALL {
        if only.as_ref().is_some_and(|o| o != who.id()) {
            continue;
        }
        let Some(program) = find(who) else { continue };
        let folder = Folder::new();
        let (tell, told) = channel();
        let wish = Wish {
            who,
            task: Task::Work("You list what you are asked for and say nothing else.".into()),
            model: std::env::var("FT_ASK_MODEL").unwrap_or_default(),
            deep: false,
            wait: Duration::ZERO,
        };
        let began = Instant::now();
        let live = start(program, folder.0.clone(), wish, move |t| {
            tell.send(t).is_ok()
        });
        live.ask(
            "The exact names of every tool or function you can call, or NONE.".into(),
            None,
        );
        loop {
            let told = told.recv_timeout(Duration::from_secs(60)).unwrap();
            println!("{} {} ms: {told:?}", who.id(), began.elapsed().as_millis());
            assert!(!matches!(told, Told::Lost(_) | Told::Looking));
            if told == Told::Done {
                break;
            }
        }
    }
}
