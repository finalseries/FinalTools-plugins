//! The whole of it from outside: the memory of this process and of those it starts, which those are, and whom they talk to.
//! One test alone, so that nobody else's are among them.
#![cfg(windows)]

mod common;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use safe_read::{Previewer, Selected, State, View};
use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// When a process began, or none if it is not for this one to know.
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

/// The processes this one started, and those they did. A number is given again once its process is gone, so one that says
/// it is a child of theirs and is older than this one is somebody else's.
fn descendants() -> Vec<(u32, String)> {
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
            let name = String::from_utf16_lossy(name);
            all.push((entry.th32ProcessID, entry.th32ParentProcessID, name));
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    let start = birth(std::process::id()).unwrap();
    let mut found: Vec<(u32, String)> = Vec::new();
    let mut from = vec![std::process::id()];
    while let Some(parent) = from.pop() {
        for (id, _, name) in all.iter().filter(|(id, p, _)| {
            *p == parent && *id != parent && birth(*id).is_some_and(|b| b >= start)
        }) {
            from.push(*id);
            found.push((*id, name.clone()));
        }
    }
    found
}

/// The memory in use that is this process's and its descendants' alone.
fn memory() -> u64 {
    let ids = descendants().into_iter().map(|(id, _)| id);
    let of = |id: u32| {
        // SAFETY: the handle is closed, and the structure is the one its size says.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
            let mut counters = PROCESS_MEMORY_COUNTERS_EX2::default();
            let size = size_of_val(&counters) as u32;
            let got = GetProcessMemoryInfo(process, std::ptr::from_mut(&mut counters).cast(), size);
            let _ = CloseHandle(process);
            got.ok()?;
            Some(counters.PrivateWorkingSetSize as u64)
        }
    };
    ids.chain([std::process::id()]).filter_map(of).sum()
}

/// Who has a TCP connection or waits for one, over IPv4 and IPv6.
fn talkers() -> BTreeSet<u32> {
    let mut ids = BTreeSet::new();
    // The process is the last number of a row of the one, and of the other.
    for (family, row, at) in [(2, 24, 20), (23, 56, 52)] {
        let mut table = vec![0_u8; 1 << 20];
        let mut size = table.len() as u32;
        // SAFETY: the table is as long as is said.
        let done = unsafe {
            GetExtendedTcpTable(
                Some(table.as_mut_ptr().cast()),
                &mut size,
                false,
                family,
                TCP_TABLE_OWNER_PID_ALL,
                0,
            )
        };
        assert_eq!(done, 0);
        let number = |at: usize| u32::from_le_bytes(*table[at..].first_chunk().unwrap());
        for n in 0..number(0) as usize {
            ids.insert(number(4 + n * row + at));
        }
    }
    ids
}

fn show(previewer: &Previewer, seen: &Mutex<Option<View>>, path: &std::path::Path) {
    *seen.lock().unwrap() = None;
    previewer.select(Selected::File(path.into()));
    for _ in 0..3_000 {
        if seen.lock().unwrap().as_ref().is_some_and(settled) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("{path:?} does not end");
}

/// What Windows kept of crashes of the worker's, wherever it does for this person or for all.
fn dumps() -> usize {
    let base = |name| PathBuf::from(std::env::var_os(name).unwrap());
    let kept = [
        base("LOCALAPPDATA").join("CrashDumps"),
        base("LOCALAPPDATA").join(r"Microsoft\Windows\WER\ReportArchive"),
        base("LOCALAPPDATA").join(r"Microsoft\Windows\WER\ReportQueue"),
        base("PROGRAMDATA").join(r"Microsoft\Windows\WER\ReportArchive"),
        base("PROGRAMDATA").join(r"Microsoft\Windows\WER\ReportQueue"),
    ];
    kept.iter()
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .flat_map(|dir| dir.filter_map(Result::ok))
        .filter(|e| e.file_name().to_string_lossy().contains("safe-read"))
        .count()
}

const MB: u64 = 1 << 20;

#[test]
fn memory_comes_back_and_nobody_else_is_there() {
    let folder = Folder::new("whole");
    let mut files = vec![
        folder.file("large.png", png(40 << 20, 1)),
        folder.file(
            "large.jpg",
            [b"\xFF\xD8\xFF".as_slice(), &png(32 << 20, 2)].concat(),
        ),
        folder.file("a.txt", "http://example.com/ <script>go()</script>"),
        folder.file("a.gif", b"GIF89a\0 http://example.com/"),
        folder.file("a.zip", b"PK\x03\x04\0"),
        folder.path("none.png"),
    ];
    for how in ["abort", "wild", "panic", "start"] {
        files.push(folder.file(&format!("a.{how}"), how));
    }
    std::thread::sleep(Duration::from_secs(2));
    let (dumps_before, at_rest) = (dumps(), memory());

    let (over, most) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicU64::new(0)),
    );
    let (ended, peak) = (over.clone(), most.clone());
    let watcher = std::thread::spawn(move || {
        let mut names = BTreeSet::new();
        while !ended.load(Ordering::Relaxed) {
            let now = descendants();
            let talk = talkers();
            assert!(!now.iter().any(|(id, _)| talk.contains(id)), "{now:?}");
            names.extend(now.into_iter().map(|(_, name)| name));
            peak.fetch_max(memory(), Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(10));
        }
        names
    });

    // As the preview's own process would live: from the first file to the close.
    let round = || {
        assert!(!watcher.is_finished(), "see above");
        let seen = Arc::new(Mutex::new(None));
        let to = seen.clone();
        let previewer = Previewer::start(config(), move |view| {
            *to.lock().unwrap() = Some(view);
        })
        .unwrap();
        for path in &files {
            show(&previewer, &seen, path);
        }
        show(&previewer, &seen, &files[0]);
        let held: u64 = match &seen.lock().unwrap().as_ref().unwrap().state {
            State::Content(c) => c.parts.iter().map(|p| p.len() as u64).sum(),
            state => panic!("{state:?}"),
        };
        assert_eq!(held, 32 * MB);
        previewer.close();
    };
    let ten_seconds = || {
        std::thread::sleep(Duration::from_secs(10));
        assert_eq!(descendants(), [], "nobody is left");
        memory()
    };
    round();
    let once = ten_seconds();
    (1..10).for_each(|_| round());
    let ten = ten_seconds();
    (10..50).for_each(|_| round());
    let fifty = ten_seconds();
    over.store(true, Ordering::Relaxed);
    let names = watcher.join().unwrap();
    let most = most.load(Ordering::Relaxed);

    let mb = |n: u64| format!("{:.1} MB", n as f64 / MB as f64);
    println!(
        "at rest {}, at most {}, after the 1st {}, the 10th {}, the 50th {}",
        mb(at_rest),
        mb(most),
        mb(once),
        mb(ten),
        mb(fifty)
    );
    assert!(once <= at_rest + 10 * MB);
    assert!(ten <= at_rest + 10 * MB);
    assert!(fifty <= ten + 4 * MB);
    assert!(most <= at_rest + 300 * MB);
    // Windows itself has a look at a process that aborted (`WerFault.exe`), and is to keep nothing of it.
    let windows = |name: &String| name.eq_ignore_ascii_case("WerFault.exe");
    let started: Vec<_> = names.into_iter().filter(|n| !windows(n)).collect();
    assert_eq!(started, ["safe-read-test-worker.exe"]);
    assert_eq!(dumps(), dumps_before);
}
