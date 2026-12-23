//! The release program run by FinalTools' own host (`ft-plugin-run`): every picture in `testdata/` dropped, read and
//! compressed in both modes, the result saved through the host and its folder opened (打开所在文件夹), the time of each
//! compression printed (`cargo test -p tinyimg --test host -- --nocapture`).
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

use ft_plugin_guest::core::protocol::{FileOutcome, RequestId};
use ft_plugin_guest::core::ui::{Event, Kind, ListRow};
use ft_plugin_run::host::{Action, Dropped, Record};
use ft_plugin_run::{build, workspace, Run};

/// The program, built once per test run.
fn program() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| build("tinyimg"))
}

fn open() -> Run {
    Run::open(program(), Record::Empty).0
}

fn rows(actions: &[Action]) -> &[ListRow] {
    let Some(Action::Ui(tree)) = actions.last() else {
        panic!("{actions:?}")
    };
    let Kind::List { rows } = &tree.find("files").unwrap().kind else {
        panic!()
    };
    rows
}

fn subtitle(actions: &[Action]) -> String {
    rows(actions)[0].subtitle.clone()
}

fn reads(actions: &[Action]) -> Vec<RequestId> {
    let read = |a: &Action| match a {
        Action::Read { request, .. } => Some(*request),
        _ => None,
    };
    actions.iter().filter_map(read).collect()
}

/// The numbers and the names of the files to be written.
fn writes(actions: &[Action]) -> Vec<(RequestId, String)> {
    let write = |a: &Action| match a {
        Action::Write {
            request,
            name,
            bytes,
            ..
        } => {
            assert!(!bytes.is_empty() && name.contains(".min."), "{name}");
            Some((*request, name.clone()))
        }
        _ => None,
    };
    actions.iter().filter_map(write).collect()
}

fn data(bytes: &[u8]) -> FileOutcome {
    FileOutcome::Data {
        size: bytes.len() as u64,
    }
}

#[test]
fn every_test_picture_compresses_in_the_program() {
    let mut failures = Vec::new();
    for name in [
        "photo.jpg",
        "screenshot.png",
        "icon.png",
        "gradient.png",
        "photo.webp",
    ] {
        let path = workspace().join("testdata").join(name);
        let bytes = std::fs::read(&path).unwrap();
        for lossless in [false, true] {
            let mode = if lossless {
                "无损"
            } else {
                "有损（默认）"
            };
            let label = format!("{name} {mode}");
            let mut run = open();
            if lossless {
                run.tell(|h| h.event(Event::Clicked { id: "mode".into() }));
            }
            let dropped = Dropped {
                path: path.clone(),
                name: name.into(),
                size: bytes.len() as u64,
            };
            let request = reads(&run.tell(|h| h.drop_files("drop", vec![dropped])))[0];
            let started = Instant::now();
            let actions = run.tell(|h| h.file_read(request, data(&bytes), bytes.clone()));
            let row = subtitle(&actions);
            println!("{label}: {} ms, {row}", started.elapsed().as_millis());
            if row.starts_with("已压缩") || row.starts_with("已无损压缩") {
                if let Err(why) = save_and_reveal(&mut run, &path) {
                    failures.push(format!("{label}: {why}"));
                }
            } else if row != "已经够小，不用压缩" {
                failures.push(format!("{label}: {row}"));
            }
            run.quit();
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// 保存 through the host, which numbers the written file, then 打开所在文件夹 on it: the host is to show the file it
/// wrote, not the original.
fn save_and_reveal(run: &mut Run, original: &Path) -> Result<(), String> {
    let row = |name: &str| Event::RowButton {
        list: "files".into(),
        row: "1".into(),
        button: name.into(),
    };
    let (request, name) = writes(&run.tell(|h| h.event(row("save")))).remove(0);
    let written = original.with_file_name(&name);
    let actions = run.tell(|h| h.written(request, Ok(written.clone())));
    if !subtitle(&actions).starts_with("已保存为") {
        return Err(subtitle(&actions));
    }
    let actions = run.tell(|h| h.event(row("reveal")));
    let shown = actions.iter().find_map(|a| match a {
        Action::Reveal { path } => Some(path.clone()),
        _ => None,
    });
    if shown.as_ref() != Some(&written) {
        return Err(format!("revealed {shown:?}, not {written:?}"));
    }
    Ok(())
}

/// One that gets smaller at once.
fn small_png() -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, 32, 32);
    e.set_color(png::ColorType::Rgb);
    e.set_compression(png::Compression::NoCompression);
    let pixels = [7; 32 * 32 * 3];
    e.write_header().unwrap().write_image_data(&pixels).unwrap();
    out
}

/// Regression: each answer brought on another batch of requests, so that a list full of small files had more of them
/// open than the host allows, and it ended the plug-in.
#[test]
fn a_full_list_is_read_and_saved() {
    const FILES: usize = 500;
    let path = PathBuf::from("small.png");
    let bytes = small_png();
    let file = |i| Dropped {
        path: path.clone(),
        name: format!("{i}.png"),
        size: bytes.len() as u64,
    };
    let mut run = open();
    let actions = run.tell(|h| h.drop_files("drop", (0..FILES).map(file).collect()));
    let mut open = reads(&actions);
    let mut read = 0;
    while let Some(request) = open.pop() {
        read += 1;
        open.extend(reads(
            &run.tell(|h| h.file_read(request, data(&bytes), bytes.clone())),
        ));
    }
    assert_eq!(read, FILES);
    let actions = run.tell(|h| {
        h.event(Event::Clicked {
            id: "save_all".into(),
        })
    });
    let mut open = writes(&actions);
    let mut saved = 0;
    let mut last = Vec::new();
    while let Some((request, name)) = open.pop() {
        saved += 1;
        last = run.tell(|h| h.written(request, Ok(path.with_file_name(name))));
        open.extend(writes(&last));
    }
    assert_eq!(saved, FILES);
    assert!(rows(&last)
        .iter()
        .all(|r| r.subtitle.starts_with("已保存为")));
    println!("private memory: {} KB", run.memory() >> 10);
    run.quit();
}
