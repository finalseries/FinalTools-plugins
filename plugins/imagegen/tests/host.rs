//! The release program run by FinalTools' own host (`ft-plugin-run`). The services are stood in for by answers made here,
//! no request leaves the computer. The time of each message that does real work is printed
//! (`cargo test -p imagegen --test host -- --nocapture`).
#![cfg(windows)]

use std::path::PathBuf;
use std::time::Instant;

use ft_plugin_guest::core::protocol::{FileOutcome, HttpOutcome, RequestId, SaveOutcome};
use ft_plugin_guest::core::ui::{Event, Kind, Tile, TileState, Tree};
use ft_plugin_run::host::{Action, Dropped, Record};
use ft_plugin_run::{build, Run};

fn tree(actions: &[Action]) -> &Tree {
    let Some(Action::Ui(tree)) = actions.last() else {
        panic!("no tree")
    };
    tree
}

fn tiles(actions: &[Action]) -> Vec<Tile> {
    match tree(actions).find("gallery").map(|n| n.kind.clone()) {
        Some(Kind::Gallery { tiles, .. }) => tiles,
        _ => vec![],
    }
}

fn choose(s: &mut Run, id: &str, option: &str) -> Vec<Action> {
    s.tell(|h| {
        h.event(Event::Chosen {
            id: id.into(),
            option: option.into(),
        })
    })
}

/// A picture as large as a detailed one from OpenAI: noise over a gradient, which does not compress.
fn picture(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, width, height);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    let mut n = 1u32;
    let pixels: Vec<u8> = (0..width * height * 3)
        .map(|i| {
            n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (i / width) as u8 ^ (n >> 27) as u8
        })
        .collect();
    e.write_header().unwrap().write_image_data(&pixels).unwrap();
    out
}

