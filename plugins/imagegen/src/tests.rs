//! The plug-in run natively: messages in, what it sends looked at. Every tree goes through the host's own check.

use std::collections::HashMap;

use ft_plugin_guest::core::protocol::{Header, MAX_RECORD};
use ft_plugin_guest::core::ui::DroppedFile;
use ft_plugin_guest::{deliver, sent};

use super::*;
use crate::picture::tests::{jpg, png};

const KEY: &str = "sk-test-0123456789";
const GEMINI_KEY: &str = "AIza-test-0123456789";

type Sent = Vec<(FromPlugin, Vec<u8>)>;

#[test]
fn short_matches_cutting_the_finished_line() {
    let cap = 2 * MAX_PROMPT;
    for input in [
        "",
        "\0\t\u{85}\u{3000}",
        " \u{2003}雪\0🌅\n山\u{a0} ",
        "a\u{7f}\u{9f}b\u{301}c",
        &"画🌅\t e\u{301}\u{3000}".repeat(100),
        &format!("{} \t\u{3000}", "画".repeat(40)),
        &format!("{} \t\u{3000}月", "画".repeat(40)),
        &format!("{}日月", " ".repeat(cap - 1)),
        &format!("日{}月", "\0".repeat(cap - 1)),
        &format!("日{}月", "\u{3000}".repeat(cap - 2)),
    ] {
        let line = one_line(input);
        for limit in [0, 1, 2, 3, 4, 24, 40, 120, 160, 400] {
            let expected = match line.char_indices().nth(limit) {
                Some((end, _)) => format!("{}…", &line[..end]),
                None => line.clone(),
            };
            assert_eq!(short(input, limit), expected, "limit {limit}");
        }
    }
}

/// Hands the plug-in a message and checks what it sends as the host does.
fn tell(p: &mut ImageGen, message: ToPlugin, payload: &[u8]) -> Sent {
    deliver(p, message, payload);
    let out = sent();
    assert!(out.len() <= 64, "{} frames", out.len());
    for (m, payload) in &out {
        assert_eq!(m.check(payload.len()), Ok(()), "{m:?}");
    }
    out
}

fn event(p: &mut ImageGen, event: Event) -> Sent {
    tell(p, ToPlugin::Event { event }, &[])
}

/// Presses the button `what`, whatever its id says it is about besides.
fn click(p: &mut ImageGen, what: &str) -> Sent {
    let id = id_of(p, what).unwrap_or_else(|| what.into());
    event(p, Event::Clicked { id })
}

/// The id of the first button on the panel that does `what`.
fn id_of(p: &ImageGen, what: &str) -> Option<String> {
    fn find(n: &Node, what: &str) -> Option<String> {
        match &n.kind {
            Kind::Row { children } | Kind::Column { children } => {
                children.iter().find_map(|c| find(c, what))
            }
            Kind::Button { .. } if parts(&n.id).0 == what => Some(n.id.clone()),
            _ => None,
        }
    }
    find(&p.tree().root, what)
}

fn change(p: &mut ImageGen, id: &str, value: &str) -> Sent {
    event(
        p,
        Event::Changed {
            id: id.into(),
            value: value.into(),
        },
    )
}

/// Chooses one of a few, as the panel offers them.
fn pick(p: &mut ImageGen, id: &str, option: &str) -> Sent {
    assert!(p.tree().offers(id, option), "{option} of {id}");
    event(
        p,
        Event::Chosen {
            id: id.into(),
            option: option.into(),
        },
    )
}

/// Presses 生成 so many times; the pictures asked for, in that order. The gallery has them the other way round.
fn presses(p: &mut ImageGen, times: usize) -> Vec<Asked> {
    (0..times)
        .flat_map(|_| asked(&click(p, "generate")))
        .collect()
}

fn gallery(p: &ImageGen) -> (Vec<Tile>, String) {
    match p.tree().find("gallery").map(|n| n.kind.clone()) {
        Some(Kind::Gallery { tiles, chosen, .. }) => (tiles, chosen),
        _ => (vec![], String::new()),
    }
}

fn tiles(p: &ImageGen) -> Vec<Tile> {
    gallery(p).0
}

fn states(p: &ImageGen) -> Vec<TileState> {
    tiles(p).iter().map(|t| t.state).collect()
}

/// Shows the tile at `at` large.
fn look(p: &mut ImageGen, at: usize) -> Sent {
    let tile = tiles(p)[at].id.clone();
    event(
        p,
        Event::TileClicked {
            id: "gallery".into(),
            tile,
        },
    )
}

/// The words of a text on the panel.
fn words(p: &ImageGen, id: &str) -> String {
    match p.tree().find(id).map(|n| n.kind.clone()) {
        Some(Kind::Text { text, .. }) => text,
        _ => String::new(),
    }
}

/// What is said of the picture shown.
fn about(p: &ImageGen) -> String {
    words(p, "about")
}

/// What can be done with it: each button's id and label.
fn actions(p: &ImageGen) -> Vec<(String, String)> {
    let Some(Kind::Row { children }) = p.tree().find("shown_actions").map(|n| n.kind.clone())
    else {
        return vec![];
    };
    children
        .into_iter()
        .filter_map(|n| match n.kind {
            Kind::Button { label, .. } => Some((n.id, label)),
            _ => None,
        })
        .collect()
}

/// Those ids without the picture's own, which is the one shown.
fn action_ids(p: &ImageGen) -> Vec<String> {
    let shown = format!("-{}", p.shown.unwrap());
    let own = |id: String| id.strip_suffix(&shown).unwrap().to_string();
    actions(p).into_iter().map(|(id, _)| own(id)).collect()
}

/// Presses a button of the picture shown.
fn act(p: &mut ImageGen, button: &str) -> Sent {
    let there = action_ids(p);
    assert!(there.iter().any(|b| b == button), "{button} in {there:?}");
    let id = format!("{button}-{}", p.shown.unwrap());
    event(p, Event::Clicked { id })
}

/// Presses the first button that makes the picture shown again.
fn retry(p: &mut ImageGen) -> Sent {
    let first = action_ids(p)[0].clone();
    assert!(first.starts_with("retry-"), "{first}");
    act(p, &first)
}

fn press(p: &mut ImageGen, list: &str, at: usize, button: &str) -> Sent {
    let row = rows(p, list)[at].clone();
    assert!(
        row.buttons.iter().any(|b| b.id == button),
        "{button} on {row:?}"
    );
    event(
        p,
        Event::RowButton {
            list: list.into(),
            row: row.id,
            button: button.into(),
        },
    )
}

fn rows(p: &ImageGen, list: &str) -> Vec<ListRow> {
    match p.tree().find(list).map(|n| n.kind.clone()) {
        Some(Kind::List { rows }) => rows,
        _ => vec![],
    }
}

fn open(record: RecordOutcome, payload: &[u8]) -> (ImageGen, Sent) {
    let mut p = ImageGen::default();
    let out = tell(
        &mut p,
        ToPlugin::Open {
            api: 1,
            record: Some(record),
            app: None,
            account: None,
        },
        payload,
    );
    if Record::decode(payload).is_none() {
        p.lane = Lane::Key;
    }
    (p, out)
}

/// Opened for the first time and paying with a key, unless the record says otherwise; the key and a prompt typed.
fn ready() -> ImageGen {
    let (mut p, _) = open(RecordOutcome::Empty, &[]);
    change(&mut p, "key", KEY);
    change(&mut p, "prompt", "一只猫");
    p
}

struct Asked {
    request: RequestId,
    url: String,
    headers: Vec<Header>,
    wait: Option<u32>,
    after: Option<u32>,
    body: serde_json::Value,
}

fn asked(out: &Sent) -> Vec<Asked> {
    out.iter()
        .filter_map(|(m, body)| match m {
            FromPlugin::Http {
                request,
                url,
                headers,
                wait,
                after,
                ..
            } if url.contains("/images/") || url.ends_with("/interactions") => Some(Asked {
                request: *request,
                url: url.clone(),
                headers: headers.clone(),
                wait: *wait,
                after: *after,
                body: serde_json::from_slice(body).unwrap(),
            }),
            _ => None,
        })
        .collect()
}

fn written(out: &Sent) -> Option<(RequestId, String, Vec<u8>)> {
    out.iter().find_map(|(m, bytes)| {
        if let FromPlugin::Write { request, name, .. } = m {
            Some((*request, name.clone(), bytes.clone()))
        } else {
            None
        }
    })
}

fn notices(out: &Sent) -> Vec<String> {
    out.iter()
        .filter_map(|(m, _)| {
            if let FromPlugin::Notify { text, .. } = m {
                Some(text.clone())
            } else {
                None
            }
        })
        .collect()
}

fn record_in(out: &Sent) -> Option<(RequestId, Vec<u8>)> {
    out.iter().find_map(|(m, bytes)| {
        if let FromPlugin::Save { request } = m {
            Some((*request, bytes.clone()))
        } else {
            None
        }
    })
}

fn answer(
    p: &mut ImageGen,
    request: RequestId,
    status: u16,
    headers: Vec<Header>,
    body: &[u8],
) -> Sent {
    tell(
        p,
        ToPlugin::Http {
            request,
            outcome: HttpOutcome::Response { status, headers },
        },
        body,
    )
}

fn picture_answer(picture: &[u8]) -> Vec<u8> {
    let mut b64 = String::new();
    base64::encode_into(picture, &mut b64);
    format!("{{\"created\":1797897600,\"data\":[{{\"b64_json\":\"{b64}\"}}]}}").into_bytes()
}

/// Answers a request with a picture and the write with a file; what was written.
fn make(p: &mut ImageGen, request: RequestId, picture: &[u8], file: u32) -> Vec<u8> {
    let out = answer(p, request, 200, vec![], &picture_answer(picture));
    let (write, name, bytes) = written(&out).expect("saved at once");
    tell(
        p,
        ToPlugin::Written {
            request: write,
            outcome: WriteOutcome::Written {
                file: FileId(file),
                name,
            },
        },
        &[],
    );
    bytes
}

fn drop_file(p: &mut ImageGen, file: u32, name: &str, bytes: &[u8]) {
    let out = event(
        p,
        Event::Dropped {
            id: "drop".into(),
            files: vec![DroppedFile {
                file: FileId(file),
                name: name.into(),
                size: bytes.len() as u64,
                path: None,
            }],
        },
    );
    let request = out
        .iter()
        .find_map(|(m, _)| {
            if let FromPlugin::Read { request, .. } = m {
                Some(*request)
            } else {
                None
            }
        })
        .expect("read");
    tell(
        p,
        ToPlugin::File {
            request,
            outcome: FileOutcome::Data {
                size: bytes.len() as u64,
            },
        },
        bytes,
    );
}

