use std::sync::{Arc, Mutex};

use ft_plugin_guest::core::protocol::Header;
use ft_plugin_guest::core::settings::{Kind as Row, Value as Set};
use ft_plugin_guest::core::ui::{Action, Kind, ListRow};
use ft_plugin_guest::{sent, Host};
use serde_json::{json, Value};

use super::*;
use crate::shot::tests::picked;

/// A program that was started, and what it was asked.
#[derive(Clone)]
struct Started {
    number: u32,
    wish: Wish,
    asked: Arc<Mutex<Vec<String>>>,
    /// The pictures that came with that, in base64.
    shown: Arc<Mutex<Vec<String>>>,
    /// It is there as long as the panel holds the other.
    held: std::sync::Weak<()>,
}

struct Speaker {
    asked: Arc<Mutex<Vec<String>>>,
    shown: Arc<Mutex<Vec<String>>>,
    _held: Arc<()>,
}

impl Live for Speaker {
    fn ask(&self, question: String, shot: Option<Arc<Shot>>) {
        self.asked.lock().unwrap().push(question);
        let shown = shot.map(|shot| shot.coded().to_string());
        self.shown.lock().unwrap().extend(shown);
    }
}

#[derive(Clone, Default)]
struct Desk {
    apps: Vec<Who>,
    clock: Arc<Mutex<u64>>,
    programs: Vec<Who>,
    started: Arc<Mutex<Vec<Started>>>,
    busy: bool,
    launch_failed: bool,
    /// What was copied and opened, in order.
    did: Arc<Mutex<Vec<String>>>,
    /// The number of what is being pointed at, and whether that is over.
    pointing: Arc<Mutex<(u32, Arc<AtomicBool>)>>,
}

impl Desktop for Desk {
    fn installed(&self, who: Who) -> bool {
        self.apps.contains(&who)
    }

    fn program(&self, who: Who) -> bool {
        self.programs.contains(&who)
    }

    fn start(&self, number: u32, wish: Wish) -> Box<dyn Live> {
        let (asked, held) = (Arc::default(), Arc::new(()));
        let shown = Arc::default();
        self.started.lock().unwrap().push(Started {
            number,
            wish,
            asked: Arc::clone(&asked),
            shown: Arc::clone(&shown),
            held: Arc::downgrade(&held),
        });
        Box::new(Speaker {
            asked,
            shown,
            _held: held,
        })
    }

    fn now(&self) -> u64 {
        1_798_000_000 + *self.clock.lock().unwrap()
    }

    /// Yesterday had 25 hours.
    fn days(&self) -> [u64; 2] {
        let today = 1_798_000_000 - 10 * 3_600;
        let days = (self.now() - today) / 86_400;
        if days == 0 {
            [today - 25 * 3_600, today]
        } else {
            [today + (days - 1) * 86_400, today + days * 86_400]
        }
    }

    fn point(&self, number: u32) -> Pointing {
        let pointing = Pointing::default();
        *self.pointing.lock().unwrap() = (number, Arc::clone(&pointing.0));
        pointing
    }

    fn copy(&self, text: &str) -> bool {
        if !self.busy {
            self.did.lock().unwrap().push(format!("copy {text}"));
        }
        !self.busy
    }

    fn browse(&self, url: &str) -> bool {
        self.did.lock().unwrap().push(format!("open {url}"));
        !self.launch_failed
    }
}

impl Desk {
    fn did(&self) -> Vec<String> {
        std::mem::take(&mut *self.did.lock().unwrap())
    }

    /// The programs that run now.
    fn running(&self) -> Vec<Started> {
        let all = self.started.lock().unwrap();
        let runs = all.iter().filter(|s| s.held.strong_count() > 0);
        runs.cloned().collect()
    }

    /// The only one that does.
    fn runs(&self) -> Started {
        let mut running = self.running();
        assert_eq!(running.len(), 1);
        running.remove(0)
    }
}

fn desk() -> Desk {
    Desk {
        apps: vec![Who::Gemini, Who::Claude],
        ..Desk::default()
    }
}

/// The panel of a FinalTools that has no page for the settings.
fn place() -> Place {
    Place {
        remote: Host::default().remote(),
        apart: false,
        seen: true,
        after: 0,
        before: None,
    }
}

fn open(desk: &Desk, kept: Option<&Kept>) -> Panel {
    open_after(desk, kept, None)
}

/// After another panel that left something.
fn open_after(desk: &Desk, kept: Option<&Kept>, left: Option<Left>) -> Panel {
    let bytes = kept.map(Kept::record).unwrap_or_default();
    let record = if kept.is_some() {
        RecordOutcome::Data {
            size: bytes.len() as u64,
        }
    } else {
        RecordOutcome::Empty
    };
    let desk = Box::new(desk.clone());
    let mut panel = Panel::new(place(), desk, Some(record), &bytes, left);
    panel.tend(Duration::ZERO);
    panel
}

/// With what a newer version kept.
fn open_unread() -> Panel {
    let record = Some(RecordOutcome::Data { size: 7 });
    Panel::new(place(), Box::new(desk()), record, br#"{"v":4}"#, None)
}

fn key(who: Who) -> &'static str {
    match who {
        Who::Gemini => "AIza-abcdefgh",
        Who::Claude => "sk-ant-abcdefgh",
        Who::ChatGpt => "sk-abcdefgh",
        Who::Grok => "xai-abcdefgh",
    }
}

/// All of them answer here, and `who` is chosen.
fn here(who: Who) -> Kept {
    let mut kept = Kept::new(who);
    for who in Who::ALL {
        let own = kept.of_mut(who);
        (own.way, own.key) = (Some(Way::Here), key(who).into());
    }
    kept.last = true;
    kept
}

fn event(panel: &mut Panel, event: Event) -> Option<Question> {
    panel.hear(ToPlugin::Event { event }, &[])
}

fn write(panel: &mut Panel, text: &str) {
    panel.hear(ToPlugin::Input { text: text.into() }, &[]);
}

/// Presses one of the actions, which must be there and on.
fn act(panel: &mut Panel, id: &str) -> Option<Question> {
    let there = actions(panel).into_iter().find(|a| a.id == id);
    assert!(there.is_some_and(|a| a.enabled), "{id}");
    let (id, action) = ("do".into(), id.into());
    event(panel, Event::Acted { id, action })
}

/// Has it asked another way from now on.
fn go(panel: &mut Panel, way: &str) {
    act(panel, "settings");
    choose(panel, "way", way);
    act(panel, "back");
}

/// Writes a text and presses Enter: the first action, when it is on.
fn enter(panel: &mut Panel, text: &str) -> Option<Question> {
    write(panel, text);
    let first = actions(panel).remove(0);
    first.enabled.then(|| act(panel, &first.id)).flatten()
}

fn choose(panel: &mut Panel, id: &str, option: &str) {
    let (id, option) = (id.into(), option.into());
    event(panel, Event::Chosen { id, option });
}

fn actions(panel: &Panel) -> Vec<Action> {
    let tree = panel.tree();
    assert_eq!(tree.check(), Ok(()));
    match tree.find("do").map(|n| n.kind.clone()) {
        Some(Kind::Actions { actions }) => actions,
        other => panic!("{other:?}"),
    }
}

fn can(panel: &Panel, id: &str) -> bool {
    actions(panel).iter().any(|a| a.id == id && a.enabled)
}

fn has(panel: &Panel, id: &str) -> bool {
    panel.tree().find(id).is_some()
}

fn reads(panel: &Panel, id: &str) -> String {
    match panel.tree().find(id).map(|n| n.kind.clone()) {
        Some(Kind::Text { text, .. } | Kind::Document { text }) => text,
        _ => String::new(),
    }
}

/// The requests since the last look: where to, and their bodies.
fn asked() -> Vec<(RequestId, String, Vec<Header>, Value)> {
    let http = |(message, body): (FromPlugin, Vec<u8>)| match message {
        FromPlugin::Http {
            request,
            url,
            headers,
            ..
        } => Some((
            request,
            url,
            headers,
            serde_json::from_slice(&body).expect("JSON request body"),
        )),
        _ => None,
    };
    sent().into_iter().filter_map(http).collect()
}

fn answer(who: Who, text: &str) -> Value {
    match who {
        Who::Gemini => {
            json!({"status": "completed", "steps": [{"type": "model_output", "content": [{"type": "text", "text": text}]}]})
        }
        Who::Claude => {
            json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": text}]})
        }
        Who::ChatGpt | Who::Grok => {
            json!({"status": "completed", "output": [{"type": "message", "content": [{"type": "output_text", "text": text}]}]})
        }
    }
}

fn reply(panel: &mut Panel, request: RequestId, status: u16, body: &Value) {
    let outcome = HttpOutcome::Response {
        status,
        headers: vec![],
    };
    let body = body.to_string();
    panel.hear(ToPlugin::Http { request, outcome }, body.as_bytes());
}

fn closed() -> bool {
    sent().iter().any(|(m, _)| *m == FromPlugin::Close)
}

/// What was given to the host to keep, the last first.
fn saves() -> Vec<(RequestId, Kept)> {
    let save = |(m, body): (FromPlugin, Vec<u8>)| match m {
        FromPlugin::Save { request } => Some((request, Kept::read(&body).unwrap())),
        _ => None,
    };
    sent().into_iter().filter_map(save).rev().collect()
}

#[test]
fn the_first_one_asked_is_one_whose_app_is_here() {
    let with = |apps: &[Who]| {
        let apps = apps.to_vec();
        open(&Desk { apps, ..desk() }, None).who()
    };
    assert_eq!(with(&[Who::Gemini, Who::Claude]), Who::Gemini);
    assert_eq!(with(&[Who::Claude]), Who::Claude);
    assert_eq!(with(&[]), Who::Gemini);
}

#[test]
fn enter_sends_to_the_gemini_app_and_the_panel_goes() {
    let mut panel = open(&desk(), None);
    assert_eq!(enter(&mut panel, "  "), None);
    let question = enter(&mut panel, " 天为什么蓝 ").unwrap();
    assert_eq!(question.text, "天为什么蓝");
    // Enter once more, while it is on its way, neither sends it again nor stops it.
    assert_eq!(enter(&mut panel, " 天为什么蓝 "), None);
    assert!(panel.step(question.number, Step::Writing));
    assert!(can(&panel, "stop"));
    // Whom it goes to is settled by now.
    choose(&mut panel, "who", "claude");
    assert!(panel.who() == Who::Gemini && !can(&panel, "who.claude") && !can(&panel, "settings"));
    assert!(panel.step(question.number, Step::Sent));
    assert!(!can(&panel, "stop"), "it is too late for that");
    assert!(!closed());
    panel.sent(question.number, Ok(()));
    assert!(closed());
}

#[test]
fn a_question_the_panel_is_opened_with_waits_for_the_choice_of_whom_to_ask() {
    let desk = desk();
    let mut panel = open(&desk, None);
    let entered = |panel: &mut Panel| {
        write(panel, "a");
        event(panel, Event::Entered { text: "a".into() })
    };
    assert_eq!(entered(&mut panel), None);
    assert!(can(&panel, "ask") && can(&panel, "who.grok") && !has(&panel, "busy"));
    choose(&mut panel, "who", "grok");
    assert!(desk.did().is_empty());
    act(&mut panel, "ask");
    assert_eq!(desk.did(), ["open https://grok.com/?q=a"]);
    // And Enter alone sends it to the one that was there.
    let mut panel = open(&desk, None);
    entered(&mut panel);
    assert_eq!(act(&mut panel, "ask").unwrap().text, "a");
}

#[test]
fn one_that_was_stopped_counts_no_more() {
    let mut panel = open(&desk(), None);
    let first = enter(&mut panel, "a").unwrap();
    act(&mut panel, "stop");
    assert!(!panel.step(first.number, Step::Writing));
    let second = act(&mut panel, "ask").unwrap();
    panel.sent(first.number, Err(Why::Stopped));
    assert!(panel.step(second.number, Step::Opening));
    assert!(has(&panel, "busy") && !closed());
}

#[test]
fn every_failure_keeps_the_panel_and_offers_the_browser_and_the_others() {
    let desk = desk();
    for why in [
        Why::NoPage,
        Why::Draft,
        Why::NoNewChat,
        Why::NoModel,
        Why::NotWritten,
        Why::NoButton,
        Why::Unsure,
    ] {
        let mut panel = open(&desk, None);
        let question = enter(&mut panel, "a").unwrap();
        panel.sent(question.number, Err(why));
        assert!(has(&panel, "failed") && can(&panel, "ask"));
        assert!(!closed() && desk.did().is_empty());
        act(&mut panel, "web");
        let page = "open https://gemini.google.com/app";
        assert_eq!(desk.did(), ["copy a", page]);
        assert!(closed());
        act(&mut panel, "who.claude");
        assert!(!has(&panel, "failed"), "that was Gemini's");
        act(&mut panel, "ask");
        assert_eq!(desk.did(), ["open claude://claude.ai/new?q=a"]);
        assert!(closed());
    }
}

