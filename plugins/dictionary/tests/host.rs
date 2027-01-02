//! The release program run by FinalTools' own host (`ft-plugin-run`). Youdao is stood in for by its answers in `testdata`.
//! Nothing here is heard, and nothing is copied: the loudspeaker and the clipboard are the person's at this computer.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use ft_plugin_guest::core::process::AskFrom;
use ft_plugin_guest::core::protocol::{HttpOutcome, Method, RequestId, SaveOutcome};
use ft_plugin_guest::core::settings::{Page, Value};
use ft_plugin_guest::core::ui::{Event, Kind, Tree};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};

/// The program, built once per test run.
fn program() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| build("dictionary"))
}

const LONG: Duration = Duration::from_secs(30);
/// What it may have for itself while nothing goes on.
const IDLE: u64 = 10 << 20;

const UBIQUITOUS: &[u8] = include_bytes!("../testdata/youdao/ubiquitous.json");
const EVERYWHERE: &[u8] = include_bytes!("../testdata/youdao/zh-everywhere.json");
const ATE: &[u8] = include_bytes!("../testdata/youdao/ja-ate.json");
const PHONE: &[u8] = include_bytes!("../testdata/youdao/zh-ja-phone.json");

fn tree(actions: &[Action]) -> &Tree {
    let tree = actions.iter().rev().find_map(|a| match a {
        Action::Ui(tree) => Some(tree),
        _ => None,
    });
    tree.expect("a tree")
}

fn reads<'a>(tree: &'a Tree, id: &str) -> &'a str {
    match tree.find(id).map(|n| &n.kind) {
        Some(Kind::Text { text, .. } | Kind::Document { text }) => text,
        _ => "",
    }
}

fn act(run: &mut Run, action: &str) -> Vec<Action> {
    let (id, action) = ("actions".into(), action.into());
    run.tell(|h| h.event(Event::Acted { id, action }))
}

/// The request whose address has `about` in it, made by itself or for what was just done. Youdao is all it may ask.
fn asked(run: &mut Run, actions: &[Action], about: &str) -> RequestId {
    let http = |a: &Action| matches!(a, Action::Http { url, .. } if url.contains(about));
    let found = actions.iter().find(|a| http(a)).cloned();
    let Action::Http {
        request,
        method,
        target,
        headers,
        body,
        ..
    } = found.unwrap_or_else(|| run.wait(LONG, http))
    else {
        unreachable!()
    };
    assert_eq!(
        (method, target.host.as_str()),
        (Method::Get, "dict.youdao.com")
    );
    assert!(headers.is_empty() && body.is_empty());
    request
}

fn answer(run: &mut Run, request: RequestId, body: &[u8]) -> Vec<Action> {
    let outcome = HttpOutcome::Response {
        status: 200,
        headers: vec![],
    };
    run.tell(|h| h.http(request, outcome, body.into()))
}

/// Keeps what it wants kept, and says what that is in the end.
fn saved(run: &mut Run, actions: &[Action]) -> Vec<u8> {
    let mut record = None;
    for action in actions {
        if let Action::Save { request, bytes } = action {
            let done = run.tell(|h| h.saved(*request, SaveOutcome::Saved));
            assert!(done.is_empty(), "{done:?}");
            record = Some(bytes.clone());
        }
    }
    record.expect("it is kept")
}

fn page(actions: &[Action]) -> &Page {
    let page = actions.iter().rev().find_map(|a| match a {
        Action::Settings { page, .. } => Some(&**page),
        _ => None,
    });
    page.expect("the settings")
}