#[test]
fn an_older_host_is_told_of_and_asked_for_nothing() {
    let mut p = ImageGen::default();
    let out = tell(
        &mut p,
        ToPlugin::Open {
            api: 1,
            record: None,
            app: None,
            account: None,
        },
        &[],
    );
    assert_eq!(out.len(), 1);
    let Kind::Text { text, .. } = &p.tree().find("status").unwrap().kind.clone() else {
        panic!()
    };
    assert!(text.contains("更新"), "{text}");
    for e in [
        Event::Submitted {
            id: "prompt".into(),
            value: "x".into(),
        },
        Event::Submitted {
            id: "key".into(),
            value: KEY.into(),
        },
        Event::Clicked {
            id: "generate".into(),
        },
    ] {
        assert!(
            matches!(event(&mut p, e)[..], [(FromPlugin::Ui { .. }, _)]),
            "neither a request nor a save, which would stop the plug-in there"
        );
    }
}

#[test]
fn each_press_is_a_picture_and_one_failure_leaves_the_others_alone() {
    let mut p = ready();
    assert_eq!(presses(&mut p, 1).len(), 1, "a press is a picture");
    let mut p = ready();
    let all = presses(&mut p, 4);
    assert_eq!((all.len(), p.active()), (4, 4), "and needs no waiting");
    for a in &all {
        assert_eq!(a.url, "https://api.openai.com/v1/images/generations");
        assert_eq!((a.wait, a.after), (Some(300), None));
        assert!(a
            .headers
            .iter()
            .any(|h| h.name == "Authorization" && h.value == format!("Bearer {KEY}")));
        assert_eq!(a.body["prompt"], "一只猫");
        assert!(a.body.get("n").is_none(), "one picture a request");
    }
    answer(
        &mut p,
        all[1].request,
        400,
        vec![],
        br#"{"error":{"code":"moderation_blocked","message":"no"}}"#,
    );
    let bytes = make(&mut p, all[2].request, &png(1024, 1024), 5);
    assert_eq!(p.active(), 2);
    use TileState::{Busy, Failed, Ready};
    assert_eq!(
        states(&p),
        [Busy, Ready, Failed, Busy],
        "the last press first, and each stays in its place"
    );
    assert!(words(&p, "failures").contains("没画成：被 OpenAI 的内容审查拦下"));
    assert!(id_of(&p, "retry_all").is_none());

    // The first one that came is shown.
    let (made, chosen) = gallery(&p);
    assert_eq!((&made[1].id, made[1].label.as_str()), (&chosen, "一只猫"));
    assert!(p.tree().find("shown").is_some());
    let said = about(&p);
    assert!(
        said.contains("GPT 快速")
            && said.contains("gpt-image-2.6-flare_1x1_20261222_一只猫.png")
            && said.contains("12/22 00:00 UTC"),
        "{said}"
    );
    let origin = picture::origin(&bytes).unwrap();
    assert_eq!(
        (
            origin.prompt.as_str(),
            origin.model.as_str(),
            origin.created
        ),
        ("一只猫", MODELS[0].0, Some(1_797_897_600))
    );
    let out = act(&mut p, "reveal");
    assert!(out
        .iter()
        .any(|(m, _)| *m == FromPlugin::Reveal { file: FileId(5) }));
    look(&mut p, 2);
    assert!(about(&p).starts_with("没画成"), "{}", about(&p));
    assert_eq!(
        action_ids(&p),
        ["remove"],
        "the same prompt would be blocked again"
    );
    assert!(words(&p, "failures").is_empty(), "said once");
    // One more while others are on their way takes nothing's place; a new start takes that of what failed.
    let more = presses(&mut p, 1);
    assert_eq!(states(&p), [Busy, Busy, Ready, Failed, Busy]);
    for a in [&all[0], &all[3], &more[0]] {
        make(&mut p, a.request, &png(8, 8), 6);
    }
    presses(&mut p, 1);
    assert_eq!(states(&p), [Busy, Ready, Ready, Ready, Ready]);
}

#[test]
fn no_more_than_eight_are_made_at_once() {
    let mut p = ready();
    let first = presses(&mut p, 8);
    assert_eq!(first.len(), MAX_AT_ONCE);
    let out = click(&mut p, "generate");
    assert!(asked(&out).is_empty() && notices(&out)[0].contains("8 张"));
    make(&mut p, first[0].request, &png(16, 16), 1);
    assert_eq!(
        asked(&click(&mut p, "generate")).len(),
        1,
        "one place came free, and one is asked for"
    );
}

#[test]
fn what_is_missing_is_said_and_nothing_is_sent() {
    let (mut p, _) = open(RecordOutcome::Empty, &[]);
    let out = click(&mut p, "generate");
    assert!(asked(&out).is_empty() && notices(&out)[0].contains("想画什么"));
    assert!(
        words(&p, "status").contains("计费"),
        "nothing written yet is not complained about"
    );
    change(&mut p, "prompt", "x");
    assert!(notices(&click(&mut p, "generate"))[0].contains("密钥"));
    assert!(
        words(&p, "status").contains("密钥"),
        "said before the press"
    );
    change(&mut p, "key", "sk with space");
    assert!(notices(&event(
        &mut p,
        Event::Submitted {
            id: "key".into(),
            value: "sk with space".into()
        }
    ))[0]
        .contains("密钥"));
    change(&mut p, "key", KEY);
    change(&mut p, "prompt", &"长".repeat(MAX_PROMPT + 1));
    assert!(notices(&click(&mut p, "generate"))[0].contains("太长"));
    // Text the host's text field would refuse is made fit for it.
    change(&mut p, "prompt", &"a\tb\u{7}".repeat(40_000));
    tell(
        &mut p,
        ToPlugin::Input {
            text: "画\n猫".into(),
        },
        &[],
    );
    assert_eq!(p.prompt, "画 猫");
    tell(&mut p, ToPlugin::Input { text: " ".into() }, &[]);
    assert_eq!(p.prompt, "", "deleted in the box, deleted here");
    assert!(asked(&click(&mut p, "generate")).is_empty());
}

#[test]
fn a_per_minute_limit_is_waited_out_by_itself() {
    let mut p = ready();
    click(&mut p, "settings");
    pick(&mut p, "model", MODELS[1].0);
    let all = presses(&mut p, 4);
    let busy = br#"{"error":{"code":"rate_limit_exceeded","message":"Rate limit reached on images per min. Please try again in 12s."}}"#;
    // The key is changed meanwhile: a retry keeps the one its picture was started with.
    click(&mut p, "change_key");
    change(&mut p, "key", "sk-another-key");
    let again = asked(&answer(&mut p, all[0].request, 429, vec![], busy));
    assert_eq!(
        (again.len(), again[0].after, again[0].wait),
        (1, Some(12), Some(300))
    );
    assert_eq!(again[0].body, all[0].body);
    assert!(again[0]
        .headers
        .iter()
        .any(|h| h.value == format!("Bearer {KEY}")));
    let last = asked(&answer(&mut p, all[3].request, 429, vec![], busy));
    assert_eq!(
        last[0].after,
        Some(13),
        "a batch does not come back all at once"
    );
    assert!(tiles(&p)[3].label.contains("12 秒"));
    look(&mut p, 3);
    assert!(about(&p).contains("等 12 秒自动再试"), "{}", about(&p));
    assert_eq!(p.active(), 4, "one that waits has its place");

    let mut request = again[0].request;
    for _ in 0..20 {
        match asked(&answer(&mut p, request, 429, vec![], busy)).first() {
            Some(a) => request = a.request,
            None => break,
        }
    }
    assert!(about(&p).contains("没画成"), "it ends");
    let retried = asked(&retry(&mut p));
    assert_eq!((retried.len(), retried[0].after), (1, None));
    assert!(
        retried[0]
            .headers
            .iter()
            .any(|h| h.value == "Bearer sk-another-key"),
        "by hand, with the key as it is now"
    );
}

#[test]
fn a_spent_account_a_bad_key_and_no_network_wait_for_the_person() {
    let mut p = ready();
    let all = presses(&mut p, 4);
    assert!(asked(&answer(
        &mut p,
        all[0].request,
        429,
        vec![],
        br#"{"error":{"code":"insufficient_quota","message":"You exceeded your current quota"}}"#
    ))
    .is_empty());
    answer(
        &mut p,
        all[1].request,
        401,
        vec![],
        br#"{"error":{"message":"Incorrect API key provided: sk-t***789"}}"#,
    );
    tell(
        &mut p,
        ToPlugin::Http {
            request: all[2].request,
            outcome: HttpOutcome::Unreachable,
        },
        &[],
    );
    answer(&mut p, all[3].request, 200, vec![], b"{}");
    assert_eq!(p.active(), 0);
    assert!(
        about(&p).contains("没有图片"),
        "with none made, the last is shown"
    );
    assert!(words(&p, "failures").contains("几张没画成"));
    let said: Vec<String> = (0..4)
        .rev()
        .map(|i| {
            look(&mut p, i);
            about(&p)
        })
        .collect();
    for (s, part) in said
        .iter()
        .zip(["额度", "密钥无效", "可能已经计费", "没有图片"])
    {
        assert!(s.contains(part), "{s}");
    }
    assert!(!said.concat().contains("sk-"));
    let again = asked(&click(&mut p, "retry_all"));
    assert_eq!(
        (again.len(), p.active()),
        (4, 4),
        "all of them at one press"
    );
    for a in again {
        answer(&mut p, a.request, 500, vec![], b"");
    }
    click(&mut p, "generate");
    assert_eq!(
        tiles(&p).len(),
        1,
        "a new start takes the place of what failed"
    );
}

/// Fails the picture asked for, for a reason that may pass.
fn fail(p: &mut ImageGen, a: &Asked) {
    answer(p, a.request, 500, vec![], b"");
}

