//! What is said of what has no content: folders, drives, shortcuts, and what Windows calls things.
#![cfg(windows)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use common::*;
use safe_read::facts::{About, Aim, Bin, Count, Counting, Drive, DriveKind, Fact, Halt, Tree};
use safe_read::{Place, Reason, Selected, State, View, Why};
use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_TYPE_BYTE, PIPE_WAIT,
};

const LONG: Duration = Duration::from_secs(70);

fn folder_of(preview: &Preview, path: &Path) -> View {
    preview.choose(Selected::Folder(path.to_path_buf()));
    preview.until(LONG, settled)
}

fn tree_of(view: &View) -> Option<(Count, Counting)> {
    match &view.state {
        State::Card(card) => match &card.about {
            About::Folder(Tree::Counted(count, counting)) => Some((*count, *counting)),
            _ => None,
        },
        _ => None,
    }
}

fn tree(view: &View) -> (Count, Counting) {
    tree_of(view).unwrap_or_else(|| panic!("{:?}", brief(view)))
}

/// Everything below, with when it was changed.
fn all_below(folder: &Path) -> BTreeMap<PathBuf, (u32, u64, SystemTime)> {
    let mut all = BTreeMap::new();
    let mut todo = vec![folder.to_path_buf()];
    while let Some(folder) = todo.pop() {
        for one in fs::read_dir(folder).unwrap() {
            let one = one.unwrap();
            // Of the thing itself: what its folder says of it may be older.
            let about = fs::symlink_metadata(one.path()).unwrap();
            let what = (
                about.file_attributes(),
                about.len(),
                about.modified().unwrap(),
            );
            all.insert(one.path(), what);
            if about.is_dir() && !about.is_symlink() {
                todo.push(one.path());
            }
        }
    }
    all
}

#[test]
fn a_folder_is_counted_with_all_that_is_below_and_stays_as_it_is() {
    let folder = Folder::new("folder.plan");
    let preview = Preview::new();
    fs::create_dir_all(folder.path(r"a\b")).unwrap();
    folder.file("one.txt", "12345");
    folder.file(r"a\two.txt", "123");
    folder.file(r"a\b\none", "");
    fs::hard_link(folder.path("one.txt"), folder.path(r"a\same.txt")).unwrap();
    // In a circle, and to a place outside with more in it.
    junction(&folder.path(r"a\b\up"), &folder.0);
    let outside = Folder::new("outside");
    outside.file("many", "123456789");
    junction(&folder.path("out"), &outside.0);

    let before = all_below(&folder.path("a"));
    let view = folder_of(&preview, &folder.0);
    preview.previewer.close();
    assert_eq!(before, all_below(&folder.path("a")));
    let (count, counting) = tree(&view);
    let all = Count {
        files: 4,
        folders: 4,
        // Each name of the one file for itself.
        bytes: 13,
        links: 2,
        ..Count::default()
    };
    assert_eq!((count, counting), (all, Counting::Whole));
    let card = card(&view);
    assert_eq!(card.why, None);
    assert!(matches!(card.modified, Fact::Is(_)));
    assert!(matches!(&card.kind, Fact::Is(kind) if !kind.is_empty()));
    assert!(card.icon.as_ref().is_some_and(|i| i.side >= 48));
    assert_eq!((view.action(), view.notes()), (None, vec![]));

    // A link to a folder is that folder, chosen as what it is or not.
    let link = outside.path("link");
    junction(&link, &folder.path("a"));
    let through = tree(&folder_of(&preview, &link)).0;
    assert_eq!((through.files, through.folders, through.links), (3, 2, 1));
    assert_eq!(tree(&preview.show(&link)).0, through);
    // Nothing in it.
    fs::create_dir(folder.path("empty")).unwrap();
    let view = folder_of(&preview, &folder.path("empty"));
    assert_eq!(tree(&view), (Count::default(), Counting::Whole));
}

/// Whether both have an icon, and the same. Windows makes it anew now and then, and a few dots are a shade lighter then.
fn look_the_same(one: &View, other: &View) -> bool {
    let (Some(one), Some(other)) = (&card(one).icon, &card(other).icon) else {
        return false;
    };
    let mut dots = one.dots.iter().zip(&*other.dots);
    one.side == other.side && dots.all(|(a, b)| a.abs_diff(*b) <= 4)
}

