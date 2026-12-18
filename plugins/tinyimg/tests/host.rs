//! The release module run by the host itself: FinalTools' engine and sandbox (`vendor/ft-plugin-host`) under its
//! default limits, every picture in `testdata/` dropped, read and compressed in both modes, the result saved
//! through the host and its folder opened (打开所在文件夹), the time of each compression printed
//! (`cargo test -p tinyimg --release --test host -- --nocapture`). Under FinalTools 8f476f7 one message had a fixed
//! fuel and three of the pictures ran out of it; the host now runs a call in fuel slices bounded by time.

use std::path::{Path, PathBuf};
use std::time::Instant;

use ft_plugin_guest::core::manifest;
use ft_plugin_guest::core::protocol::{FileOutcome, RequestId};
use ft_plugin_guest::core::ui::{Event, Kind};
use ft_plugin_host::{Action, Dropped, Engine, Limits, Session};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// The release module, built for wasm32 as it is shipped, into a target folder of its own.
fn module() -> Vec<u8> {
    let ws = workspace();
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = std::process::Command::new(cargo)
        .args(["build", "-p", "tinyimg", "--release", "--target", "wasm32-unknown-unknown", "--target-dir", "target/plugins"])
        .current_dir(&ws)
        .status()
        .expect("cargo runs");
    assert!(status.success(), "tinyimg builds for wasm32-unknown-unknown");
    std::fs::read(ws.join("target/plugins/wasm32-unknown-unknown/release/tinyimg.wasm")).expect("the built module")
}

fn subtitle(actions: &[Action]) -> String {
    let Some(Action::Ui(tree)) = actions.last() else { panic!("{actions:?}") };
    let Kind::List { rows } = &tree.find("files").unwrap().kind else { panic!() };
    rows[0].subtitle.clone()
}

#[test]
fn every_test_picture_compresses_inside_the_host() {
    let wasm = module();
    let plugin = manifest::decode(&std::fs::read_to_string(workspace().join("plugins/tinyimg/plugin.json")).unwrap()).unwrap();
    let engine = Engine::new();
    let mut failures = Vec::new();
    for name in ["photo.jpg", "screenshot.png", "icon.png", "gradient.png", "photo.webp"] {
        let path = workspace().join("testdata").join(name);
        let bytes = std::fs::read(&path).unwrap();
        for lossless in [false, true] {
            let label = format!("{name} {}", if lossless { "无损" } else { "有损（默认）" });
            let (mut s, _) = Session::open(&engine, plugin.clone(), &wasm, Limits::default()).unwrap();
            if lossless {
                s.event(Event::Clicked { id: "mode".into() }).unwrap();
            }
            let actions = s.drop_files("drop", vec![Dropped { path: path.clone(), name: name.into(), size: bytes.len() as u64 }]).unwrap();
            let request = actions.iter().find_map(|a| if let Action::Read { request, .. } = a { Some(*request) } else { None }).expect("a read");
            let started = Instant::now();
            let answer = s.file_read(request, FileOutcome::Data { size: bytes.len() as u64 }, bytes.clone());
            let took = started.elapsed();
            match answer {
                Ok(actions) => {
                    let row = subtitle(&actions);
                    println!("{label}: {} ms, {row}", took.as_millis());
                    if row.starts_with("已压缩") || row.starts_with("已无损压缩") {
                        if let Err(why) = save_and_reveal(&mut s, &path) {
                            failures.push(format!("{label}: {why}"));
                        }
                    } else if row != "已经够小，不用压缩" {
                        failures.push(format!("{label}: {row}"));
                    }
                }
                Err(fault) => {
                    println!("{label}: {fault:?} after {} ms", took.as_millis());
                    failures.push(format!("{label}: {fault:?}"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// 保存 through the host, which numbers the written file, then 打开所在文件夹 on it: the host is to show the file it
/// wrote, not the original.
fn save_and_reveal(s: &mut Session, original: &Path) -> Result<(), String> {
    let row = |name: &str| Event::RowButton { list: "files".into(), row: "1".into(), button: name.into() };
    let actions = s.event(row("save")).map_err(|f| format!("save: {f:?}"))?;
    let (request, name, bytes): (RequestId, String, usize) = actions
        .iter()
        .find_map(|a| if let Action::Write { request, name, bytes, .. } = a { Some((*request, name.clone(), bytes.len())) } else { None })
        .ok_or("no write")?;
    if bytes == 0 || !name.contains(".min.") {
        return Err(format!("write {name:?} of {bytes} bytes"));
    }
    let written = original.with_file_name(&name);
    let actions = s.written(request, Ok(written.clone())).map_err(|f| format!("written: {f:?}"))?;
    if !subtitle(&actions).starts_with("已保存为") {
        return Err(subtitle(&actions));
    }
    let actions = s.event(row("reveal")).map_err(|f| format!("reveal: {f:?}"))?;
    match actions.iter().find_map(|a| if let Action::Reveal { path } = a { Some(path.clone()) } else { None }) {
        Some(path) if path == written => Ok(()),
        other => Err(format!("revealed {other:?}, not {written:?}")),
    }
}