#[test]
fn a_word_is_here_at_once_and_youdao_adds_to_it() {
    let exe = program();
    println!("program: {} KB", exe.metadata().unwrap().len() / 1024);
    let began = Instant::now();
    let (mut run, _) = Run::open(exe, Record::Empty);
    println!("open after {} ms", began.elapsed().as_millis());
    println!("open: {} KB", run.memory() >> 10);

    let began = Instant::now();
    let actions = run.tell(|h| h.input("ubiquitous"));
    println!("a word after {} ms", began.elapsed().as_millis());
    let own = tree(&actions).clone();
    assert_eq!(reads(&own, "word"), "ubiquitous");
    assert!(!reads(&own, "senses").is_empty());
    let request = asked(&mut run, &actions, "&q=ubiquitous&");
    let actions = answer(&mut run, request, UBIQUITOUS);
    let both = tree(&actions);
    assert!(!reads(both, "examples").is_empty());
    assert!(reads(both, "senses").starts_with(reads(&own, "senses")));
    println!("a word: {} KB", run.memory() >> 10);

    // The sound of it, which does not come.
    let actions = act(&mut run, "say");
    let request = asked(&mut run, &actions, "/dictvoice?audio=ubiquitous&");
    let actions = run.tell(|h| h.http(request, HttpOutcome::Unreachable, vec![]));
    assert!(
        matches!(&actions[..], [Action::Notify { .. }, ..]),
        "{actions:?}"
    );

    // The form of a word, and one in the Chinese for which there is a choice.
    let actions = run.tell(|h| h.input("went"));
    assert_eq!(reads(tree(&actions), "word"), "go");
    let actions = run.tell(|h| h.input("无处不在"));
    let request = asked(
        &mut run,
        &actions,
        "&q=%E6%97%A0%E5%A4%84%E4%B8%8D%E5%9C%A8&",
    );
    let actions = answer(&mut run, request, EVERYWHERE);
    let Some(Kind::List { rows }) = tree(&actions).find("english").map(|n| &n.kind) else {
        panic!("{actions:?}")
    };
    let everywhere = rows.iter().find(|r| r.title == "everywhere");
    assert!(
        !everywhere.unwrap().subtitle.is_empty(),
        "from the words here"
    );

    // A form of a Japanese word, and Japanese for the Chinese.
    let actions = run.tell(|h| h.input("食べました"));
    assert_eq!(reads(tree(&actions), "word"), "食べる");
    let request = asked(&mut run, &actions, "&le=ja&q=%E9%A3%9F%E3%81%B9%E3%82%8B&");
    let actions = answer(&mut run, request, ATE);
    assert!(reads(tree(&actions), "examples").contains("日本での昼食"));
    let actions = run.tell(|h| h.input("手机"));
    let request = asked(&mut run, &actions, "jsonversion=2&q=%E6%89%8B%E6%9C%BA&");
    run.tell(|h| h.http(request, HttpOutcome::Unreachable, vec![]));
    let actions = act(&mut run, "to");
    saved(&mut run, &actions);
    let request = asked(&mut run, &actions, "&le=ja&q=%E6%89%8B%E6%9C%BA&");
    let actions = answer(&mut run, request, PHONE);
    let Some(Kind::List { rows }) = tree(&actions).find("english").map(|n| &n.kind) else {
        panic!("{actions:?}")
    };
    assert_eq!(rows[0].title, "携帯電話");
    let actions = act(&mut run, "to");
    saved(&mut run, &actions);

    // A sentence is not asked for, however long it stays.
    for (dark, sentence) in [
        (true, "It is safe to retry failed requests."),
        (false, "明天下午三点开会"),
        (true, "请把文件发给王经理"),
        (false, "明日は学校に行きます"),
    ] {
        let mut actions = run.tell(|h| h.input(sentence));
        std::thread::sleep(Duration::from_secs(1));
        actions.extend(run.tell(|h| h.theme(dark)));
        let http = |a: &Action| matches!(a, Action::Http { .. });
        assert!(!actions.iter().any(http), "{sentence}: {actions:?}");
    }

    run.tell(|h| h.close());
    std::thread::sleep(Duration::from_secs(1));
    let idle = run.memory();
    println!("closed: {} KB", idle >> 10);
    assert!(idle < IDLE, "{idle} bytes");
    run.quit();
}