#[test]
fn how_a_folder_wants_to_look_is_not_looked_for() {
    use std::os::windows::fs::{symlink_dir, symlink_file};
    let folder = Folder::new("own");
    let preview = Preview::new();
    let plain = folder.path("plain");
    let own = folder.path("own");
    fs::create_dir(&plain).unwrap();
    fs::create_dir(&own).unwrap();
    let far = r"\\no-such-computer.invalid\share\a.ico";
    let wants = format!("[.ShellClassInfo]\r\nIconResource={far},0\r\n");
    fs::write(own.join("desktop.ini"), wants).unwrap();
    // Windows reads it only of such a folder.
    let done = std::process::Command::new("attrib")
        .arg("+r")
        .arg(&own)
        .status();
    assert!(done.unwrap().success());
    let began = Instant::now();
    let (own_view, plain) = (folder_of(&preview, &own), folder_of(&preview, &plain));
    assert!(look_the_same(&own_view, &plain));
    // What leads to another computer is counted, and nobody goes there.
    if symlink_file(far, own.join("far.ico")).is_err() {
        return cannot("this person may not make links");
    }
    symlink_dir(r"\\no-such-computer.invalid\share", own.join("far")).unwrap();
    let (count, counting) = tree(&folder_of(&preview, &own));
    assert_eq!((count.files, count.folders, count.links), (2, 1, 2));
    assert_eq!(counting, Counting::Whole);
    assert!(began.elapsed() < Duration::from_secs(3));
}

#[test]
fn what_may_not_be_listed_is_counted_as_that() {
    if !as_everybody("what_may_not_be_listed_is_counted_as_that") {
        return;
    }
    let folder = Folder::new("closed");
    let preview = Preview::new();
    let closed = folder.path("closed");
    fs::create_dir(&closed).unwrap();
    folder.file(r"closed\unseen", "123");
    folder.file("seen", "12");
    let user = std::env::var("USERNAME").unwrap();
    let icacls = |args: &[&str]| {
        let done = std::process::Command::new("icacls")
            .arg(&closed)
            .args(args)
            .output();
        done.unwrap().status.success()
    };
    if !icacls(&["/deny", &format!("{user}:(RD)")]) {
        return cannot("rights cannot be taken away here");
    }
    let outer = folder_of(&preview, &folder.0);
    let inner = folder_of(&preview, &closed);
    assert!(icacls(&["/remove:d", &user]));
    let count = Count {
        files: 1,
        folders: 1,
        bytes: 2,
        closed: 1,
        ..Count::default()
    };
    assert_eq!(tree(&outer), (count, Counting::Whole));
    // Of the folder itself there are no numbers, and not even a "no less than none".
    let about = About::Folder(Tree::Closed(Reason::NoPermission));
    assert_eq!(card(&inner).about, about);
}

#[test]
fn a_thousand_levels_are_counted() {
    let folder = Folder::new("deep");
    let preview = Preview::new();
    let mut path = PathBuf::from(format!(r"\\?\{}", folder.0.display()));
    for _ in 0..1_000 {
        path.push("d");
    }
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("f"), "123").unwrap();
    let (count, counting) = tree(&folder_of(&preview, &folder.0));
    assert_eq!((count.files, count.folders, count.bytes), (1, 1_000, 3));
    assert_eq!(counting, Counting::Whole);
}