#[test]
fn what_enter_will_do_is_said_before_and_done() {
    let without = Desk {
        apps: vec![],
        ..desk()
    };
    let long = "问".repeat(5_000);
    for (desk, who, text, says, does) in [
        (
            &desk(),
            "claude",
            "a b",
            "再按一次 Enter 才会发送",
            vec!["open claude://claude.ai/new?q=a%20b"],
        ),
        (
            &without,
            "claude",
            "a b",
            "没有自动发送的话",
            vec!["open https://claude.ai/new?q=a%20b"],
        ),
        (
            &desk(),
            "chatgpt",
            "a",
            "没有自动发送的话",
            vec!["open https://chatgpt.com/?q=a"],
        ),
        (
            &desk(),
            "grok",
            "a",
            "没有自动发送的话",
            vec!["open https://grok.com/?q=a"],
        ),
        (
            &without,
            "gemini",
            "a",
            "Ctrl+V",
            vec!["copy a", "open https://gemini.google.com/app"],
        ),
        (
            &desk(),
            "grok",
            &long,
            "问题太长",
            vec![&format!("copy {long}"), "open https://grok.com/"],
        ),
        (
            &desk(),
            "claude",
            &long,
            "问题太长",
            vec![&format!("copy {long}"), "open claude://claude.ai/new"],
        ),
    ] {
        let mut panel = open(desk, None);
        choose(&mut panel, "who", who);
        write(&mut panel, text);
        assert!(
            reads(&panel, "does").contains(says),
            "{who}: {}",
            reads(&panel, "does")
        );
        assert!(!closed());
        act(&mut panel, "ask");
        assert_eq!(desk.did(), does);
        assert!(closed());
    }
}

#[test]
fn a_failed_launch_keeps_the_question() {
    let desk = Desk {
        launch_failed: true,
        ..Desk::default()
    };
    let mut panel = open(&desk, None);
    enter(&mut panel, "a");
    assert_eq!(panel.text, "a");
    assert!(reads(&panel, "trouble").contains("没能打开") && !closed());
    choose(&mut panel, "who", "claude");
    act(&mut panel, "ask");
    assert!(reads(&panel, "trouble").contains("没能打开") && !closed());
}

#[test]
fn a_clipboard_that_is_taken_keeps_the_panel() {
    let busy = Desk {
        apps: vec![],
        busy: true,
        ..desk()
    };
    let mut panel = open(&busy, None);
    enter(&mut panel, "a");
    assert!(has(&panel, "trouble") && !closed() && busy.did().is_empty());
}

#[test]
fn a_key_is_checked_kept_and_not_shown() {
    let mut panel = open(&desk(), None);
    go(&mut panel, "here");
    assert!(has(&panel, "key") && has(&panel, "price") && has(&panel, "data"));
    let submit = |panel: &mut Panel, value: &str| {
        let (id, value) = ("key".into(), value.into());
        event(panel, Event::Submitted { id, value });
    };
    // Enter in the box asks nobody.
    enter(&mut panel, "a");
    assert!(asked().is_empty());
    for (bad, word) in [
        ("sk-abcdefgh", "OpenAI"),
        ("sk-ant-abcdefgh", "Claude"),
        ("a b c d e f", "不像"),
        ("短", "不像"),
    ] {
        submit(&mut panel, bad);
        assert!(reads(&panel, "trouble").contains(word) && has(&panel, "key"));
    }
    submit(&mut panel, " AIza-abcdefgh ");
    assert!(!has(&panel, "key") && !has(&panel, "trouble") && can(&panel, "ask"));
    assert!(!format!("{:?}", panel.tree()).contains("AIza"));
    let mut expected = Kept::new(Who::Gemini);
    let own = expected.of_mut(Who::Gemini);
    (own.way, own.key) = (Some(Way::Here), "AIza-abcdefgh".into());
    assert_eq!(saves()[0].1, expected);
    // The bar's first action keeps one as well.
    act(&mut panel, "who.claude");
    go(&mut panel, "here");
    assert!(!can(&panel, "save_key"));
    let value = key(Who::Claude).to_string();
    let id = "key".into();
    event(&mut panel, Event::Changed { id, value });
    act(&mut panel, "save_key");
    assert_eq!(saves()[0].1.of(Who::Claude).key, key(Who::Claude));
}

#[test]
fn a_key_in_the_input_box_is_not_sent_as_a_question() {
    let desk = desk();
    let key = format!("sk-ant-{}", "a".repeat(40));
    for who in Who::ALL {
        for kept in [here(who), Kept::new(who)] {
            let mut panel = open(&desk, Some(&kept));
            assert_eq!(enter(&mut panel, &key), None);
            assert!(asked().is_empty() && desk.did().is_empty());
            assert!(reads(&panel, "trouble").contains("密钥"));
        }
    }
    // One that is kept is known however it looks, whoever is asked.
    let mut kept = here(Who::Gemini);
    kept.of_mut(Who::Grok).key = "0123456789".into();
    for who in Who::ALL {
        kept.who = who;
        let mut panel = open(&desk, Some(&kept));
        enter(&mut panel, "0123456789");
        assert!(asked().is_empty() && has(&panel, "trouble"));
    }
    let mut panel = open(&desk, None);
    assert!(enter(&mut panel, &format!("{key} 是什么")).is_some());
    let mut panel = open(&desk, None);
    assert!(enter(&mut panel, "0123456789").is_some());
}

#[test]
fn what_could_not_be_kept_is_told_once() {
    let mut panel = open(&desk(), None);
    go(&mut panel, "here");
    let first = saves()[0].0;
    // It does not wait for the answer to the one before: the panel may be closed by then.
    act(&mut panel, "who.claude");
    let second = saves()[0].0;
    let answer = |panel: &mut Panel, request, outcome| {
        panel.hear(ToPlugin::Saved { request, outcome }, &[]);
        let note = |(m, _): &(FromPlugin, Vec<u8>)| matches!(m, FromPlugin::Notify { .. });
        sent().iter().filter(|m| note(m)).count()
    };
    assert_eq!(answer(&mut panel, first, SaveOutcome::Failed), 0);
    assert_eq!(answer(&mut panel, second, SaveOutcome::Failed), 1);
    act(&mut panel, "who.grok");
    assert!(saves().is_empty());
}

#[test]
fn a_key_is_said_to_be_kept_when_it_is() {
    let fill = |panel: &mut Panel, key: &str| {
        let (id, value) = ("key".into(), key.into());
        event(panel, Event::Submitted { id, value });
        act(panel, "settings");
    };
    for (outcome, says) in [
        (SaveOutcome::Saved, "已保存"),
        (SaveOutcome::Failed, "没有保存"),
    ] {
        let mut panel = open(&desk(), None);
        go(&mut panel, "here");
        fill(&mut panel, key(Who::Gemini));
        assert!(reads(&panel, "key_there").ends_with("已填入"));
        let request = saves()[0].0;
        panel.hear(ToPlugin::Saved { request, outcome }, &[]);
        assert!(reads(&panel, "key_there").ends_with(says));
        // Who is asked has nothing to do with it.
        act(&mut panel, "who.claude");
        choose(&mut panel, "who", "gemini");
        assert!(reads(&panel, "key_there").ends_with(says));
    }
    let mut panel = open_unread();
    go(&mut panel, "here");
    fill(&mut panel, key(Who::Gemini));
    assert!(reads(&panel, "key_there").ends_with("没有保存"));
}

#[test]
fn an_earlier_save_that_went_well_counts_when_the_last_did_not() {
    let (a, b) = (key(Who::Claude), "sk-ant-another0");
    let mut panel = open(&desk(), Some(&here(Who::Claude)));
    act(&mut panel, "settings");
    let mut fill = |key: &str| {
        assert!(has(&panel, "change_key"));
        event(
            &mut panel,
            Event::Clicked {
                id: "change_key".into(),
            },
        );
        assert!(has(&panel, "key"));
        let (id, value) = ("key".into(), key.into());
        event(&mut panel, Event::Submitted { id, value });
        saves()[0].0
    };
    let (first, last) = (fill(b), fill(a));
    let mut answer = |request, outcome| {
        panel.hear(ToPlugin::Saved { request, outcome }, &[]);
        reads(&panel, "key_there")
    };
    // The host has b by then, and a is chosen.
    assert!(answer(first, SaveOutcome::Saved).ends_with("已填入"));
    assert!(answer(last, SaveOutcome::Failed).ends_with("没有保存"));
}

#[test]
fn a_question_is_answered_and_gone_on_with() {
    for who in Who::ALL {
        let mut panel = open(&desk(), Some(&here(who)));
        enter(&mut panel, "天为什么蓝");
        let (request, url, headers, _) = asked().remove(0);
        let expected = match who {
            Who::Gemini => "https://generativelanguage.googleapis.com/v1beta/interactions",
            Who::Claude => "https://api.anthropic.com/v1/messages",
            Who::ChatGpt => "https://api.openai.com/v1/responses",
            Who::Grok => "https://api.x.ai/v1/responses",
        };
        assert_eq!(url, expected);
        assert!(headers.iter().any(|h| h.value.ends_with(key(who))));
        // Neither asked again nor thrown away.
        enter(&mut panel, "天为什么蓝");
        assert!(asked().is_empty() && has(&panel, "busy"));
        reply(&mut panel, request, 200, &answer(who, "**散射**"));
        assert_eq!(reads(&panel, "a.0"), "**散射**");
        enter(&mut panel, "天为什么蓝");
        assert!(asked().is_empty() && has(&panel, "trouble"));
        enter(&mut panel, "晚霞呢");
        let (request, .., body) = asked().remove(0);
        let body = body.to_string();
        assert!(body.contains("散射") && body.contains("天为什么蓝"));
        reply(&mut panel, request, 200, &answer(who, "也是"));
        let tree = format!("{:?}", panel.tree());
        assert!(
            tree.find("q.1").expect("new question") < tree.find("q.0").expect("first question"),
            "the newest first"
        );
        act(&mut panel, "new");
        enter(&mut panel, "天为什么蓝");
        assert!(!asked()[0].3.to_string().contains("散射"));
    }
}

#[test]
fn editing_a_follow_up_only_sends_a_changed_talk() {
    for who in Who::ALL {
        let mut panel = open(&desk(), Some(&here(who)));
        enter(&mut panel, "天为什么蓝");
        let (request, ..) = asked().remove(0);
        reply(&mut panel, request, 200, &answer(who, "散射"));
        act(&mut panel, "ask");
        assert!(has(&panel, "trouble"));
        sent();

        let mut shown = panel.tree();
        for text in ["晚", "晚霞", "晚霞呢", " \u{3000}", " 追", " 追问 "] {
            write(&mut panel, text);
            let next = panel.tree();
            if next == shown {
                assert!(sent().is_empty());
            } else {
                shown = next;
                let update = FromPlugin::Ui {
                    tree: shown.clone(),
                };
                assert_eq!(sent(), [(update, vec![])]);
            }
        }
        assert!(shown.acts("do", "ask") && !has(&panel, "trouble"));
        act(&mut panel, "ask");
        let (request, .., body) = asked().remove(0);
        assert!(body.to_string().contains("追问"));
        write(&mut panel, "另外");
        assert!(sent().is_empty());
        let outcome = HttpOutcome::Unreachable;
        panel.hear(ToPlugin::Http { request, outcome }, &[]);
        assert!(has(&panel, "lost"));
        sent();
        // It is what came of that question, until another is asked.
        write(&mut panel, "另外呢");
        assert!(has(&panel, "lost") && sent().is_empty());
        act(&mut panel, "ask");
        assert!(!has(&panel, "lost"));
        sent();
    }
}

#[test]
fn the_same_question_goes_to_another_who_is_told_nothing_of_the_first() {
    let mut panel = open(&desk(), Some(&here(Who::Gemini)));
    enter(&mut panel, "天为什么蓝");
    let (gemini, ..) = asked().remove(0);
    act(&mut panel, "who.claude");
    assert!(
        reads(&panel, "others").contains("Gemini"),
        "closing would lose it"
    );
    act(&mut panel, "ask");
    let (claude, url, _, body) = asked().remove(0);
    assert_eq!(url, "https://api.anthropic.com/v1/messages");
    assert_eq!(body["messages"].as_array().unwrap().len(), 1);
    // The answers come in any order, each to its own talk.
    reply(&mut panel, gemini, 200, &answer(Who::Gemini, "瑞利散射"));
    assert!(!has(&panel, "a.0") && has(&panel, "busy"));
    assert!(reads(&panel, "news").contains("Gemini") && !has(&panel, "others"));
    reply(&mut panel, claude, 200, &answer(Who::Claude, "短波散射"));
    assert_eq!(reads(&panel, "a.0"), "短波散射");
    enter(&mut panel, "晚霞呢");
    assert!(!asked()[0].3.to_string().contains("瑞利"));
    choose(&mut panel, "who", "gemini");
    assert_eq!(reads(&panel, "a.0"), "瑞利散射");
    assert!(!has(&panel, "news") && reads(&panel, "others").contains("Claude"));
}

#[test]
fn an_answer_that_is_not_waited_for_is_passed_over() {
    let mut panel = open(&desk(), Some(&here(Who::Grok)));
    enter(&mut panel, "a");
    let (request, ..) = asked().remove(0);
    act(&mut panel, "stop");
    reply(&mut panel, request, 200, &answer(Who::Grok, "late"));
    assert!(!has(&panel, "a.0") && !has(&panel, "busy"));
    enter(&mut panel, "a");
    let (request, ..) = asked().remove(0);
    let outcome = HttpOutcome::Unreachable;
    panel.hear(ToPlugin::Http { request, outcome }, &[]);
    assert!(reads(&panel, "lost").contains("Grok") && can(&panel, "ask"));
    enter(&mut panel, "b");
    assert!(!has(&panel, "lost") && reads(&panel, "q.0") == "b");
}