/// Failed ones stay beside one that is on its way, as many as can be made again at a time and some more; trying all again
/// takes as many as there is room for.
#[test]
fn what_failed_does_not_pile_up_and_is_tried_again_in_parts() {
    let mut p = ready();
    let slow = presses(&mut p, 1);
    for a in presses(&mut p, 7) {
        fail(&mut p, &a);
    }
    for a in presses(&mut p, 7) {
        fail(&mut p, &a);
    }
    assert_eq!((p.jobs.len(), p.active()), (15, 1));
    let out = click(&mut p, "generate");
    assert!(asked(&out).is_empty() && notices(&out)[0].contains("没画成的太多了"));

    let label = |p: &ImageGen| match id_of(p, "retry_all")
        .and_then(|id| p.tree().find(&id).map(|n| n.kind.clone()))
    {
        Some(Kind::Button { label, .. }) => label,
        _ => String::new(),
    };
    assert_eq!(label(&p), "重试：先画 7 张");
    fail(&mut p, &slow[0]);
    assert_eq!(label(&p), "重试：先画 8 张");
    let first = asked(&click(&mut p, "retry_all"));
    assert_eq!((first.len(), p.active()), (8, 8));
    let out = click(&mut p, "retry_all");
    assert!(asked(&out).is_empty() && notices(&out)[0].contains("最多生成 8 张"));
    for (i, a) in first.iter().enumerate() {
        make(&mut p, a.request, &png(8, 8), i as u32);
    }
    assert_eq!(label(&p), "全部重试");
    assert_eq!(asked(&click(&mut p, "retry_all")).len(), 7);
}

/// Those that fail again go behind the ones not tried again yet.
#[test]
fn each_that_failed_has_its_turn_again() {
    let mut p = ready();
    let slow = presses(&mut p, 1);
    for _ in 0..2 {
        for a in presses(&mut p, 7) {
            fail(&mut p, &a);
        }
    }
    fail(&mut p, &slow[0]);
    let first = p.next_again();
    for a in asked(&click(&mut p, "retry_all")) {
        fail(&mut p, &a);
    }
    let second = p.next_again();
    let not_yet = p.jobs.iter().filter(|j| !first.contains(&j.id));
    assert!(first.len() == 8 && not_yet.clone().count() == 7);
    assert!(not_yet.map(|j| j.id).all(|id| second.contains(&id)));
}

/// A failed one says which prompt it was, and keeps its shape through a service that has none like it.
#[test]
fn a_failed_one_keeps_its_prompt_and_its_shape() {
    let mut p = gemini();
    pick(&mut p, "shape", "4x3");
    let all = presses(&mut p, 1);
    fail(&mut p, &all[0]);
    look(&mut p, 0);
    assert_eq!(words(&p, "asked"), "提示词：一只猫");
    pick(&mut p, "lane", "openai");
    change(&mut p, "key", KEY);
    let again = asked(&retry(&mut p));
    assert_eq!(again[0].body["size"], "1536x1024");
    fail(&mut p, &again[0]);
    pick(&mut p, "lane", "gemini");
    let again = asked(&retry(&mut p));
    assert_eq!(again[0].body["response_format"]["aspect_ratio"], "4:3");
}

/// Different reference pictures with each: what failed holds only so many bytes of them.
#[test]
fn what_failed_holds_only_so_much() {
    let mut p = ready();
    let mut slow = None;
    let mut tries = 0;
    loop {
        p.references.clear();
        let mut large = png(8, 8);
        large.resize(MAX_REFERENCE_BYTES as usize, 0);
        drop_file(&mut p, tries, "a.png", &large);
        let all = presses(&mut p, 1);
        match (all.first(), &slow) {
            (None, _) => break,
            (Some(a), None) => slow = Some(a.request),
            (Some(a), Some(_)) => fail(&mut p, a),
        }
        tries += 1;
    }
    assert_eq!(tries, 8, "one on its way, and seven failed of 15 MB each");
}

#[test]
fn pictures_dropped_go_along_and_say_what_made_them() {
    let mut p = ready();
    let origin = Origin {
        prompt: "旧的\n提示词".into(),
        model: MODELS[1].0.into(),
        size: "1024x1536".into(),
        quality: "gone".into(),
        created: None,
    };
    drop_file(
        &mut p,
        1,
        "旧图.png",
        &picture::with_origin(png(8, 8), &origin),
    );
    let jpeg = jpg(8, 8);
    drop_file(&mut p, 2, "b.jpg", &jpeg);
    assert!(rows(&p, "references")[0].subtitle.contains("提示词"));
    press(&mut p, "references", 0, "reuse");
    assert_eq!(
        (
            p.prompt.as_str(),
            p.settings.model.as_str(),
            p.settings.shape.as_str(),
            p.settings.quality.as_str()
        ),
        ("旧的 提示词", MODELS[1].0, "2:3", "auto")
    );
    // What was written before can be had back, once.
    click(&mut p, "undo");
    assert_eq!(
        (p.prompt.as_str(), p.settings.shape.as_str()),
        ("一只猫", "auto")
    );
    assert!(p.tree().find("undo").is_none());
    press(&mut p, "references", 0, "reuse");
    change(&mut p, "prompt", "写了别的");
    assert!(p.tree().find("undo").is_none(), "typing goes on from here");
    // The settings alone can be had back too.
    for prompt in ["", "旧的 提示词"] {
        change(&mut p, "prompt", prompt);
        p.settings = Settings::default();
        press(&mut p, "references", 0, "reuse");
        assert_eq!(p.settings.shape, "2:3");
        click(&mut p, "undo");
        assert_eq!(
            (p.prompt.as_str(), &p.settings),
            (prompt, &Settings::default())
        );
    }
    change(&mut p, "prompt", "写了别的");
    // Which one is changed can be chosen.
    press(&mut p, "references", 1, "first");
    assert_eq!(rows(&p, "references")[0].title, "b.jpg");
    press(&mut p, "references", 1, "first");
    let all = presses(&mut p, 1);
    assert_eq!(all[0].url, "https://api.openai.com/v1/images/edits");
    let images = all[0].body["images"].as_array().unwrap();
    assert_eq!(images.len(), 2);
    let mut expected = String::from("data:image/jpeg;base64,");
    base64::encode_into(&jpeg, &mut expected);
    assert_eq!(images[1]["image_url"], expected);

    drop_file(&mut p, 3, "c.webp", b"not a picture");
    let out = click(&mut p, "generate");
    assert!(asked(&out).is_empty() && notices(&out)[0].contains("移除"));
    press(&mut p, "references", 2, "remove");
    let many = (10..20)
        .map(|n| DroppedFile {
            file: FileId(n),
            name: "x.png".into(),
            size: if n == 10 { MAX_REFERENCE_BYTES + 1 } else { 5 },
            path: None,
        })
        .collect();
    let out = event(
        &mut p,
        Event::Dropped {
            id: "drop".into(),
            files: many,
        },
    );
    assert_eq!(rows(&p, "references").len(), MAX_REFERENCES);
    assert!(notices(&out)[0].contains("8 张没有加入"));
    assert_eq!(
        out.iter()
            .filter(|(m, _)| matches!(m, FromPlugin::Read { .. }))
            .count(),
        1,
        "one too large is not read"
    );
}

#[test]
fn incomplete_references_never_leave_the_panel() {
    let mut p = ready();
    for bytes in [&b"\x89PNG"[..], &[0xff, 0xd8, 0xff, 0], &png(8, 8)[..40]] {
        p.references.clear();
        drop_file(&mut p, 1, "a.png", bytes);
        assert!(matches!(p.references[0].state, Loaded::Failed(_)));
        assert!(asked(&click(&mut p, "generate")).is_empty());
    }
}

#[test]
fn reference_pictures_have_a_limit_together() {
    let mut p = ready();
    let mut large = png(8, 8);
    large.resize(11_000_000, 0);
    drop_file(&mut p, 1, "a.png", &large);
    drop_file(&mut p, 2, "b.png", &large);
    assert!(rows(&p, "references")[1].subtitle.contains("合计"));
    // Eight with the largest references is still under what one call may send.
    press(&mut p, "references", 1, "remove");
    large.truncate(8_999_000);
    drop_file(&mut p, 3, "c.png", &large);
    let out: Sent = (0..8).flat_map(|_| click(&mut p, "generate")).collect();
    assert_eq!(asked(&out).len(), 8);
    assert!(out.iter().map(|(_, b)| b.len()).sum::<usize>() < 256 << 20);
}

#[test]
fn a_picture_made_can_be_gone_on_with() {
    let mut p = ready();
    let all = presses(&mut p, 2);
    let bytes = make(&mut p, all[0].request, &png(64, 64), 1);
    let out = act(&mut p, "go_on");
    assert!(out
        .iter()
        .any(|(m, _)| matches!(m, FromPlugin::Picture { .. })));
    assert_eq!(
        p.prompt, "",
        "the prompt that made it makes way for what is to change"
    );
    change(&mut p, "prompt", "写到一半");
    act(&mut p, "go_on");
    assert_eq!(p.prompt, "写到一半", "anything else stays");
    assert_eq!(rows(&p, "references").len(), 1, "once");
    // With others there, the one gone on with comes first, which is the one OpenAI edits.
    drop_file(&mut p, 7, "a.png", &png(8, 8));
    make(&mut p, all[1].request, &png(32, 32), 2);
    let order = |p: &ImageGen| {
        p.references
            .iter()
            .map(|r| r.name.clone())
            .collect::<Vec<_>>()
    };
    let first = order(&p)[0].clone();
    p.entries[0].file = Some("second.png".into());
    look(&mut p, 0);
    act(&mut p, "go_on");
    assert_eq!(order(&p), ["second.png", first.as_str(), "a.png"]);
    look(&mut p, 1);
    act(&mut p, "go_on");
    assert_eq!(order(&p), [first.as_str(), "second.png", "a.png"]);
    assert!(rows(&p, "references")[0].subtitle.contains("为底"));
    press(&mut p, "references", 1, "remove");
    press(&mut p, "references", 1, "remove");
    change(&mut p, "prompt", "加一顶帽子");
    let next = asked(&click(&mut p, "generate"));
    let mut b64 = String::from("data:image/png;base64,");
    base64::encode_into(&bytes, &mut b64);
    assert_eq!(
        (
            next[0].body["images"][0]["image_url"].as_str(),
            next[0].body["prompt"].as_str()
        ),
        (Some(b64.as_str()), Some("加一顶帽子"))
    );
}

