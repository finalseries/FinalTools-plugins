//! The release program run by FinalTools' own host (`ft-plugin-run`): files dropped on the panel become what was asked for,
//! in a process of its own that is gone afterwards.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::{OnceLock, PoisonError, RwLock};
use std::time::Duration;

use ft_plugin_guest::core::settings::Kind as Set;
use ft_plugin_guest::core::ui::{Event, Kind, ListRow, Tree};
use ft_plugin_run::host::{Action, Dropped, Record};
use ft_plugin_run::{build, workspace, Run};
use ring_link::Taken;

/// The program, built once per test run.
fn program() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| build("convert"))
}

/// Only one program at a time is asked by another ring: the test of that has none beside it.
static ALONE: RwLock<()> = RwLock::new(());

/// Without the menu: a FinalTools this computer has in use may have it, and there is only one.
fn open(program: &Path) -> Run {
    let without = |data: &Path| {
        std::fs::write(data.join("settings.json"), "{\"menu\": false}").unwrap();
    };
    let mut run = Run::start(program, without);
    run.tell(|h| h.open(Some(Record::Empty)));
    run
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
    let _here = ALONE.read().unwrap_or_else(PoisonError::into_inner);
    let folder = Folder::new("panel");
    let mut run = open(program());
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

/// A computer without FFmpeg, whatever this one has: none is found on the way there.
fn without_ffmpeg() -> Run {
    let program = program();
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs = std::env::split_paths(&path).filter(|d| !d.join("ffmpeg.exe").exists());
    std::env::set_var("PATH", std::env::join_paths(dirs).unwrap());
    open(program)
}

/// A second of a tone.
fn tone(folder: &Folder, name: &str) -> Dropped {
    let samples = (0..8000u32).flat_map(|n| ((n % 20 * 800) as i16).to_le_bytes());
    let mut wav = b"RIFF\xA4\x3E\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    wav.extend(8000u32.to_le_bytes());
    wav.extend(16000u32.to_le_bytes());
    wav.extend(b"\x02\0\x10\0data\x80\x3E\0\0");
    wav.extend(samples);
    let path = folder.0.join(name);
    std::fs::write(&path, &wav).unwrap();
    Dropped {
        name: name.into(),
        size: wav.len() as u64,
        path,
    }
}

#[test]
fn nothing_is_fetched_without_a_yes() {
    let _here = ALONE.read().unwrap_or_else(PoisonError::into_inner);
    let folder = Folder::new("asks");
    let mut run = without_ffmpeg();
    let seen = run.tell(|h| h.drop_files("files", vec![tone(&folder, "a.wav")]));
    tree(&mut run, seen, |t| t.find("make8").is_some());
    let seen = click(&mut run, "make8");
    let asks = tree(&mut run, seen, |t| t.find("fetch").is_some());
    assert_eq!(says(&asks, "asks"), "1 个文件在等 FFmpeg");
    let seen = click(&mut run, "not");
    tree(&mut run, seen, |t| t.find("fetch").is_none());
    assert_eq!(folder.names(), ["a.wav"]);
    run.quit();
}

#[test]
#[ignore = "fetches 37 MB from GitHub"]
fn after_a_yes_it_is_fetched_and_done() {
    let _here = ALONE.read().unwrap_or_else(PoisonError::into_inner);
    let folder = Folder::new("fetches");
    let mut run = without_ffmpeg();
    let seen = run.tell(|h| h.drop_files("files", vec![tone(&folder, "a.wav")]));
    tree(&mut run, seen, |t| t.find("make8").is_some());
    let seen = click(&mut run, "make8");
    tree(&mut run, seen, |t| t.find("fetch").is_some());
    let seen = click(&mut run, "fetch");
    let going = tree(&mut run, seen, |t| t.find("part").is_some());
    println!("{}", says(&going, "job"));
    let done = tree(&mut run, vec![], |t| {
        t.find("job").is_some() && t.find("part").is_none()
    });
    assert_eq!(says(&done, "job"), "已转成 MP3", "{:?}", rows(&done));
    assert_eq!(folder.names(), ["a.mp3", "a.wav"]);
    // It is there from now on.
    let done = made(&mut run, vec![tone(&folder, "b.wav")], "make8");
    assert_eq!(says(&done, "job"), "已转成 MP3");
    run.quit();
}

/// As many are being made into PNGs.
fn sixty(folder: &Folder) -> (Run, Vec<Action>) {
    let files: Vec<_> = (0..60)
        .map(|n| folder.copy("photo.jpg", &format!("{n:02}.jpg")))
        .collect();
    let mut run = open(program());
    let seen = run.tell(|h| h.drop_files("files", files));
    tree(&mut run, seen, |t| t.find("make1").is_some());
    let seen = click(&mut run, "make1");
    (run, seen)
}

#[test]
fn ending_in_the_middle_leaves_nothing_half_done() {
    let _here = ALONE.read().unwrap_or_else(PoisonError::into_inner);
    let folder = Folder::new("ended");
    let (mut run, seen) = sixty(&folder);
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
    let _here = ALONE.read().unwrap_or_else(PoisonError::into_inner);
    let folder = Folder::new("cancelled");
    let (mut run, seen) = sixty(&folder);
    tree(&mut run, seen, |t| t.find("cancel").is_some());
    let seen = click(&mut run, "cancel");
    let done = tree(&mut run, seen, |t| t.find("part").is_none());
    assert_eq!(says(&done, "job"), "已取消");
    assert!(folder.names().iter().all(|n| !n.ends_with(".part")));
    run.quit();
}

#[test]
fn documents_become_each_other() {
    let _here = ALONE.read().unwrap_or_else(PoisonError::into_inner);
    let folder = Folder::new("documents");
    let mut run = open(program());
    let notes = folder.0.join("笔记.md");
    std::fs::write(&notes, "# 标题\n\n一段**粗**字\n").unwrap();
    let drop = |path: PathBuf| Dropped {
        name: path.file_name().unwrap().to_str().unwrap().into(),
        size: std::fs::metadata(&path).unwrap().len(),
        path,
    };
    let done = made(&mut run, vec![drop(notes.clone())], "make12");
    assert_eq!(says(&done, "job"), "已转成 Word");
    std::fs::remove_file(&notes).unwrap();
    let done = made(&mut run, vec![drop(folder.0.join("笔记.docx"))], "make13");
    assert_eq!(rows(&done)[0].subtitle, "→ 笔记.md");
    let back = std::fs::read_to_string(&notes).unwrap();
    assert_eq!(back, "# 标题\n\n一段**粗**字\n");
    let old = folder.0.join("旧.docx");
    std::fs::write(&old, [0xD0, 0xCF, 0x11, 0xE0]).unwrap();
    let done = made(&mut run, vec![drop(old)], "make14");
    assert!(rows(&done)[0].subtitle.contains("密码"));
    assert_eq!(folder.names(), ["旧.docx", "笔记.docx", "笔记.md"]);
    run.quit();
}

/// What the last settings say of the ring: whether it can be switched here.
fn has_switch(seen: &[Action]) -> bool {
    let page = seen.iter().rev().find_map(|a| match a {
        Action::Settings { page, .. } => Some(page),
        _ => None,
    });
    let ring = page.expect("the settings").row("ring").unwrap();
    matches!(ring.kind, Set::Switch { .. })
}

#[test]
fn another_ring_hands_over_what_is_dropped_on_it() {
    let _here = ALONE.write().unwrap_or_else(PoisonError::into_inner);
    if std::env::var_os("CI").is_none() {
        return println!("not beside a FinalTools that is in use: set CI to try it");
    }
    let folder = Folder::new("link");
    let mut run = open(program());
    let photo = folder.copy("photo.webp", "照片.webp").path;
    let seen = run.tell(|h| h.open_settings(1, None));
    assert!(has_switch(&seen));
    run.tell(|h| h.close_settings());

    // This stands in for 快捷圆环.
    let here = ring_link::here().unwrap();
    let seen = run.tell(|h| h.open_settings(2, None));
    assert!(!has_switch(&seen));
    let files = [photo];
    let offers = ring_link::offers(ring_link::CONVERT, &files);
    println!("{offers:?}");
    let jpg = offers.iter().find(|o| o.name == "JPG").unwrap();
    let take = |id| ring_link::take(ring_link::CONVERT, &files, id, (0, 0));
    assert_eq!((take(200), take(jpg.id)), (Taken::No, Taken::Yes));
    let until = std::time::Instant::now() + Duration::from_secs(60);
    while folder.names() != ["照片.jpg", "照片.webp"] {
        assert!(std::time::Instant::now() < until, "{:?}", folder.names());
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(here);
    run.quit();
}

/// Whether it is in this person's part of the registry.
fn is_there(key: &str) -> bool {
    let key = format!(r"HKCU\Software\Classes\{key}");
    let mut asked = std::process::Command::new("reg");
    asked
        .args(["query", &key])
        .output()
        .unwrap()
        .status
        .success()
}

#[test]
fn the_menu_is_there_for_as_long_as_it_runs() {
    let _here = ALONE.read().unwrap_or_else(PoisonError::into_inner);
    if std::env::var_os("CI").is_none() {
        return println!("not beside a FinalTools that is in use: set CI to try it");
    }
    let dll = ft_plugin_run::build_dll("file-menu-shell");
    assert_eq!(dll.parent(), program().parent());
    let keys = [
        r"CLSID\{7c3e9d52-41b8-4f0a-9a6d-d2b05e8f1c34}\InprocServer32",
        r"*\shellex\ContextMenuHandlers\FinalTools.Files",
    ];
    let run = Run::open(program(), Record::Empty).0;
    assert!(keys.iter().all(|k| is_there(k)));
    run.quit();
    assert!(!keys.iter().any(|k| is_there(k)));
}