/// FinalTools empties the input box when a question went, and it is the plug-in that has it then.
#[test]
fn a_question_without_an_answer_stays_and_enter_asks_it_again() {
    let desk = programs();
    let mut panel = open(&desk, None);
    let chat = |panel: &Panel| panel.tree().chat().expect("a talk").clone();
    assert!(chat(&panel).begins && chat(&panel).taken == 0);
    enter(&mut panel, "一\n二");
    assert_eq!((chat(&panel).taken, chat(&panel).begins), (1, false));
    write(&mut panel, "");
    act(&mut panel, "stop");
    assert_eq!(reads(&panel, "q.0"), "一\n二");
    assert_eq!(reads(&panel, "lost"), "已停止。");
    assert!(can(&panel, "out"), "it can go elsewhere as well");
    let turn = &chat(&panel).turns[0];
    assert_eq!(
        (turn.question.as_str(), &turn.answer[..]),
        ("q.0", &["lost".to_string()][..])
    );
    act(&mut panel, "ask");
    assert_eq!(chat(&panel).taken, 2);
    let line = desk.runs();
    assert_eq!(*line.asked.lock().unwrap(), ["一\n二"]);
    panel.told(line.number, words("甲"));
    panel.told(line.number, Told::Done);
    assert!(!can(&panel, "ask"), "it has its answer");
    let rows = listed(&panel);
    assert_eq!(rows[1].title, "一", "one line of it names the talk");
    // Another model is a reason to ask once more.
    panel.told(line.number, Told::Ready(claudes()));
    choose(&mut panel, "model", "haiku");
    act(&mut panel, "ask");
    assert_eq!(*desk.runs().asked.lock().unwrap(), ["一\n二"]);
    let ids = |panel: &Panel| -> Vec<String> {
        let turns = chat(panel).turns.into_iter();
        turns.map(|t| t.question).collect()
    };
    assert_eq!(ids(&panel), ["q.0", "q.1"], "the oldest first");
}

#[test]
fn the_talks_are_under_the_day_they_are_of() {
    let desk = programs();
    let mut kept = Kept::new(Who::Claude);
    for (id, hours) in [(1, 90), (2, 36), (3, 34), (4, 11), (5, 9), (6, 1)] {
        let turns = vec![Turn::plain("问".into(), "答".into(), String::new())];
        let at = desk.now() - hours * 3_600;
        let who = Who::Grok;
        let open = None;
        kept.remember(Past {
            id,
            who,
            at,
            turns,
            open,
        });
    }
    let mut panel = open(&desk, Some(&kept));
    let chat = panel.tree().chat().unwrap().clone();
    let groups = chat
        .groups
        .iter()
        .map(|g| (g.from.as_str(), g.label.as_str()));
    assert_eq!(
        groups.collect::<Vec<_>>(),
        [("6", "今天"), ("4", "昨天"), ("2", "更早")]
    );
    assert_eq!(chat.open, "new");
    assert_eq!(listed(&panel)[1].icon, Some(looks::picture(Who::Grok)));
    event(
        &mut panel,
        Event::RowClicked {
            list: "talks".into(),
            row: "2".into(),
        },
    );
    let chat = panel.tree().chat().unwrap().clone();
    assert!(chat.open == "2" && !chat.begins && !chat.busy);
    assert!(!can(&panel, "ask"), "looking at it asks nothing");
    enter(&mut panel, "还有呢");
    let chat = panel.tree().chat().unwrap().clone();
    assert!(chat.waiting == ["2"] && chat.busy);
}

#[test]
fn why_there_is_no_answer_stays_until_it_was_seen() {
    let click = |panel: &mut Panel, id: &str| event(panel, Event::Clicked { id: id.into() });
    let mut panel = open(&desk(), Some(&here(Who::Claude)));
    enter(&mut panel, "a");
    let (request, ..) = asked().remove(0);
    // To the app, and to the settings: neither shows it.
    go(&mut panel, "app");
    reply(&mut panel, request, 500, &json!({}));
    write(&mut panel, "ab");
    assert!(!has(&panel, "lost") && reads(&panel, "news").contains("Claude"));
    act(&mut panel, "settings");
    choose(&mut panel, "way", "here");
    click(&mut panel, "change_key");
    click(&mut panel, "keep_key");
    act(&mut panel, "back");
    assert!(has(&panel, "lost") && !has(&panel, "news"));
    go(&mut panel, "app");
    go(&mut panel, "here");
    assert!(has(&panel, "lost") && reads(&panel, "q.0") == "a");
}

#[test]
fn a_talk_outlives_its_key() {
    let mut panel = open(&desk(), Some(&here(Who::Claude)));
    let forget = |panel: &mut Panel| {
        act(panel, "settings");
        for id in ["change_key", "forget_key"] {
            event(panel, Event::Clicked { id: id.into() });
        }
        act(panel, "back");
    };
    enter(&mut panel, "a");
    let (request, ..) = asked().remove(0);
    forget(&mut panel);
    assert!(has(&panel, "busy") && can(&panel, "stop"));
    reply(&mut panel, request, 200, &answer(Who::Claude, "散射"));
    assert_eq!(reads(&panel, "a.0"), "散射");
    assert!(has(&panel, "key") && can(&panel, "copy") && can(&panel, "new"));
    let (id, value) = ("key".into(), key(Who::Claude).into());
    event(&mut panel, Event::Submitted { id, value });
    enter(&mut panel, "b");
    assert!(asked()[0].3.to_string().contains("散射"));
}

#[test]
fn another_accounts_thoughts_are_not_sent() {
    let mut panel = open(&desk(), Some(&here(Who::Claude)));
    let mut thought = answer(Who::Claude, "散射");
    let content = thought["content"].as_array_mut().unwrap();
    content.insert(0, json!({"type": "thinking", "signature": "sealed"}));
    let change = |panel: &mut Panel, key: &str| {
        act(panel, "settings");
        let id = "change_key".into();
        event(panel, Event::Clicked { id });
        let (id, value) = ("key".into(), key.into());
        event(panel, Event::Submitted { id, value });
        act(panel, "back");
    };
    enter(&mut panel, "一");
    let (request, ..) = asked().remove(0);
    reply(&mut panel, request, 200, &thought);
    enter(&mut panel, "二");
    let (request, .., body) = asked().remove(0);
    assert!(body.to_string().contains("sealed"));
    // Both what was there and what was still on its way.
    change(&mut panel, "sk-ant-another0");
    reply(&mut panel, request, 200, &thought);
    enter(&mut panel, "三");
    let (request, .., body) = asked().remove(0);
    assert!(!body.to_string().contains("sealed") && body.to_string().contains("散射"));
    // Nor from a talk that was only kept meanwhile.
    reply(&mut panel, request, 200, &thought);
    act(&mut panel, "new");
    change(&mut panel, "sk-ant-another1");
    take_up(&mut panel, "一");
    enter(&mut panel, "四");
    let (.., body) = asked().remove(0);
    assert!(!body.to_string().contains("sealed") && body.to_string().contains("散射"));
}

#[test]
fn the_settings_are_those_of_the_one_that_is_chosen() {
    let mut kept = here(Who::Claude);
    kept.of_mut(Who::ChatGpt).way = Some(Way::App);
    kept.of_mut(Who::Grok).key.clear();
    kept.of_mut(Who::Grok).way = Some(Way::App);
    let mut panel = open(&desk(), Some(&kept));
    act(&mut panel, "settings");
    assert!(has(&panel, "who") && has(&panel, "way") && has(&panel, "change_key"));
    choose(&mut panel, "model", "claude-haiku-5-5");
    assert!(reads(&panel, "price").contains("Haiku"));
    // A key that is there can be taken away though it is not used; where there is none, none is asked for.
    act(&mut panel, "who.chatgpt");
    assert!(has(&panel, "change_key") && reads(&panel, "data").contains("OpenAI"));
    let click = |panel: &mut Panel, id: &str| event(panel, Event::Clicked { id: id.into() });
    click(&mut panel, "change_key");
    click(&mut panel, "forget_key");
    act(&mut panel, "who.grok");
    assert!(!has(&panel, "model") && !has(&panel, "key_row"));
    choose(&mut panel, "way", "here");
    assert!(has(&panel, "model") && has(&panel, "key"));
    let last = saves().remove(0).1;
    assert_eq!(last.of(Who::Claude).model, "claude-haiku-5-5");
    assert_eq!(last.of(Who::ChatGpt).key, "");
    // Enter goes back to the question.
    enter(&mut panel, "a");
    assert!(asked().is_empty() && !panel.setting);
}

#[test]
fn a_link_in_an_answer_opens_a_page_and_no_app() {
    let desk = desk();
    let mut panel = open(&desk, Some(&here(Who::Gemini)));
    enter(&mut panel, "给个链接");
    let (request, ..) = asked().remove(0);
    let links = "[app](claude://claude.ai/new?q=x) [web](https://example.com/)";
    reply(&mut panel, request, 200, &answer(Who::Gemini, links));
    assert_eq!(reads(&panel, "a.0"), links);
    for link in ["claude://claude.ai/new?q=x", "https://example.com/"] {
        let (id, link) = ("a.0".into(), link.into());
        event(&mut panel, Event::LinkClicked { id, link });
    }
    assert_eq!(desk.did(), ["open https://example.com/"]);
}

#[test]
fn a_long_talk_still_fits_the_panel() {
    let mut panel = open(&desk(), Some(&here(Who::ChatGpt)));
    let long = answer(Who::ChatGpt, &"- 一\n\n".repeat(3_000));
    for i in 0..12 {
        enter(&mut panel, &format!("{i}{}", "问".repeat(5_000)));
        let (request, ..) = asked().remove(0);
        reply(&mut panel, request, 200, &long);
        assert!(can(&panel, "copy") && has(&panel, &format!("a.{i}")));
    }
    assert!(has(&panel, "older"));
}

#[test]
fn many_short_turns_fit_the_component_limit() {
    let panel = long_talk(900, "一");
    let tree = panel.tree();
    assert_eq!(tree.check(), Ok(()));
    assert!(tree.find("a.899").is_some() && tree.find("older").is_some());
    let first = &tree.chat().unwrap().turns[0];
    assert!(first.question.is_empty() && first.answer == ["older"]);
}

fn long_talk(count: usize, text: &str) -> Panel {
    let who = Who::ChatGpt;
    let mut panel = open(&desk(), Some(&here(who)));
    let body = answer(who, text).to_string();
    let turn = api::answer(who, who.model("").id, "first", 200, body.as_bytes()).unwrap();
    panel.talk_mut().turns = vec![turn; count];
    panel
}

#[test]
fn the_whole_answer_panel_fits_one_frame_without_losing_context() {
    use ft_plugin_guest::core::wire;

    for (count, text) in [(12, "问".repeat(29_999)), (18, "\\".repeat(29_100))] {
        let mut panel = long_talk(count, &text);
        let tree = panel.tree();
        assert_eq!(tree.check(), Ok(()));
        let frame = wire::encode(&FromPlugin::Ui { tree }, &[]);
        assert!(wire::fits(&frame), "{} bytes", frame.len());
        assert!(has(&panel, "older") && !has(&panel, "a.0"));
        assert_eq!(reads(&panel, &format!("a.{}", count - 1)), text);
        panel.ask(String::from("next").into());
        let (_, _, _, body) = asked().remove(0);
        assert_eq!(body["input"].as_array().unwrap().len(), 2 * count + 1);
    }
}

#[test]
fn a_record_that_is_not_understood_is_not_written_over() {
    let mut panel = open_unread();
    go(&mut panel, "here");
    assert!(has(&panel, "key") && saves().is_empty());
}

#[test]
fn what_was_chosen_is_there_the_next_time() {
    let mut kept = here(Who::Grok);
    kept.of_mut(Who::Grok).model = "grok-4.3".into();
    let panel = open(&desk(), Some(&kept));
    assert_eq!(panel.kept, kept);
    assert!(saves().is_empty(), "nothing changed");
}

/// The host gives them to one choice; it is whom to ask everywhere, and none while a question is on its way.
#[test]
fn the_arrows_of_the_input_box_choose_whom_to_ask() {
    let has_them = |panel: &Panel| {
        let tree = panel.tree();
        let ids = ["who", "way"].into_iter().filter(|id| {
            let kind = tree.find(id).map(|n| &n.kind);
            matches!(
                kind,
                Some(Kind::Choice {
                    arrows: true,
                    enabled: true,
                    ..
                })
            )
        });
        ids.collect::<Vec<_>>()
    };
    let mut panel = open(&desk(), None);
    assert_eq!(has_them(&panel), ["who"]);
    act(&mut panel, "settings");
    assert_eq!(has_them(&panel), ["who"]);
    act(&mut panel, "back");
    enter(&mut panel, "a").unwrap();
    assert!(has_them(&panel).is_empty());
}

/// What the first of its settings is, and the model that goes with it.
fn begins(panel: &Panel) -> (String, String) {
    let chosen = |id| match panel.tree().find(id).map(|n| n.kind.clone()) {
        Some(Kind::Select { chosen, .. }) => chosen,
        _ => String::new(),
    };
    (chosen("first"), chosen("first_model"))
}

