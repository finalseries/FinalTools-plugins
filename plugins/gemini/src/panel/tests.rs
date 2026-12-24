use std::sync::{Arc, Mutex};

use ft_plugin_guest::core::protocol::Header;
use ft_plugin_guest::{sent, Host};
use serde_json::json;

use super::*;

#[derive(Clone, Default)]
struct Desk {
    installed: bool,
    busy: bool,
    /// What was copied and opened, in order.
    did: Arc<Mutex<Vec<String>>>,
}

impl Desktop for Desk {
    fn installed(&self) -> bool {
        self.installed
    }

    fn copy(&self, text: &str) -> bool {
        if !self.busy {
            self.did.lock().unwrap().push(format!("copy {text}"));
        }
        !self.busy
    }

    fn browse(&self, url: &str) {
        self.did.lock().unwrap().push(format!("open {url}"));
    }
}

fn desk() -> Desk {
    Desk {
        installed: true,
        ..Desk::default()
    }
}

fn open(desk: &Desk, kept: Option<&Kept>) -> Panel {
    let bytes = kept
        .map(|k| serde_json::to_vec(k).unwrap())
        .unwrap_or_default();
    let record = if kept.is_some() {
        RecordOutcome::Data {
            size: bytes.len() as u64,
        }
    } else {
        RecordOutcome::Empty
    };
    let desk = Box::new(desk.clone());
    Panel::new(Host::default().remote(), desk, Some(record), &bytes)
}

fn api() -> Kept {
    Kept {
        v: VERSION,
        to: To::Api,
        key: "AIza-abcdefgh".into(),
        model: MODELS[0].id.into(),
    }
}

fn event(panel: &mut Panel, event: Event) -> Option<Question> {
    panel.hear(ToPlugin::Event { event }, &[])
}

fn enter(panel: &mut Panel, text: &str) -> Option<Question> {
    panel.hear(ToPlugin::Input { text: text.into() }, &[]);
    event(panel, Event::Entered { text: text.into() })
}

fn click(panel: &mut Panel, id: &str) -> Option<Question> {
    event(panel, Event::Clicked { id: id.into() })
}

/// The requests to Google since the last look, and their bodies.
fn asked() -> Vec<(RequestId, Vec<Header>, serde_json::Value)> {
    let http = |(message, body): (FromPlugin, Vec<u8>)| match message {
        FromPlugin::Http {
            request,
            url,
            headers,
            ..
        } => {
            assert_eq!(url, api::ENDPOINT);
            Some((request, headers, serde_json::from_slice(&body).unwrap()))
        }
        _ => None,
    };
    sent().into_iter().filter_map(http).collect()
}

fn reply(panel: &mut Panel, request: RequestId, text: &str) {
    let body = json!({"status": "completed", "steps": [{"type": "model_output", "content": [{"type": "text", "text": text}]}]});
    let outcome = HttpOutcome::Response {
        status: 200,
        headers: vec![],
    };
    panel.hear(
        ToPlugin::Http { request, outcome },
        body.to_string().as_bytes(),
    );
}

fn has(panel: &Panel, id: &str) -> bool {
    let tree = panel.tree();
    assert_eq!(tree.check(), Ok(()));
    tree.find(id).is_some()
}

fn closed() -> bool {
    sent().iter().any(|(m, _)| *m == FromPlugin::Close)
}

#[test]
fn enter_sends_to_the_app_and_the_panel_goes() {
    let mut panel = open(&desk(), None);
    assert_eq!(enter(&mut panel, "  "), None);
    let question = enter(&mut panel, " 天为什么蓝 ").unwrap();
    assert_eq!(question.text, "天为什么蓝");
    // Enter once more, while it is on its way.
    assert_eq!(enter(&mut panel, " 天为什么蓝 "), None);
    assert!(panel.step(question.number, Step::Writing));
    assert!(has(&panel, "stop"));
    assert!(panel.step(question.number, Step::Sent));
    assert!(!has(&panel, "stop"), "it is too late for that");
    assert!(!closed());
    panel.sent(question.number, Ok(()));
    assert!(closed());
}

