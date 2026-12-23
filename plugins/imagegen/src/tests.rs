//! The plug-in run natively: messages in, what it sends looked at. Every tree goes through the host's own check.

use std::collections::HashMap;

use ft_plugin_guest::core::protocol::{Header, MAX_RECORD};
use ft_plugin_guest::core::ui::DroppedFile;
use ft_plugin_guest::{deliver, sent};

use super::*;
use crate::picture::tests::png;

const KEY: &str = "sk-test-0123456789";

type Sent = Vec<(FromPlugin, Vec<u8>)>;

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

fn click(p: &mut ImageGen, id: &str) -> Sent {
    event(p, Event::Clicked { id: id.into() })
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
            } if url.contains("/images/") => Some(Asked {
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
fn a_batch_goes_out_at_once_and_one_failure_leaves_the_others_alone() {
    let mut p = ready();
    let out = click(&mut p, "generate");
    let all = asked(&out);
    assert_eq!(all.len(), DEFAULT_COUNT);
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
    let failed: Vec<ListRow> = rows(&p, "jobs")
        .into_iter()
        .filter(|r| r.subtitle.starts_with("失败"))
        .collect();
    assert_eq!((failed.len(), failed[0].right.as_str()), (1, "2/4"));
    assert!(
        !failed[0].buttons.iter().any(|b| b.id == "retry"),
        "the same prompt would be blocked again"
    );

    let made = rows(&p, "history");
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].title, "一只猫");
    assert!(
        made[0]
            .subtitle
            .contains("gpt-image-2.6-flare_1x1_20261222_一只猫.png"),
        "{}",
        made[0].subtitle
    );
    assert_eq!(made[0].right, "12/22 00:00 UTC");
    let origin = picture::origin(&bytes).unwrap();
    assert_eq!(
        (
            origin.prompt.as_str(),
            origin.model.as_str(),
            origin.created
        ),
        ("一只猫", MODELS[0].0, Some(1_797_897_600))
    );
    let out = press(&mut p, "history", 0, "reveal");
    assert!(out
        .iter()
        .any(|(m, _)| *m == FromPlugin::Reveal { file: FileId(5) }));
}

#[test]
fn no_more_than_eight_are_made_at_once() {
    let mut p = ready();
    click(&mut p, "count");
    let first = asked(&click(&mut p, "generate"));
    assert_eq!(first.len(), MAX_AT_ONCE);
    let out = click(&mut p, "generate");
    assert!(asked(&out).is_empty() && notices(&out)[0].contains("8 张"));
    click(&mut p, "count");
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
    change(&mut p, "prompt", "x");
    assert!(notices(&click(&mut p, "generate"))[0].contains("密钥"));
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
    click(&mut p, "model");
    let all = asked(&click(&mut p, "generate"));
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
        Some(14),
        "a batch does not come back all at once"
    );
    assert!(rows(&p, "jobs")[0].subtitle.contains("12 秒"));
    assert_eq!(p.active(), 4, "one that waits has its place");

    let mut request = again[0].request;
    for _ in 0..20 {
        match asked(&answer(&mut p, request, 429, vec![], busy)).first() {
            Some(a) => request = a.request,
            None => break,
        }
    }
    assert!(rows(&p, "jobs")[0].subtitle.contains("失败"), "it ends");
    let retried = asked(&press(&mut p, "jobs", 0, "retry"));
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
    let all = asked(&click(&mut p, "generate"));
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
    let said: Vec<String> = rows(&p, "jobs").into_iter().map(|r| r.subtitle).collect();
    for (s, part) in said
        .iter()
        .zip(["额度", "密钥无效", "可能已经计费", "没有图片"])
    {
        assert!(s.contains(part), "{s}");
    }
    assert!(!said.concat().contains("sk-"));
    click(&mut p, "generate");
    assert_eq!(
        rows(&p, "jobs").len(),
        DEFAULT_COUNT,
        "a new batch takes the place of what failed"
    );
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
    drop_file(&mut p, 2, "b.jpg", &[0xff, 0xd8, 0xff, 0]);
    assert!(rows(&p, "references")[0].subtitle.contains("提示词"));
    press(&mut p, "references", 0, "reuse");
    assert_eq!(
        (
            p.prompt.as_str(),
            p.params.model.as_str(),
            p.params.size.as_str(),
            p.params.quality.as_str()
        ),
        ("旧的 提示词", MODELS[1].0, "1024x1536", "auto")
    );
    let all = asked(&click(&mut p, "generate"));
    assert_eq!(all[0].url, "https://api.openai.com/v1/images/edits");
    let images = all[0].body["images"].as_array().unwrap();
    assert_eq!(images.len(), 2);
    assert_eq!(images[1]["image_url"], "data:image/jpeg;base64,/9j/AA==");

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
fn reference_pictures_have_a_limit_together() {
    let mut p = ready();
    let mut large = png(8, 8);
    large.resize(11_000_000, 0);
    drop_file(&mut p, 1, "a.png", &large);
    drop_file(&mut p, 2, "b.png", &large);
    assert!(rows(&p, "references")[1].subtitle.contains("合计"));
    // The largest batch with the largest references is still under what one call may send.
    press(&mut p, "references", 1, "remove");
    large.truncate(8_999_000);
    drop_file(&mut p, 3, "c.png", &large);
    click(&mut p, "count");
    let out = click(&mut p, "generate");
    assert_eq!(asked(&out).len(), 8);
    assert!(out.iter().map(|(_, b)| b.len()).sum::<usize>() < 256 << 20);
}