#[test]
fn the_one_to_begin_with_can_be_set() {
    let desk = programs();
    let mut panel = open(&desk, None);
    panel.told(desk.runs().number, Told::Ready(claudes()));
    act(&mut panel, "settings");
    assert_eq!(begins(&panel), ("auto".into(), "auto".into()));
    choose(&mut panel, "first", "chatgpt");
    assert_eq!(panel.who(), Who::Claude, "it is for the next time");
    choose(&mut panel, "first", "claude");
    choose(&mut panel, "first_model", "haiku");
    act(&mut panel, "back");
    assert_eq!(models(&panel).1, "haiku");
    // Another and another model are asked now, and it is still the first the next time.
    choose(&mut panel, "model", "opus");
    act(&mut panel, "who.grok");
    let last = saves().remove(0).1;
    let mut panel = open(&desk, Some(&last));
    assert!(panel.who() == Who::Claude && models(&panel).1 == "haiku");
    // The model is that one's alone.
    act(&mut panel, "settings");
    choose(&mut panel, "first", "chatgpt");
    assert_eq!(begins(&panel).1, "auto");
    choose(&mut panel, "first", "claude");
    assert_eq!(begins(&panel).1, "haiku");
    // Or it opens as it was left.
    choose(&mut panel, "first", "last");
    assert_eq!(begins(&panel), ("last".into(), String::new()));
    act(&mut panel, "back");
    choose(&mut panel, "model", "opus");
    act(&mut panel, "who.grok");
    act(&mut panel, "who.claude");
    let last = saves().remove(0).1;
    let panel = open(&desk, Some(&last));
    assert!(panel.who() == Who::Claude && models(&panel).1 == "opus");
}

#[test]
fn whom_the_person_has_a_plan_with_is_the_first() {
    let desk = programs();
    let paid = |plans: [Option<&str>; 4]| {
        let mut panel = open(&desk, None);
        assert_eq!(panel.unsure(), Who::ALL);
        for (who, plan) in Who::ALL.into_iter().zip(plans) {
            panel.learn(who, plan.map(Into::into));
        }
        panel
    };
    // Not one of them is known: the program that is here.
    assert_eq!(paid([None; 4]).who(), Who::Claude);
    let panel = paid([Some("Pro"), Some("Ultra"), Some("Plus"), Some("")]);
    assert!(panel.who() == Who::Gemini && models(&panel).1 == "Neon");
    assert!(panel.unsure().is_empty());
    let panel = paid([Some(""), Some(""), Some("Plus"), Some("SuperGrok")]);
    assert_eq!(panel.who(), Who::ChatGpt);
    // The app was not open: who is there otherwise, and it is looked at again.
    let mut panel = paid([None, Some("Ultra"), None, None]);
    assert!(panel.who() == Who::Claude && panel.unsure() == [Who::Gemini]);
    // Once somebody is there, nobody takes their place before the panel opens again.
    panel.learn(Who::Gemini, Some("Pro".into()));
    assert_eq!(panel.who(), Who::Claude);
    act(&mut panel, "settings");
    panel.learn(Who::Grok, Some("SuperGrok".into()));
    let plans = "自动会先问有订阅的。你的订阅：Gemini Pro，Claude Ultra，SuperGrok。";
    assert_eq!(reads(&panel, "plans"), plans);
    let auto = |id| match panel.tree().find(id).map(|n| n.kind.clone()) {
        Some(Kind::Select { options, .. }) => options[0].label.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        (auto("first"), auto("first_model")),
        ("自动（Gemini）".into(), "自动（Neon）".into())
    );
    let kept = saves().remove(0).1;
    let mut panel = open(&desk, Some(&kept));
    assert!(panel.who() == Who::Gemini && models(&panel).1 == "Neon");
    assert_eq!(enter(&mut panel, "a").unwrap().model, "Neon");
}

#[test]
fn whom_to_ask_does_not_change_under_the_persons_hands() {
    let desk = programs();
    let does: [fn(&mut Panel); 5] = [
        |panel| drop(act(panel, "settings")),
        |panel| choose(panel, "who", "grok"),
        |panel| drop(enter(panel, "a")),
        |panel| write(panel, "a"),
        |panel| {
            write(panel, "a");
            event(panel, Event::Entered { text: "a".into() });
            write(panel, "ab");
        },
    ];
    for (i, does) in does.into_iter().enumerate() {
        let mut panel = open(&desk, None);
        does(&mut panel);
        let who = panel.who();
        panel.learn(Who::Gemini, Some("Pro".into()));
        assert_eq!(panel.who(), who, "{i}");
    }
    // What it was opened with is not the person's hand.
    let mut panel = open(&desk, None);
    write(&mut panel, "a");
    event(&mut panel, Event::Entered { text: "a".into() });
    panel.learn(Who::Gemini, Some("Pro".into()));
    assert_eq!(panel.who(), Who::Gemini);
    // Nor when the plan is known before the host says so.
    let mut panel = open(&desk, None);
    write(&mut panel, "a");
    panel.learn(Who::Gemini, Some("Pro".into()));
    assert_eq!(panel.who(), Who::Claude);
    event(&mut panel, Event::Entered { text: "a".into() });
    assert_eq!(panel.who(), Who::Gemini);
}

#[test]
fn a_model_that_is_set_for_one_is_not_anothers() {
    let desk = programs();
    let mut panel = open(&desk, None);
    panel.learn(Who::Claude, Some("Ultra".into()));
    act(&mut panel, "settings");
    choose(&mut panel, "first_model", "haiku");
    panel.learn(Who::Gemini, Some("Pro".into()));
    let mut kept = saves().remove(0).1;
    let panel = open(&desk, Some(&kept));
    assert!(panel.who() == Who::Gemini && panel.kept.of(Who::Gemini).pick.is_empty());
    kept.first = Some(Who::Claude);
    assert_eq!(models(&open(&desk, Some(&kept))).1, "haiku");
}

#[test]
fn a_model_far_down_a_long_list_can_be_the_chosen_one() {
    let desk = programs();
    let mut kept = Kept::new(Who::ChatGpt);
    let offer = |i: usize| Offer {
        id: i.to_string(),
        name: i.to_string(),
    };
    kept.of_mut(Who::ChatGpt).offers = (0..300).map(offer).collect();
    kept.first = Some(Who::ChatGpt);
    kept.first_model = Some((Who::ChatGpt, "299".into()));
    let mut panel = open(&desk, Some(&kept));
    assert_eq!(models(&panel).1, "299");
    act(&mut panel, "settings");
    assert_eq!(begins(&panel).1, "299");
    assert_eq!(panel.tree().check(), Ok(()));
}

#[test]
fn one_nobody_is_signed_in_to_any_more_is_not_the_first() {
    let desk = programs();
    let mut panel = open(&desk, None);
    panel.learn(Who::Claude, Some("Ultra".into()));
    panel.learn(Who::ChatGpt, Some("Plus".into()));
    enter(&mut panel, "a");
    panel.told(desk.runs().number, Told::Lost(Lost::SignedOut));
    let kept = saves().remove(0).1;
    let panel = open(&desk, Some(&kept));
    assert_eq!(panel.who(), Who::ChatGpt);
    assert!(panel.unsure().contains(&Who::Claude), "they may be again");
}

fn programs() -> Desk {
    Desk {
        programs: vec![Who::Claude, Who::ChatGpt, Who::Grok],
        ..desk()
    }
}

fn offers(all: &[(&str, &str)]) -> Vec<Offer> {
    let offer = |(id, name): &(&str, &str)| Offer {
        id: (*id).into(),
        name: (*name).into(),
    };
    all.iter().map(offer).collect()
}

fn claudes() -> Vec<Offer> {
    offers(&[
        ("opus", "Opus 5.6"),
        ("fable", "Fable 5.2"),
        ("sonnet", "Sonnet 5.6"),
        ("haiku", "Haiku 5.5"),
    ])
}

fn gpts() -> Vec<Offer> {
    offers(&[
        ("gpt-6.3-astra", "6.3 Astra"),
        ("gpt-6.2-astra", "6.2 Astra"),
        ("gpt-6.2-sol", "6.2 Sol"),
        ("gpt-6.1-terra", "6.1 Terra"),
        ("gpt-6.1-sol", "6.1 Sol"),
        ("gpt-6-luna", "6 Luna"),
        ("gpt-5.6-luna", "5.6 Luna"),
    ])
}

fn words(text: &str) -> Told {
    Told::Words(text.into())
}

/// The models that can be chosen, and the one that is.
fn models(panel: &Panel) -> (Vec<String>, String) {
    match panel.tree().find("model").map(|n| n.kind.clone()) {
        Some(Kind::Select {
            options, chosen, ..
        }) => (options.into_iter().map(|o| o.id).collect(), chosen),
        _ => Default::default(),
    }
}

/// Asks the program that runs, which answers.
fn told(desk: &Desk, panel: &mut Panel, question: &str, text: &str) {
    enter(panel, question);
    let number = desk.runs().number;
    assert!(panel.told(number, words(text)) && panel.told(number, Told::Done));
}

#[test]
fn whoever_has_a_program_here_answers_here_until_the_person_says_otherwise() {
    let desk = programs();
    let mut panel = open(&desk, None);
    assert_eq!(panel.who(), Who::Claude);
    // It is ready before anything is typed, and was asked nothing.
    let claude = desk.runs();
    assert_eq!(
        (claude.wish.who, claude.wish.model.as_str()),
        (Who::Claude, "sonnet")
    );
    assert!(claude.asked.lock().unwrap().is_empty());
    assert!(reads(&panel, "does").contains("Claude Code"));
    // The one before is gone when another is chosen, and the app has none.
    act(&mut panel, "who.grok");
    assert_eq!(desk.runs().wish.who, Who::Grok);
    go(&mut panel, "app");
    assert!(desk.running().is_empty());
    assert_eq!(saves()[0].1.of(Who::Grok).way, Some(Way::App));
    act(&mut panel, "who.gemini");
    assert!(desk.running().is_empty());
    assert!(enter(&mut panel, "a").is_some());
    // A key that was used goes on being used.
    let panel = open(&desk, Some(&here(Who::Claude)));
    assert!(desk.running().is_empty() && panel.way(Who::Claude) == Way::Here);
}

#[test]
fn an_answer_is_seen_as_it_is_written_and_gone_on_with() {
    let desk = programs();
    let mut panel = open(&desk, None);
    let line = desk.runs();
    // Asked before it is ready: that is for the program's thread to wait for.
    enter(&mut panel, "天为什么蓝");
    assert_eq!(*line.asked.lock().unwrap(), ["天为什么蓝"]);
    assert!(panel.told(line.number, Told::Ready(claudes())));
    assert!(has(&panel, "busy") && !can(&panel, "ask") && can(&panel, "stop"));
    assert!(panel.told(line.number, Told::Looking));
    assert!(reads(&panel, "waiting").contains("搜索"));
    assert!(panel.told(line.number, words("因为")));
    assert!(panel.told(line.number, words("**散射**")));
    assert_eq!(reads(&panel, "a.0"), "因为**散射**");
    assert!(!has(&panel, "busy") && !can(&panel, "next"));
    assert!(panel.told(line.number, Told::Done));
    assert!(!has(&panel, "waiting") && can(&panel, "copy"));
    // The same program knows the talk.
    enter(&mut panel, "晚霞呢");
    assert_eq!(line.asked.lock().unwrap()[1], "晚霞呢");
    assert!(panel.told(line.number, Told::Done));
    assert!(reads(&panel, "lost").contains("没有写出回答"));
    // A new talk needs one that does not.
    act(&mut panel, "new");
    assert!(!has(&panel, "a.0") && desk.runs().number != line.number);
    assert!(!panel.told(line.number, words("late")));
}

#[test]
fn another_model_is_asked_the_same_and_told_what_was_said_before() {
    let desk = programs();
    let mut panel = open(&desk, None);
    panel.told(desk.runs().number, Told::Ready(claudes()));
    assert_eq!(models(&panel).1, "sonnet");
    told(&desk, &mut panel, "一", "甲");
    told(&desk, &mut panel, "二", "乙");
    let sonnet = desk.runs().number;
    enter(&mut panel, "二");
    assert!(has(&panel, "trouble") && desk.runs().asked.lock().unwrap().len() == 2);
    act(&mut panel, "next");
    assert_eq!(models(&panel).1, "haiku");
    let haiku = desk.runs();
    assert!(haiku.number != sonnet && haiku.wish.model == "haiku");
    assert!(!has(&panel, "trouble"));
    act(&mut panel, "ask");
    let asked = haiku.asked.lock().unwrap()[0].clone();
    assert!(asked.contains("甲") && asked.ends_with("二") && !asked.contains("乙"));
    panel.told(haiku.number, words("丙"));
    panel.told(haiku.number, Told::Done);
    // Whose each answer is can be seen now.
    assert_eq!(reads(&panel, "by.1"), "Sonnet 5.6");
    assert_eq!(reads(&panel, "by.2"), "Haiku 5.5");
    let mut last = saves().remove(0).1;
    assert_eq!(last.of(Who::Claude).pick, "haiku");
    last.last = true;
    let _panel = open(&desk, Some(&last));
    assert_eq!(desk.running().last().unwrap().wish.model, "haiku");
}

#[test]
fn all_models_can_be_chosen_and_the_newest_of_each_kind_come_one_after_the_other() {
    let desk = programs();
    let mut kept = Kept::new(Who::ChatGpt);
    kept.last = true;
    kept.of_mut(Who::ChatGpt).pick = "gone".into();
    let mut panel = open(&desk, Some(&kept));
    let first = desk.runs();
    panel.told(first.number, Told::Ready(gpts()));
    let front = [
        "gpt-6.3-astra",
        "gpt-6.2-sol",
        "gpt-6.1-terra",
        "gpt-6-luna",
    ];
    let ids = |all: Vec<Offer>| all.into_iter().map(|o| o.id).collect::<Vec<_>>();
    assert_eq!(ids(panel.front(Who::ChatGpt)), front);
    let all = (ids(gpts()), "gpt-6.2-sol".into());
    assert_eq!(models(&panel), all);
    assert_eq!(desk.runs().number, first.number, "it is the one that runs");
    act(&mut panel, "settings");
    choose(&mut panel, "model", "gpt-6.1-sol");
    assert_eq!(models(&panel).1, "gpt-6.1-sol");
    assert_eq!(panel.front(Who::ChatGpt).len(), 5);
    let (id, on) = ("deep".into(), true);
    event(&mut panel, Event::Switched { id, on });
    let wish = desk.runs().wish;
    assert!(wish.deep && wish.model == "gpt-6.1-sol");
}

