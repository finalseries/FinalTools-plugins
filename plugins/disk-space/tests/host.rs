//! The release program run by FinalTools' own host (`ft-plugin-run`): it reads a folder of the test's own. Nothing is moved.
#![cfg(windows)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use ft_plugin_guest::core::ui::{Event, Kind, ListRow, Rings, Tree};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};

/// A folder that goes with the test.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        let name = format!("disk-space-host-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir(&path).unwrap();
        Folder(path)
    }

    fn file(&self, name: &str, size: usize) {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![7; size]).unwrap();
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

fn rings(tree: &Tree) -> Option<&Rings> {
    match tree.find("rings").map(|n| &n.kind) {
        Some(Kind::Rings(rings)) => Some(rings),
        _ => None,
    }
}

fn rows(tree: &Tree) -> &[ListRow] {
    match tree.find("list").map(|n| &n.kind) {
        Some(Kind::List { rows }) => rows,
        _ => &[],
    }
}

fn titles(tree: &Tree) -> Vec<&str> {
    rows(tree).iter().map(|r| r.title.as_str()).collect()
}

fn press(run: &mut Run, tree: &Tree, title: &str) -> Vec<Action> {
    let row = rows(tree).iter().find(|r| r.title == title).unwrap();
    let (list, row) = ("list".into(), row.id.clone());
    run.tell(|h| h.event(Event::RowClicked { list, row }))
}

fn go(run: &mut Run) -> Vec<Action> {
    let (id, action) = ("actions".into(), "go".into());
    run.tell(|h| h.event(Event::Acted { id, action }))
}

#[test]
fn a_folder_is_read_and_looked_through() {
    let folder = Folder::new();
    folder.file(r"films\old\first.mp4", 6 << 20);
    folder.file(r"films\second.mp4", 3 << 20);
    folder.file("Note.bin", 2 << 20);
    let path = folder.0.to_str().unwrap().to_string();

    let exe = build("disk-space");
    let (mut run, seen) = Run::open(&exe, Record::Empty);
    tree(&mut run, seen, |t| t.find("drives").is_some());
    let quiet = run.memory();
    run.tell(|h| h.input(&path));
    let seen = go(&mut run);
    let first = tree(&mut run, seen, |t| rings(t).is_some_and(|r| !r.busy));
    assert_eq!(titles(&first), ["films", "Note.bin"]);
    let shown = rings(&first).unwrap();
    assert_eq!((shown.value.as_str(), shown.back), ("11 MB", false));
    assert_eq!(shown.note, "3 个文件");
    assert!(shown.slices.iter().any(|s| s.label == "first.mp4"));

    let seen = press(&mut run, &first, "films");
    let films = tree(&mut run, seen, |t| rings(t).is_some_and(|r| r.back));
    assert_eq!(titles(&films), ["old", "second.mp4"]);
    let seen = press(&mut run, &films, "second.mp4");
    let marked = tree(&mut run, seen, |t| {
        rings(t).is_some_and(|r| !r.chosen.is_empty())
    });
    let said = marked.actions().unwrap().1;
    assert!(said.iter().any(|a| a.label == "把“second.mp4”移到回收站"));
    // The question comes up over what Windows says of the file, and is answered with no.
    let id = "move".into();
    let seen = run.tell(|h| h.event(Event::Clicked { id }));
    tree(&mut run, seen, |t| t.find("question").is_some());
    let (id, action) = ("actions".into(), "no".into());
    let seen = run.tell(|h| h.event(Event::Acted { id, action }));
    tree(&mut run, seen, |t| t.find("question").is_none());
    let id = "rings".into();
    let seen = run.tell(|h| h.event(Event::Clicked { id }));
    tree(&mut run, seen, |t| rings(t).is_some_and(|r| !r.back));

    // Another panel begins at the drives again.
    run.tell(|h| h.close());
    let seen = run.tell(|h| h.open(Some(Record::Empty)));
    tree(&mut run, seen, |t| t.find("drives").is_some());
    println!(
        "{} KB at first, {} KB after",
        quiet >> 10,
        run.memory() >> 10
    );
    run.quit();
}

/// With the drive Windows is on, which takes longer than this: closed in the middle, the program is done at once.
#[test]
fn it_ends_in_the_middle_of_a_drive() {
    let exe = build("disk-space");
    let (mut run, seen) = Run::open(&exe, Record::Empty);
    tree(&mut run, seen, |t| t.find("drives").is_some());
    let seen = go(&mut run);
    tree(&mut run, seen, |t| {
        rings(t).is_some_and(|r| !r.slices.is_empty())
    });
    let began = Instant::now();
    run.tell(|h| h.close());
    println!("closed after {} ms", began.elapsed().as_millis());
    run.quit();
}

/// With this computer's own drive. It prints how much and how long, and no names.
#[test]
#[ignore = "reads the whole drive of this computer"]
fn how_long_it_takes_here() {
    let exe = build("disk-space");
    let (mut run, seen) = Run::open(&exe, Record::Empty);
    tree(&mut run, seen, |t| t.find("drives").is_some());
    let began = Instant::now();
    let mut seen = go(&mut run);
    let (mut trees, mut last) = (0, None);
    // On a computer that is busy it takes minutes.
    while last.as_ref().is_none_or(|r: &Rings| r.busy) {
        let next = tree(&mut run, seen, |t| rings(t).is_some());
        seen = Vec::new();
        trees += 1;
        last = rings(&next).cloned();
    }
    let last = last.unwrap();
    println!(
        "{} s, {trees} trees, {}, {}, {} slices, not found: {:?}",
        began.elapsed().as_secs(),
        last.value,
        last.note,
        last.slices.len(),
        last.slices
            .iter()
            .find(|s| s.id == "other")
            .map(|s| &s.value)
    );
    // What has something in it is a folder, and the first ring comes first.
    let within = last.slices.iter().filter_map(|s| s.within).min();
    if let Some(folder) = within.map(|n| last.slices[n as usize].id.clone()) {
        let began = Instant::now();
        let (id, slice) = ("rings".into(), folder);
        let seen = run.tell(|h| h.event(Event::SliceClicked { id, slice }));
        let open = tree(&mut run, seen, |t| rings(t).is_some_and(|r| r.back));
        let slices = rings(&open).unwrap().slices.len();
        println!(
            "opened after {} ms: {} rows, {slices} slices",
            began.elapsed().as_millis(),
            rows(&open).len()
        );
    }
    println!("{} MB", run.memory() >> 20);
    run.quit();
}
