//! The release program run by FinalTools' own host (`ft-plugin-run`): its three processes, when each is there, and what is
//! left of them.
#![cfg(windows)]

use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::ui::{Event, Kind, Tree};
use ft_plugin_run::host::{Action, Dropped, Record};
use ft_plugin_run::{build, Run};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_TERMINATE,
};

const SOON: Duration = Duration::from_secs(10);
const NAME: &str = "preview-plugin.exe";

/// When a process began.
///
/// # Safety
/// The handle is open, and may ask.
unsafe fn born(process: HANDLE) -> Option<u64> {
    let [mut born, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: as the caller says; the times outlive the call.
    unsafe { GetProcessTimes(process, &mut born, &mut ended, &mut kernel, &mut user) }.ok()?;
    Some(u64::from(born.dwHighDateTime) << 32 | u64::from(born.dwLowDateTime))
}

fn birth(id: u32) -> Option<u64> {
    // SAFETY: the handle is closed.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let born = born(process);
        let _ = CloseHandle(process);
        born
    }
}

/// A process, by its number and when it began: the number alone is given again.
type Process = (u32, u64);

/// Those there are, each with the number of the one that started it.
fn all() -> Vec<(Process, u32, String)> {
    let mut all = Vec::new();
    // SAFETY: the structure says how long it is, and the snapshot is closed.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap();
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..PROCESSENTRY32W::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let name = entry.szExeFile.split(|&c| c == 0).next().unwrap();
            let id = entry.th32ProcessID;
            if let Some(began) = birth(id) {
                let name = String::from_utf16_lossy(name);
                all.push(((id, began), entry.th32ParentProcessID, name));
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    all
}

/// The plug-in's processes that `parent` started, and no other of that name on the computer.
fn started_by(parent: Process) -> Vec<Process> {
    let mut found = all();
    found.retain(|((_, began), of, name)| *of == parent.0 && *began >= parent.1 && name == NAME);
    found.into_iter().map(|(process, ..)| process).collect()
}

fn gone(processes: &[Process]) -> bool {
    !all().iter().any(|(p, ..)| processes.contains(p))
}

/// The preview that `plugin` started, and its readers.
fn preview_of(plugin: Process) -> (Process, Vec<Process>) {
    let previews = started_by(plugin);
    assert_eq!(previews.len(), 1, "{previews:?}");
    (previews[0], started_by(previews[0]))
}

fn end((id, began): Process) {
    let rights = PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION;
    // SAFETY: the handle is closed. As long as it is open the number is this process's, and that is the one that is meant.
    unsafe {
        let process = OpenProcess(rights, false, id).unwrap();
        assert_eq!(born(process), Some(began), "it ended before");
        TerminateProcess(process, 9).unwrap();
        let _ = CloseHandle(process);
    }
}

fn until(what: &str, limit: Duration, done: impl Fn() -> bool) {
    let by = Instant::now() + limit;
    while !done() {
        assert!(Instant::now() < by, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn says(tree: &Tree, id: &str) -> String {
    match tree.find(id).map(|n| &n.kind) {
        Some(Kind::Text { text, .. }) => text.clone(),
        _ => String::new(),
    }
}

fn drop_file(run: &mut Run, path: &Path) {
    let file = Dropped {
        path: path.into(),
        name: path.file_name().unwrap().to_str().unwrap().into(),
        size: 0,
    };
    run.tell(|h| h.drop_files("file", vec![file]));
}

/// The first tree that is as `enough` says.
fn tree(run: &mut Run, enough: impl Fn(&Tree) -> bool) -> Tree {
    let is_it = |a: &Action| matches!(a, Action::Ui(tree) if enough(tree));
    match run.wait(SOON, is_it) {
        Action::Ui(tree) => tree,
        _ => unreachable!(),
    }
}

/// The button that looks at the file again.
fn retry(tree: &Tree) -> Option<String> {
    let Kind::Column { children } = &tree.root.kind else {
        return None;
    };
    let mut ids = children.iter().map(|n| &n.id);
    ids.find(|id| id.starts_with("reload.")).cloned()
}

fn read(tree: &Tree, bytes: usize) -> bool {
    says(tree, "content") == format!("已读取 {bytes} 字节")
}

#[test]
fn it_reads_what_is_dropped_and_leaves_nobody_and_nothing() {
    let exe = build("preview");
    let here = (std::process::id(), birth(std::process::id()).unwrap());
    // One that is not there yet: it is removed with what is in it.
    let folder = (0..)
        .map(|n| std::env::temp_dir().join(format!("preview-host-{}-{n}", std::process::id())))
        .find(|folder| match std::fs::create_dir(folder) {
            Ok(()) => true,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
            Err(e) => panic!("{}: {e}", folder.display()),
        })
        .unwrap();
    let file = |name: &str, bytes: &[u8]| {
        let path = folder.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    };
    let mut large = b"\x89PNG\r\n\x1a\n\0".to_vec();
    large.resize(3_000_000, 1);
    let large = file("private-large.png", &large);
    let small = file("private-small.txt", b"hello");
    let locked = file("private-locked.png", b"\x89PNG\r\n\x1a\n\0");

    // In the background it is alone, small, and without a file.
    let mut data = PathBuf::new();
    let mut run = Run::start(&exe, |at| data = at.into());
    std::thread::sleep(Duration::from_secs(1));
    let plugins = started_by(here);
    assert_eq!(plugins.len(), 1);
    let plugin = plugins[0];
    assert_eq!(started_by(plugin), []);
    let memory = run.memory();
    println!("at rest {} KB", memory >> 10);
    assert!(memory < 10 << 20);

    run.tell(|h| h.open(Some(Record::Empty)));
    let began = Instant::now();
    drop_file(&mut run, &large);
    tree(&mut run, |t| read(t, 3_000_000));
    println!("the first file after {:?}", began.elapsed());
    let began = Instant::now();
    drop_file(&mut run, &small);
    tree(&mut run, |t| read(t, 5));
    println!("the next one after {:?}", began.elapsed());

    let alone = |path: &Path| {
        let mut options = std::fs::File::options();
        options.read(true).share_mode(0).open(path)
    };
    let held = alone(&locked).unwrap();
    drop_file(&mut run, &locked);
    let view = tree(&mut run, |t| retry(t).is_some());
    println!("{}", says(&view, "note0"));
    drop(held);
    let id = retry(&view).unwrap();
    run.tell(|h| h.event(Event::Clicked { id }));
    tree(&mut run, |t| read(t, 9));

    // The preview breaks: that is said, and the next file is shown by a new one.
    let by = Instant::now() + SOON;
    let (preview, readers) = loop {
        let (preview, readers) = preview_of(plugin);
        if !readers.is_empty() {
            break (preview, readers);
        }
        assert!(Instant::now() < by, "one waits for the next file");
        std::thread::sleep(Duration::from_millis(10));
    };
    end(preview);
    tree(&mut run, |t| says(t, "says").contains("意外结束"));
    until("its readers end with it", SOON, || {
        gone(&readers) && started_by(preview).is_empty()
    });
    drop_file(&mut run, &small);
    tree(&mut run, |t| read(t, 5));

    // Closed, all but the plug-in is gone within two seconds, and the files are free.
    let (preview, mut left) = preview_of(plugin);
    left.push(preview);
    run.tell(|h| h.close());
    until("closed", Duration::from_secs(2), || gone(&left));
    assert!(!gone(&[plugin]));
    for path in [&large, &small, &locked] {
        alone(path).unwrap();
    }

    let mut left = String::new();
    for entry in std::fs::read_dir(&data).unwrap() {
        let path = entry.unwrap().path();
        assert_eq!(
            path.file_name().unwrap(),
            "problems",
            "nothing else is kept"
        );
        for entry in std::fs::read_dir(path).unwrap() {
            left += &std::fs::read_to_string(entry.unwrap().path()).unwrap();
        }
    }
    println!("{left}");
    assert!(left.contains("png") && !left.contains("private"), "{left}");

    // It is told to end with a preview open.
    run.tell(|h| h.open(Some(Record::Empty)));
    drop_file(&mut run, &large);
    tree(&mut run, |t| read(t, 3_000_000));
    let (preview, mut left) = preview_of(plugin);
    left.extend([plugin, preview]);
    run.quit();
    until("nobody is left", SOON, || gone(&left));

    // The plug-in itself breaks.
    let (mut run, _) = Run::open(&exe, Record::Empty);
    drop_file(&mut run, &large);
    tree(&mut run, |t| read(t, 3_000_000));
    let plugin = started_by(here)[0];
    let (preview, mut left) = preview_of(plugin);
    left.push(preview);
    end(plugin);
    until("they end with it", SOON, || gone(&left));
    drop(run);
    std::fs::remove_dir_all(&folder).unwrap();
}