#[test]
fn a_picture_not_written_is_kept_until_it_is() {
    let mut p = ready();
    let all = presses(&mut p, 1);
    let (write, _, bytes) = written(&answer(
        &mut p,
        all[0].request,
        200,
        vec![],
        &picture_answer(&png(8, 8)),
    ))
    .unwrap();
    assert!(
        !action_ids(&p).iter().any(|b| b == "remove"),
        "not while it is written"
    );
    tell(
        &mut p,
        ToPlugin::Written {
            request: write,
            outcome: WriteOutcome::Failed,
        },
        &[],
    );
    assert!(about(&p).contains("写入失败"));
    assert!(tiles(&p)[0].label.contains("没存成"));
    click(&mut p, "clear");
    click(&mut p, "clear");
    assert_eq!(
        p.entries.len(),
        1,
        "paid for and in no file: clearing the list leaves it"
    );
    let (write, name, again) = written(&act(&mut p, "save")).unwrap();
    assert_eq!(again, bytes);
    tell(
        &mut p,
        ToPlugin::Written {
            request: write,
            outcome: WriteOutcome::Written {
                file: FileId(9),
                name,
            },
        },
        &[],
    );
    click(&mut p, "clear");
    change(&mut p, "prompt", "x");
    click(&mut p, "clear");
    assert_eq!(p.entries.len(), 1, "something else in between: asked again");
    click(&mut p, "clear");
    assert!(p.entries.is_empty() && p.tree().find("shown").is_none());
}

#[test]
fn a_picture_of_another_kind_is_saved_as_what_it_is() {
    let mut p = ready();
    let all = presses(&mut p, 4);
    let webp = b"RIFF\0\0\0\0WEBPVP8 ".to_vec();
    let (_, name, bytes) = written(&answer(
        &mut p,
        all[0].request,
        200,
        vec![],
        &picture_answer(&webp),
    ))
    .unwrap();
    assert!(name.ends_with(".webp") && bytes == webp, "{name}");
    let (_, name, _) = written(&answer(
        &mut p,
        all[1].request,
        200,
        vec![],
        &picture_answer(b"\x89PNG broken"),
    ))
    .unwrap();
    assert!(
        name.ends_with(".png"),
        "one that does not decode is still the person's"
    );
    assert!(asked(&answer(
        &mut p,
        all[2].request,
        200,
        vec![],
        &picture_answer(b"GIF89a")
    ))
    .is_empty());
    assert!(words(&p, "failures").contains("不是图片"));
    let out = answer(
        &mut p,
        all[3].request,
        200,
        vec![],
        &picture_answer(&jpg(400, 200)),
    );
    let (_, name, bytes) = written(&out).unwrap();
    assert!(name.contains("_2x1_") && name.ends_with(".jpg"), "{name}");
    assert_eq!(picture::origin(&bytes).unwrap().prompt, "一只猫");
    assert!(
        tiles(&p)[0].picture.is_some(),
        "it has a small copy like a PNG"
    );
}

#[test]
fn changes_go_out_before_close_even_if_the_first_save_is_pending() {
    let mut p = ready();
    let first = p.saving.unwrap();
    let (latest, record) = record_in(&pick(&mut p, "shape", "1x1")).unwrap();
    assert_ne!(first, latest);
    tell(&mut p, ToPlugin::Close, &[]);
    let (again, _) = open(
        RecordOutcome::Data {
            size: record.len() as u64,
        },
        &record,
    );
    assert_eq!(again.record(), record);
    assert_eq!(again.record(), p.record());
}

#[test]
fn the_record_brings_back_the_key_the_settings_and_the_list() {
    let mut p = ready();
    let save = p.saving.expect("the key is saved as soon as it is taken");
    assert!(record_in(&pick(&mut p, "shape", "1x1")).is_some());
    assert!(record_in(&click(&mut p, "settings")).is_none());
    assert!(record_in(&pick(&mut p, "quality", "low")).is_some());
    let all = presses(&mut p, 1);
    make(&mut p, all[0].request, &png(64, 48), 1);
    let latest = p.saving.unwrap();
    let out = tell(
        &mut p,
        ToPlugin::Saved {
            request: save,
            outcome: SaveOutcome::Failed,
        },
        &[],
    );
    assert!(notices(&out).is_empty() && record_in(&out).is_none());
    assert_eq!(p.saving, Some(latest));
    let record = p.last_record.clone();

    let (mut again, out) = open(
        RecordOutcome::Data {
            size: record.len() as u64,
        },
        &record,
    );
    assert!(record_in(&out).is_none(), "nothing changed");
    assert!(out
        .iter()
        .any(|(m, _)| matches!(m, FromPlugin::Picture { .. })));
    assert!(
        again.tree().find("lane").is_none(),
        "nothing is missing, so the settings are closed"
    );
    click(&mut again, "settings");
    assert!(again.tree().find("key").is_none() && id_of(&again, "change_key").is_some());
    assert_eq!(
        (
            again.openai.key.as_str(),
            again.settings.shape.as_str(),
            again.settings.quality.as_str()
        ),
        (KEY, "1:1", "low")
    );
    assert!(tiles(&again)[0].picture.is_some());
    assert!(
        again.tree().find("shown").is_none(),
        "none is chosen for the person"
    );
    look(&mut again, 0);
    let said = about(&again);
    assert!(
        said.contains(".png") && said.contains("1024×1024") && said.contains("拖进来"),
        "{said}"
    );
    assert_eq!(
        action_ids(&again),
        ["reuse", "remove"],
        "the file itself is not at hand any more"
    );
    act(&mut again, "reuse");
    assert_eq!(again.prompt, "一只猫");
    click(&mut again, "undo");
    assert_eq!(again.prompt, "", "as it was before that press");
    let tree = format!("{:?}", again.tree());
    assert!(!tree.contains(KEY), "the key is never shown");
}

#[test]
fn a_record_that_cannot_be_read_is_left_alone_or_replaced() {
    let (mut p, out) = open(RecordOutcome::Failed, &[]);
    assert!(notices(&out)[0].contains("不会保存"));
    change(&mut p, "key", KEY);
    assert!(record_in(&pick(&mut p, "shape", "1x1")).is_none());
    let (mut p, out) = open(RecordOutcome::Unreadable, &[]);
    assert!(notices(&out)[0].contains("重新开始") && record_in(&out).is_none());
    assert!(record_in(&change(&mut p, "key", KEY)).is_none());
    assert!(record_in(&pick(&mut p, "shape", "1x1")).is_some());
    // One this version does not know, a newer one's maybe, is not the plug-in's to replace.
    let (mut p, out) = open(RecordOutcome::Data { size: 4 }, b"what");
    assert!(record_in(&out).is_none() && p.tree().find("foreign").is_some());
    change(&mut p, "key", KEY);
    assert!(record_in(&pick(&mut p, "shape", "1x1")).is_none());
    let (_, record) = record_in(&click(&mut p, "replace_record")).expect("the person said so");
    assert_eq!(Record::decode(&record).unwrap().key, KEY);
    assert!(p.tree().find("foreign").is_none());
    let (mut p, _) = open(RecordOutcome::Data { size: 4 }, b"what");
    assert!(
        record_in(&click(&mut p, "replace_record")).is_some(),
        "also with nothing entered yet"
    );
    let (mut p, out) = open(RecordOutcome::Empty, &[]);
    assert!(
        record_in(&out).is_none(),
        "nothing entered, nothing left behind"
    );
    let (save, _) = record_in(&pick(&mut p, "shape", "3x2")).unwrap();
    assert_eq!(
        notices(&tell(
            &mut p,
            ToPlugin::Saved {
                request: save,
                outcome: SaveOutcome::Failed
            },
            &[]
        ))
        .len(),
        1
    );
    let (save, _) =
        record_in(&pick(&mut p, "shape", "2x3")).expect("tried again with the next change");
    assert!(
        notices(&tell(
            &mut p,
            ToPlugin::Saved {
                request: save,
                outcome: SaveOutcome::Failed
            },
            &[]
        ))
        .is_empty(),
        "said once"
    );
    // The same record again: the host does not have it.
    let (save, record) = record_in(&pick(&mut p, "shape", "2x3")).expect("not taken for saved");
    tell(
        &mut p,
        ToPlugin::Saved {
            request: save,
            outcome: SaveOutcome::Saved,
        },
        &[],
    );
    assert!(p.saving.is_none());
    assert_eq!(p.last_record, record);
    assert!(
        record_in(&pick(&mut p, "shape", "2x3")).is_none(),
        "nothing new"
    );
}

#[test]
fn the_oldest_job_written_last_does_not_displace_a_newer_picture() {
    let mut p = ready();
    let image = png(8, 8);
    let first = presses(&mut p, 1)[0].request;
    for file in 1..=MAX_ENTRIES as u32 {
        let request = presses(&mut p, 1)[0].request;
        make(&mut p, request, &image, file);
    }
    let ids = |p: &ImageGen| p.entries.iter().map(|e| e.id).collect::<Vec<_>>();
    let newer = ids(&p);
    make(&mut p, first, &image, 100);
    assert_eq!(ids(&p), newer);
}

/// Fifty kept, their pictures' numbers used again, the bytes held within their limit.
#[test]
fn a_long_list_stays_within_its_limits() {
    let mut p = ready();
    let mut large = png(64, 64);
    large.resize(4 << 20, 0);
    let mut shown: HashMap<PictureId, usize> = HashMap::new();
    let mut file = 0;
    for _ in 0..8 {
        let batch = presses(&mut p, 8);
        assert_eq!(batch.len(), 8);
        for a in batch {
            file += 1;
            let out = answer(&mut p, a.request, 200, vec![], &picture_answer(&large));
            for (m, bytes) in &out {
                if let FromPlugin::Picture { picture } = m {
                    shown.insert(*picture, bytes.len());
                }
            }
            let (write, name, _) = written(&out).unwrap();
            tell(
                &mut p,
                ToPlugin::Written {
                    request: write,
                    outcome: WriteOutcome::Written {
                        file: FileId(file),
                        name,
                    },
                },
                &[],
            );
            if let Some(save) = p.saving {
                tell(
                    &mut p,
                    ToPlugin::Saved {
                        request: save,
                        outcome: SaveOutcome::Saved,
                    },
                    &[],
                );
            }
        }
    }
    assert_eq!(p.entries.len(), MAX_ENTRIES);
    assert!(
        shown.len() <= 64,
        "the host holds 64 pictures: {}",
        shown.len()
    );
    // The newest are in sight, and the rest one press away.
    assert_eq!(tiles(&p).len(), 8);
    look(&mut p, 7);
    click(&mut p, "all");
    assert_eq!(tiles(&p).len(), MAX_ENTRIES);
    look(&mut p, MAX_ENTRIES - 1);
    click(&mut p, "all");
    let (few, chosen) = gallery(&p);
    assert_eq!(
        (few.len(), chosen.as_str()),
        (8, ""),
        "the one shown is not among these"
    );
    assert!(p.tree().find("shown").is_some());
    let mut icons: Vec<u32> = p.entries.iter().map(|e| e.icon.unwrap().0).collect();
    icons.sort_unstable();
    icons.dedup();
    assert_eq!(icons.len(), MAX_ENTRIES, "each its own");
    assert!(
        p.entries
            .iter()
            .filter_map(|e| e.bytes.as_ref())
            .map(|b| b.len())
            .sum::<usize>()
            <= HELD_BUDGET
    );
    assert!(
        p.entries[0].bytes.is_some() && p.entries[MAX_ENTRIES - 1].bytes.is_none(),
        "the oldest are let go"
    );
    let record = p.record();
    assert!(record.len() < MAX_RECORD / 2, "{}", record.len());
    let (mut p, out) = open(
        RecordOutcome::Data {
            size: record.len() as u64,
        },
        &record,
    );
    // However often the rest comes and goes, none of the tiles is blank.
    let mut screen = shown_pictures::Screen::default();
    screen.take(&out);
    for all in [true, false, true] {
        screen.take(&click(&mut p, "all"));
        assert!(screen.blank().is_empty());
        assert_eq!(screen.pictures().count() == MAX_ENTRIES, all);
    }
}