fn jpeg(width: u32, height: u32) -> Vec<u8> {
    let pixels: Vec<u8> = (0..width * height * 3)
        .map(|i| (i / width) as u8 ^ (i.wrapping_mul(1_664_525) >> 27) as u8)
        .collect();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90)
        .encode(&pixels, width, height, image::ExtendedColorType::Rgb8)
        .unwrap();
    out
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = u32::from(c[0]) << 16
            | u32::from(*c.get(1).unwrap_or(&0)) << 8
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i <= c.len() {
                ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

/// Answers the saves among `actions`, and those asked for in answer; the record as last saved is in `record`.
fn save(s: &mut Run, actions: Vec<Action>, record: &mut Vec<u8>) {
    let mut answers = vec![actions];
    while let Some(actions) = answers.pop() {
        for a in actions {
            if let Action::Save { request, bytes } = a {
                *record = bytes;
                answers.push(s.tell(|h| h.saved(request, SaveOutcome::Saved)));
            }
        }
    }
}

fn timed<T>(what: &str, f: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let done = f();
    println!("{what}: {} ms", started.elapsed().as_millis());
    done
}

#[test]
fn a_batch_of_eight_is_asked_for_made_saved_and_remembered_by_the_program() {
    let exe = build("imagegen");
    println!("program: {} KB", exe.metadata().unwrap().len() / 1024);
    let (mut s, _) = Run::open(&exe, Record::Empty);

    let actions = s.tell(|h| {
        h.event(Event::Clicked {
            id: "sign_in".into(),
        })
    });
    let request = actions
        .iter()
        .find_map(|a| match a {
            Action::Http {
                request, target, ..
            } if target.host == "auth.openai.com" => Some(*request),
            _ => None,
        })
        .expect("a code is asked for");
    s.tell(|h| h.http(request, HttpOutcome::Unreachable, vec![]));
    let mut record = Vec::new();
    let actions = choose(&mut s, "lane", "openai");
    save(&mut s, actions, &mut record);

    s.tell(|h| {
        h.event(Event::Changed {
            id: "key".into(),
            value: "sk-test-0123456789".into(),
        })
    });
    s.tell(|h| h.input("一只猫"));
    // The largest reference pictures together, so each of the eight bodies is as large as they get.
    let reference = {
        let mut p = picture(16, 16);
        p.resize(9_990_000, 0);
        p
    };
    for name in ["a.png", "b.png"] {
        let dropped = Dropped {
            path: PathBuf::from(name),
            name: name.into(),
            size: reference.len() as u64,
        };
        let actions = s.tell(|h| h.drop_files("drop", vec![dropped]));
        let request = actions
            .iter()
            .find_map(|a| {
                if let Action::Read { request, .. } = a {
                    Some(*request)
                } else {
                    None
                }
            })
            .expect("a read");
        save(&mut s, actions, &mut record);
        let size = reference.len() as u64;
        s.tell(|h| h.file_read(request, FileOutcome::Data { size }, reference.clone()));
    }
    let actions = timed("eight presses with 20 MB of reference pictures", || {
        let press = |s: &mut Run| {
            s.tell(|h| {
                h.event(Event::Clicked {
                    id: "generate".into(),
                })
            })
        };
        (0..8).flat_map(|_| press(&mut s)).collect::<Vec<_>>()
    });
    let requests: Vec<RequestId> = actions
        .iter()
        .filter_map(|a| match a {
            Action::Http {
                request,
                body,
                wait,
                target,
                ..
            } => {
                assert_eq!(
                    (target.host.as_str(), wait.as_secs()),
                    ("api.openai.com", 300)
                );
                assert!(body.len() > 26_000_000);
                Some(*request)
            }
            _ => None,
        })
        .collect();
    assert_eq!(requests.len(), 8);
    drop(actions);

    for (i, request) in requests.into_iter().enumerate() {
        let (w, h) = [(1024, 1024), (2048, 1152), (1536, 1024), (1152, 2048)][i % 4];
        let png = picture(w, h);
        let body = format!(
            "{{\"created\":1797897600,\"data\":[{{\"b64_json\":\"{}\"}}]}}",
            base64(&png)
        )
        .into_bytes();
        let outcome = HttpOutcome::Response {
            status: 200,
            headers: vec![],
        };
        let actions = timed(
            &format!("a {w}×{h} picture of {:.1} MB", png.len() as f64 / 1e6),
            || s.tell(|h| h.http(request, outcome, body)),
        );
        let (write, name) = actions
            .iter()
            .find_map(|a| match a {
                Action::Write {
                    request,
                    name,
                    bytes,
                    beside,
                } => {
                    assert!(bytes.len() > png.len() && beside.is_none());
                    Some((*request, name.clone()))
                }
                _ => None,
            })
            .expect("saved at once");
        let tile = &tiles(&actions)[7 - i];
        assert!(
            tile.picture.is_some() && tile.state == TileState::Ready,
            "a small copy is shown in its place"
        );
        save(&mut s, actions, &mut record);
        let actions = s.tell(|h| h.written(write, Ok(PathBuf::from(&name))));
        save(&mut s, actions, &mut record);
    }
    // Two of the PNGs, neither shown large yet. FinalTools needs the JPEG again on every switch.
    let gallery = tiles(&s.tell(|h| h.input("一只猫")));
    let mut first = None;
    let mut large = None;
    for (step, at) in [5, 6, 5, 5].into_iter().enumerate() {
        let actions = timed(&format!("gallery click {step}"), || {
            s.tell(|h| {
                if let Some(id) = large {
                    let jpeg = h.picture(id).unwrap();
                    match step {
                        1 => first = Some(jpeg.to_vec()),
                        2 => assert!(first.as_deref() != Some(jpeg)),
                        3 => assert!(first.as_deref() == Some(jpeg)),
                        _ => unreachable!(),
                    }
                }
                h.event(Event::TileClicked {
                    id: "gallery".into(),
                    tile: gallery[at].id.clone(),
                });
            })
        });
        match &actions[..] {
            [Action::Picture(id), Action::Ui(_)] if step < 3 => large = Some(*id),
            [Action::Ui(_)] if step == 3 => {}
            _ => panic!("unexpected gallery actions at step {step}"),
        }
    }
    // One by Gemini, as large as it draws them: a JPEG.
    let actions = choose(&mut s, "lane", "gemini");
    save(&mut s, actions, &mut record);
    let actions = s.tell(|h| {
        h.event(Event::Changed {
            id: "gemini_key".into(),
            value: "AIza-test-0123456789".into(),
        })
    });
    save(&mut s, actions, &mut record);
    let actions = choose(&mut s, "resolution", "4K");
    save(&mut s, actions, &mut record);
    for _ in 0..2 {
        let first = match tree(&s.tell(|h| h.input("一只狗")))
            .find("references")
            .map(|n| n.kind.clone())
        {
            Some(Kind::List { rows }) => rows[0].id.clone(),
            _ => panic!("reference pictures"),
        };
        s.tell(|h| {
            h.event(Event::RowButton {
                list: "references".into(),
                row: first,
                button: "remove".into(),
            })
        });
    }
    let actions = s.tell(|h| {
        h.event(Event::Clicked {
            id: "generate".into(),
        })
    });
    let request = actions
        .iter()
        .find_map(|a| match a {
            Action::Http {
                request,
                target,
                headers,
                ..
            } => {
                assert_eq!(target.host, "generativelanguage.googleapis.com");
                assert!(headers.iter().any(|h| h.name == "x-goog-api-key"));
                Some(*request)
            }
            _ => None,
        })
        .expect("Gemini is asked");
    let large = jpeg(5504, 3072);
    let body = format!(
        r#"{{"status":"completed","steps":[{{"type":"model_output","content":[{{"type":"image","mime_type":"image/jpeg","data":"{}"}}]}}]}}"#,
        base64(&large)
    );
    let outcome = HttpOutcome::Response {
        status: 200,
        headers: vec![],
    };
    let actions = timed(
        &format!("a 4K JPEG of {:.1} MB", large.len() as f64 / 1e6),
        || s.tell(|h| h.http(request, outcome, body.into_bytes())),
    );
    let write = actions
        .iter()
        .find_map(|a| match a {
            Action::Write {
                request,
                name,
                bytes,
                ..
            } if name.ends_with(".jpg") && bytes.len() > large.len() => Some(*request),
            _ => None,
        })
        .expect("the JPEG is written");
    assert!(tiles(&actions)[0].picture.is_some());
    save(&mut s, actions, &mut record);
    let actions = s.tell(|h| h.written(write, Ok(PathBuf::from("actual-name.jpg"))));
    save(&mut s, actions, &mut record);
    let length = u32::from_le_bytes(record[..4].try_into().unwrap()) as usize;
    let head: serde_json::Value = serde_json::from_slice(&record[4..4 + length]).unwrap();
    assert_eq!(head["entries"][0]["file"], "actual-name.jpg");
    println!(
        "record: {} KB; private memory: {} MB",
        record.len() / 1024,
        s.memory() >> 20
    );
    s.quit();

    let (s, actions) = timed("opened again", || Run::open(&exe, Record::Data(record)));
    assert!(
        tree(&actions).find("lane").is_none(),
        "nothing is missing, so the settings are closed"
    );
    let kept = tiles(&actions);
    assert_eq!(kept.len(), 4, "a row of them");
    assert_eq!(kept[0].label, "一只狗");
    assert!(kept[1..]
        .iter()
        .all(|t| t.label == "一只猫" && t.picture.is_some()));
    assert_eq!(
        actions
            .iter()
            .filter(|a| matches!(a, Action::Picture(_)))
            .count(),
        kept.len(),
        "the ones that are in sight; FinalTools would let go of the others"
    );
    s.quit();
}
