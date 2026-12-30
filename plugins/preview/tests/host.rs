//! The release program run by FinalTools' own host (`ft-plugin-run`): its processes, when each is there, and what is left of
//! them.
#![cfg(windows)]

mod common;

use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use common::{is_seen, press, process_of, shows, switch, tree, until, windows, SOON};
use ft_plugin_guest::core::ui::{Event, Kind, Tree};
use ft_plugin_run::host::{Action, Dropped, Record};
use ft_plugin_run::{build, Run};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HWND};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_TERMINATE,
};

const NAME: &str = "preview-plugin.exe";

/// The plug-in is found by its name among all that this process started, so one test at a time has one.
static ONE: Mutex<()> = Mutex::new(());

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

/// The process with the windows that `plugin` started, as soon as it is there.
fn preview_of(plugin: Process) -> Process {
    until("a preview", SOON, || started_by(plugin).len() == 1);
    started_by(plugin)[0]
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

/// Has the file shown beside the results. The window it says and why there is none, as soon as either is said.
fn beside(run: &mut Run, number: u32, path: &Path) -> (HWND, String) {
    let path = path.as_os_str().encode_wide().collect();
    let received = run.tell(|h| h.preview(number, false, path));
    let is_it = |a: &Action| matches!(a, Action::Preview { number: n, .. } if *n == number);
    let said = received.into_iter().find(is_it);
    // On a busy computer a film may take as long as its reader is given.
    match said.unwrap_or_else(|| run.wait(SOON * 3, is_it)) {
        Action::Preview {
            window, trouble, ..
        } => (HWND(window as *mut _), trouble),
        other => panic!("{other:?}"),
    }
}

/// Each has its place in the archive before the list of them.
fn zip(name: &str, content: &str) -> Vec<u8> {
    let long = |n: usize| (n as u32).to_le_bytes();
    // The version, no flags, stored, a time, no sum, how large it is packed and not, and how long its name is.
    let same = |version: &[u8]| {
        let mut same = [version, &[0, 0, 0, 0, 0, 0, 0x21, 0x58, 0, 0, 0, 0]].concat();
        same.extend([long(content.len()), long(content.len()), long(name.len())].concat());
        same
    };
    let entry = [
        b"PK\x03\x04",
        &same(&[20, 0])[..],
        name.as_bytes(),
        content.as_bytes(),
    ]
    .concat();
    let mut list = [b"PK\x01\x02", &same(&[20, 0, 20, 0])[..]].concat();
    list.extend([0; 14]);
    list.extend(name.as_bytes());
    let end = [
        &b"PK\x05\x06\0\0\0\0\x01\0\x01\0"[..],
        &long(list.len()),
        &long(entry.len()),
    ];
    [entry, list, end.concat(), vec![0, 0]].concat()
}

/// Two empty pages.
fn pdf() -> Vec<u8> {
    let page = "<</Type /Page /Parent 2 0 R /MediaBox [0 0 600 800]>>";
    let all = [
        "<</Type /Catalog /Pages 2 0 R>>",
        "<</Type /Pages /Count 2 /Kids [3 0 R 4 0 R]>>",
        page,
        page,
    ];
    let (mut file, mut table) = (String::from("%PDF-1.4\n"), String::new());
    for (n, object) in all.iter().enumerate() {
        table += &format!("{:010} 00000 n \n", file.len());
        file += &format!("{} 0 obj\n{object}\nendobj\n", n + 1);
    }
    let at = file.len();
    file += &format!("xref\n0 5\n0000000000 65535 f \n{table}");
    file += &format!("trailer\n<</Size 5 /Root 1 0 R>>\nstartxref\n{at}\n%%EOF\n");
    file.into()
}

#[test]
fn it_shows_what_is_dropped_and_leaves_nobody_and_nothing() {
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let exe = build("preview");
    let here = (std::process::id(), birth(std::process::id()).unwrap());
    // One that is not there yet: it is removed with what is in it.
    let folder = common::folder::create("host");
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
    let picture = file(
        "private-picture.png",
        include_bytes!("../../volume/icon.png"),
    );

    // Known by its extension alone: the picture above, behind the 22 bytes that say so.
    // <https://learn.microsoft.com/en-us/previous-versions/ms997538(v=msdn.10)>
    let inside = include_bytes!("../../volume/icon.png");
    let mut icon = b"\0\0\x01\0\x01\0\0\0\0\0\x01\0\x20\0".to_vec();
    icon.extend((inside.len() as u32).to_le_bytes());
    icon.extend(22_u32.to_le_bytes());
    icon.extend(inside);
    let icon = file("private-icon.ico", &icon);

    // An archive with one stored file in it, written down byte by byte.
    // <https://pkware.cachefly.net/webdocs/casestudies/APPNOTE.TXT>
    let list = file(
        "private-list.zip",
        &zip("folder/private-needle.txt", "needle"),
    );
    let pages = file("private-pages.pdf", &pdf());
    let document = file("private-document.md", b"# One\n\n- [x] two\n");
    // Two kinds of files that have the same extension.
    let code = file("private-code.ts", b"export const a: number = 1;\n");
    let film = file(
        "private-film.ts",
        include_bytes!("../../../crates/preview-media/samples/film.ts"),
    );

    // In the background it is small, and without a file. It hears the keys, and so far nobody could be told that its
    // settings are none.
    let mut data = PathBuf::new();
    let mut run = Run::start(&exe, |at| {
        data = at.into();
        std::fs::write(data.join("settings.json"), "not mine").unwrap();
    });
    std::thread::sleep(Duration::from_secs(1));
    let plugins = started_by(here);
    assert_eq!(plugins.len(), 1);
    let plugin = plugins[0];
    let memory = run.memory();
    println!("at rest {} KB", memory >> 10);
    assert!(memory < 10 << 20);
    // One waits for the first Space, with nothing to be seen, and is small as well.
    let waits = preview_of(plugin);
    assert_eq!(windows(waits.0), []);
    assert_eq!(started_by(waits), []);
    let memory = own_memory(waits);
    println!("the one that waits {} KB", memory >> 10);
    assert!(memory < 3 << 20);

    let said = run.tell(|h| h.open(Some(Record::Empty)));
    let is_told = |a: &Action| matches!(a, Action::Notify { text, .. } if text.contains("已损坏"));
    assert!(said.iter().any(is_told), "{said:?}");
    let Some(Action::Ui(view)) = said.last() else {
        panic!("{said:?}");
    };
    assert!(view.find("understood").is_some());
    assert!(view.find("retry").is_none(), "it hears the keys");
    let id = "understood".into();
    let received = run.tell(|h| h.event(Event::Clicked { id }));
    tree(&mut run, &received, |t| t.find("trouble").is_none());
    // Whoever uses this computer meanwhile may press Space.
    switch(&mut run, "on", false);
    until("none waits", SOON, || gone(&[waits]));
    let began = Instant::now();
    drop_file(&mut run, &large);
    let (preview, _) = preview_of(plugin);
    let window = shows(preview, &["private-large.png", "3,000,000 字节"]);
    println!("the first file after {:?}", began.elapsed());
    let began = Instant::now();
    drop_file(&mut run, &small);
    let read = ["private-small.txt", "共 1 行。编码 UTF-8"];
    assert_eq!(shows(preview, &read), window, "in the same one");
    println!("the next one after {:?}", began.elapsed());
    let began = Instant::now();
    drop_file(&mut run, &picture);
    shows(
        preview,
        &["private-picture.png", "宽 256、高 256 像素", "PNG", "100%"],
    );
    println!("a picture after {:?}", began.elapsed());
    drop_file(&mut run, &icon);
    shows(
        preview,
        &["private-icon.ico", "宽 256、高 256 像素", "ICO", "100%"],
    );

    drop_file(&mut run, &list);
    let words = [
        "private-list.zip",
        "ZIP · ",
        "1 个文件 · 1 个文件夹",
        "6 字节",
    ];
    shows(preview, &words);
    drop_file(&mut run, &pages);
    shows(
        preview,
        &["private-pages.pdf", "PDF 文档。第 1 页，共 2 页", "%"],
    );

    // It is typeset first, and as it is written if that is wanted.
    drop_file(&mut run, &document);
    let typeset = [
        "private-document.md",
        "。排版。第 1 行起，共 3 行。编码 UTF-8",
    ];
    assert_eq!(shows(preview, &typeset), window);
    press(window, "原始文字");
    shows(preview, &["private-document.md", "。原始文字。第 1 行起"]);

    drop_file(&mut run, &code);
    shows(preview, &["private-code.ts", "共 1 行。编码 UTF-8"]);

    let alone = |path: &Path| {
        let mut options = std::fs::File::options();
        options.read(true).share_mode(0).open(path)
    };
    let held = alone(&locked).unwrap();
    drop_file(&mut run, &locked);
    shows(preview, &["private-locked.png", "其他程序使用"]);
    drop(held);
    press(window, "重试");
    shows(preview, &["private-locked.png", "大小：9 字节"]);
    // One that is pinned stays as it is, and the next is in another.
    press(window, "固定");
    shows(preview, &["private-locked.png", "已固定"]);
    drop_file(&mut run, &small);
    assert_ne!(shows(preview, &read), window);

    // The preview breaks: that is said, and the next file is shown by a new one.
    let preview = preview_of(plugin);
    end(preview);
    tree(&mut run, &[], |t| says(t, "broken").contains("意外结束"));
    until("all it started ends with it", SOON, || {
        started_by(preview).is_empty()
    });
    drop_file(&mut run, &small);
    let preview = preview_of(plugin);
    let window = shows(preview.0, &read);

    // It outlives the panel. Closed, all but the plug-in is gone within two seconds, and the files are free.
    run.tell(|h| h.close());
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(windows(preview.0), [window]);
    press(window, "关闭");
    until("closed", Duration::from_secs(2), || {
        gone(&[preview]) && started_by(preview).is_empty()
    });
    assert!(!gone(&[plugin]));
    for path in [
        &large, &small, &locked, &picture, &list, &pages, &code, &film,
    ] {
        alone(path).unwrap();
    }

    let mut left = String::new();
    let mut names = Vec::new();
    let mut folders = vec![data.clone()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            left += &std::fs::read_to_string(&path).unwrap();
            names.push(path.file_name().unwrap().to_str().unwrap().to_string());
        }
    }
    println!("{names:?} {left}");
    names.retain(|n| n != "settings.json" && !n.starts_with("settings.damaged-"));
    assert_eq!(
        names.len(),
        1,
        "only the problems beside the settings: {names:?}"
    );
    assert!(left.contains("not mine"), "what was damaged is kept");
    assert!(left.contains(r#""enabled": false"#));
    assert!(left.contains("png") && !left.contains("private"), "{left}");
    assert!(!left.contains("needle"), "{left}");

    // It is told to end with two windows open.
    run.tell(|h| h.open(Some(Record::Empty)));
    drop_file(&mut run, &large);
    let preview = preview_of(plugin);
    let window = shows(preview.0, &["3,000,000 字节"]);
    press(window, "固定");
    drop_file(&mut run, &small);
    shows(preview.0, &read);
    let both = windows(preview.0);
    assert_eq!(both.len(), 2);
    // The one beside the results is in the same process, and neither has to do with the other. Nobody sees it here.
    let (third, trouble) = beside(&mut run, 1, &picture);
    assert_eq!((process_of(third), trouble.as_str()), (preview.0, ""));
    assert!(common::says(third).contains("private-picture.png"));
    run.tell(|h| h.preview_over());
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(windows(preview.0), both);
    beside(&mut run, 2, &picture);
    both.into_iter().for_each(|window| press(window, "关闭"));
    until("both are closed", SOON, || windows(preview.0).is_empty());
    let (window, _) = beside(&mut run, 3, &small);
    assert_eq!(process_of(window), preview.0, "it stays for the third");
    run.quit();
    until("nobody is left", SOON, || gone(&[plugin, preview]));

    // The plug-in itself breaks.
    let quiet = r#"{"version":1,"enabled":false,"hold":true,"skip":[],"likings":{"media.mute":1}}"#;
    let mut run = Run::start(&exe, |at| {
        std::fs::write(at.join("settings.json"), quiet).unwrap();
    });
    run.tell(|h| h.open(Some(Record::Empty)));
    drop_file(&mut run, &large);
    let plugin = started_by(here)[0];
    let preview = preview_of(plugin);
    shows(preview.0, &["3,000,000 字节"]);

    // Nobody hears it: that it was liked so has come all the way.
    drop_file(&mut run, &film);
    let has = |words: &str| {
        let window = windows(preview.0).first().copied();
        window.is_some_and(|window| common::says(window).contains(words))
    };
    until("the film", SOON, || {
        // Some editions of Windows come without a player.
        has("视频。宽 160、高 90 像素") || has("没有影音播放功能")
    });
    if has("视频") {
        assert!(has("private-film.ts"));
        let window = windows(preview.0)[0];
        let names = common::buttons(window);
        // Without anything to be heard on there is nothing to mute.
        if names.iter().any(|name| name.starts_with("静音")) {
            assert!(names.contains(&"静音（M）：已开启".into()), "{names:?}");
        }
        assert!(names.contains(&"循环（L）：已关闭".into()), "{names:?}");
    }
    end(plugin);
    until("they end with it", SOON, || gone(&[preview]));
    drop(run);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// All of it without a window that anybody sees: FinalTools would show the one it is told of.
#[test]
fn it_shows_a_file_beside_the_results() {
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let exe = build("preview");
    let here = (std::process::id(), birth(std::process::id()).unwrap());
    let folder = common::folder::create("beside");
    let file = |name: &str, bytes: &[u8]| {
        let path = folder.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    };
    let small = file("private-small.txt", b"hello");
    let picture = file(
        "private-picture.png",
        include_bytes!("../../volume/icon.png"),
    );
    let skipped = file("private-skipped.log", b"secret");
    let film = file(
        "private-film.ts",
        include_bytes!("../../../crates/preview-media/samples/film.ts"),
    );
    // Whoever uses this computer meanwhile may press Space.
    let quiet =
        r#"{"version":1,"enabled":false,"hold":true,"skip":["log"],"likings":{"media.mute":1}}"#;
    let mut run = Run::start(&exe, |at| {
        std::fs::write(at.join("settings.json"), quiet).unwrap();
    });
    until("the plug-in", SOON, || started_by(here).len() == 1);
    let plugin = started_by(here)[0];
    let says = |window: HWND, all: &[&str]| {
        until(&format!("{all:?}"), SOON, || {
            let says = common::says(window);
            all.iter().all(|words| says.contains(words))
        });
    };

    let began = Instant::now();
    let (window, trouble) = beside(&mut run, 1, &small);
    println!("the first file after {:?}", began.elapsed());
    assert_eq!(trouble, "");
    let preview = preview_of(plugin);
    assert_eq!(process_of(window), preview.0);
    says(window, &["private-small.txt", "编码 UTF-8"]);
    let began = Instant::now();
    assert_eq!(beside(&mut run, 2, &picture).0, window, "in the same one");
    println!("the next one after {:?}", began.elapsed());
    says(window, &["private-picture.png", "宽 256、高 256 像素"]);
    assert_eq!(beside(&mut run, 3, &skipped).0, window);
    says(window, &["private-skipped.log", "略过预览"]);
    let began = Instant::now();
    assert_eq!(beside(&mut run, 4, &film).0, window);
    println!("a film after {:?}", began.elapsed());
    std::thread::sleep(Duration::from_millis(500));
    let names = common::buttons(window);
    // Some editions of Windows come without a player.
    if names.iter().any(|name| name.starts_with("循环")) {
        assert!(
            names.iter().any(|name| name.starts_with("播放")),
            "{names:?}"
        );
        assert!(
            !names.iter().any(|name| name.starts_with("暂停")),
            "{names:?}"
        );
    }
    assert!(!is_seen(window), "that is up to FinalTools");

    // It breaks: that is said of the file, which is not tried again, and the next one is shown by another process.
    let began = Instant::now();
    end(preview);
    let broke = |a: &Action| matches!(a, Action::Preview { number: 4, window: 0, trouble } if trouble.contains("意外结束"));
    run.wait(SOON, broke);
    println!("told that it broke after {:?}", began.elapsed());
    let (window, trouble) = beside(&mut run, 5, &small);
    assert_eq!(trouble, "");
    let next = (process_of(window), birth(process_of(window)).unwrap());
    assert_ne!(next, preview);
    assert!(started_by(plugin).contains(&next));
    says(window, &["private-small.txt", "编码 UTF-8"]);

    // Nothing is left of it when it is over, and one without a file waits for the next.
    run.tell(|h| h.preview_over());
    until("it ends", Duration::from_secs(2), || {
        gone(&[next]) && started_by(next).is_empty()
    });
    for path in [&small, &picture, &skipped, &film] {
        let mut options = std::fs::File::options();
        options.read(true).share_mode(0).open(path).unwrap();
    }
    let waits = preview_of(plugin);
    let began = Instant::now();
    let (window, _) = beside(&mut run, 6, &small);
    println!("by the one that waits after {:?}", began.elapsed());
    assert_eq!(process_of(window), waits.0);

    run.quit_and(|data| {
        assert!(!data.join("crash.txt").exists());
        let problems = std::fs::read_dir(data.join("problems"));
        for left in problems.into_iter().flatten() {
            let left = std::fs::read_to_string(left.unwrap().path()).unwrap();
            assert!(!left.contains("private"), "{left}");
        }
    });
    until("nobody is left", SOON, || gone(&[plugin, waits]));
    std::fs::remove_dir_all(&folder).unwrap();
}

/// On, with no preview, it is to use at most a thousandth of the computer.
#[test]
#[ignore = "takes ten minutes"]
fn at_rest_it_costs_next_to_nothing() {
    const WHILE: Duration = Duration::from_secs(600);
    let exe = build("preview");
    let here = (std::process::id(), birth(std::process::id()).unwrap());
    let run = Run::start(&exe, |_| ());
    std::thread::sleep(Duration::from_secs(3));
    let plugin = started_by(here)[0];
    let waits = preview_of(plugin);
    let both = || busy(plugin.0) + busy(waits.0);
    let before = both();
    std::thread::sleep(WHILE);
    let used = both() - before;
    let cores = std::thread::available_parallelism().unwrap().get() as u32;
    let share = used.as_secs_f64() / (WHILE * cores).as_secs_f64();
    println!("{used:?} in {WHILE:?}, {:.5} %", share * 100.0);
    assert!(share <= 0.001);
    run.quit();
}

/// The bytes that are its alone, counted as FinalTools counts them.
fn own_memory((id, _): Process) -> usize {
    let mut all = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of_val(&all) as u32;
    // SAFETY: the handle is closed, and the structure outlives the call and is as long as is said.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).unwrap();
        let to = (&raw mut all).cast();
        let asked = GetProcessMemoryInfo(process, to, size);
        let _ = CloseHandle(process);
        asked.unwrap();
    }
    all.PrivateUsage
}

/// The time the processor worked for it.
fn busy(id: u32) -> Duration {
    let [mut born, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: the handle is closed, and the times outlive the call.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).unwrap();
        GetProcessTimes(process, &mut born, &mut ended, &mut kernel, &mut user).unwrap();
        let _ = CloseHandle(process);
    }
    let time = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    // In steps of 100 ns.
    Duration::from_nanos((time(kernel) + time(user)) * 100)
}
