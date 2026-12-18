//! The release module run by the host itself: FinalTools' engine and sandbox (`vendor/ft-plugin-host`) under its
//! default limits, every picture in `testdata/` dropped, read and compressed in both modes, the time of each
//! compression printed (`cargo test -p tinyimg --release --test host -- --ignored --nocapture`).
//!
//! Ignored for now: under FinalTools 8f476f7's `Limits::default` (4,000,000,000 fuel for one message) the
//! compression of gradient.png, screenshot.png and icon.png runs out of fuel and traps, lossless gradient.png too.
//! The host is to refill fuel in segments (FinalTools #59); once that head is vendored here, this test is to pass
//! as it stands and the `ignore` goes. `TINYIMG_HOST_FUEL=<units>` raises the fuel of one message, to measure the
//! times before then.

use std::path::{Path, PathBuf};
use std::time::Instant;

use ft_plugin_guest::core::manifest;
use ft_plugin_guest::core::protocol::FileOutcome;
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

fn limits() -> Limits {
    let mut limits = Limits::default();
    if let Some(fuel) = std::env::var("TINYIMG_HOST_FUEL").ok().and_then(|v| v.parse().ok()) {
        limits.fuel_per_message = fuel;
    }
    limits
}

fn subtitle(actions: &[Action]) -> String {
    let Some(Action::Ui(tree)) = actions.last() else { panic!("{actions:?}") };
    let Kind::List { rows } = &tree.find("files").unwrap().kind else { panic!() };
    rows[0].subtitle.clone()
}

#[test]
#[ignore = "traps for want of fuel under FinalTools 8f476f7's default limits until the host refills fuel in segments (#59)"]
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
            let (mut s, _) = Session::open(&engine, plugin.clone(), &wasm, limits()).unwrap();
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
                    if !(row.starts_with("已压缩") || row.starts_with("已无损压缩") || row == "已经够小，不用压缩") {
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
