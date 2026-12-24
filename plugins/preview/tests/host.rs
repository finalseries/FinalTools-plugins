//! The release program run by FinalTools' own host (`ft-plugin-run`): its three processes, when each is there, and what is
//! left of them.
#![cfg(windows)]

use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::ui::{Event, Kind, Tree};
use ft_plugin_run::host::{Action, Dropped, Record};
use ft_plugin_run::{build, Run};
use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_TERMINATE,
};

const SOON: Duration = Duration::from_secs(10);
const NAME: &str = "preview-plugin.exe";

fn birth(id: u32) -> Option<u64> {
    let [mut born, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: the handle is closed.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let got = GetProcessTimes(process, &mut born, &mut ended, &mut kernel, &mut user);
        let _ = CloseHandle(process);
        got.ok()?;
    }
    Some(u64::from(born.dwHighDateTime) << 32 | u64::from(born.dwLowDateTime))
}

/// The plug-in's processes that began after `since`, the first one first. Only this test runs the program.
fn processes(since: u64) -> Vec<u32> {
    let mut found = Vec::new();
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
            if String::from_utf16_lossy(name) == NAME {
                found.extend(birth(entry.th32ProcessID).map(|at| (at, entry.th32ProcessID)));
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    found.retain(|(at, _)| *at >= since);
    found.sort_unstable();
    found.into_iter().map(|(_, id)| id).collect()
}

fn end(id: u32) {
    // SAFETY: the handle is closed. The process is one of this test's.
    unsafe {
        let process = OpenProcess(PROCESS_TERMINATE, false, id).unwrap();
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

fn read(tree: &Tree, bytes: usize) -> bool {
    says(tree, "content") == format!("已读取 {bytes} 字节")
}

#[test]
fn it_reads_what_is_dropped_and_leaves_nobody_and_nothing() {
    let exe = build("preview");
    let here = birth(std::process::id()).unwrap();
    let folder = std::env::temp_dir().join(format!("preview-host-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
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
    assert_eq!(processes(here).len(), 1);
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
    let view = tree(&mut run, |t| t.find("reload").is_some());
    println!("{}", says(&view, "note0"));
    drop(held);
    let press = |id: &str| Event::Clicked { id: id.into() };
    run.tell(|h| h.event(press("reload")));
    tree(&mut run, |t| read(t, 9));

    // The preview breaks: that is said, and the next file is shown by a new one.
    end(processes(here)[1]);
    tree(&mut run, |t| says(t, "says").contains("意外结束"));
    until("its reader ends with it", SOON, || {
        processes(here).len() == 1
    });
    drop_file(&mut run, &small);
    tree(&mut run, |t| read(t, 5));

    // Closed, all but the plug-in is gone within two seconds, and the files are free.
    run.tell(|h| h.close());
    until("closed", Duration::from_secs(2), || {
        processes(here).len() == 1
    });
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
    run.quit();
    until("nobody is left", SOON, || processes(here).is_empty());

    // The plug-in itself breaks.
    let (mut run, _) = Run::open(&exe, Record::Empty);
    drop_file(&mut run, &large);
    tree(&mut run, |t| read(t, 3_000_000));
    end(processes(here)[0]);
    until("they end with it", SOON, || processes(here).is_empty());
    drop(run);
    std::fs::remove_dir_all(&folder).unwrap();
}