#[test]
fn a_folder_that_changes_while_it_is_counted_comes_to_an_end() {
    let folder = Folder::new("changes");
    let preview = Preview::new();
    for n in 0..200 {
        fs::create_dir_all(folder.path(&format!("{n}\\sub"))).unwrap();
    }
    let root = folder.0.clone();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stopped = stop.clone();
    let changes = std::thread::spawn(move || {
        let mut n = 0;
        while !stopped.load(std::sync::atomic::Ordering::Relaxed) {
            n += 1;
            let sub = root.join(format!("{}\\sub", n % 200));
            // Refused while it is being listed: then the next.
            let _ = fs::remove_dir(&sub);
            let _ = fs::create_dir(&sub);
            let _ = fs::write(sub.join("f"), "1");
            let _ = fs::remove_file(sub.join("f"));
        }
    });
    for _ in 0..10 {
        let (count, counting) = tree(&folder_of(&preview, &folder.0));
        assert_eq!(counting, Counting::Whole);
        assert!((200..=400).contains(&count.folders), "{count:?}");
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    changes.join().unwrap();
}

/// Makes so many empty files, a thousand to a folder.
fn fill(folder: &Path, files: usize) {
    std::thread::scope(|scope| {
        for thread in 0..8 {
            scope.spawn(move || {
                for n in (thread..files.div_ceil(1_000)).step_by(8) {
                    let sub = folder.join(n.to_string());
                    fs::create_dir(&sub).unwrap();
                    for file in n * 1_000..files.min((n + 1) * 1_000) {
                        fs::File::create(sub.join(file.to_string())).unwrap();
                    }
                }
            });
        }
    });
}

#[test]
fn the_card_is_there_before_all_is_counted() {
    let folder = Folder::new("many");
    let preview = Preview::new();
    fill(&folder.0, 20_000);
    let began = Instant::now();
    preview.choose(Selected::Folder(folder.0.clone()));
    let is_card = |v: &View| matches!(v.state, State::Card(_));
    let first = preview.until(SOON, is_card);
    println!("the card after {:?}", began.elapsed());
    assert!(began.elapsed() < Duration::from_secs(1));
    assert_eq!(tree(&first).1, Counting::Going);
    let view = preview.until(LONG, settled);
    println!("20,020 counted after {:?}", began.elapsed());
    let (count, counting) = tree(&view);
    assert_eq!((count.files, count.folders), (20_000, 20));
    assert_eq!(counting, Counting::Whole);
}

/// Takes a minute or two and half a million files: `cargo test -p safe-read --test cards -- --ignored --nocapture`.
#[test]
#[ignore = "makes 600,000 files"]
fn half_a_million_are_counted_and_no_more() {
    let folder = Folder::new("half-a-million");
    let preview = Preview::new();
    let made = Instant::now();
    // With their folders one less than the most.
    fill(&folder.0, 499_499);
    println!("made after {:?}", made.elapsed());
    let count = |whole: Counting, items: u64| {
        let began = Instant::now();
        let (count, counting) = tree(&folder_of(&preview, &folder.0));
        println!("{} after {:?}", count.items(), began.elapsed());
        assert_eq!((count.items(), counting), (items, whole));
    };
    count(Counting::Whole, 499_999);
    folder.file("one more", "");
    count(Counting::Stopped(Halt::Items), 500_000);
    fs::create_dir(folder.path("more")).unwrap();
    fill(&folder.path("more"), 100_000);
    count(Counting::Stopped(Halt::Items), 500_000);
    // Left while it is counted: the next shows as soon as ever.
    let good = folder.file("good.png", png(100, 1));
    preview.show(&good);
    let began = Instant::now();
    preview.show(&good);
    let alone = began.elapsed();
    preview.choose(Selected::Folder(folder.0.clone()));
    let going = |v: &View| matches!(tree_of(v), Some((c, Counting::Going)) if c.files > 0);
    preview.until(SOON, going);
    let began = Instant::now();
    assert_eq!(content(&preview.show(&good)), png(100, 1));
    let took = began.elapsed();
    println!("left for a file, which showed after {took:?}, and alone after {alone:?}");
    assert!(took < alone + Duration::from_millis(200));
}

/// A place that notices whoever so much as asks after it: a pipe of this test's, which anybody who opens the path, or
/// asks Windows what is there, is connected to.
struct Nobody {
    path: String,
    came: Arc<AtomicBool>,
    closing: Arc<AtomicBool>,
    waiting: std::thread::JoinHandle<()>,
}

impl Nobody {
    fn new(name: &str) -> Nobody {
        let path = format!(r"\\.\pipe\safe-read-{name}-{}", std::process::id());
        let (came, closing) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        let (is_there, there) = channel();
        let (name, noticed, over) = (HSTRING::from(&path), came.clone(), closing.clone());
        let waiting = std::thread::spawn(move || {
            // SAFETY: a pipe of this name is made here and closed below, and nothing else is pointed to.
            unsafe {
                let kind = PIPE_TYPE_BYTE | PIPE_WAIT;
                let pipe = CreateNamedPipeW(&name, PIPE_ACCESS_DUPLEX, kind, 1, 0, 0, 0, None);
                assert_ne!(pipe, INVALID_HANDLE_VALUE);
                is_there.send(()).unwrap();
                let connected = ConnectNamedPipe(pipe, None)
                    .map_or_else(|e| e.code() == ERROR_PIPE_CONNECTED.to_hresult(), |()| true);
                if connected && !over.load(Ordering::Acquire) {
                    noticed.store(true, Ordering::Release);
                }
                CloseHandle(pipe).unwrap();
            }
        });
        there.recv().unwrap();
        Nobody {
            path,
            came,
            closing,
            waiting,
        }
    }

    /// Whether anybody came by, and the end of the pipe.
    fn anybody(self) -> bool {
        self.closing.store(true, Ordering::Release);
        // The test itself, to let the pipe go; or nobody, if somebody came before.
        let _ = fs::File::open(&self.path);
        self.waiting.join().unwrap();
        self.came.load(Ordering::Acquire)
    }
}

#[test]
fn a_shortcut_says_where_it_leads_and_nobody_goes_there() {
    let folder = Folder::new("shortcuts");
    let preview = Preview::new();
    let nobody = Nobody::new("there");
    let there = nobody.path.clone();
    // As Windows itself writes them.
    let script = r#"$s=New-Object -ComObject WScript.Shell;
         $a=$s.CreateShortcut("$env:SHORTCUTS\near.lnk");$a.TargetPath="$env:windir\notepad.exe";
         $a.Arguments='/p  "x y"';$a.Save();
         $a=$s.CreateShortcut("$env:SHORTCUTS\none.lnk");$a.TargetPath='C:\no such\file.txt';$a.Save()"#;
    let done = std::process::Command::new("powershell")
        .env("SHORTCUTS", &folder.0)
        .args(["-NoProfile", "-Command", script])
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
    folder.file(
        "there.url",
        format!("[InternetShortcut]\r\nURL=file:{there}\r\n"),
    );
    let aim = |name: &str| {
        let view = preview.show(folder.path(name));
        assert_eq!((why(&view), view.action()), (Why::Shortcut, None));
        assert!(matches!(card(&view).size, Fact::Is(_)));
        match &card(&view).about {
            About::Shortcut(Aim::At { targets, arguments }) => {
                (targets.join("|").to_lowercase(), arguments.clone())
            }
            about => panic!("{name}: {about:?}"),
        }
    };
    let (target, arguments) = aim("near.lnk");
    assert!(target.ends_with(r"\windows\notepad.exe"), "{target}");
    assert_eq!(arguments.as_deref(), Some("/p  \"x y\""));
    // Windows wrote down only how to get there from the shortcut.
    let (target, _) = aim("none.lnk");
    assert!(target.ends_with(r"\no such\file.txt"), "{target}");
    assert_eq!(aim("there.url"), (format!("file:{there}"), None));
    assert!(!nobody.anybody(), "somebody went there");

    // Broken, or not a shortcut at all.
    let whole = fs::read(folder.path("near.lnk")).unwrap();
    for (name, bytes, aim) in [
        ("cut.lnk", &whole[..90], Aim::Damaged),
        ("text.lnk", b"nothing", Aim::Damaged),
        ("large.lnk", &vec![0; (1 << 20) + 1], Aim::TooLarge),
    ] {
        let view = preview.show(folder.file(name, bytes));
        assert_eq!(card(&view).about, About::Shortcut(aim), "{name}");
    }
}

#[test]
fn drives_say_how_much_is_left_and_the_numbers_go_together() {
    let preview = Preview::new();
    let check = |drive: &Drive| {
        let Fact::Is(space) = &drive.space else {
            panic!("{drive:?}")
        };
        assert!(space.total > 0, "{space:?}");
        assert!(space.total >= space.free && space.free >= space.available);
        assert!(space.limited || space.free == space.available);
    };
    let system = std::env::var("SystemDrive").unwrap();
    let view = folder_of(&preview, Path::new(&format!(r"{system}\")));
    let About::Drive(drive) = &card(&view).about else {
        panic!("{:?}", brief(&view))
    };
    assert_eq!((&drive.name, drive.kind), (&system, DriveKind::Fixed));
    check(drive);
    assert_eq!(card(&view).why, None);
    assert!(card(&view).icon.is_some());

    let gone = ('D'..='Z')
        .rev()
        .find(|d| !Path::new(&format!("{d}:\\")).exists());
    let view = folder_of(&preview, Path::new(&format!(r"{}:\", gone.unwrap())));
    let Why::Drive(_) = why(&view) else {
        panic!("{:?}", brief(&view))
    };
    assert!(view.action().is_some());

    let place = |place| {
        let name = "x".into();
        preview.choose(Selected::Place { place, name });
        preview.until(SOON, settled)
    };
    let view = place(Place::Computer);
    let About::Computer(drives) = &card(&view).about else {
        panic!("{:?}", brief(&view))
    };
    println!("{drives:#?}");
    let of = drives.iter().find(|d| d.name == system).unwrap();
    check(of);
    // The network is not asked.
    let far = drives.iter().filter(|d| d.kind == DriveKind::Network);
    assert!(far.into_iter().all(|d| d.space == Fact::Unknown));
    let view = place(Place::Bin);
    assert!(card(&view).icon.is_some());
    match &card(&view).about {
        About::Bin(Fact::Is(Bin { items, bytes })) => println!("{items} items, {bytes} bytes"),
        about => panic!("{about:?}"),
    }
}

#[test]
fn what_is_on_no_disk_is_called_what_a_file_so_named_is() {
    let folder = Folder::new("kinds");
    let preview = Preview::new();
    let there = preview.show(folder.file("a.exe", "MZ\0\0"));
    assert_eq!(why(&there), Why::Unsupported(None));
    let name = "b.exe".into();
    preview.choose(Selected::Item {
        name,
        size: Some(3),
        modified: None,
    });
    let item = preview.until(SOON, settled);
    assert_eq!(card(&there).kind, card(&item).kind);
    assert!(look_the_same(&there, &item));
    // A file that says how it wants to look is not asked.
    let own = std::env::current_exe().unwrap();
    let own = preview.show(own);
    assert_eq!(card(&own).kind, card(&item).kind);
    assert!(look_the_same(&own, &item));
    let other = preview.show(folder.file("a.dll", "MZ\0\0"));
    assert!(!look_the_same(&other, &item));
}