/// Pictures paid for whose files could not be written: none has to leave the list for a new one.
#[test]
fn pictures_in_no_file_are_never_pushed_out_of_the_list() {
    let mut p = ready();
    for batch in 0..7 {
        let all = presses(&mut p, 8);
        assert_eq!(
            all.len(),
            if batch < 6 { 8 } else { 2 },
            "48 kept, and no place for more than two more"
        );
        for a in all {
            let (write, ..) = written(&answer(
                &mut p,
                a.request,
                200,
                vec![],
                &picture_answer(&png(8, 8)),
            ))
            .unwrap();
            tell(
                &mut p,
                ToPlugin::Written {
                    request: write,
                    outcome: WriteOutcome::Failed,
                },
                &[],
            );
        }
    }
    assert!(presses(&mut p, 1).is_empty());
    assert_eq!(
        p.entries.iter().filter(|e| e.unsaved()).count(),
        MAX_ENTRIES
    );
}

#[test]
fn a_key_stays_until_another_is_in_or_it_is_deleted() {
    let mut p = ready();
    click(&mut p, "settings");
    let kept = |p: &ImageGen| Record::decode(&p.record()).unwrap().key;
    click(&mut p, "change_key");
    assert_eq!(kept(&p), KEY, "closing the panel now loses nothing");
    let out = click(&mut p, "generate");
    assert!(
        asked(&out).is_empty() && notices(&out)[0].contains("不换了"),
        "and it is not used meanwhile"
    );
    change(&mut p, "key", "sk-half-typed");
    click(&mut p, "keep_key");
    assert_eq!(
        (kept(&p).as_str(), asked(&click(&mut p, "generate")).len()),
        (KEY, 1)
    );
    click(&mut p, "change_key");
    change(&mut p, "key", "sk-another-key");
    click(&mut p, "forget_key");
    assert_eq!(kept(&p), "");
    assert!(p.tree().find("key").is_some() && p.tree().find("keep_key").is_none());
}

/// What the record does not hold puts no record together: with fifty pictures it is a megabyte.
#[test]
fn typing_a_prompt_and_looking_at_pictures_save_nothing() {
    let mut p = ready();
    let request = p.saving.unwrap();
    tell(
        &mut p,
        ToPlugin::Saved {
            request,
            outcome: SaveOutcome::Saved,
        },
        &[],
    );
    change(&mut p, "prompt", "x");
    assert!(!p.changed && p.saving.is_none());
    click(&mut p, "settings");
    assert!(!p.changed && p.saving.is_none());
    let original = p.record();
    let (first, _) = record_in(&pick(&mut p, "model", MODELS[1].0)).unwrap();
    let (second, restored) = record_in(&pick(&mut p, "model", MODELS[0].0)).unwrap();
    assert_ne!(first, second);
    assert_eq!(restored, original, "undo must supersede a pending save");
}

/// The request to this address: its number, its delay and its body.
fn sent_to(out: &Sent, address: &str) -> Option<(RequestId, Option<u32>, Vec<u8>)> {
    out.iter().find_map(|(m, body)| match m {
        FromPlugin::Http {
            request,
            url,
            after,
            ..
        } if url == address => Some((*request, *after, body.clone())),
        _ => None,
    })
}

const CODE: &[u8] = br#"{"device_auth_id":"dev-1","user_code":"ABCD-12345","interval":"5"}"#;

/// Signed in to ChatGPT with these tokens, a prompt typed; the record goes out with the tokens in it.
fn signed_in(access: &str, refresh: &str) -> ImageGen {
    let (mut p, _) = open(RecordOutcome::Empty, &[]);
    p.lane = Lane::Account;
    let (ask, ..) = sent_to(&click(&mut p, "sign_in"), chatgpt::USER_CODE).unwrap();
    let out = answer(&mut p, ask, 200, vec![], CODE);
    let (ask, ..) = sent_to(&out, chatgpt::DEVICE_TOKEN).unwrap();
    let grant = br#"{"authorization_code":"c","code_verifier":"v"}"#;
    let out = answer(&mut p, ask, 200, vec![], grant);
    let (ask, ..) = sent_to(&out, chatgpt::TOKEN).unwrap();
    let tokens = chatgpt::tests::tokens("acc-1", access, refresh);
    let out = answer(&mut p, ask, 200, vec![], &tokens);
    let (save, record) = record_in(&out).expect("saved at once");
    assert!(p.session.is_some());
    assert_eq!(Record::decode(&record).unwrap().session, p.session);
    tell(
        &mut p,
        ToPlugin::Saved {
            request: save,
            outcome: SaveOutcome::Saved,
        },
        &[],
    );
    change(&mut p, "prompt", "一只猫");
    p
}

fn bearer(a: &Asked) -> &str {
    let h = a.headers.iter().find(|h| h.name == "Authorization");
    h.unwrap().value.strip_prefix("Bearer ").unwrap()
}

#[test]
fn only_the_services_are_asked() {
    let lanes = [Lane::Key, Lane::Account, Lane::Gemini];
    let settings = Settings::default();
    let made = lanes
        .map(|lane| api::request(lane, "x", &settings.params(lane), &[], api::More::default()).0);
    let sign_in = [chatgpt::USER_CODE, chatgpt::DEVICE_TOKEN, chatgpt::TOKEN];
    for url in made.into_iter().chain(sign_in) {
        let host = ft_plugin_guest::core::manifest::plugin_url(url).map(|u| u.host);
        let named = [
            "api.openai.com",
            "auth.openai.com",
            "chatgpt.com",
            "generativelanguage.googleapis.com",
        ];
        assert!(host.is_some_and(|h| named.contains(&&*h)), "{url}");
    }
}

#[test]
fn the_manifest_is_one_the_host_takes() {
    let plugin = ft_plugin_guest::core::manifest::decode(include_str!("../plugin.json")).unwrap();
    assert_eq!(plugin.version.to_string(), env!("CARGO_PKG_VERSION"));
}

#[test]
fn signing_in_shows_a_code_and_waits_until_it_is_typed() {
    let (mut p, _) = open(RecordOutcome::Empty, &[]);
    p.lane = Lane::Account;
    change(&mut p, "prompt", "x");
    assert!(notices(&click(&mut p, "generate"))[0].contains("登录"));
    let (ask, after, _) = sent_to(&click(&mut p, "sign_in"), chatgpt::USER_CODE).unwrap();
    assert_eq!(after, None);
    let out = click(&mut p, "sign_in");
    assert!(
        sent_to(&out, chatgpt::USER_CODE).is_none(),
        "one code at a time"
    );
    let mut out = answer(&mut p, ask, 200, vec![], CODE);
    let Some(Kind::TextField { value, masked, .. }) =
        p.tree().find("sign_in_code").map(|n| n.kind.clone())
    else {
        panic!("the code is shown")
    };
    assert_eq!((value.as_str(), masked), ("ABCD-12345", false));
    // Asked every five seconds and no longer than the code is good for, were every silence as long as it may be.
    let (mut asked, mut seconds) = (0, 0);
    while let Some((ask, after, _)) = sent_to(&out, chatgpt::DEVICE_TOKEN) {
        assert!(asked < 180, "polling after the code expired");
        assert_eq!(after, Some(5));
        asked += 1;
        seconds += if asked % 2 == 0 {
            5
        } else {
            5 + chatgpt::POLL_WAIT
        };
        out = if asked % 2 == 0 {
            answer(&mut p, ask, 403, vec![], b"{}")
        } else {
            tell(
                &mut p,
                ToPlugin::Http {
                    request: ask,
                    outcome: HttpOutcome::Unreachable,
                },
                &[],
            )
        };
    }
    assert!((880..=900).contains(&seconds), "{seconds}");
    // Where OpenAI says what time it is, that counts, however long or short the answers took.
    // One that stands still (-5: as much as the pause) does not make the code last.
    for (took, times) in [(-5, 180), (0, 180), (1, 150), (10, 60), (25, 30)] {
        let date = |s: i32| {
            vec![Header {
                name: "date".into(),
                value: format!("Tue, 22 Dec 2026 23:{:02}:{:02} GMT", 40 + s / 60, s % 60),
            }]
        };
        let (ask, ..) = sent_to(&click(&mut p, "sign_in"), chatgpt::USER_CODE).unwrap();
        let mut out = answer(&mut p, ask, 200, date(0), CODE);
        let (mut asked, mut now) = (0, 0);
        while let Some((ask, ..)) = sent_to(&out, chatgpt::DEVICE_TOKEN) {
            assert!(asked < times, "polling beyond {times} replies");
            asked += 1;
            now += 5 + took;
            out = answer(&mut p, ask, 403, date(now), b"{}");
        }
        assert_eq!(asked, times, "answers that take {took} s");
    }
    assert!(format!("{:?}", p.tree().find("account")).contains("过期"));
    // Given up on, the answer still on its way has its place and changes nothing.
    let (ask, ..) = sent_to(&click(&mut p, "sign_in"), chatgpt::USER_CODE).unwrap();
    click(&mut p, "cancel_sign_in");
    assert_eq!(p.places_taken(), 1);
    assert!(sent_to(
        &answer(&mut p, ask, 200, vec![], CODE),
        chatgpt::DEVICE_TOKEN
    )
    .is_none());
    assert_eq!(p.places_taken(), 0);
    let (ask, ..) = sent_to(&click(&mut p, "sign_in"), chatgpt::USER_CODE).unwrap();
    answer(&mut p, ask, 404, vec![], b"");
    assert!(format!("{:?}", p.tree().find("account")).contains("设备码"));
}