#[test]
fn one_that_was_stopped_counts_no_more() {
    let mut panel = open(&desk(), None);
    let first = enter(&mut panel, "a").unwrap();
    click(&mut panel, "stop");
    assert!(!panel.step(first.number, Step::Writing));
    let second = click(&mut panel, "send").unwrap();
    panel.sent(first.number, Err(Why::Stopped));
    assert!(panel.step(second.number, Step::Opening));
    assert!(has(&panel, "busy") && !closed());
}

#[test]
fn every_failure_keeps_the_panel_and_offers_the_browser() {
    let desk = desk();
    for why in [
        Why::NoPage,
        Why::Draft,
        Why::NoNewChat,
        Why::NotWritten,
        Why::NoButton,
        Why::Unsure,
    ] {
        let mut panel = open(&desk, None);
        let question = enter(&mut panel, "a").unwrap();
        panel.sent(question.number, Err(why));
        assert!(has(&panel, "failed") && has(&panel, "web") && has(&panel, "send"));
        assert!(!closed() && desk.did.lock().unwrap().is_empty());
        click(&mut panel, "web");
        let did = std::mem::take(&mut *desk.did.lock().unwrap());
        assert_eq!(did, ["copy a".to_string(), format!("open {WEB}")]);
        assert!(closed());
    }
}

#[test]
fn without_the_app_enter_opens_the_browser() {
    let desk = Desk::default();
    let mut panel = open(&desk, None);
    assert_eq!(enter(&mut panel, "a b"), None);
    assert_eq!(
        *desk.did.lock().unwrap(),
        ["copy a b".to_string(), format!("open {WEB}")]
    );
    assert!(closed());

    let busy = Desk { busy: true, ..desk };
    let mut panel = open(&busy, None);
    enter(&mut panel, "a");
    assert!(has(&panel, "trouble") && !closed());
}

#[test]
fn a_key_is_checked_kept_and_not_shown() {
    let mut panel = open(&desk(), None);
    let to = |option: &str| Event::Chosen {
        id: "to".into(),
        option: option.into(),
    };
    event(&mut panel, to("api"));
    let before = panel.saving.unwrap();
    enter(&mut panel, "a");
    assert!(asked().is_empty() && has(&panel, "trouble"));
    let key = |value: &str| Event::Submitted {
        id: "key".into(),
        value: value.into(),
    };
    for bad in ["sk-abcdefgh", "a b c d e f", "短"] {
        event(&mut panel, key(bad));
        assert!(has(&panel, "trouble") && has(&panel, "key"), "{bad}");
    }
    event(&mut panel, key(" AIza-abcdefgh "));
    assert!(!has(&panel, "key") && !has(&panel, "trouble"));
    assert!(!format!("{:?}", panel.tree()).contains("AIza"));
    // None waits for the answer to the one before: the panel may be closed by then.
    let saves = |sent: Vec<(FromPlugin, Vec<u8>)>| -> Vec<(RequestId, Kept)> {
        let save = |(m, body): (FromPlugin, Vec<u8>)| match m {
            FromPlugin::Save { request } => Some((request, serde_json::from_slice(&body).unwrap())),
            _ => None,
        };
        sent.into_iter().filter_map(save).collect()
    };
    let with = saves(sent()).pop().unwrap();
    assert_eq!(with.1, api());
    let answer = |panel: &mut Panel, request, outcome| {
        panel.hear(ToPlugin::Saved { request, outcome }, &[]);
        let all = sent();
        let note = |(m, _): &&(FromPlugin, Vec<u8>)| matches!(m, FromPlugin::Notify { .. });
        all.iter().filter(note).count()
    };
    // The first failed, but the key was kept after it, and can be taken away again.
    assert_eq!(answer(&mut panel, before, SaveOutcome::Failed), 0);
    assert_eq!(answer(&mut panel, with.0, SaveOutcome::Saved), 0);
    click(&mut panel, "change_key");
    click(&mut panel, "forget_key");
    let gone = saves(sent()).pop().unwrap();
    assert_eq!(gone.1.key, "");
    // Once the last one failed the person is told, and nothing is saved after it.
    assert_eq!(answer(&mut panel, gone.0, SaveOutcome::Failed), 1);
    event(&mut panel, key("AIza-abcdefgh"));
    click(&mut panel, "forget_key");
    assert!(saves(sent()).is_empty());
}

