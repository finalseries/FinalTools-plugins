//! The release program run by FinalTools' own host (`ft-plugin-run`): files dropped on the panel become what was asked for,
//! in a process of its own that is gone afterwards.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use ft_plugin_guest::core::ui::{Event, Kind, ListRow, Tree};
use ft_plugin_run::host::{Action, Dropped, Record};
use ft_plugin_run::{build, workspace, Run};

/// The program, built once per test run.
fn program() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| build("convert"))
}

/// A folder that goes with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let name = format!("convert-host-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir(&path).unwrap();
        Folder(path)
    }

    fn copy(&self, from: &str, to: &str) -> Dropped {
        let path = self.0.join(to);
        std::fs::copy(workspace().join("testdata").join(from), &path).unwrap();
        Dropped {
            name: to.into(),
            size: std::fs::metadata(&path).unwrap().len(),
            path,
        }
    }

    fn names(&self) -> Vec<String> {
        let all = std::fs::read_dir(&self.0).unwrap();
        let mut all: Vec<_> = all
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        all.sort();
        all
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The first tree that is as asked: among `seen`, what the plug-in did while it was told something, or to come.
fn tree(run: &mut Run, seen: Vec<Action>, wanted: impl Fn(&Tree) -> bool) -> Tree {
    let wanted = |a: &Action| matches!(a, Action::Ui(tree) if wanted(tree));
    let action = seen.into_iter().find(|a| wanted(a));
    match action.unwrap_or_else(|| run.wait(Duration::from_secs(60), wanted)) {
        Action::Ui(tree) => tree,
        other => panic!("{other:?}"),
    }
}

fn click(run: &mut Run, id: &str) -> Vec<Action> {
    run.tell(|h| h.event(Event::Clicked { id: id.into() }))
}

fn rows(tree: &Tree) -> &[ListRow] {
    match tree.find("done").map(|n| &n.kind) {
        Some(Kind::List { rows }) => rows,
        _ => &[],
    }
}

fn says(tree: &Tree, id: &str) -> String {
    match tree.find(id).map(|n| &n.kind) {
        Some(Kind::Text { text, .. }) => text.clone(),
        _ => String::new(),
    }
}

/// Drops them, presses that button, and waits for the end.
fn made(run: &mut Run, files: Vec<Dropped>, button: &str) -> Tree {
    let seen = run.tell(|h| h.drop_files("files", files));
    tree(run, seen, |t| t.find(button).is_some());
    let seen = click(run, button);
    tree(run, seen, |t| {
        t.find("job").is_some() && t.find("part").is_none()
    })
}

#[test]
fn files_on_the_panel_become_what_was_asked_for() {
    let folder = Folder::new("panel");
    let mut run = Run::open(program(), Record::Empty).0;
    let quiet = run.memory();
    let photo = folder.copy("photo.webp", "照片 1.webp");
    let done = made(&mut run, vec![photo], "make0");
    assert_eq!(says(&done, "job"), "已转成 JPG");
    assert_eq!(rows(&done)[0].subtitle, "→ 照片 1.jpg");

    let files = ["photo.jpg", "icon.png"]
        .map(|n| folder.copy(n, n))
        .to_vec();
    let done = made(&mut run, files, "make3");
    assert_eq!(says(&done, "job"), "已转成一个 PDF");
    assert_eq!(rows(&done).len(), 1);

    std::fs::write(folder.0.join("broken.png"), "none").unwrap();
    let broken = Dropped {
        name: "broken.png".into(),
        size: 4,
        path: folder.0.join("broken.png"),
    };
    let good = folder.copy("photo.jpg", "other.jpg");
    let done = made(&mut run, vec![good, broken], "make2");
    assert_eq!(says(&done, "job"), "有 1 个没有转成");
    // What went wrong comes first.
    assert_eq!(rows(&done)[0].title, "broken.png");
    assert_eq!(rows(&done)[0].subtitle, "内容不是能认出的图片或 PDF");
    assert_eq!(
        folder.names(),
        [
            "broken.png",
            // One of all has the name of the first in their order, whichever was dropped first.
            "icon.pdf",
            "icon.png",
            "other.jpg",
            "other.pdf",
            "photo.jpg",
            "照片 1.jpg",
            "照片 1.webp",
        ]
    );
    println!(
        "{} KB at first, {} KB after",
        quiet >> 10,
        run.memory() >> 10
    );
    assert!(run.memory() < 10 << 20);
    run.quit();
}

#[test]
fn ending_in_the_middle_leaves_nothing_half_done() {
    let folder = Folder::new("ended");
    let files: Vec<_> = (0..60)
        .map(|n| folder.copy("photo.jpg", &format!("{n:02}.jpg")))
        .collect();
    let mut run = Run::open(program(), Record::Empty).0;
    let seen = run.tell(|h| h.drop_files("files", files));
    tree(&mut run, seen, |t| t.find("make1").is_some());
    let seen = click(&mut run, "make1");
    tree(&mut run, seen, |t| {
        rows(t).iter().any(|r| r.subtitle.starts_with('→'))
    });
    run.quit();
    let names = folder.names();
    let done = names.iter().filter(|n| n.ends_with(".png")).count();
    println!("{done} of 60 were done");
    assert_eq!(names.len(), 60 + done, "{names:?}");
    for name in names.iter().filter(|n| n.ends_with(".png")) {
        let bytes = std::fs::read(folder.0.join(name)).unwrap();
        assert!(bytes.ends_with(b"IEND\xAE\x42\x60\x82"), "{name}");
    }
}

#[test]
fn cancelled_from_the_panel() {
    let folder = Folder::new("cancelled");
    let files: Vec<_> = (0..60)
        .map(|n| folder.copy("photo.jpg", &format!("{n:02}.jpg")))
        .collect();
    let mut run = Run::open(program(), Record::Empty).0;
    let seen = run.tell(|h| h.drop_files("files", files));
    tree(&mut run, seen, |t| t.find("make1").is_some());
    let seen = click(&mut run, "make1");
    tree(&mut run, seen, |t| t.find("cancel").is_some());
    let seen = click(&mut run, "cancel");
    let done = tree(&mut run, seen, |t| t.find("part").is_none());
    assert_eq!(says(&done, "job"), "已取消");
    assert!(folder.names().iter().all(|n| !n.ends_with(".part")));
    run.quit();
}