#[test]
fn a_subscription_makes_pictures_and_is_remembered() {
    let mut p = signed_in("at-1", "rt-1");
    let all = presses(&mut p, 2);
    assert_eq!(all.len(), 2);
    for a in &all {
        assert_eq!(
            a.url,
            "https://chatgpt.com/backend-api/codex/images/generations"
        );
        assert_eq!(bearer(a), "at-1");
        assert!(a
            .headers
            .iter()
            .any(|h| h.name == "chatgpt-account-id" && h.value == "acc-1"));
    }
    let bytes = make(&mut p, all[0].request, &png(64, 64), 1);
    let origin = picture::origin(&bytes).unwrap();
    assert_eq!(
        (origin.prompt.as_str(), origin.model.as_str()),
        ("一只猫", "gpt-image-2")
    );
    let record = p.record();
    let (mut again, _) = open(
        RecordOutcome::Data {
            size: record.len() as u64,
        },
        &record,
    );
    click(&mut again, "settings");
    let tree = format!("{:?}", again.tree());
    assert!(tree.contains("已登录（plus）") && again.tree().find("key").is_none());
    for secret in ["at-1", "rt-1", "acc-1", "someone@"] {
        assert!(!tree.contains(secret), "{secret}");
    }
    click(&mut again, "sign_out");
    assert_eq!(Record::decode(&again.record()).unwrap().session, None);
    assert!(again.tree().find("sign_in").is_some());
}

/// A refresh token is good for one use, so eight refusals bring one renewal.
#[test]
fn a_token_that_ran_out_is_renewed_once_for_all() {
    let mut p = signed_in("at-1", "rt-1");
    let (save, _) = record_in(&pick(&mut p, "shape", "1x1")).unwrap();
    tell(
        &mut p,
        ToPlugin::Saved {
            request: save,
            outcome: SaveOutcome::Saved,
        },
        &[],
    );
    let all = presses(&mut p, 8);
    assert_eq!(all.len(), 8);
    let (renewal, _, body) = sent_to(
        &answer(&mut p, all[0].request, 401, vec![], b"{}"),
        chatgpt::TOKEN,
    )
    .unwrap();
    assert!(String::from_utf8(body).unwrap().contains("rt-1"));
    for a in &all[1..6] {
        let waiting = answer(&mut p, a.request, 401, vec![], b"{}");
        assert!(asked(&waiting).is_empty());
        assert!(sent_to(&waiting, chatgpt::TOKEN).is_none());
    }
    assert_eq!(
        (p.active(), p.places_taken()),
        (8, 8),
        "those that wait keep their places"
    );
    let tokens = chatgpt::tests::tokens("acc-1", "at-2", "rt-2");
    let out = answer(&mut p, renewal, 200, vec![], &tokens);
    let again = asked(&out);
    assert_eq!(again.len(), 6);
    assert!(again.iter().all(|a| bearer(a) == "at-2"));
    let (_, record) = record_in(&out).expect("the new tokens are saved at once");
    let kept = Record::decode(&record).unwrap().session.unwrap();
    assert_eq!(
        (kept.access.as_str(), kept.refresh.as_str()),
        ("at-2", "rt-2")
    );
    // One refused late, with the old token: the new one is there already.
    let late = answer(&mut p, all[6].request, 401, vec![], b"{}");
    assert!(sent_to(&late, chatgpt::TOKEN).is_none());
    assert_eq!(bearer(&asked(&late)[0]), "at-2");
    // Refused with the new one too: the person's to look at.
    let out = answer(&mut p, again[0].request, 401, vec![], b"{}");
    assert!(sent_to(&out, chatgpt::TOKEN).is_none());
    assert!(words(&p, "failures").contains("重新登录"));
}

/// One refused late, with a token older than the one being renewed, waits for the renewal with the others.
#[test]
fn a_late_refusal_joins_a_renewal() {
    let mut p = signed_in("at-1", "rt-1");
    let first = presses(&mut p, 2);
    let out = answer(&mut p, first[0].request, 401, vec![], b"{}");
    let (renewal, ..) = sent_to(&out, chatgpt::TOKEN).unwrap();
    let tokens = chatgpt::tests::tokens("acc-1", "at-2", "rt-2");
    answer(&mut p, renewal, 200, vec![], &tokens);
    let second = asked(&click(&mut p, "generate"));
    let out = answer(&mut p, second[0].request, 401, vec![], b"{}");
    let (renewal, ..) = sent_to(&out, chatgpt::TOKEN).unwrap();
    let late = answer(&mut p, first[1].request, 401, vec![], b"{}");
    assert!(asked(&late).is_empty() && sent_to(&late, chatgpt::TOKEN).is_none());
    let tokens = chatgpt::tests::tokens("acc-1", "at-3", "rt-3");
    let again = asked(&answer(&mut p, renewal, 200, vec![], &tokens));
    assert_eq!(again.len(), 2);
    assert!(again.iter().all(|a| bearer(a) == "at-3"));
}

#[test]
fn nothing_more_is_sent_for_an_account_signed_out() {
    let mut p = signed_in("at-1", "rt-1");
    let all = presses(&mut p, 4);
    let busy = br#"{"error":{"message":"Rate limit reached. Please try again in 9s"}}"#;
    assert_eq!(
        asked(&answer(&mut p, all[0].request, 429, vec![], busy)).len(),
        1
    );
    click(&mut p, "sign_out");
    assert!(asked(&answer(&mut p, all[1].request, 429, vec![], busy)).is_empty());
    let session = signed_in("at-9", "rt-9")
        .session
        .expect("alternate account");
    p.session = Some(Session {
        account: "acc-2".into(),
        ..session
    });
    assert!(asked(&answer(&mut p, all[2].request, 429, vec![], busy)).is_empty());
    let failed = |s: &&TileState| **s == TileState::Failed;
    assert_eq!(states(&p).iter().filter(failed).count(), 2);
}

#[test]
fn a_renewal_refused_signs_out_and_one_that_did_not_arrive_does_not() {
    for (status, signed_out) in [(400, true), (401, true), (503, false)] {
        let mut p = signed_in("at-1", "rt-1");
        let all = presses(&mut p, 4);
        let out = answer(&mut p, all[0].request, 401, vec![], b"{}");
        let (renewal, ..) = sent_to(&out, chatgpt::TOKEN).unwrap();
        answer(&mut p, renewal, status, vec![], b"{}");
        assert_eq!(p.session.is_none(), signed_out, "{status}");
        look(&mut p, 3);
        assert!(about(&p).contains("没画成") && action_ids(&p)[0].starts_with("retry-"));
        assert_eq!(p.active(), 3);
    }
    let mut p = signed_in("at-1", "rt-1");
    let all = presses(&mut p, 4);
    let out = answer(&mut p, all[0].request, 401, vec![], b"{}");
    let (renewal, ..) = sent_to(&out, chatgpt::TOKEN).unwrap();
    click(&mut p, "sign_out");
    let tokens = chatgpt::tests::tokens("acc-1", "at-2", "rt-2");
    assert!(asked(&answer(&mut p, renewal, 200, vec![], &tokens)).is_empty());
    assert!(p.session.is_none(), "signed out stays signed out");
}

#[test]
fn what_failed_is_tried_again_with_the_other_way_of_paying() {
    let mut p = signed_in("at-1", "rt-1");
    pick(&mut p, "shape", "16x9");
    let all = presses(&mut p, 1);
    let used_up = br#"{"error":{"type":"usage_limit_reached","message":"The usage limit has been reached","resets_in_seconds":7000}}"#;
    assert!(asked(&answer(&mut p, all[0].request, 429, vec![], used_up)).is_empty());
    look(&mut p, 0);
    assert!(about(&p).contains("2 小时"));
    // The panel's shape is another by now; the picture keeps its own.
    pick(&mut p, "shape", "1x1");
    click(&mut p, "settings");
    pick(&mut p, "lane", "openai");
    change(&mut p, "key", KEY);
    let again = asked(&retry(&mut p));
    assert_eq!(bearer(&again[0]), KEY);
    assert_eq!(
        (again[0].url.as_str(), &again[0].body["model"]),
        (
            "https://api.openai.com/v1/images/generations",
            &serde_json::json!(MODELS[0].0)
        )
    );
    assert_eq!(again[0].body["size"], "2048x1152");
    // And from there to Gemini, which has its own words for it.
    answer(&mut p, again[0].request, 500, vec![], b"");
    pick(&mut p, "lane", "gemini");
    change(&mut p, "gemini_key", GEMINI_KEY);
    let label = actions(&p)[0].1.clone();
    assert_eq!(label, "用 Gemini 密钥重试（按张收费）");
    let again = asked(&retry(&mut p));
    assert_eq!(again[0].body["model"], GEMINI_MODELS[0].0);
    assert_eq!(again[0].body["response_format"]["aspect_ratio"], "16:9");
}

