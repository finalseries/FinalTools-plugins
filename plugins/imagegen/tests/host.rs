//! The release module run by the host itself: FinalTools' engine and sandbox (`vendor/ft-plugin-host`) under its
//! default limits. OpenAI is stood in for by an answer made here, no request leaves the computer. The time of each
//! message that does real work is printed (`cargo test -p imagegen --release --test host -- --nocapture`).

use std::path::{Path, PathBuf};
use std::time::Instant;

use ft_plugin_guest::core::manifest;
use ft_plugin_guest::core::protocol::{FileOutcome, HttpOutcome, RequestId, SaveOutcome};
use ft_plugin_guest::core::ui::{Event, Kind, ListRow, Tree};
use ft_plugin_host::{Action, Dropped, Engine, Limits, Record, Session, Stop};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// The release module, built for wasm32 as it is shipped, into a target folder of its own.
fn module() -> Vec<u8> {
    let ws = workspace();
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = std::process::Command::new(cargo)
        .args([
            "build",
            "-p",
            "imagegen",
            "--release",
            "--target",
            "wasm32-unknown-unknown",
            "--target-dir",
            "target/plugins",
        ])
        .current_dir(&ws)
        .status()
        .expect("cargo runs");
    assert!(
        status.success(),
        "imagegen builds for wasm32-unknown-unknown"
    );
    std::fs::read(ws.join("target/plugins/wasm32-unknown-unknown/release/imagegen.wasm"))
        .expect("the built module")
}

fn tree(actions: &[Action]) -> &Tree {
    let Some(Action::Ui(tree)) = actions.last() else {
        panic!("no tree")
    };
    tree
}

fn rows(actions: &[Action], list: &str) -> Vec<ListRow> {
    match tree(actions).find(list).map(|n| n.kind.clone()) {
        Some(Kind::List { rows }) => rows,
        _ => vec![],
    }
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
fn save(s: &mut Session, actions: Vec<Action>, record: &mut Vec<u8>) {
    let mut answers = vec![actions];
    while let Some(actions) = answers.pop() {
        for a in actions {
            if let Action::Save { request, bytes } = a {
                *record = bytes;
                answers.push(s.saved(request, SaveOutcome::Saved).unwrap());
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
fn a_batch_of_eight_is_asked_for_made_saved_and_remembered_inside_the_host() {
    let wasm = module();
    println!("module: {} KB", wasm.len() / 1024);
    let plugin = manifest::decode(
        &std::fs::read_to_string(workspace().join("plugins/imagegen/plugin.json")).unwrap(),
    )
    .unwrap();
    let engine = Engine::new();
    let open = |record| {
        Session::open_with_record(
            &engine,
            plugin.clone(),
            &wasm,
            Limits::default(),
            Stop::new(),
            record,
        )
        .unwrap()
    };
    let (mut s, _) = open(Record::Empty);

    // The sign-in is within what the manifest allows.
    let actions = s
        .event(Event::Clicked {
            id: "sign_in".into(),
        })
        .unwrap();
    let request = actions
        .iter()
        .find_map(|a| match a {
            Action::Http {
                request, target, ..
            } if target.host == "auth.openai.com" => Some(*request),
            _ => None,
        })
        .expect("a code is asked for");
    s.http(request, HttpOutcome::Unreachable, vec![]).unwrap();
    let mut record = Vec::new();
    let actions = s.event(Event::Clicked { id: "lane".into() }).unwrap();
    save(&mut s, actions, &mut record);

    s.event(Event::Changed {
        id: "key".into(),
        value: "sk-test-0123456789".into(),
    })
    .unwrap();
    s.input("一只猫").unwrap();
    // The largest reference pictures together, so each of the eight bodies is as large as they get.
    let reference = {
        let mut p = picture(16, 16);
        p.resize(9_990_000, 0);
        p
    };
    for name in ["a.png", "b.png"] {
        let actions = s
            .drop_files(
                "drop",
                vec![Dropped {
                    path: PathBuf::from(name),
                    name: name.into(),
                    size: reference.len() as u64,
                }],
            )
            .unwrap();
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
        s.file_read(
            request,
            FileOutcome::Data {
                size: reference.len() as u64,
            },
            reference.clone(),
        )
        .unwrap();
    }
    let actions = s.event(Event::Clicked { id: "count".into() }).unwrap();
    save(&mut s, actions, &mut record);
    let actions = timed("eight requests with 20 MB of reference pictures", || {
        s.event(Event::Clicked {
            id: "generate".into(),
        })
    })
    .unwrap();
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
            || s.http(request, outcome, body),
        )
        .unwrap();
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
        let row = &rows(&actions, "history")[0];
        assert!(row.icon.is_some(), "a small copy is shown");
        save(&mut s, actions, &mut record);
        let actions = s.written(write, Ok(PathBuf::from(&name))).unwrap();
        save(&mut s, actions, &mut record);
    }
    println!(
        "record: {} KB; memory: {} MB",
        record.len() / 1024,
        s.memory_bytes() >> 20
    );

    let (mut s, actions) = timed("opened again", || open(Record::Data(record)));
    let kept = rows(&actions, "history");
    assert_eq!(kept.len(), 8);
    assert!(kept
        .iter()
        .all(|r| r.title == "一只猫" && r.subtitle.contains(".png")));
    assert_eq!(
        actions
            .iter()
            .filter(|a| matches!(a, Action::Picture(_)))
            .count(),
        8
    );
    s.close().unwrap();
}