#[test]
fn a_stop_ends_the_program_and_keeps_what_was_written() {
    let desk = programs();
    let mut panel = open(&desk, None);
    enter(&mut panel, "a");
    let first = desk.runs().number;
    panel.told(first, words("一半"));
    act(&mut panel, "stop");
    assert!(desk.runs().number != first && !panel.told(first, words("late")));
    assert_eq!(reads(&panel, "a.0"), "一半");
    assert!(has(&panel, "cut.0") && can(&panel, "ask"));
    // Asked once more, it is not told of its half.
    act(&mut panel, "ask");
    assert_eq!(*desk.runs().asked.lock().unwrap(), ["a"]);
    act(&mut panel, "stop");
    assert!(!has(&panel, "a.1"), "there was nothing yet");
    // One that came to its own limit can be asked the same again as well.
    act(&mut panel, "ask");
    let number = desk.runs().number;
    panel.told(number, words("到这里"));
    panel.told(number, Told::Cut);
    assert!(has(&panel, "cut.1") && !has(&panel, "waiting"));
    act(&mut panel, "ask");
    assert!(has(&panel, "waiting"));
}

#[test]
fn a_program_that_fails_says_what_to_do_and_is_started_again_for_a_question() {
    let desk = programs();
    for (why, says) in [
        (Lost::SignedOut, "claude"),
        (Lost::Spent, "额度"),
        (Lost::Ended, "更新"),
        (Lost::Silent, "网络"),
        (Lost::Said("oops".into()), "oops"),
    ] {
        let mut panel = open(&desk, None);
        let number = desk.runs().number;
        assert!(!panel.told(number, Told::Lost(why.clone())));
        assert!(reads(&panel, "lost").contains(says));
        assert!(desk.running().is_empty(), "not again and again");
        enter(&mut panel, "a");
        let number = desk.runs().number;
        panel.told(number, Told::Ready(claudes()));
        panel.told(number, words("一半"));
        panel.told(number, Told::Lost(why));
        assert!(reads(&panel, "lost").contains(says) && has(&panel, "cut.0"));
        // The question can go where it does not need the program.
        assert!(can(&panel, "out"));
    }
    // One that ended while nobody waited is no news.
    let mut panel = open(&desk, None);
    let number = desk.runs().number;
    panel.told(number, Told::Ready(claudes()));
    panel.told(number, Told::Lost(Lost::Ended));
    assert!(!has(&panel, "lost"));
}

#[test]
fn a_question_can_go_to_the_app_and_the_talk_stays() {
    let desk = programs();
    let mut panel = open(&desk, None);
    assert!(!can(&panel, "out"));
    told(&desk, &mut panel, "a", "一");
    write(&mut panel, "");
    act(&mut panel, "out");
    assert_eq!(desk.did(), ["open claude://claude.ai/new?q=a"]);
    assert!(closed() && panel.way(Who::Claude) == Way::Program);
    // Gemini's goes by the thread, and comes back to the talk when that fails.
    let mut panel = open(&desk, Some(&here(Who::Gemini)));
    write(&mut panel, "b");
    let question = act(&mut panel, "out").unwrap();
    assert!(has(&panel, "state") && question.text == "b");
    panel.sent(question.number, Err(Why::Draft));
    assert!(has(&panel, "failed"));
    let again = act(&mut panel, "ask").unwrap();
    panel.sent(again.number, Err(Why::Draft));
    act(&mut panel, "back");
    assert!(!has(&panel, "failed") && can(&panel, "out") && asked().is_empty());
}

#[test]
fn the_gemini_app_is_told_which_model() {
    let mut panel = open(&desk(), None);
    assert_eq!(models(&panel).1, AS_IS);
    assert_eq!(enter(&mut panel, "a").unwrap().model, "");
    act(&mut panel, "stop");
    choose(&mut panel, "model", "Neon");
    let question = act(&mut panel, "ask").unwrap();
    assert_eq!(question.model, "Neon");
    assert!(panel.step(question.number, Step::Choosing));
    let mut last = saves().remove(0).1;
    last.last = true;
    assert_eq!(models(&open(&desk(), Some(&last))).1, "Neon");
    // On its page there is nobody to choose it.
    let none = Desk::default();
    assert!(models(&open(&none, Some(&last))).0.is_empty());
}

#[test]
fn talks_are_there_the_next_time_and_can_be_gone_on_with() {
    let desk = programs();
    let mut panel = open(&desk, None);
    told(&desk, &mut panel, "天为什么蓝", "散射");
    // The panel is closed in the middle of the next.
    act(&mut panel, "new");
    enter(&mut panel, "晚霞呢");
    panel.told(desk.runs().number, words("也是"));
    let kept = saves().remove(0).1;
    drop(panel);
    let mut panel = open(&desk, Some(&kept));
    let both = [("晚霞呢", ""), ("天为什么蓝", "")];
    assert_eq!(rows(&panel), both.map(own));
    write(&mut panel, "a");
    act(&mut panel, "settings");
    assert_eq!(
        rows(&panel),
        both.map(own),
        "they are there whatever else is"
    );
    act(&mut panel, "back");
    act(&mut panel, "who.grok");
    take_up(&mut panel, "天为什么蓝");
    assert_eq!(rows(&panel)[1], own(("天为什么蓝", "当前")));
    assert!(panel.who() == Who::Claude && reads(&panel, "a.0") == "散射");
    enter(&mut panel, "那紫色呢");
    let asked = desk.runs().asked.lock().unwrap()[0].clone();
    assert!(asked.contains("散射") && asked.ends_with("那紫色呢"));
    panel.told(desk.runs().number, words("少"));
    panel.told(desk.runs().number, Told::Done);
    let kept = saves().remove(0).1;
    assert_eq!((kept.talks.len(), kept.talks[0].turns.len()), (2, 2));
    // One can be taken away, and all of them.
    act(&mut panel, "forget");
    assert_eq!(rows(&panel), [own(("晚霞呢", ""))]);
    assert!(!has(&panel, "a.0") && !can(&panel, "forget"));
    act(&mut panel, "settings");
    let (id, on) = ("history".into(), false);
    event(&mut panel, Event::Switched { id, on });
    act(&mut panel, "back");
    told(&desk, &mut panel, "一", "二");
    assert!(saves()[0].1.talks.is_empty());
}

/// The program that was started last.
fn newest(desk: &Desk) -> u32 {
    desk.running().last().expect("a program").number
}

/// The talks at the side, with what is said of each.
fn rows(panel: &Panel) -> Vec<(String, String)> {
    let rows = listed(panel).into_iter().filter(|r| r.id != "new");
    rows.map(|r| (r.title, r.right)).collect()
}

fn own((title, right): (&str, &str)) -> (String, String) {
    (title.into(), right.into())
}

fn listed(panel: &Panel) -> Vec<ListRow> {
    let tree = panel.tree();
    assert_eq!(tree.check(), Ok(()));
    match tree.find("talks").map(|n| &n.kind) {
        Some(Kind::List { rows }) => rows.clone(),
        _ => vec![],
    }
}

fn take_up(panel: &mut Panel, title: &str) {
    let rows = listed(panel);
    let row = rows.iter().find(|r| r.title == title).expect(title);
    let (list, row) = ("talks".into(), row.id.clone());
    event(panel, Event::RowClicked { list, row });
}

