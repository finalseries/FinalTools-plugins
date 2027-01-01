//! The release program run by FinalTools' own host (`ft-plugin-run`).
#![cfg(windows)]

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::PictureId;
use ft_plugin_guest::core::ui::{Kind, ListRow, Picture, Tree};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};
use history::sqlite::Database;

fn tree(actions: &[Action]) -> &Tree {
    let mut trees = actions.iter().filter_map(|a| match a {
        Action::Ui(tree) => Some(tree),
        _ => None,
    });
    trees.next_back().expect("a tree")
}

fn rows(tree: &Tree) -> &[ListRow] {
    match tree.find("pages").map(|n| &n.kind) {
        Some(Kind::List { rows }) => rows,
        _ => &[],
    }
}

/// How many pages were found, and no more than that of them.
fn state(tree: &Tree) -> String {
    match (rows(tree), tree.find("state").map(|n| &n.kind)) {
        ([], Some(Kind::Text { text, .. })) => text.clone(),
        ([.., last], _) if last.id == "more" => last.title.clone(),
        (rows, _) => format!("{} rows", rows.len()),
    }
}

/// The tree once the histories are read, which is the one after "正在读取" on a computer that is busy.
fn read(run: &mut Run, actions: &[Action]) -> Tree {
    let is_read = |tree: &Tree| tree.find("actions").is_some();
    let now = tree(actions);
    if is_read(now) {
        return now.clone();
    }
    let later = |a: &Action| matches!(a, Action::Ui(tree) if is_read(tree));
    match run.wait(Duration::from_secs(30), later) {
        Action::Ui(tree) => tree,
        other => panic!("{other:?}"),
    }
}

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// With a browser that is running, in a home folder made for this.
#[test]
fn it_finds_a_page_opens_again_and_ends() {
    let exe = build("history");
    let home = std::env::temp_dir().join(format!("ft-history-host-{}", std::process::id()));
    let home = Folder(home);
    let profile = home.0.join(r"Google\Chrome\User Data\Default");
    fs::create_dir_all(&profile).unwrap();
    let file = profile.join("History");
    fs::write(&file, b"").unwrap();
    let running = Database::open(file.to_str().unwrap(), true).unwrap();
    for sql in [
        "CREATE TABLE urls (url, title, last_visit_time INTEGER, hidden INTEGER, visit_count INTEGER)",
        "INSERT INTO urls VALUES ('https://a.b/', '第一页', 13400000000000000, 0, 1), ('https://c.d/', '第二页', 13400000001000000, 0, 1)",
        "PRAGMA locking_mode = EXCLUSIVE",
        "BEGIN EXCLUSIVE",
    ] {
        running.each(sql, |_| ()).unwrap();
    }
    let file = profile.join("Favicons");
    fs::write(&file, b"").unwrap();
    let icons = Database::open(file.to_str().unwrap(), true).unwrap();
    let icon: String = include_bytes!("../globe.png")
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    for sql in [
        "CREATE TABLE icon_mapping (page_url, icon_id INTEGER)",
        "CREATE TABLE favicon_bitmaps (icon_id INTEGER, image_data BLOB, width INTEGER)",
        "INSERT INTO icon_mapping VALUES ('https://a.b/other', 7)",
        &format!("INSERT INTO favicon_bitmaps VALUES (7, X'{icon}', 48)"),
        "PRAGMA locking_mode = EXCLUSIVE",
        "BEGIN EXCLUSIVE",
    ] {
        icons.each(sql, |_| ()).unwrap();
    }
    // The plug-in's process gets them from this one, whose only test this is.
    std::env::set_var("LOCALAPPDATA", &home.0);
    std::env::set_var("APPDATA", &home.0);

    let (mut run, actions) = Run::open(&exe, Record::Empty);
    let titles = |tree: &Tree| {
        rows(tree)
            .iter()
            .map(|r| r.title.clone())
            .collect::<Vec<_>>()
    };
    let first = read(&mut run, &actions);
    assert_eq!(titles(&first), ["第二页", "第一页"]);
    // The other page of the same site has a picture. It comes with the first tree, or soon after on a busy computer.
    let icon = |tree: &Tree| rows(tree).iter().map(|r| r.icon).collect::<Vec<_>>();
    let sent = |n| {
        let picture = PictureId(n);
        Some(Picture::Sent { picture })
    };
    if icon(&first) != [sent(0), sent(1)] {
        run.wait(
            Duration::from_secs(30),
            |a| matches!(a, Action::Ui(tree) if icon(tree) == [sent(0), sent(1)]),
        );
    }
    let actions = run.tell(|h| h.input("a.b"));
    assert_eq!(titles(tree(&actions)), ["第一页"]);
    for _ in 0..20 {
        run.tell(|h| h.close());
        let actions = run.tell(|h| h.open(Some(Record::Empty)));
        assert_eq!(rows(&read(&mut run, &actions)).len(), 2);
    }
    run.tell(|h| h.close());
    run.quit();
}

/// With this computer's own histories. It prints how many and how long, and no page.
#[test]
#[ignore = "reads the histories of this computer"]
fn how_long_it_takes_here() {
    let exe = build("history");
    let began = Instant::now();
    let (mut run, actions) = Run::open(&exe, Record::Empty);
    println!("first tree after {} ms", began.elapsed().as_millis());
    let whole = read(&mut run, &actions);
    println!(
        "the pages after {} ms: {}",
        began.elapsed().as_millis(),
        state(&whole)
    );
    if let Some(node) = whole.find("failed") {
        println!("{node:?}");
    }
    let mut pictures = actions
        .iter()
        .filter(|a| matches!(a, Action::Picture(_)))
        .count();
    if pictures == 0 {
        run.wait(Duration::from_secs(10), |a| matches!(a, Action::Picture(_)));
        pictures = 1;
    }
    println!(
        "{pictures} or more pictures after {} ms",
        began.elapsed().as_millis()
    );
    for text in ["g", "gi", "git", "github", "nothing has all of these words"] {
        let began = Instant::now();
        let actions = run.tell(|h| h.input(text));
        println!(
            "{text:?}: {:.1} ms, {}",
            began.elapsed().as_secs_f64() * 1e3,
            state(tree(&actions))
        );
    }
    println!("private memory: {} KB", run.memory() >> 10);
    run.tell(|h| h.close());
    run.quit();
}