/// The subscription's side is not documented: when it no longer does what it did, the panel says that OpenAI may have
/// changed it, and one press makes that picture with the key, if there is one. Nothing goes to the key by itself.
#[test]
fn a_changed_interface_is_said_and_the_key_takes_over_when_asked() {
    let odd: [(u16, &[u8]); 5] = [
        (404, b"{}"),
        (405, b""),
        (410, b"gone"),
        (422, br#"{"detail":"no such field"}"#),
        (200, br#"{"id":"task_1"}"#),
    ];
    for (status, body) in odd {
        let mut p = signed_in("at-1", "rt-1");
        let all = presses(&mut p, 1);
        assert!(asked(&answer(&mut p, all[0].request, status, vec![], body)).is_empty());
        look(&mut p, 0);
        assert!(
            about(&p).contains("OpenAI 改了订阅生图的接口"),
            "{status}: {}",
            about(&p)
        );
        assert_eq!(
            action_ids(&p),
            ["retry-account", "remove"],
            "no key to pay with"
        );
        click(&mut p, "settings");
        pick(&mut p, "lane", "openai");
        change(&mut p, "key", KEY);
        // Whatever goes to the key says that it is charged, and is there once.
        let labels = |p: &ImageGen| -> Vec<String> {
            actions(p).into_iter().map(|(_, label)| label).collect()
        };
        let paid = "用 OpenAI 密钥重试（按张收费）";
        assert_eq!(labels(&p), [paid, "移除"]);
        pick(&mut p, "lane", "account");
        assert_eq!(labels(&p), ["重试", paid, "移除"]);
        let again = asked(&act(&mut p, "retry-openai"));
        assert_eq!(again.len(), 1);
        assert_eq!(bearer(&again[0]), KEY);
        assert_eq!(
            (again[0].url.as_str(), &again[0].body["model"]),
            (
                "https://api.openai.com/v1/images/generations",
                &serde_json::json!(MODELS[0].0)
            )
        );
        assert_eq!(p.lane, Lane::Account, "the next ones as before");
    }
}

/// What the content check refused is refused with the key too, and a picture paid with the key has no second button.
#[test]
fn the_key_is_offered_only_where_it_may_help() {
    let mut p = signed_in("at-1", "rt-1");
    p.openai = KeySlot::holding(Lane::Key, KEY.into());
    p.gemini = KeySlot::holding(Lane::Gemini, GEMINI_KEY.into());
    let all = presses(&mut p, 2);
    let blocked = br#"{"error":{"code":"moderation_blocked","message":"no"}}"#;
    answer(&mut p, all[0].request, 400, vec![], blocked);
    look(&mut p, 1);
    assert_eq!(action_ids(&p), ["remove"]);
    answer(&mut p, all[1].request, 500, vec![], b"");
    look(&mut p, 0);
    assert_eq!(
        action_ids(&p),
        ["retry-account", "retry-openai", "retry-gemini", "remove"]
    );
    let mut p = ready();
    let all = asked(&click(&mut p, "generate"));
    answer(&mut p, all[0].request, 500, vec![], b"");
    look(&mut p, 0);
    assert_eq!(action_ids(&p), ["retry-openai", "remove"]);
}

#[test]
fn an_answer_nobody_waits_for_changes_nothing() {
    let mut p = ready();
    let request = RequestId(9_999);
    let before = p.tree();
    tell(
        &mut p,
        ToPlugin::Http {
            request,
            outcome: HttpOutcome::Unreachable,
        },
        &[],
    );
    tell(
        &mut p,
        ToPlugin::File {
            request,
            outcome: FileOutcome::Missing,
        },
        &[],
    );
    tell(
        &mut p,
        ToPlugin::Written {
            request,
            outcome: WriteOutcome::Failed,
        },
        &[],
    );
    tell(
        &mut p,
        ToPlugin::Saved {
            request,
            outcome: SaveOutcome::Failed,
        },
        &[],
    );
    assert_eq!(p.tree(), before);
    assert!(matches!(
        tell(&mut p, ToPlugin::Close, &[])[..],
        [(FromPlugin::Close, _)]
    ));
}

/// Opened with a Gemini key and a prompt typed.
fn gemini() -> ImageGen {
    let (mut p, _) = open(RecordOutcome::Empty, &[]);
    pick(&mut p, "lane", "gemini");
    change(&mut p, "gemini_key", GEMINI_KEY);
    change(&mut p, "prompt", "一只猫");
    p
}

fn gemini_answer(picture: &[u8]) -> Vec<u8> {
    let mut b64 = String::new();
    base64::encode_into(picture, &mut b64);
    serde_json::json!({"status": "completed", "steps": [
        {"type": "model_output", "content": [{"type": "image", "mime_type": "image/png", "data": b64}]}
    ]})
    .to_string()
    .into_bytes()
}

#[test]
fn gemini_makes_pictures_with_a_key_of_its_own() {
    let mut p = gemini();
    pick(&mut p, "model", "gemini-3-pro-image");
    pick(&mut p, "resolution", "2K");
    pick(&mut p, "shape", "21x9");
    assert_eq!(
        words(&p, "status"),
        "Nano Banana Pro · 2K · 每张约 US$0.134"
    );
    let all = presses(&mut p, 2);
    assert_eq!(all.len(), 2);
    for a in &all {
        assert!(a.url.ends_with("/v1beta/interactions"), "{}", a.url);
        assert_eq!(a.wait, Some(300));
        let key = a.headers.iter().find(|h| h.name == "x-goog-api-key");
        assert_eq!(key.unwrap().value, GEMINI_KEY);
        assert!(a.headers.iter().all(|h| h.name != "Authorization"));
        assert_eq!(a.body["model"], "gemini-3-pro-image");
        assert_eq!(a.body["response_format"]["aspect_ratio"], "21:9");
        assert_eq!(a.body["response_format"]["image_size"], "2K");
        assert_eq!(a.body["store"], false);
    }
    let date = Header {
        name: "Date".into(),
        value: "Tue, 22 Dec 2026 02:37:28 GMT".into(),
    };
    let out = answer(
        &mut p,
        all[0].request,
        200,
        vec![date],
        &gemini_answer(&png(210, 90)),
    );
    let (_, name, bytes) = written(&out).unwrap();
    assert_eq!(name, "gemini-3-pro-image_21x9_20261222_一只猫.png");
    let origin = picture::origin(&bytes).unwrap();
    assert_eq!(
        (origin.size.as_str(), origin.quality.as_str()),
        ("21:9", "2K")
    );
    let said = about(&p);
    assert!(said.starts_with("Nano Banana Pro · 21:9 · 2K · "), "{said}");

    // OpenAI has no such shape and gets the nearest; back at Gemini it is there again.
    pick(&mut p, "lane", "openai");
    assert!(words(&p, "status").contains("OpenAI API 密钥"));
    let Some(Kind::Choice {
        chosen, options, ..
    }) = p.tree().find("shape").map(|n| n.kind.clone())
    else {
        panic!()
    };
    assert_eq!((chosen.as_str(), options.len()), ("16x9", 6));
    pick(&mut p, "lane", "gemini");
    assert_eq!(p.settings.params(p.lane).size, "21:9");

    // Both are remembered.
    let kept = Record::decode(&p.record()).unwrap();
    assert_eq!(
        (kept.lane, kept.gemini_key.as_str(), kept.key.as_str()),
        (Lane::Gemini, GEMINI_KEY, "")
    );
    assert_eq!(kept.settings, p.settings);
    assert!(!format!("{:?}", p.tree()).contains(GEMINI_KEY));
}

#[test]
fn a_key_does_not_go_to_the_other_service() {
    let (mut p, _) = open(RecordOutcome::Empty, &[]);
    let submit = |p: &mut ImageGen, id: &str, value: &str| {
        event(
            p,
            Event::Submitted {
                id: id.into(),
                value: value.into(),
            },
        )
    };
    assert!(notices(&submit(&mut p, "key", GEMINI_KEY))[0].contains("Google 的密钥"));
    pick(&mut p, "lane", "gemini");
    assert!(notices(&submit(&mut p, "gemini_key", KEY))[0].contains("OpenAI 的密钥"));
    change(&mut p, "prompt", "x");
    assert!(asked(&click(&mut p, "generate")).is_empty());
    assert!(!p.openai.ready() && !p.gemini.ready());
    assert!(notices(&submit(&mut p, "gemini_key", GEMINI_KEY)).is_empty());
    assert_eq!(presses(&mut p, 1).len(), 1);

    // An older version took any key: what it left is not sent either, and can be replaced or deleted.
    let left = Record {
        lane: Lane::Key,
        key: GEMINI_KEY.into(),
        ..Record::default()
    };
    let bytes = left.encode();
    let there = RecordOutcome::Data {
        size: bytes.len() as u64,
    };
    let (mut p, _) = open(there, &bytes);
    change(&mut p, "prompt", "x");
    let out = click(&mut p, "generate");
    assert!(asked(&out).is_empty() && notices(&out)[0].contains("另一家"));
    assert!(p.tree().find("key").is_some() && p.tree().find("keep_key").is_none());
    click(&mut p, "forget_key");
    assert!(p.openai.key.is_empty() && p.tree().find("forget_key").is_none());
    change(&mut p, "key", KEY);
    assert_eq!(bearer(&presses(&mut p, 1)[0]), KEY);
}

/// Each way of paying keeps its own quality, also across an opening.
#[test]
fn each_way_of_paying_has_its_own_quality() {
    let mut p = ready();
    p.settings_open = true;
    for (lane, quality) in [("account", "high"), ("openai", "low")] {
        pick(&mut p, "lane", lane);
        pick(&mut p, "quality", quality);
    }
    pick(&mut p, "lane", "gemini");
    pick(&mut p, "resolution", "2K");
    let kept = Record::decode(&p.record()).unwrap().settings;
    let each = [Lane::Account, Lane::Key, Lane::Gemini].map(|lane| kept.params(lane).quality);
    assert_eq!(each, ["high", "low", "2K"]);
}

#[test]
fn gemini_takes_less_of_reference_pictures() {
    let mut p = gemini();
    let mut large = png(8, 8);
    large.resize(MAX_GEMINI_BYTES + 1, 0);
    drop_file(&mut p, 1, "a.png", &large);
    assert!(words(&p, "status").contains("14 MB"));
    let out = click(&mut p, "generate");
    assert!(asked(&out).is_empty() && notices(&out)[0].contains("14 MB"));
    // One started for OpenAI does not go to Gemini either.
    pick(&mut p, "lane", "openai");
    change(&mut p, "key", KEY);
    let all = asked(&click(&mut p, "generate"));
    answer(&mut p, all[0].request, 500, vec![], b"");
    pick(&mut p, "lane", "gemini");
    let out = retry(&mut p);
    assert!(asked(&out).is_empty() && notices(&out)[0].contains("14 MB"));
    p.references.clear();
    large.truncate(MAX_GEMINI_BYTES);
    drop_file(&mut p, 2, "b.png", &large);
    let out = click(&mut p, "generate");
    let body = out
        .iter()
        .find(|(m, _)| matches!(m, FromPlugin::Http { .. }))
        .map(|(_, b)| b.len());
    assert!(body.is_some_and(|b| b < 20_000_000), "{body:?}");
}

/// Of some that failed, only those Gemini takes go to it; the rest stay for another service, with the reason.
#[test]
fn one_with_too_much_for_gemini_holds_up_none_of_the_others() {
    let mut p = ready();
    let mut large = png(8, 8);
    large.resize(MAX_GEMINI_BYTES + 1, 0);
    drop_file(&mut p, 1, "a.png", &large);
    let mut all = presses(&mut p, 1);
    p.references.clear();
    all.extend(presses(&mut p, 2));
    all.iter().for_each(|a| fail(&mut p, a));
    click(&mut p, "settings");
    pick(&mut p, "lane", "gemini");
    change(&mut p, "gemini_key", GEMINI_KEY);
    assert_eq!(asked(&click(&mut p, "retry_all")).len(), 2);
    let out = click(&mut p, "retry_all");
    assert!(asked(&out).is_empty() && notices(&out)[0].contains("14 MB"));
    pick(&mut p, "lane", "openai");
    assert_eq!(asked(&click(&mut p, "retry_all")).len(), 1);
}

/// The panel may be another by the time a press on it comes: it is about what it was on, and paid as it said.
#[test]
fn a_late_press_is_about_what_was_there() {
    // One that failed after the button was drawn is not among those it said, nor goes to what is paid with since.
    let mut p = signed_in("at-1", "rt-1");
    p.openai = KeySlot::holding(Lane::Key, KEY.into());
    p.gemini = KeySlot::holding(Lane::Gemini, GEMINI_KEY.into());
    let all = presses(&mut p, 2);
    click(&mut p, "settings");
    pick(&mut p, "lane", "gemini");
    fail(&mut p, &all[0]);
    let late = id_of(&p, "retry_all").unwrap_or_else(|| {
        look(&mut p, 1);
        id_of(&p, "retry").unwrap()
    });
    fail(&mut p, &all[1]);
    pick(&mut p, "lane", "openai");
    let press = |p: &mut ImageGen, id: &str| event(p, Event::Clicked { id: id.into() });
    let again = asked(&press(&mut p, &late));
    assert_eq!(again.len(), 1);
    assert!(again[0].url.contains("generativelanguage"), "as it said");
    assert!(asked(&press(&mut p, &late)).is_empty(), "it is on its way");
    // A second press on the same button takes nothing else away.
    let mut p = ready();
    for a in presses(&mut p, 3) {
        make(&mut p, a.request, &png(8, 8), 1);
    }
    look(&mut p, 1);
    let late = id_of(&p, "remove").unwrap();
    press(&mut p, &late);
    let shown = p.shown;
    press(&mut p, &late);
    assert_eq!((p.entries.len(), p.shown), (2, shown));
    // A key that is not the one the button was beside stays; and one service's model is none of the other's.
    let mut p = ready();
    p.gemini = KeySlot::holding(Lane::Gemini, GEMINI_KEY.into());
    click(&mut p, "settings");
    click(&mut p, "change_key");
    let late = id_of(&p, "forget_key").unwrap();
    pick(&mut p, "lane", "gemini");
    press(&mut p, &late);
    assert_eq!(
        (p.openai.key.as_str(), p.gemini.key.as_str()),
        ("", GEMINI_KEY)
    );
    let model = p.settings.gemini_model.clone();
    let option = MODELS[1].0.into();
    event(
        &mut p,
        Event::Chosen {
            id: "model".into(),
            option,
        },
    );
    assert_eq!(p.settings.gemini_model, model);
}

mod preview;

/// The gallery shows what comes, and never takes the person's eyes off what they chose.
#[test]
fn what_comes_late_does_not_take_the_place_of_what_is_looked_at() {
    let mut p = ready();
    let first = presses(&mut p, 3);
    make(&mut p, first[1].request, &png(700, 700), 1);
    let (tiles_now, chosen) = gallery(&p);
    assert_eq!(chosen, tiles_now[1].id, "the first that came");
    make(&mut p, first[2].request, &png(700, 700), 2);
    assert_eq!(gallery(&p).1, chosen, "and it stays");
    // Shown from the bytes held, larger than the gallery's small copy, once.
    let large = |out: &Sent| {
        out.iter().find_map(|(m, b)| match m {
            FromPlugin::Picture { picture } if *picture == LARGE => picture::size(b),
            _ => None,
        })
    };
    assert_eq!(large(&look(&mut p, 0)), Some((700, 700)));
    assert_eq!(large(&look(&mut p, 0)), None);
    // One more, pressed while another is on its way, does not take the eyes off it either.
    let chosen = gallery(&p).1;
    let more = presses(&mut p, 2);
    assert_eq!(tiles(&p)[2].id, chosen, "the new ones are before it");
    make(&mut p, more[0].request, &png(8, 8), 3);
    assert_eq!(gallery(&p).1, chosen);
    // One being made is looked at, and is there when it comes.
    look(&mut p, 0);
    let place = gallery(&p).1;
    assert_eq!(about(&p), "正在生成…");
    make(&mut p, more[1].request, &png(8, 8), 4);
    assert_eq!(gallery(&p).1, place);
    assert!(p.tree().find("shown").is_some());
    // What goes makes way for the one beside it.
    act(&mut p, "remove");
    assert_eq!(gallery(&p).1, tiles(&p)[0].id);
    // With all done, the next one asked for is shown when it comes, unless one is chosen meanwhile.
    make(&mut p, first[0].request, &png(8, 8), 5);
    for choose in [false, true] {
        let next = presses(&mut p, 1);
        let new = tiles(&p)[0].id.clone();
        if choose {
            look(&mut p, 2);
        }
        make(&mut p, next[0].request, &png(8, 8), 6);
        assert_eq!(gallery(&p).1 == new, !choose);
    }
}

#[test]
#[ignore = "writes the panels of the store's pictures: tools/shots.ps1"]
fn store_shots() {
    use ft_plugin_run::shots::{sample, Shots};
    const PROMPTS: [&str; 4] = [
        "一台白瓷质感的显示器，屏幕是天蓝色，浅灰背景",
        "四角星形的白瓷摆件，嵌在粉紫渐变的方块里",
        "唱片从粉色封套里露出一半，封套上有白瓷音符",
        "白瓷音量旋钮，一道橙色刻度，柔和的影子",
    ];
    let Some(mut shots) = Shots::of("imagegen") else {
        return;
    };
    let mut p = gemini();
    for (at, prompt) in PROMPTS.iter().enumerate() {
        shots.take(change(&mut p, "prompt", prompt));
        let request = presses(&mut p, 1).remove(0).request;
        let picture = sample(&format!("made-{}.jpg", 4 - at));
        let out = answer(&mut p, request, 200, vec![], &gemini_answer(&picture));
        let (write, name, _) = written(&out).expect("saved at once");
        shots.take(out);
        let file = FileId(at as u32 + 1);
        let outcome = WriteOutcome::Written { file, name };
        let request = write;
        shots.take(tell(&mut p, ToPlugin::Written { request, outcome }, &[]));
    }
    p.took = Some(38);
    shots.take(click(&mut p, "settings"));
    shots.save("made", "");
    // The next one is on its way, after a picture dropped on the panel.
    drop_file(&mut p, 9, "旋钮.jpg", &sample("made-1.jpg"));
    shots.file(FileId(9), sample("made-1.jpg"));
    shots.take(change(&mut p, "prompt", "换成黑色，刻度改成蓝色"));
    shots.take(click(&mut p, "generate"));
    shots.save("reference", "");
}

/// The panel with a folder that a canvas reads.
fn beside_a_canvas(
    p: &mut ImageGen,
    folder: &crate::shared::tests::Folder,
) -> crate::shared::Shared {
    p.side = side::Side::new(&folder.0);
    assert!(p.share(true, &Host::default()));
    crate::shared::Shared::new(&folder.0).unwrap()
}

#[test]
fn the_canvas_is_told_what_changes_and_nothing_before_it_is_wanted() {
    let folder = crate::shared::tests::Folder::new();
    let mut p = ready();
    p.side = side::Side::new(&folder.0);
    change(&mut p, "prompt", "猫");
    let shared = crate::shared::Shared::new(&folder.0).unwrap();
    assert!(shared.changed().is_none(), "nobody asked for a canvas");
    beside_a_canvas(&mut p, &folder);
    assert_eq!(shared.load().unwrap().key, KEY);
    let square = shape_id(&api::shapes(p.lane)[1]);
    pick(&mut p, "shape", &square);
    assert_eq!(shared.load().unwrap().shape, "1:1");
    click(&mut p, "settings");
    click(&mut p, "change_key");
    click(&mut p, "forget_key");
    assert_eq!(shared.load().unwrap().key, "");
}

#[test]
fn a_sign_in_renewed_by_the_canvas_is_taken_and_saved() {
    use crate::shared::tests::session;
    let folder = crate::shared::tests::Folder::new();
    let mut p = signed_in("access-1", "refresh-1");
    let account = p.session.clone().unwrap().account;
    let shared = beside_a_canvas(&mut p, &folder);
    let newer = Session {
        account,
        ..session(2)
    };
    let mut handed = shared.load().unwrap();
    handed.sign(Some(newer.clone()), true);
    let lock = shared.lock(std::time::Duration::ZERO).unwrap();
    shared.write(&lock, &handed).unwrap();
    drop(lock);
    // Refused, it goes on with the one of the canvas, and asks for none.
    change(&mut p, "prompt", "猫");
    let all = presses(&mut p, 1);
    let out = answer(&mut p, all[0].request, 401, vec![], b"{}");
    assert!(sent_to(&out, chatgpt::TOKEN).is_none());
    assert_eq!(bearer(&asked(&out)[0]), "access-2");
    let (_, record) = record_in(&out).expect("the one before is used up");
    assert_eq!(Record::decode(&record).unwrap().session, Some(newer));

    // A record from before that is not newer than what the canvas has.
    let mut old = signed_in("access-1", "refresh-1");
    old.side = side::Side::new(&folder.0);
    let out = change(&mut old, "prompt", "狗");
    assert_eq!(old.session.as_ref().unwrap().access, "access-2");
    assert!(record_in(&out).is_some());
    // One that signed in anew is.
    let mut new = signed_in("access-9", "refresh-9");
    new.side = side::Side::new(&folder.0);
    change(&mut new, "prompt", "狗");
    assert_eq!(shared.load().unwrap().session.unwrap().access, "access-9");
}

#[test]
fn the_canvas_waits_while_the_panel_renews() {
    let folder = crate::shared::tests::Folder::new();
    let mut p = signed_in("access-1", "refresh-1");
    let shared = beside_a_canvas(&mut p, &folder);
    change(&mut p, "prompt", "猫");
    let all = presses(&mut p, 1);
    let out = answer(&mut p, all[0].request, 401, vec![], b"{}");
    let (request, ..) = sent_to(&out, chatgpt::TOKEN).unwrap();
    let now = std::time::Duration::ZERO;
    assert!(shared.lock(now).is_none());
    let account = p.session.clone().unwrap().account;
    let tokens = chatgpt::tests::tokens(&account, "access-2", "refresh-2");
    answer(&mut p, request, 200, vec![], &tokens);
    assert!(shared.lock(now).is_some());
    let handed = shared.load().unwrap();
    assert_eq!(handed.session, p.session);
    assert_eq!(handed.from.len(), 2);
    click(&mut p, "sign_out");
    assert_eq!(shared.load().unwrap().session, None);
}