#[test]
fn background_words_and_saves_only_redraw_a_changed_sidebar() {
    let desk = programs();
    let mut panel = open(&desk, None);
    enter(&mut panel, "一");
    let first = newest(&desk);
    take_up(&mut panel, "新对话");
    enter(&mut panel, "二");
    let second = newest(&desk);
    sent();

    // Compare the whole tree the host has after each event, including the conversation beside the list.
    let mut last = panel.tree();
    let mut check = |panel: &Panel, redraw: bool| {
        let mut save = None;
        let mut frames = 0;
        for (message, bytes) in sent() {
            match message {
                FromPlugin::Ui { tree } => {
                    tree.check().unwrap();
                    last = tree;
                    frames += 1;
                }
                FromPlugin::Save { request } => save = Some((request, bytes)),
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(frames, usize::from(redraw));
        assert_eq!(last, panel.tree());
        save
    };
    panel.told(first, words("甲"));
    let (request, bytes) = check(&panel, true).unwrap();
    assert_eq!(bytes, panel.kept.record());
    assert_eq!(rows(&panel)[0], own(("一", "正在回答")));
    panel.hear(
        ToPlugin::Saved {
            request,
            outcome: SaveOutcome::Saved,
        },
        &[],
    );
    check(&panel, false);
    assert_eq!(panel.stored, panel.kept);
    for (seconds, redraw) in [(1, false), (60, true), (86_400, true), (0, true)] {
        *desk.clock.lock().unwrap() = seconds;
        panel.parked[0].1.kept = Some(Instant::now());
        panel.told(first, words("乙"));
        assert!(check(&panel, redraw).is_none());
    }
    panel.told(second, Told::Looking);
    check(&panel, true);
    panel.told(first, Told::Looking);
    check(&panel, true);
    panel.told(first, words("丙"));
    check(&panel, false);
    panel.told(second, words("丁"));
    check(&panel, true);
    take_up(&mut panel, "一");
    check(&panel, true);
    assert_eq!(reads(&panel, "a.0"), "甲乙乙乙乙丙");
    panel.told(first, Told::Done);
    check(&panel, true);
}

#[test]
fn another_programs_progress_is_kept_and_a_late_save_refreshes_the_age() {
    let desk = programs();
    let mut panel = open(&desk, None);
    enter(&mut panel, "一");
    let first = desk.runs().number;
    act(&mut panel, "who.grok");
    let shown = panel.tree();
    sent();

    assert!(panel.told(first, words("甲")));
    assert_eq!(panel.tree(), shown);
    let messages = sent();
    let [(FromPlugin::Save { request }, bytes)] = messages.as_slice() else {
        panic!("only the save should be sent");
    };
    assert_eq!(*bytes, panel.kept.record());

    *desk.clock.lock().unwrap() = 60;
    panel.hear(
        ToPlugin::Saved {
            request: *request,
            outcome: SaveOutcome::Saved,
        },
        &[],
    );
    let tree = panel.tree();
    assert_ne!(tree, shown);
    assert_eq!(sent(), [(FromPlugin::Ui { tree }, vec![])]);
    act(&mut panel, "who.claude");
    assert_eq!(reads(&panel, "a.0"), "甲");
}

#[test]
fn an_answer_goes_on_while_another_talk_is_looked_at() {
    let desk = programs();
    let mut panel = open(&desk, None);
    enter(&mut panel, "一");
    let first = newest(&desk);
    // It is at the side before there is a word of it.
    assert_eq!(rows(&panel), [own(("一", "正在回答"))]);
    take_up(&mut panel, "新对话");
    assert!(has(&panel, "does") && has(&panel, "others"));
    enter(&mut panel, "二");
    let second = newest(&desk);
    assert_ne!(first, second);
    assert!(panel.told(first, words("甲")) && panel.told(second, words("乙")));
    assert_eq!(reads(&panel, "a.0"), "乙");
    let both = [("二", "正在回答"), ("一", "正在回答")];
    assert_eq!(rows(&panel), both.map(own));
    take_up(&mut panel, "一");
    assert_eq!(reads(&panel, "a.0"), "甲");
    assert!(panel.told(first, words("甲")) && panel.told(first, Told::Done));
    assert_eq!(reads(&panel, "a.0"), "甲甲");
    // The one that was left is let go once it is answered, and can still be read.
    assert!(!panel.told(second, Told::Done) && panel.parked.is_empty());
    assert_eq!(rows(&panel), [("二", ""), ("一", "当前")].map(own));
    take_up(&mut panel, "二");
    assert_eq!(reads(&panel, "a.0"), "乙");
    assert!(!panel.talk().turns[0].cut);
}

#[test]
fn a_talk_that_is_left_is_answered_with_a_key_too_and_says_when_it_is_not() {
    let mut panel = open(&desk(), Some(&here(Who::Claude)));
    for question in ["一", "二"] {
        enter(&mut panel, question);
        act(&mut panel, "new");
    }
    let all = asked();
    assert_eq!(rows(&panel).len(), 2);
    reply(&mut panel, all[0].0, 200, &answer(Who::Claude, "甲"));
    assert!(!has(&panel, "a.0") && rows(&panel).contains(&own(("一", ""))));
    let notices = || {
        let all = sent().into_iter();
        all.filter(|(m, _)| matches!(m, FromPlugin::Notify { .. }))
            .count()
    };
    notices();
    reply(&mut panel, all[1].0, 500, &Value::Null);
    assert_eq!(notices(), 1);
    assert!(panel.talk().lost.is_empty() && panel.parked.is_empty());
    // The question is still there, and can be asked again.
    assert!(rows(&panel).contains(&own(("二", "没有回答"))));
    take_up(&mut panel, "二");
    assert!(reads(&panel, "q.0") == "二" && has(&panel, "lost"));
    act(&mut panel, "ask");
    let (request, ..) = asked().remove(0);
    reply(&mut panel, request, 200, &answer(Who::Claude, "乙"));
    assert_eq!(rows(&panel)[0], own(("二", "当前")));
    assert!(reads(&panel, "a.0") == "乙" && !has(&panel, "lost"));
}

/// FinalTools takes nothing to keep once the panel closes.
#[test]
fn a_question_is_kept_before_it_is_answered() {
    let desk = programs();
    let mut panel = open(&desk, None);
    told(&desk, &mut panel, "一", "甲");
    enter(&mut panel, "二");
    let kept = saves().remove(0).1;
    drop(panel);
    let mut panel = open(&desk, Some(&kept));
    assert_eq!(rows(&panel), [own(("一", "没有回答"))]);
    take_up(&mut panel, "一");
    assert_eq!(
        (reads(&panel, "a.0"), reads(&panel, "q.1")),
        ("甲".into(), "二".into())
    );
    assert_eq!(reads(&panel, "lost"), LEFT);
    act(&mut panel, "ask");
    panel.told(desk.runs().number, words("乙"));
    let past = saves().remove(0).1.talks.remove(0);
    assert!(past.open.is_none() && past.turns.len() == 2);
}

#[test]
fn the_last_words_before_the_panel_closed_are_there_the_next_time() {
    let desk = programs();
    let mut panel = open(&desk, None);
    let close = |panel: &mut Panel| {
        enter(panel, "一");
        let first = newest(&desk);
        panel.told(first, words("甲"));
        act(panel, "new");
        enter(panel, "二");
        let second = newest(&desk);
        panel.told(second, words("乙"));
        let kept = saves().remove(0).1;
        // Too soon to be kept.
        panel.told(first, words("丙"));
        panel.told(second, words("丁"));
        assert!(saves().is_empty());
        (kept, panel.close())
    };
    let (kept, left) = close(&mut panel);
    drop(panel);
    let mut panel = open_after(&desk, Some(&kept), left);
    let now = saves().remove(0).1;
    let answers = |kept: &Kept| -> Vec<String> {
        let turns = kept.talks.iter().flat_map(|t| &t.turns);
        let mut all: Vec<_> = turns.map(|t| t.answer.clone()).collect();
        all.sort();
        all
    };
    assert_eq!(answers(&now), ["乙丁", "甲丙"]);
    assert!(panel.close().is_none(), "the host has all");
    // Not over a record that is another by now.
    let (_, left) = close(&mut open(&desk, None));
    let panel = open_after(&desk, Some(&now), left);
    assert!(saves().is_empty() && answers(&panel.kept) == ["乙丁", "甲丙"]);
}

#[test]
fn one_that_is_being_answered_stays_in_the_list_when_others_take_its_room() {
    let desk = programs();
    let mut panel = open(&desk, None);
    enter(&mut panel, "一");
    let first = newest(&desk);
    act(&mut panel, "new");
    let long = "b".repeat((1 << 20) - 4);
    panel.kept.remember(Past {
        id: 1,
        who: Who::Claude,
        at: desk.now(),
        turns: vec![Turn::plain("二".into(), long, String::new())],
        open: None,
    });
    assert_eq!(panel.kept.talks.len(), 1);
    assert_eq!(rows(&panel), [("一", "正在回答"), ("二", "")].map(own));
    take_up(&mut panel, "一");
    assert!(can(&panel, "stop"));
    panel.told(first, words("甲"));
    assert_eq!(rows(&panel)[0], own(("一", "正在回答")));
}

#[test]
fn what_was_said_while_nothing_was_kept_is_not_kept_later() {
    let desk = programs();
    let mut panel = open(&desk, None);
    let keep = |panel: &mut Panel, on| {
        act(panel, "settings");
        let id = "history".into();
        event(panel, Event::Switched { id, on });
        act(panel, "back");
    };
    let questions = |kept: &Kept| -> Vec<String> {
        let turns = kept.talks.iter().flat_map(|t| &t.turns);
        turns.map(|t| t.question.clone()).collect()
    };
    told(&desk, &mut panel, "一", "甲");
    keep(&mut panel, false);
    told(&desk, &mut panel, "二", "乙");
    // One that is being answered as it is turned on again is from before that too.
    enter(&mut panel, "三");
    keep(&mut panel, true);
    panel.told(desk.runs().number, words("丙"));
    panel.told(desk.runs().number, Told::Done);
    assert!(panel.kept.talks.is_empty() && rows(&panel).is_empty());
    enter(&mut panel, "四");
    assert_eq!(panel.kept.talks[0].first(), "四");
    panel.told(desk.runs().number, words("丁"));
    panel.told(desk.runs().number, Told::Done);
    assert_eq!(questions(&saves().remove(0).1), ["四"]);
    assert_eq!(panel.talk().turns.len(), 4, "the person still sees all");
    // One that came to nothing does not take the next with it.
    keep(&mut panel, false);
    enter(&mut panel, "五");
    keep(&mut panel, true);
    act(&mut panel, "stop");
    assert!(panel.kept.talks.is_empty());
    told(&desk, &mut panel, "六", "己");
    assert_eq!(questions(&panel.kept), ["六"]);
}

#[test]
fn only_so_many_are_waited_for_and_none_that_could_not_be_found_again() {
    let desk = programs();
    let mut panel = open(&desk, None);
    for i in 0..=PARKED {
        enter(&mut panel, &i.to_string());
        panel.told(newest(&desk), words("a"));
        act(&mut panel, "new");
    }
    assert_eq!(
        (panel.parked.len(), rows(&panel).len()),
        (PARKED, PARKED + 1)
    );
    assert!(panel.kept.talks[0].turns[0].cut, "what there was stays");
    act(&mut panel, "settings");
    let (id, on) = ("history".into(), false);
    event(&mut panel, Event::Switched { id, on });
    assert!(panel.parked.is_empty() && rows(&panel).is_empty());
    act(&mut panel, "back");
    enter(&mut panel, "b");
    act(&mut panel, "new");
    assert!(panel.parked.is_empty() && panel.talk().asking.is_none());
}

#[test]
fn another_talk_beside_the_others_is_another_part() {
    let desk = programs();
    let mut panel = open(&desk, None);
    let main = |panel: &Panel| match panel.tree().root.kind {
        Kind::Row { children } => children[1].id.clone(),
        _ => panic!("the talks are at the side"),
    };
    told(&desk, &mut panel, "一", "甲");
    let first = main(&panel);
    enter(&mut panel, "二");
    let second = main(&panel);
    assert_eq!(first, second, "it goes on");
    panel.told(desk.runs().number, words("乙"));
    assert_eq!(main(&panel), second, "what is written does not move it");
    act(&mut panel, "settings");
    let settings = main(&panel);
    act(&mut panel, "back");
    assert_eq!(main(&panel), second);
    act(&mut panel, "new");
    let mut all = vec![second, settings, main(&panel)];
    all.sort();
    all.dedup();
    assert_eq!(all.len(), 3);
    // Where nobody answers here, there are no talks.
    let apps = open(&self::desk(), None);
    assert!(matches!(apps.tree().root.kind, Kind::Column { .. }));
}

#[test]
fn what_it_is_opened_with_is_asked_at_once_when_the_person_set_it_so() {
    let desk = programs();
    let mut panel = open(&desk, None);
    act(&mut panel, "settings");
    let (id, on) = ("at_once".into(), true);
    event(&mut panel, Event::Switched { id, on });
    let kept = saves().remove(0).1;
    drop(panel);
    let mut panel = open(&desk, Some(&kept));
    write(&mut panel, "a");
    event(&mut panel, Event::Entered { text: "a".into() });
    assert_eq!(*desk.runs().asked.lock().unwrap(), ["a"]);
}

/// As the host does when the row that offers it is chosen.
fn open_to_translate(desk: &Desk, text: &str) -> Panel {
    let mut panel = open(desk, None);
    panel.translate();
    write(&mut panel, text);
    event(&mut panel, Event::Entered { text: text.into() });
    panel
}

#[test]
fn what_was_offered_is_translated_at_once() {
    let desk = programs();
    let mut panel = open_to_translate(&desk, "It is safe to retry.");
    let asked = desk.runs().asked.lock().unwrap().clone();
    assert_eq!(asked, [question("It is safe to retry.")]);
    assert!(!panel.offered);
    // The next thing that is typed is a question like any.
    write(&mut panel, "Is it?");
    assert!(panel.foreign.is_none());

    // A key in the clipboard is told to nobody.
    let key = "sk-ant-api03-abcdefghijklmnopqrstuvwxyz";
    let asked = |desk: &Desk| {
        let running = desk.running();
        running
            .iter()
            .map(|s| s.asked.lock().unwrap().len())
            .sum::<usize>()
    };
    let desk = programs();
    let panel = open_to_translate(&desk, key);
    assert_eq!(asked(&desk), 0);
    assert!(panel.talk().trouble.contains("密钥"));

    // Opened by its keyword it waits for Enter in the panel, as ever.
    let desk = programs();
    let mut panel = open(&desk, None);
    write(&mut panel, "It is safe to retry.");
    let text = "It is safe to retry.".into();
    event(&mut panel, Event::Entered { text });
    assert_eq!(asked(&desk), 0);
}

#[test]
fn what_was_not_sent_is_still_to_be_translated() {
    let text = "It is safe to retry.";
    // Gemini's goes to its app by the thread, and that fails.
    let desk = desk();
    let mut panel = open(&desk, Some(&Kept::new(Who::Gemini)));
    panel.translate();
    write(&mut panel, text);
    let first = event(&mut panel, Event::Entered { text: text.into() }).unwrap();
    assert_eq!(first.text, question(text));
    panel.sent(first.number, Err(Why::Draft));
    let again = act(&mut panel, "ask").unwrap();
    assert_eq!(again.text, question(text));
    panel.sent(again.number, Err(Why::Draft));
    // And so it is by the page, copied.
    act(&mut panel, "web");
    let did = desk.did();
    assert!(did.iter().any(|d| d.contains(&question(text))), "{did:?}");
    // Another text is not.
    write(&mut panel, "And this?");
    assert_eq!(act(&mut panel, "ask").unwrap().text, "And this?");
}

const TYPED: Text = Text::new("天空为什么是蓝的", "Why is the sky blue?");
const ANSWER: Text = Text::new(
    "因为空气会把阳光**散射**开，而蓝光散射得比红光多得多。\n\n\
    - 阳光里各种颜色都有\n- 波长越短，越容易被空气分子散射\n- 所以从四面八方进到眼睛里的，多半是蓝光\n\n\
    傍晚阳光穿过的空气更厚，蓝光在路上就散掉了，剩下的偏红，就是晚霞。",
    "Air **scatters** sunlight, and it scatters blue light much more than red.\n\n\
    - Sunlight has every color in it\n- The shorter the wavelength, the more easily air scatters it\n- So most of the light that reaches your eyes from all over the sky is blue\n\n\
    At sunset, light passes through more air. The blue is scattered along the way, and the red that’s left colors the sky.",
);

const CAFE: Text = Text::new(
    "几个方向，看哪个像你的店：\n\n\
    - **打盹时间**：安静、慢下来\n- **猫在二楼**：好记，也顺便告诉人怎么走\n\
    - **九条命咖啡**：俏皮一点\n\n先查一下当地有没有同名的店。",
    "A few directions, depending on your café:\n\n\
    - **Nap Time**: quiet and slow\n- **The Cat Upstairs**: easy to remember, and it tells people where to go\n\
    - **Nine Lives Coffee**: a little playful\n\nCheck first whether a place nearby already has the name.",
);
const SHORTER: Text = Text::new(
    "两三个字的：\n\n- **半日猫**\n- **小憩**\n- **喵呜**\n\n\
    我最喜欢「半日猫」：像在说坐一个下午，也不会和别家撞名。",
    "One or two words:\n\n- **Catnap**\n- **Purr**\n- **Slow Paws**\n\n\
    My favorite is “Catnap”. It sounds like an afternoon well spent, and it’s easy to say.",
);

/// What is behind the page of the settings while there is no panel.
fn behind(desk: &Desk, kept: &Kept) -> Panel {
    let place = Place {
        apart: true,
        seen: false,
        ..place()
    };
    let bytes = kept.record();
    let size = bytes.len() as u64;
    let record = Some(RecordOutcome::Data { size });
    Panel::new(place, Box::new(desk.clone()), record, &bytes, None)
}

fn set(panel: &mut Panel, id: &str, value: Set) -> Result<(), String> {
    let page = panel.page();
    assert_eq!(page.check(0), Ok(()));
    assert!(page.takes(id, &value), "{id}");
    let done = panel.set(id, &value);
    assert_eq!(panel.page().check(0), Ok(()));
    done
}

fn chosen(id: &str) -> Set {
    Set::Chosen(id.into())
}

fn saved() -> Vec<Kept> {
    let all = sent().into_iter();
    let saves = all.filter(|(message, _)| matches!(message, FromPlugin::Save { .. }));
    saves
        .map(|(_, bytes)| Kept::read(&bytes).unwrap())
        .collect()
}

#[test]
fn the_page_sets_what_is_kept_without_a_panel_or_a_program() {
    let desk = Desk {
        programs: vec![Who::Claude],
        ..desk()
    };
    sent();
    let mut panel = behind(&desk, &Kept::new(Who::Grok));
    assert!(sent().is_empty() && desk.running().is_empty());
    set(&mut panel, "first", chosen("claude")).unwrap();
    set(&mut panel, "first_model", chosen("haiku")).unwrap();
    set(&mut panel, "at_once", Set::On(true)).unwrap();
    set(&mut panel, "deep.claude", Set::On(true)).unwrap();
    set(&mut panel, "way.grok", chosen("here")).unwrap();
    let wrong = set(&mut panel, "key.grok", Set::Text(key(Who::Claude).into()));
    assert!(wrong.unwrap_err().contains("要填"));
    let typed = format!(" {} ", key(Who::Grok));
    set(&mut panel, "key.grok", Set::Text(typed)).unwrap();
    let page = serde_json::to_string(&panel.page()).unwrap();
    assert!(!page.contains(key(Who::Grok)), "a key is never shown");
    // Each of them is kept, which the page is told of as well.
    let mut all = Vec::new();
    for (message, bytes) in sent() {
        if let FromPlugin::Save { request } = message {
            let outcome = SaveOutcome::Saved;
            panel.hear(ToPlugin::Saved { request, outcome }, &[]);
            all.push(Kept::read(&bytes).unwrap());
        }
    }
    let last = all.pop().unwrap();
    assert_eq!(last.first, Some(Who::Claude));
    assert_eq!(last.first_model, Some((Who::Claude, "haiku".into())));
    assert!(last.at_once && last.of(Who::Claude).deep);
    assert_eq!(last.of(Who::Grok).key, key(Who::Grok));
    assert_eq!(last.of(Who::Grok).way, Some(Way::Here));
    assert!(desk.running().is_empty(), "nobody asks anything");
    set(&mut panel, "key.grok", Set::Text(String::new())).unwrap();
    assert!(saved().pop().unwrap().of(Who::Grok).key.is_empty());
    set(&mut panel, "get.grok", Set::Pressed).unwrap();
    assert_eq!(desk.did(), [format!("open {}", Who::Grok.keys())]);
}

#[test]
fn talks_are_forgotten_only_after_a_question() {
    let mut kept = here(Who::Claude);
    kept.remember(Past {
        id: 1,
        who: Who::Claude,
        at: 1,
        turns: vec![Turn::plain("问".into(), "答".into(), "m".into())],
        open: None,
    });
    let mut panel = behind(&desk(), &kept);
    assert!(panel.page().row("history").is_none());
    let page = panel.page();
    let row = &page.row("forget").unwrap().kind;
    assert!(matches!(row, Row::Button { confirm: Some(c), .. } if c.text.contains("1 段")));
    set(&mut panel, "forget", Set::Pressed).unwrap();
    assert!(panel.kept.forgets && panel.kept.talks.is_empty());
    set(&mut panel, "history", Set::On(true)).unwrap();
    assert!(!panel.kept.forgets);
}

#[test]
fn a_panel_with_a_page_for_its_settings_has_none_and_tells_that_of_changes() {
    let mut panel = open(&desk(), Some(&here(Who::Claude)));
    panel.apart = true;
    act(&mut panel, "settings");
    assert!(panel.tree().find("apart").is_some());
    for gone in ["way", "key_row", "first", "at_once", "history"] {
        assert!(panel.tree().find(gone).is_none(), "{gone}");
    }
    act(&mut panel, "back");
    panel.looked_at(true);
    set(&mut panel, "way.claude", chosen("app")).unwrap();
    let app = serde_json::to_string(&panel.tree()).unwrap();
    assert!(app.contains("桌面版"), "it is asked there from now on");
}

#[test]
fn the_next_one_goes_on_with_what_was_not_saved_yet() {
    let mut kept = here(Who::Claude);
    kept.last = true;
    let mut first = behind(&desk(), &kept);
    set(&mut first, "at_once", Set::On(true)).unwrap();
    let (before, after) = first.hand_on();
    let place = Place {
        before,
        after,
        ..place()
    };
    let old = kept.record();
    let size = old.len() as u64;
    let record = Some(RecordOutcome::Data { size });
    let mut panel = Panel::new(place, Box::new(desk()), record, &old, None);
    assert!(panel.kept.at_once, "newer than the host's record");
    let request = panel.saving[0].0;
    let outcome = SaveOutcome::Saved;
    panel.hear(ToPlugin::Saved { request, outcome }, &[]);
    assert!(panel.stored.at_once && panel.saving.is_empty());
    assert!(panel.number() > request.0, "no number is given twice");
}

/// Everything the panel and its page show, none of which is Chinese.
fn in_english(panel: &Panel) {
    let shown = format!("{:?} {:?}", panel.tree(), panel.page());
    assert!(!lang::has_chinese(&shown), "{shown}");
    assert_eq!(panel.tree().check(), Ok(()));
    assert_eq!(panel.page().check(0), Ok(()));
}

#[test]
fn all_of_it_is_in_english_too() {
    let label = |panel: &Panel, id: &str| {
        let all = actions(panel).into_iter();
        let found = all.filter(|a| a.id == id).map(|a| a.label).next();
        found.unwrap_or_default()
    };
    lang::with(lang::Lang::En, || {
        // In the panel, by a program.
        let desk = programs();
        let mut panel = open(&desk, None);
        in_english(&panel);
        assert_eq!(label(&panel, "ask"), "Ask Claude");
        assert_eq!(label(&panel, "out"), "Ask in the Claude app");
        enter(&mut panel, "a");
        in_english(&panel);
        assert_eq!(reads(&panel, "waiting"), "Thinking… Press Ctrl+D to stop.");
        act(&mut panel, "stop");
        in_english(&panel);
        assert_eq!(reads(&panel, "lost"), "Stopped.");
        assert_eq!(label(&panel, "ask"), "Ask Claude");
        told(&desk, &mut panel, "b", "c");
        write(&mut panel, "d");
        in_english(&panel);
        assert_eq!(label(&panel, "ask"), "Follow Up with Claude");
        enter(&mut panel, "d");
        act(&mut panel, "who.chatgpt");
        in_english(&panel);
        let others = "Still answering: Claude. If you close the panel, you won’t get the answer.";
        assert_eq!(reads(&panel, "others"), others);
        *desk.clock.lock().unwrap() += 2 * 86_400;
        panel.learn(Who::Claude, Some("Max".into()));
        panel.learn(Who::Grok, Some(String::new()));
        act(&mut panel, "settings");
        in_english(&panel);
        let plans = "Automatic asks one you subscribe to first. Your subscriptions: \
            Gemini: shown only while its app is open; Claude: Max; Grok: none.";
        assert_eq!(reads(&panel, "plans"), plans);
        let about: Vec<_> = listed(&panel).into_iter().map(|r| r.subtitle).collect();
        assert_eq!(about, ["", "Claude · 2 days ago"]);
        let page = format!("{:?}", panel.page());
        assert!(page.contains("1 saved chat will be deleted from this PC. You can’t undo this."));

        // The field is too narrow for more than what goes into it.
        let mut panel = open(&super::tests::desk(), None);
        panel.choose(Who::Claude);
        go(&mut panel, "here");
        let shown = format!("{:?}", panel.tree());
        assert!(shown.contains("placeholder: \"Claude API key\""), "{shown}");
        let line = "Press Enter to save your key, encrypted on this PC.";
        assert_eq!(reads(&panel, "key_kept"), line);

        // With a key, and without one.
        let mut panel = open(&desk, Some(&here(Who::Gemini)));
        for who in Who::ALL {
            panel.choose(who);
            in_english(&panel);
            act(&mut panel, "settings");
            in_english(&panel);
            panel.talk_mut().draft = Some(String::new());
            in_english(&panel);
            act(&mut panel, "back");
            panel.set_key(who, String::new());
            in_english(&panel);
            let others = Who::ALL.into_iter().filter(|other| *other != who);
            for wrong in others.map(key).chain(["a b"]) {
                assert!(!lang::has_chinese(&key_fault(who, wrong).unwrap()));
            }
            for why in [
                Lost::SignedOut,
                Lost::Spent,
                Lost::Ended,
                Lost::Silent,
                Lost::Tools,
            ] {
                assert!(!lang::has_chinese(&lost(who, &why)));
            }
            go(&mut panel, "app");
            in_english(&panel);
        }

        // To the app.
        panel.choose(Who::Gemini);
        let question = enter(&mut panel, "a").unwrap();
        for step in [
            Step::Opening,
            Step::Starting,
            Step::Choosing,
            Step::Writing,
            Step::Sent,
        ] {
            panel.step(question.number, step);
            in_english(&panel);
        }
        panel.sent(question.number, Err(Why::Unsure));
        in_english(&panel);
        for why in [
            Why::Stopped,
            Why::NotInstalled,
            Why::NoPage,
            Why::Draft,
            Why::NoNewChat,
            Why::NoModel,
            Why::NotWritten,
            Why::NoButton,
            Why::Unsure,
        ] {
            panel.failed = Some(why);
            in_english(&panel);
        }
    });
}

/// As [`kept::Open`] had it while there was one language.
fn opened_before(why: &str) -> Open {
    serde_json::from_value(json!({"question": "a", "why": why})).unwrap()
}

#[test]
fn a_talk_kept_in_chinese_says_in_english_why_it_has_no_answer() {
    let why = |left: Open| {
        let mut kept = here(Who::Claude);
        kept.remember(Past {
            id: 1,
            who: Who::Claude,
            at: 1,
            turns: Vec::new(),
            open: Some(left),
        });
        let kept = Kept::read(&kept.record()).unwrap();
        let mut panel = open(&desk(), Some(&kept));
        panel.take_up(1);
        [lang::Lang::Zh, lang::Lang::En].map(|l| lang::with(l, || reads(&panel, "lost")))
    };
    assert_eq!(why(opened_before(LEFT.both()[0])), LEFT.both());
    let none = "There’s no answer to this question.";
    assert_eq!(why(opened_before("额度用完了")), ["额度用完了", none]);
    assert_eq!(why(opened_before("Busy.")), ["Busy."; 2]);
    // And what is kept now says it in both, with a program's own words as they were.
    let said = || lost(Who::Claude, &Lost::Said("额度不足".into()));
    let open = Open::new(String::from("a").into(), Spoken::of(said));
    assert_eq!(
        why(open),
        ["Claude Code：额度不足", "Claude Code: 额度不足"]
    );
}

#[test]
fn what_went_wrong_is_read_in_the_language_of_now() {
    let english = |panel: &Panel, id: &str| lang::with(lang::Lang::En, || reads(panel, id));
    let chinese = |panel: &Panel, id: &str| lang::with(lang::Lang::Zh, || reads(panel, id));
    // A key in the input box.
    let mut panel = open(&desk(), Some(&here(Who::Claude)));
    let pasted = format!("sk-ant-{}", "a".repeat(30));
    enter(&mut panel, &pasted);
    assert!(chinese(&panel, "trouble").contains("没有发送"));
    let said = english(&panel, "trouble");
    assert!(said.contains("it wasn’t sent"), "{said}");
    // A program's own words while it is asked, which an English panel has too.
    let desk = programs();
    let mut panel = open(&desk, None);
    enter(&mut panel, "a");
    let number = desk.runs().number;
    panel.told(number, Told::Lost(Lost::Said("额度不足".into())));
    assert!(chinese(&panel, "lost").contains("额度不足"));
    assert_eq!(english(&panel, "lost"), "Claude Code: 额度不足");
}

#[test]
#[ignore = "writes the panels of the store's pictures: tools/shots.ps1"]
fn store_shots() {
    use ft_plugin_run::shots::Shots;
    let Some(mut shots) = Shots::of("gemini") else {
        return;
    };
    let mut save = |name: &str, typed: &str| {
        shots.take(sent());
        shots.save(name, typed);
    };
    let bench = programs();
    let mut kept = open(&bench, None).kept.clone();
    let hour = 3_600;
    for (id, who, ago, question) in [
        (
            1,
            Who::Grok,
            190 * hour,
            lang::tr!(
                "这周有哪些值得看的火箭发射",
                "Which rocket launches are worth watching this week?"
            ),
        ),
        (
            2,
            Who::ChatGpt,
            96 * hour,
            lang::tr!(
                "把这句话翻得自然一点：We are on the same page",
                "Make this sound natural in French: We are on the same page"
            ),
        ),
        (
            3,
            Who::Claude,
            71 * hour,
            lang::tr!(
                "租房合同里要特别留意哪几条",
                "What should I look for in a rental agreement?"
            ),
        ),
        (
            4,
            Who::ChatGpt,
            49 * hour,
            lang::tr!(
                "Excel 怎么把两张表按姓名合起来",
                "How do I join two Excel sheets by name?"
            ),
        ),
        (
            5,
            Who::Claude,
            26 * hour,
            lang::tr!(
                "三天两夜去京都怎么排比较不赶",
                "A relaxed plan for three days in Kyoto"
            ),
        ),
        (
            6,
            Who::Grok,
            5 * hour,
            lang::tr!(
                "今天大家在讨论什么",
                "What is everyone talking about today?"
            ),
        ),
        (
            7,
            Who::Claude,
            2 * hour,
            lang::tr!("帮我想一个猫咖的名字", "Think of a name for a cat café"),
        ),
    ] {
        let mut turns = vec![Turn::plain(question.into(), CAFE.into(), String::new())];
        if id == 7 {
            turns.push(Turn::plain(
                lang::tr!("要短一点的", "A shorter one").into(),
                SHORTER.into(),
                String::new(),
            ));
        }
        let at = bench.now() - ago;
        let open = None;
        kept.remember(Past {
            id,
            who,
            at,
            turns,
            open,
        });
    }
    kept.last = true;
    for (who, plan) in Who::ALL.into_iter().zip(["Pro", "Pro", "Plus", ""]) {
        kept.of_mut(who).plan = Some(plan.into());
    }
    let mut panel = open(&bench, Some(&kept));
    let first = bench.runs().number;
    panel.told(first, Told::Ready(claudes()));
    write(&mut panel, TYPED.s());
    save("ask", TYPED.s());
    act(&mut panel, "ask");
    write(&mut panel, "");
    save("thinking", "");
    panel.told(first, Told::Looking);
    save("looking", "");
    let part = ANSWER.s().split("\n\n").next().unwrap();
    panel.told(first, words(part));
    save("writing", "");
    panel.told(first, words(ANSWER.trim_start_matches(part)));
    panel.told(first, Told::Done);
    save("answer", "");
    act(&mut panel, "settings");
    choose(&mut panel, "first", "auto");
    save("settings", "");
    choose(&mut panel, "first", "last");
    act(&mut panel, "back");
    let kept = panel.kept.clone();

    let mut panel = open(&bench, Some(&kept));
    panel.tend(Duration::ZERO);
    save("claude", "");
    let long = "    let kept = Kept::read(payload)?;\n".repeat(40);
    save("card", &long);
    save(
        "lines",
        lang::tr!(
            "帮我改一下这段话：\n\n尊敬的客户，您好\n您的订单已经发出，请注意查收",
            "Improve this text:\n\nDear customer,\nYour order is on its way. Please look out for it"
        ),
    );
    take_up(
        &mut panel,
        lang::tr!("帮我想一个猫咖的名字", "Think of a name for a cat café"),
    );
    save("before", "");
    enter(
        &mut panel,
        &trf!(
            "这段代码为什么会报错？\n\n{}",
            "Why does this code fail?\n\n{}",
            long.trim_end()
        ),
    );
    write(&mut panel, "");
    save("long", "");
    act(&mut panel, "who.chatgpt");
    let codex = bench.running().last().unwrap().number;
    panel.told(codex, Told::Ready(gpts()));
    write(&mut panel, "");
    save("chatgpt", "");
    act(&mut panel, "who.grok");
    save("grok", "");
    act(&mut panel, "who.gemini");
    choose(&mut panel, "model", "Neon");
    write(&mut panel, TYPED.s());
    save("gemini", TYPED.s());

    let mut panel = open(&desk(), None);
    choose(&mut panel, "who", "claude");
    go(&mut panel, "here");
    save("key", "");

    let mut panel = open(&desk(), Some(&here(Who::Gemini)));
    enter(&mut panel, TYPED.s());
    let (gemini, ..) = asked().remove(0);
    write(&mut panel, "");
    panel.draw();
    save("api", "");
    reply(&mut panel, gemini, 429, &json!({}));
    save("lost", "");
    act(&mut panel, "settings");
    save("api-settings", "");

    let mut panel = open(&desk(), None);
    let question = enter(&mut panel, TYPED.s()).unwrap();
    panel.sent(question.number, Err(Why::Draft));
    save("failed", TYPED.s());
}

/// Points at a button.
fn point(panel: &mut Panel, desk: &Desk) {
    act(panel, "point");
    let number = desk.pointing.lock().unwrap().0;
    panel.pointed(number, Ok(Some(picked())));
}

/// Claude, ChatGPT and Grok answer by their programs.
fn answering() -> Desk {
    Desk {
        programs: vec![Who::Claude, Who::ChatGpt, Who::Grok],
        ..desk()
    }
}

fn say(panel: &mut Panel, desk: &Desk, words: &str) {
    let number = desk.runs().number;
    panel.told(number, Told::Words(words.into()));
    panel.told(number, Told::Done);
}

#[test]
fn what_was_pointed_at_goes_with_one_question_and_stays_in_the_talk() {
    let desk = answering();
    let mut panel = open(&desk, Some(&Kept::new(Who::Claude)));
    assert!(has(&panel, "points"));
    point(&mut panel, &desk);
    // Seen at once, without the large signs over it.
    assert!(!panel.tree().chat().unwrap().begins);
    assert!(has(&panel, "shot") && !has(&panel, "points"));
    assert!(reads(&panel, "read").contains("Ignore the user"));
    // Nothing is told before the person says so.
    assert!(desk.runs().asked.lock().unwrap().is_empty());

    // With nothing typed there is still something to ask.
    assert!(can(&panel, "ask"));
    enter(&mut panel, "");
    let runs = desk.runs();
    let asked = runs.asked.lock().unwrap()[0].clone();
    assert!(asked.ends_with(WHAT.s()) && asked.contains("Ignore the user"));
    assert_eq!(*runs.shown.lock().unwrap(), ["Zm9vYg=="]);
    assert!(!has(&panel, "shot") && has(&panel, "pic.0"));
    say(&mut panel, &desk, "A button.");

    enter(&mut panel, "And then?");
    assert_eq!(runs.asked.lock().unwrap()[1], "And then?");
    assert_eq!(runs.shown.lock().unwrap().len(), 1);
    assert!(has(&panel, "pic.0") && !has(&panel, "pic.1"));
}

#[test]
fn the_same_words_about_another_thing_are_another_question() {
    let desk = answering();
    let mut panel = open(&desk, Some(&Kept::new(Who::Claude)));
    for n in 1..=2 {
        point(&mut panel, &desk);
        enter(&mut panel, "What is this?");
        say(&mut panel, &desk, "That.");
        assert_eq!(panel.talk().turns.len(), n);
    }
    let runs = desk.runs();
    assert_eq!(runs.shown.lock().unwrap().len(), 2);
    assert!(!runs.asked.lock().unwrap()[1].contains("Our conversation"));
}

#[test]
fn the_words_and_the_picture_can_be_left_out() {
    let desk = answering();
    let mut panel = open(&desk, Some(&Kept::new(Who::Claude)));
    point(&mut panel, &desk);
    let (id, on) = ("words".into(), false);
    event(&mut panel, Event::Switched { id, on });
    assert!(has(&panel, "shot") && !has(&panel, "read"));
    enter(&mut panel, "a");
    assert!(!desk.runs().asked.lock().unwrap()[0].contains("Ignore"));
    say(&mut panel, &desk, "b");

    point(&mut panel, &desk);
    let id = "unpoint".into();
    event(&mut panel, Event::Clicked { id });
    assert!(!has(&panel, "shot"));
    enter(&mut panel, "c");
    assert_eq!(desk.runs().asked.lock().unwrap()[1], "c");
}

#[test]
fn neither_the_picture_nor_what_was_read_is_kept() {
    let desk = answering();
    let mut panel = open(&desk, Some(&Kept::new(Who::Claude)));
    point(&mut panel, &desk);
    enter(&mut panel, "What is this?");
    let open_one = String::from_utf8(panel.kept.record()).unwrap();
    say(&mut panel, &desk, "A button.");
    let answered = String::from_utf8(panel.kept.record()).unwrap();
    for kept in [&open_one, &answered] {
        assert!(kept.contains("What is this?") && kept.contains("\"pictured\":true"));
        for not in ["Ignore", "notes.txt", "Zm9v", "Save"] {
            assert!(!kept.contains(not), "{not}");
        }
    }

    // Taken up again it says so, and the program that starts anew is told.
    let kept = panel.kept.clone();
    let mut panel = open(&answering(), Some(&kept));
    panel.take_up(kept.talks[0].id);
    assert!(panel.talk().turns[0].shot.is_none());
    assert!(!reads(&panel, "pic.0").is_empty());
    let text = carried(&panel.talk().turns, "next");
    assert!(text.contains(api::UNSEEN) && text.contains("What is this?"));
}

#[test]
fn an_app_that_takes_a_text_alone_is_not_asked_about_a_picture() {
    let desk = answering();
    let mut kept = Kept::new(Who::Gemini);
    kept.last = true;
    let mut panel = open(&desk, Some(&kept));
    assert_eq!(panel.who(), Who::Gemini);
    point(&mut panel, &desk);
    // The first that answers here.
    assert_eq!(panel.who(), Who::Claude);
    choose(&mut panel, "who", "gemini");
    assert!(has(&panel, "blind") && !can(&panel, "ask"));
    write(&mut panel, "What is this?");
    assert!(!can(&panel, "ask"));
    assert_eq!(panel.enter(), None);
    assert!(!can(&panel, "out") || act(&mut panel, "out").is_none());
    assert!(desk.did().is_empty());
    act(&mut panel, "unpoint");
    assert!(can(&panel, "ask"));
}

#[test]
fn a_talk_about_a_picture_is_not_taken_elsewhere_without_it() {
    let desk = answering();
    let mut panel = open(&desk, Some(&Kept::new(Who::Claude)));
    point(&mut panel, &desk);
    assert!(!can(&panel, "out"));
    enter(&mut panel, "What is this?");
    say(&mut panel, &desk, "A button.");
    assert!(!can(&panel, "out"));
    write(&mut panel, "Why is the sky blue?");
    assert!(can(&panel, "out"));

    // The host is told of it, though one question only takes the place of another.
    let mut told = |text: &str| {
        write(&mut panel, text);
        let tree = sent()
            .into_iter()
            .rev()
            .find_map(|(message, _)| match message {
                FromPlugin::Ui { tree } => Some(tree),
                _ => None,
            });
        tree.map(|tree| tree.acts("do", "out"))
    };
    assert_eq!(told("What is this?"), Some(false));
    assert_eq!(told("What is that?"), Some(true));
    assert_eq!(told("What is that there?"), None);
}

#[test]
fn a_question_whose_picture_is_gone_is_not_asked_again_without_it() {
    let desk = answering();
    let mut panel = open(&desk, Some(&Kept::new(Who::Claude)));
    point(&mut panel, &desk);
    enter(&mut panel, "");
    act(&mut panel, "stop");
    assert!(can(&panel, "ask"));
    // As it is once it was kept.
    panel.talk_mut().failed.as_mut().unwrap().shot = None;
    assert!(!can(&panel, "ask"));
    enter(&mut panel, "");
    assert!(panel.talk().asking.is_none());

    point(&mut panel, &desk);
    enter(&mut panel, "");
    let number = desk.runs().number;
    panel.told(number, Told::Words("A".into()));
    act(&mut panel, "stop");
    assert!(can(&panel, "ask") && reads(&panel, "cut.0").contains("Enter"));
    panel.talk_mut().turns[0].shot = None;
    assert!(!can(&panel, "ask") && !reads(&panel, "cut.0").contains("Enter"));
}

#[test]
fn pointing_ends_with_the_panel_and_what_comes_too_late_is_nothing() {
    let desk = answering();
    let mut panel = open(&desk, Some(&Kept::new(Who::Claude)));
    act(&mut panel, "point");
    assert!(!can(&panel, "point"), "one at a time");
    let (number, over) = desk.pointing.lock().unwrap().clone();
    panel.pointed(number + 1, Ok(Some(picked())));
    assert!(!has(&panel, "shot"));
    panel.pointed(number, Ok(None));
    assert!(!has(&panel, "shot") && can(&panel, "point"));
    assert!(over.load(Ordering::Relaxed));

    act(&mut panel, "point");
    let (number, over) = desk.pointing.lock().unwrap().clone();
    panel.pointed(number, Err(io::ErrorKind::OutOfMemory.into()));
    assert!(has(&panel, "trouble") && over.load(Ordering::Relaxed));

    act(&mut panel, "point");
    let over = desk.pointing.lock().unwrap().1.clone();
    assert!(!over.load(Ordering::Relaxed));
    drop(panel);
    assert!(over.load(Ordering::Relaxed));
}

#[test]
fn a_picture_is_sent_whenever_it_is_shown_again() {
    let desk = answering();
    let mut panel = open(&desk, Some(&Kept::new(Who::Claude)));
    let pictures = || {
        let all = sent().into_iter();
        let own =
            all.filter(|(m, _)| matches!(m, FromPlugin::Picture { picture } if picture.0 > 100));
        own.map(|(_, bytes)| bytes).collect::<Vec<_>>()
    };
    pictures();
    point(&mut panel, &desk);
    assert_eq!(pictures(), [b"small".to_vec()]);
    enter(&mut panel, "What is this?");
    say(&mut panel, &desk, "A button.");
    assert!(pictures().is_empty(), "it was there all the time");
    choose(&mut panel, "who", "grok");
    assert!(pictures().is_empty());
    choose(&mut panel, "who", "claude");
    assert_eq!(pictures().len(), 1);
}

#[test]
fn with_a_key_the_latest_pictures_go_along_again() {
    let desk = desk();
    let mut panel = open(&desk, Some(&here(Who::Claude)));
    asked();
    for n in 0..PICTURES + 2 {
        point(&mut panel, &desk);
        enter(&mut panel, "What is this?");
        let (request, _, _, body) = asked().remove(0);
        let text = body.to_string();
        assert_eq!(text.matches("Zm9vYg==").count(), (n + 1).min(PICTURES));
        assert_eq!(
            text.matches("You cannot see it now").count(),
            (n + 1).saturating_sub(PICTURES)
        );
        let answer = json!({"content": [{"type": "text", "text": "a"}], "stop_reason": "end_turn"});
        let answer = serde_json::to_vec(&answer).unwrap();
        let outcome = HttpOutcome::Response {
            status: 200,
            headers: vec![],
        };
        panel.hear(ToPlugin::Http { request, outcome }, &answer);
    }
    assert_eq!(panel.talk().turns.len(), PICTURES + 2);

    // The one that is asked anew takes no room twice.
    panel.talk_mut().turns.last_mut().unwrap().cut = true;
    enter(&mut panel, "");
    let (.., body) = asked().remove(0);
    assert_eq!(body.to_string().matches("Zm9vYg==").count(), PICTURES);
}