#[test]
fn a_question_is_answered_and_gone_on_with() {
    let mut panel = open(&desk(), Some(&api()));
    enter(&mut panel, "天为什么蓝");
    let (request, headers, body) = asked().remove(0);
    assert!(headers.iter().any(|h| h.value == "AIza-abcdefgh"));
    assert_eq!(body["input"].as_array().unwrap().len(), 1);
    enter(&mut panel, "天为什么蓝");
    assert!(asked().is_empty(), "it is asked already");
    reply(&mut panel, request, "**散射**");
    assert!(has(&panel, "a.0"));
    enter(&mut panel, "天为什么蓝");
    assert!(asked().is_empty() && has(&panel, "trouble"));
    enter(&mut panel, "晚霞呢");
    let (request, _, body) = asked().remove(0);
    assert_eq!(body["input"].as_array().unwrap().len(), 3);
    reply(&mut panel, request, "也是");
    let tree = format!("{:?}", panel.tree());
    assert!(
        tree.find("晚霞呢") < tree.find("天为什么蓝"),
        "the newest first"
    );
    click(&mut panel, "new");
    enter(&mut panel, "天为什么蓝");
    assert_eq!(asked()[0].2["input"].as_array().unwrap().len(), 1);
}

#[test]
fn an_answer_that_is_not_waited_for_is_passed_over() {
    let mut panel = open(&desk(), Some(&api()));
    enter(&mut panel, "a");
    let (request, ..) = asked().remove(0);
    click(&mut panel, "stop");
    reply(&mut panel, request, "late");
    assert!(panel.turns.is_empty() && !has(&panel, "busy"));
    enter(&mut panel, "a");
    let (request, ..) = asked().remove(0);
    let outcome = HttpOutcome::Unreachable;
    panel.hear(ToPlugin::Http { request, outcome }, &[]);
    assert!(has(&panel, "trouble") && has(&panel, "ask"));
}

#[test]
fn a_long_talk_still_fits_the_panel() {
    let mut panel = open(&desk(), Some(&api()));
    for i in 0..12 {
        enter(&mut panel, &format!("{i}{}", "问".repeat(5_000)));
        let (request, ..) = asked().remove(0);
        reply(&mut panel, request, &"- 一\n\n".repeat(3_000));
        assert!(has(&panel, &format!("a.{i}")));
    }
    assert!(has(&panel, "older"));
}

#[test]
fn a_record_that_is_not_understood_is_not_written_over() {
    let newer = Kept {
        v: VERSION + 1,
        ..api()
    };
    let mut panel = open(&desk(), Some(&newer));
    event(
        &mut panel,
        Event::Chosen {
            id: "to".into(),
            option: "api".into(),
        },
    );
    let saved = sent()
        .iter()
        .any(|(m, _)| matches!(m, FromPlugin::Save { .. }));
    assert!(!saved && has(&panel, "key"));
}

#[test]
fn what_was_chosen_is_there_the_next_time() {
    let kept = Kept {
        model: MODELS[1].id.into(),
        ..api()
    };
    let panel = open(&desk(), Some(&kept));
    assert_eq!(panel.kept, kept);
    let gone = Kept {
        model: "gone".into(),
        ..api()
    };
    assert_eq!(open(&desk(), Some(&gone)).kept.model, MODELS[0].id);
}

#[test]
#[ignore = "writes the panels of the store's pictures: tools/shots.ps1"]
fn store_shots() {
    use ft_plugin_run::shots::Shots;
    let Some(mut shots) = Shots::of("gemini") else {
        return;
    };
    let typed = "天空为什么是蓝的";
    let mut panel = open(&desk(), None);
    panel.hear(ToPlugin::Input { text: typed.into() }, &[]);
    shots.take(sent());
    shots.save("app", typed);

    let mut panel = open(&desk(), Some(&api()));
    enter(&mut panel, typed);
    let (request, ..) = asked().remove(0);
    let answer = "因为空气会把阳光**散射**开，而蓝光散射得比红光多得多。\n\n\
        - 阳光里各种颜色都有\n- 波长越短，越容易被空气分子散射\n- 所以从四面八方进到眼睛里的，多半是蓝光\n\n\
        傍晚阳光穿过的空气更厚，蓝光在路上就散掉了，剩下的偏红，就是晚霞。";
    reply(&mut panel, request, answer);
    let next = "那为什么不是紫色";
    panel.hear(ToPlugin::Input { text: next.into() }, &[]);
    shots.take(sent());
    shots.save("answer", next);
}