#[test]
fn what_is_starred_and_set_is_kept() {
    let (mut run, _) = Run::open(program(), Record::Empty);
    run.tell(|h| h.input("quota"));
    // What is not answered fails when the panel closes, which would be one more thing for it to be told then.
    let request = asked(&mut run, &[], "&q=quota&");
    let actions = run.tell(|h| h.http(request, HttpOutcome::Unreachable, vec![]));
    assert!(reads(tree(&actions), "trouble").starts_with("没连上网"));
    let actions = act(&mut run, "star");
    assert!(reads(tree(&actions), "under").contains("已收藏"));
    let record = saved(&mut run, &actions);
    run.tell(|h| h.close());

    // The settings alone, without a panel.
    let actions = run.tell(|h| h.open_settings(1, Some(Record::Data(record))));
    assert!(!page(&actions).row("export").unwrap().off);
    let actions = run.tell(|h| assert!(h.set("online", Value::On(false)).is_none()));
    let record = saved(&mut run, &actions);
    run.tell(|h| h.close_settings());

    // What opens next has both, and asks nobody.
    let (exe, data) = (program(), Record::Data(record));
    run.quit();
    let (mut run, _) = Run::open(exe, data);
    let actions = run.tell(|h| h.input(""));
    let Some(Kind::List { rows }) = tree(&actions).find("words").map(|n| &n.kind) else {
        panic!("{actions:?}")
    };
    assert_eq!(rows[0].title, "quota");
    let actions = run.tell(|h| h.input("doomscrolling"));
    assert!(reads(tree(&actions), "under").contains("现在关着"));
    let entered = Event::Entered {
        text: "doomscrolling".into(),
    };
    assert!(run.tell(|h| h.event(entered)).is_empty());
    // It ends with its panel open as well.
    run.quit();
}

#[test]
fn in_english_a_chinese_word_is_explained() {
    let (mut run, _) = Run::open(program(), Record::Empty);
    let actions = run.tell(|h| h.input("爱"));
    let request = asked(&mut run, &actions, "&q=%E7%88%B1&");
    run.tell(|h| h.http(request, HttpOutcome::Unreachable, vec![]));

    // FinalTools goes over to English with the panel open.
    let actions = run.tell(|h| h.language("en"));
    let tree_ = tree(&actions);
    assert_eq!(reads(tree_, "word"), "爱");
    assert!(reads(tree_, "under").starts_with("ài  ·  Traditional 愛"));
    assert!(reads(tree_, "senses").starts_with("to love"));
    let request = asked(&mut run, &actions, "&q=%E7%88%B1&");
    run.tell(|h| h.http(request, HttpOutcome::Unreachable, vec![]));

    let began = Instant::now();
    let actions = run.tell(|h| h.input("love"));
    println!(
        "Chinese for a word after {} ms",
        began.elapsed().as_millis()
    );
    let Some(Kind::List { rows }) = tree(&actions).find("chinese").map(|n| &n.kind) else {
        panic!("{actions:?}")
    };
    assert!(rows.iter().any(|r| r.title == "爱"), "{rows:?}");
    println!("with the Chinese words: {} KB", run.memory() >> 10);

    // Back in Chinese, it is English that is explained.
    run.tell(|h| h.language("zh-CN"));
    let actions = run.tell(|h| h.input("quota"));
    assert!(reads(tree(&actions), "senses").contains("配额"));
    run.quit();
}

/// From the row of the result list to what is pasted, with the program of one who is signed in here.
#[test]
#[ignore = "asks a signed-in program, out of its plan"]
fn a_copied_sentence_is_translated() {
    let mut run = Run::start(program(), |_| ());
    for (text, title) in [
        ("明天的会改到三点，你有空吗？", "翻译成英文"),
        ("It is safe to retry failed requests.", "翻译成中文"),
    ] {
        let mut actions = run.tell(|h| _ = h.ask(text, AskFrom::Attached));
        let row = actions.pop().expect("a row");
        let said = format!("{row:?}");
        assert!(said.contains(title), "{said}");
        println!("{said}");

        let Action::Answer { ask, .. } = row else {
            unreachable!()
        };
        let began = Instant::now();
        run.tell(|h| h.open_from(Some(ask), Some(Record::Empty)));
        run.tell(|h| h.input(text));
        let entered = Event::Entered { text: text.into() };
        run.tell(|h| h.event(entered));
        // Its first version is whole once Enter does something with it.
        let whole = |a: &Action| {
            let Action::Ui(tree) = a else { return false };
            let Some(Kind::Actions { actions }) = tree.find("actions").map(|n| &n.kind) else {
                return false;
            };
            actions[0].enabled && ["give", "take"].contains(&&*actions[0].id)
        };
        let done = run.wait(LONG, whole);
        println!("{} ms", began.elapsed().as_millis());
        println!("{}", reads(tree(&[done]), "said0"));
        run.tell(|h| h.close());
    }
    run.quit();
}