#[test]
fn a_picture_made_can_be_gone_on_with() {
    let mut p = ready();
    let all = asked(&click(&mut p, "generate"));
    let bytes = make(&mut p, all[0].request, &png(64, 64), 1);
    let out = press(&mut p, "history", 0, "go_on");
    assert!(out
        .iter()
        .any(|(m, _)| matches!(m, FromPlugin::Picture { .. })));
    press(&mut p, "history", 0, "go_on");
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
    press(&mut p, "history", 0, "go_on");
    assert_eq!(order(&p), ["second.png", first.as_str(), "a.png"]);
    press(&mut p, "history", 1, "go_on");
    assert_eq!(order(&p), [first.as_str(), "second.png", "a.png"]);
    assert!(rows(&p, "references")[0].subtitle.contains("为底"));
    press(&mut p, "references", 1, "remove");
    press(&mut p, "references", 1, "remove");
    change(&mut p, "prompt", "加一顶帽子");
    click(&mut p, "count");
    click(&mut p, "count");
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
    let all = asked(&click(&mut p, "generate"));
    let (write, _, bytes) = written(&answer(
        &mut p,
        all[0].request,
        200,
        vec![],
        &picture_answer(&png(8, 8)),
    ))
    .unwrap();
    assert!(
        !rows(&p, "history")[0]
            .buttons
            .iter()
            .any(|b| b.id == "remove"),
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
    assert!(rows(&p, "history")[0].subtitle.contains("写入失败"));
    click(&mut p, "clear");
    click(&mut p, "clear");
    assert_eq!(
        rows(&p, "history").len(),
        1,
        "paid for and in no file: clearing the list leaves it"
    );
    let (write, name, again) = written(&press(&mut p, "history", 0, "save")).unwrap();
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
    assert_eq!(
        rows(&p, "history").len(),
        1,
        "something else in between: asked again"
    );
    click(&mut p, "clear");
    assert!(rows(&p, "history").is_empty());
}

#[test]
fn a_picture_of_another_kind_is_saved_as_what_it_is() {
    let mut p = ready();
    let all = asked(&click(&mut p, "generate"));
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
    assert!(rows(&p, "jobs")
        .iter()
        .any(|r| r.subtitle.contains("没有图片")));
}

#[test]
fn the_record_brings_back_the_key_the_settings_and_the_list() {
    let mut p = ready();
    let save = p.saving.expect("the key is saved as soon as it is taken");
    assert!(
        record_in(&click(&mut p, "size")).is_none()
            && record_in(&click(&mut p, "quality")).is_none(),
        "one save at a time"
    );
    let all = asked(&click(&mut p, "generate"));
    make(&mut p, all[0].request, &png(64, 48), 1);
    // What changed meanwhile goes out with the answer.
    let out = tell(
        &mut p,
        ToPlugin::Saved {
            request: save,
            outcome: SaveOutcome::Saved,
        },
        &[],
    );
    let (_, record) = record_in(&out).expect("the newest state");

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
    assert!(again.tree().find("key").is_none() && again.tree().find("change_key").is_some());
    assert_eq!(
        (
            again.key.as_str(),
            again.params.size.as_str(),
            again.params.quality.as_str()
        ),
        (KEY, "1024x1024", "low")
    );
    let row = &rows(&again, "history")[0];
    assert!(row.subtitle.contains(".png") && row.icon.is_some());
    let buttons: Vec<&str> = row.buttons.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(
        buttons,
        ["reuse", "remove"],
        "the file itself is not at hand any more"
    );
    press(&mut again, "history", 0, "reuse");
    assert_eq!(again.prompt, "一只猫");
    let tree = format!("{:?}", again.tree());
    assert!(!tree.contains(KEY), "the key is never shown");
}

#[test]
fn a_record_that_cannot_be_read_is_left_alone_or_replaced() {
    let (mut p, out) = open(RecordOutcome::Failed, &[]);
    assert!(notices(&out)[0].contains("不会保存"));
    change(&mut p, "key", KEY);
    assert!(record_in(&click(&mut p, "size")).is_none());
    let (mut p, out) = open(RecordOutcome::Unreadable, &[]);
    assert!(notices(&out)[0].contains("重新开始") && record_in(&out).is_none());
    assert!(record_in(&change(&mut p, "key", KEY)).is_none());
    assert!(record_in(&click(&mut p, "size")).is_some());
    // One this version does not know, a newer one's maybe, is not the plug-in's to replace.
    let (mut p, out) = open(RecordOutcome::Data { size: 4 }, b"what");
    assert!(record_in(&out).is_none() && p.tree().find("foreign").is_some());
    change(&mut p, "key", KEY);
    assert!(record_in(&click(&mut p, "size")).is_none());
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
    let (save, _) = record_in(&click(&mut p, "size")).unwrap();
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
    let (save, _) = record_in(&click(&mut p, "size")).expect("tried again with the next change");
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
    let (save, record) = record_in(&click(&mut p, "clear")).expect("not taken for saved");
    tell(
        &mut p,
        ToPlugin::Saved {
            request: save,
            outcome: SaveOutcome::Saved,
        },
        &[],
    );
    assert_eq!(p.saved, record);
    assert!(record_in(&click(&mut p, "clear")).is_none(), "nothing new");
}

/// Fifty kept, their pictures' numbers used again, the bytes held within their limit.
#[test]
fn a_long_list_stays_within_its_limits() {
    let mut p = ready();
    click(&mut p, "count");
    let mut large = png(64, 64);
    large.resize(4 << 20, 0);
    let mut shown: HashMap<PictureId, usize> = HashMap::new();
    let mut file = 0;
    for _ in 0..8 {
        let batch = asked(&click(&mut p, "generate"));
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
    let (_, out) = open(
        RecordOutcome::Data {
            size: record.len() as u64,
        },
        &record,
    );
    assert_eq!(
        out.iter()
            .filter(|(m, _)| matches!(m, FromPlugin::Picture { .. }))
            .count(),
        MAX_ENTRIES
    );
}

/// Pictures paid for whose files could not be written: none has to leave the list for a new one.
#[test]
fn pictures_in_no_file_are_never_pushed_out_of_the_list() {
    let mut p = ready();
    click(&mut p, "count");
    for batch in 0..7 {
        let all = asked(&click(&mut p, "generate"));
        assert_eq!(
            all.len(),
            if batch < 6 { 8 } else { 0 },
            "48 kept, and no place for 8 more"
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
    click(&mut p, "count");
    click(&mut p, "count");
    assert_eq!(
        asked(&click(&mut p, "generate")).len(),
        2,
        "two more have one"
    );
    assert_eq!(p.entries.iter().filter(|e| e.unsaved()).count(), 48);
}

#[test]
fn a_key_stays_until_another_is_in_or_it_is_deleted() {
    let mut p = ready();
    click(&mut p, "size");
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
        (KEY, 4)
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
    click(&mut p, "model");
    assert!(p.saving.is_some());
    click(&mut p, "model");
    assert!(p.changed, "remembered while a save is on its way");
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
fn only_openai_is_asked() {
    let lanes = [Lane::Key, Lane::Account];
    let made = lanes.map(|lane| api::request(lane, "x", &Params::default(), &[]).0);
    let sign_in = [chatgpt::USER_CODE, chatgpt::DEVICE_TOKEN, chatgpt::TOKEN];
    for url in made.into_iter().chain(sign_in) {
        let host = ft_plugin_guest::core::manifest::plugin_url(url).map(|u| u.host);
        let named = ["api.openai.com", "auth.openai.com", "chatgpt.com"];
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
    let all = asked(&click(&mut p, "generate"));
    assert_eq!(all.len(), DEFAULT_COUNT);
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
    let (save, _) = record_in(&click(&mut p, "count")).unwrap();
    tell(
        &mut p,
        ToPlugin::Saved {
            request: save,
            outcome: SaveOutcome::Saved,
        },
        &[],
    );
    let all = asked(&click(&mut p, "generate"));
    assert_eq!(all.len(), 8);
    let (renewal, _, body) = sent_to(
        &answer(&mut p, all[0].request, 401, vec![], b"{}"),
        chatgpt::TOKEN,
    )
    .unwrap();
    assert!(String::from_utf8(body).unwrap().contains("rt-1"));
    for a in &all[1..6] {
        assert!(asked(&answer(&mut p, a.request, 401, vec![], b"{}")).is_empty());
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
    assert!(rows(&p, "jobs")[0].subtitle.contains("重新登录"));
}

/// One refused late, with a token older than the one being renewed, waits for the renewal with the others.
#[test]
fn a_late_refusal_joins_a_renewal() {
    let mut p = signed_in("at-1", "rt-1");
    let first = asked(&click(&mut p, "generate"));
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
    let all = asked(&click(&mut p, "generate"));
    let busy = br#"{"error":{"message":"Rate limit reached. Please try again in 9s"}}"#;
    assert_eq!(
        asked(&answer(&mut p, all[0].request, 429, vec![], busy)).len(),
        1
    );
    click(&mut p, "sign_out");
    assert!(asked(&answer(&mut p, all[1].request, 429, vec![], busy)).is_empty());
    if let Some(s) = signed_in("at-9", "rt-9").session {
        p.session = Some(Session {
            account: "acc-2".into(),
            ..s
        });
    }
    assert!(asked(&answer(&mut p, all[2].request, 429, vec![], busy)).is_empty());
    let failed = rows(&p, "jobs");
    assert_eq!(
        failed
            .iter()
            .filter(|r| r.subtitle.contains("失败"))
            .count(),
        2
    );
}

#[test]
fn a_renewal_refused_signs_out_and_one_that_did_not_arrive_does_not() {
    for (status, signed_out) in [(400, true), (401, true), (503, false)] {
        let mut p = signed_in("at-1", "rt-1");
        let all = asked(&click(&mut p, "generate"));
        let out = answer(&mut p, all[0].request, 401, vec![], b"{}");
        let (renewal, ..) = sent_to(&out, chatgpt::TOKEN).unwrap();
        answer(&mut p, renewal, status, vec![], b"{}");
        assert_eq!(p.session.is_none(), signed_out, "{status}");
        let row = &rows(&p, "jobs")[0];
        assert!(row.subtitle.contains("失败") && row.buttons.iter().any(|b| b.id == "retry"));
        assert_eq!(p.active(), 3);
    }
    let mut p = signed_in("at-1", "rt-1");
    let all = asked(&click(&mut p, "generate"));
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
    let all = asked(&click(&mut p, "generate"));
    let used_up = br#"{"error":{"type":"usage_limit_reached","message":"The usage limit has been reached","resets_in_seconds":7000}}"#;
    assert!(asked(&answer(&mut p, all[0].request, 429, vec![], used_up)).is_empty());
    assert!(rows(&p, "jobs")[0].subtitle.contains("2 小时"));
    click(&mut p, "lane");
    change(&mut p, "key", KEY);
    let again = asked(&press(&mut p, "jobs", 0, "retry"));
    assert_eq!(bearer(&again[0]), KEY);
    assert_eq!(
        (again[0].url.as_str(), &again[0].body["model"]),
        (
            "https://api.openai.com/v1/images/generations",
            &serde_json::json!(MODELS[0].0)
        )
    );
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
        let all = asked(&click(&mut p, "generate"));
        assert!(asked(&answer(&mut p, all[0].request, status, vec![], body)).is_empty());
        let row = &rows(&p, "jobs")[0];
        assert!(
            row.subtitle.contains("OpenAI 改了订阅生图的接口"),
            "{status}: {row:?}"
        );
        assert!(
            row.buttons.iter().all(|b| b.id != "retry_key"),
            "no key to pay with"
        );
        click(&mut p, "lane");
        change(&mut p, "key", KEY);
        // Whatever goes to the key says that it is charged, and is there once.
        let labels = |p: &ImageGen| -> Vec<String> {
            let row = rows(p, "jobs").remove(0);
            row.buttons.into_iter().map(|b| b.label).collect()
        };
        let paid = "用 API 密钥重试（按张收费）";
        assert_eq!(labels(&p), [paid, "移除"]);
        click(&mut p, "lane");
        assert_eq!(labels(&p), ["重试", paid, "移除"]);
        let again = asked(&press(&mut p, "jobs", 0, "retry_key"));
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
    p.key = KEY.into();
    p.key_editing = false;
    let all = asked(&click(&mut p, "generate"));
    let blocked = br#"{"error":{"code":"moderation_blocked","message":"no"}}"#;
    answer(&mut p, all[0].request, 400, vec![], blocked);
    let ids = |p: &ImageGen| -> Vec<String> {
        rows(p, "jobs")[0]
            .buttons
            .iter()
            .map(|b| b.id.clone())
            .collect()
    };
    assert_eq!(ids(&p), ["remove"]);
    let mut p = ready();
    let all = asked(&click(&mut p, "generate"));
    answer(&mut p, all[0].request, 500, vec![], b"");
    assert_eq!(ids(&p), ["retry", "remove"]);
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
