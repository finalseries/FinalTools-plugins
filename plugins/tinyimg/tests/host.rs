//! The release program run by FinalTools' own host (`ft-plugin-run`): pictures dropped on it are there beside the originals
//! a moment later, and the panel answers meanwhile. The times are printed (`cargo test -p tinyimg --test host --
//! --nocapture`).
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use ft_plugin_guest::core::settings::{Page, Value};
use ft_plugin_guest::core::ui::{Event, Kind, ListRow, Tree};
use ft_plugin_run::host::{Action, Dropped, Record};
use ft_plugin_run::{build, workspace, Run};

/// The program, built once per test run.
fn program() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| build("tinyimg"))
}

/// A folder that goes with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let name = format!("tinyimg-host-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir(&path).unwrap();
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dropped(path: PathBuf) -> Dropped {
    Dropped {
        name: path.file_name().unwrap().to_string_lossy().into_owned(),
        size: std::fs::metadata(&path).unwrap().len(),
        path,
    }
}

fn rows(tree: &Tree) -> &[ListRow] {
    match tree.find("files").map(|n| &n.kind) {
        Some(Kind::List { rows }) => rows,
        _ => &[],
    }
}

/// More than any of this takes.
const LONG: Duration = Duration::from_secs(120);

/// The first tree that is as asked: among `seen`, what the plug-in did while it was told something, or to come.
fn tree(run: &mut Run, seen: Vec<Action>, wanted: impl Fn(&Tree) -> bool) -> Tree {
    let wanted = |a: &Action| matches!(a, Action::Ui(tree) if wanted(tree));
    let action = seen.into_iter().find(|a| wanted(a));
    match action.unwrap_or_else(|| run.wait(LONG, wanted)) {
        Action::Ui(tree) => tree,
        other => panic!("{other:?}"),
    }
}

/// The first tree with every picture finished.
fn finished(run: &mut Run, seen: Vec<Action>) -> Tree {
    tree(run, seen, |tree| {
        !rows(tree).is_empty() && tree.find("progress").is_none()
    })
}

#[test]
fn every_test_picture_is_compressed_beside_its_original() {
    const NAMES: [&str; 5] = [
        "photo.jpg",
        "screenshot.png",
        "icon.png",
        "gradient.png",
        "photo.webp",
    ];
    for (level, results) in [("balanced", 4), ("smaller", 4), ("lossless", 2)] {
        let dir = Folder::new(level);
        let files = NAMES.map(|name| {
            let to = dir.0.join(name);
            std::fs::copy(workspace().join("testdata").join(name), &to).unwrap();
            dropped(to)
        });
        let mut run = Run::open(program(), Record::Empty).0;
        run.tell(|h| h.event(Event::Clicked { id: level.into() }));
        let started = Instant::now();
        let seen = run.tell(|h| h.drop_files("drop", files.into()));
        let tree = finished(&mut run, seen);
        println!("{level}: {} ms", started.elapsed().as_millis());
        for row in rows(&tree) {
            println!("  {}: {} {}", row.title, row.subtitle, row.right);
            assert!(!row.subtitle.starts_with("失败"), "{row:?}");
        }
        let written = std::fs::read_dir(&dir.0).unwrap().count() - NAMES.len();
        assert_eq!(written, results, "{level}");
        run.quit();
    }
}

/// The last page of the settings that was sent.
fn page(seen: &[Action]) -> &Page {
    let page = seen.iter().rev().find_map(|a| match a {
        Action::Settings { page, .. } => Some(&**page),
        _ => None,
    });
    page.expect("a page")
}

#[test]
fn its_settings_are_in_one_place_with_either_finaltools() {
    let mut run = Run::start(program(), |_| ());
    let seen = run.tell(|h| h.open_settings(1, Some(Record::Empty)));
    assert!(page(&seen).row("place").is_some());
    let replace = Value::Chosen("replace".into());
    let seen = run.tell(|h| assert_eq!(h.set("place", replace), None));
    assert!(page(&seen).trouble.is_none());
    let kept = seen.iter().any(|a| matches!(a, Action::Save { .. }));
    assert!(kept, "it is kept though there is no panel");
    let seen = run.tell(|h| h.open(Some(Record::Empty)));
    let open = tree(&mut run, seen, |tree| tree.find("balanced").is_some());
    assert!(open.find("replace").is_none() && open.find("cloud").is_none());
    run.tell(|h| h.close_settings());
    run.tell(|h| h.close());
    let seen = run.tell(|h| h.open(Some(Record::Empty)));
    let alone = tree(&mut run, seen, |tree| tree.find("balanced").is_some());
    assert!(alone.find("replace").is_none() && alone.find("cloud").is_none());
    run.quit();
    let mut run = Run::start_before_settings(program(), |_| ());
    let seen = run.tell(|h| h.open(Some(Record::Empty)));
    tree(&mut run, seen, |tree| tree.find("replace").is_some());
    run.quit();
}

/// Regression: the pictures were compressed on the thread that answers FinalTools, so that nothing on the panel moved
/// until the last one was done.
#[test]
fn a_full_list_goes_by_while_the_panel_answers() {
    const FILES: usize = 200;
    let dir = Folder::new("many");
    let picture = workspace().join("testdata/icon.png");
    let files: Vec<Dropped> = (0..FILES)
        .map(|i| {
            let to = dir.0.join(format!("{i}.png"));
            std::fs::copy(&picture, &to).unwrap();
            dropped(to)
        })
        .collect();
    let mut run = Run::open(program(), Record::Empty).0;
    let started = Instant::now();
    let mut seen = run.tell(|h| h.drop_files("drop", files));
    let mut slowest = Duration::ZERO;
    for text in ["2", "20", "200", "200k", ""] {
        let asked = Instant::now();
        seen.extend(run.tell(|h| h.input(text)));
        slowest = slowest.max(asked.elapsed());
    }
    let busy = run.memory() >> 20;
    let tree = finished(&mut run, seen);
    println!(
        "{FILES} pictures: {} ms, the slowest answer {} ms, {busy} MB at work, {} MB after",
        started.elapsed().as_millis(),
        slowest.as_millis(),
        run.memory() >> 20
    );
    assert!(rows(&tree).iter().all(|r| r.right.starts_with('−')));
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 2 * FILES);
    assert!(slowest < Duration::from_secs(1), "{slowest:?}");
    run.quit();
}

/// A panel closed in the middle leaves whole files only.
#[test]
fn ending_in_the_middle_leaves_no_half_file() {
    let dir = Folder::new("ended");
    let files: Vec<Dropped> = (0..40)
        .map(|i| {
            let to = dir.0.join(format!("{i}.png"));
            std::fs::copy(workspace().join("testdata/icon.png"), &to).unwrap();
            dropped(to)
        })
        .collect();
    let mut run = Run::open(program(), Record::Empty).0;
    let seen = run.tell(|h| h.drop_files("drop", files));
    tree(&mut run, seen, |tree| {
        rows(tree).iter().any(|r| r.right.starts_with('−'))
    });
    run.quit();
    for entry in std::fs::read_dir(&dir.0).unwrap() {
        let path = entry.unwrap().path();
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.ends_with(b"IEND\xAE\x42\x60\x82"), "{path:?}");
    }
}
