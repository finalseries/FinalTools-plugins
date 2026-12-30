//! Real folders on the disk, each test in one of its own under the temporary folder.
#![cfg(windows)]

use std::ffi::OsString;
use std::fs;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use disk_scan::{Entry, Id, Kind, Scan, ROOT};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, SE_BACKUP_NAME, TOKEN_ADJUST_PRIVILEGES,
    TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

const KB: usize = 1 << 10;
const MB: usize = 1 << 20;

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("disk-scan-{}-{name}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        // The short form of a name in the variable would make other paths of the same.
        Temp(PathBuf::from(
            dir.canonicalize()
                .unwrap()
                .to_str()
                .unwrap()
                .replace(r"\\?\", ""),
        ))
    }

    fn file(&self, name: &str, size: usize) {
        let file = self.0.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, vec![1; size]).unwrap();
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        // The long form, for the names only it can say. A junction in it is removed, not followed.
        let long = PathBuf::from(format!(r"\\?\{}", self.0.display()));
        if let Err(e) = fs::remove_dir_all(long) {
            eprintln!("{} is left: {e}", self.0.display());
        }
    }
}

fn whole(root: &Path) -> Scan {
    let scan = Scan::start(root).unwrap();
    wait(&scan);
    scan
}

fn wait(scan: &Scan) {
    let began = Instant::now();
    while !scan.progress().done {
        assert!(
            began.elapsed() < Duration::from_secs(60),
            "{:?}",
            scan.progress()
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn named(scan: &Scan, folder: Id, name: &str) -> Entry {
    let all = scan.children(folder, usize::MAX);
    all.iter()
        .find(|e| e.name == name)
        .unwrap_or_else(|| panic!("{name} in {all:?}"))
        .clone()
}

/// By way of `cmd`, as only that makes a junction without more rights.
fn junction(link: &Path, to: &Path) {
    let line = format!(r#"/d /c mklink /J "{}" "{}""#, link.display(), to.display());
    assert!(Command::new("cmd")
        .raw_arg(line)
        .output()
        .unwrap()
        .status
        .success());
}

#[test]
fn sizes_and_counts() {
    let temp = Temp::new("sizes");
    temp.file(r"a\b\c\big", 3 * MB);
    temp.file(r"a\b\second", MB);
    temp.file(r"a\100 KB", 100 * KB);
    temp.file("top", 2 * MB);
    fs::create_dir(temp.0.join("empty")).unwrap();
    let scan = whole(&temp.0);

    let p = scan.progress();
    assert_eq!((p.files, p.folders, p.denied, p.done), (4, 4, 0, true));
    assert_eq!(p.bytes, (6 * MB + 100 * KB) as u64);
    let top = scan.entry(ROOT).unwrap();
    assert_eq!((top.kind, top.size, top.files), (Kind::Folder, p.bytes, 4));
    assert_eq!(top.name, temp.0.file_name().unwrap().to_str().unwrap());
    assert_eq!(
        (scan.root(), scan.path(ROOT)),
        (&*temp.0, Some(temp.0.clone()))
    );
    let told = |e: &Entry| (e.name.clone(), e.kind, e.files, e.size as usize / KB);
    assert_eq!(
        scan.children(ROOT, 9).iter().map(told).collect::<Vec<_>>(),
        [
            ("a".into(), Kind::Folder, 3, 4096 + 100),
            ("top".into(), Kind::File, 1, 2048),
            ("empty".into(), Kind::Folder, 0, 0),
        ]
    );
    assert_eq!(scan.children(ROOT, 1).len(), 1);

    let a = named(&scan, ROOT, "a").id;
    let c = named(&scan, named(&scan, a, "b").id, "c");
    let big = named(&scan, c.id, "big");
    assert_eq!(scan.entry(big.id), Some(big.clone()));
    assert_eq!(scan.parent(big.id), Some(c.id));
    assert_eq!((scan.parent(a), scan.parent(ROOT)), (Some(ROOT), None));
    assert_eq!(scan.path(big.id), Some(temp.0.join(r"a\b\c\big")));
    assert!(scan.children(big.id, 9).is_empty());
    assert!(scan.entry(Id(1 << 30)).is_none() && scan.children(Id(1 << 30), 9).is_empty());
}

#[test]
fn small_files_far_down_are_told_together() {
    let temp = Temp::new("small");
    (0..20).for_each(|n| temp.file(&format!(r"1\2\3\4\{n}"), 8 * KB));
    temp.file(r"1\2\3\4\large", MB);
    let scan = whole(&temp.0);
    let four = ["1", "2", "3", "4"]
        .iter()
        .fold(ROOT, |at, name| named(&scan, at, name).id);
    let [large, small] = &scan.children(four, 9)[..] else {
        panic!()
    };
    assert_eq!((large.name.as_str(), large.kind), ("large", Kind::File));
    assert_eq!((small.kind, small.name.as_str()), (Kind::Small, ""));
    assert_eq!((small.size, small.files), (160 * KB as u64, 20));
    assert_eq!(
        (scan.path(small.id), scan.parent(small.id)),
        (None, Some(four))
    );
    scan.remove(small.id);
    assert_eq!(scan.entry(ROOT).unwrap().files, 21);
}

#[test]
fn paths_longer_than_windows_likes() {
    let temp = Temp::new("long");
    let part = "a folder with quite a long name ".repeat(5) + "end";
    let mut deep = PathBuf::from(format!(r"\\?\{}", temp.0.display()));
    (0..4).for_each(|_| deep.push(&part));
    fs::create_dir_all(&deep).unwrap();
    fs::write(deep.join("file"), vec![1; MB]).unwrap();
    let scan = whole(&temp.0);
    assert_eq!(
        (scan.progress().bytes, scan.progress().denied),
        (MB as u64, 0)
    );
    let at = (0..4).fold(ROOT, |at, _| named(&scan, at, &part).id);
    let path = scan.path(named(&scan, at, "file").id).unwrap();
    assert!(path.as_os_str().len() > 600);
    assert_eq!(fs::metadata(path).unwrap().len(), MB as u64);
}

#[test]
fn names_that_are_no_text_or_no_usual_path() {
    let temp = Temp::new("names");
    let long = PathBuf::from(format!(r"\\?\{}", temp.0.display()));
    let broken = OsString::from_wide(&[0xD800, 'x' as u16, 0xDC00, 0x4E2D]);
    for (name, size) in [
        (&broken, 1),
        (&"dot.".into(), 2),
        (&"\u{E9}t\u{E9}".into(), 3),
    ] {
        fs::create_dir(long.join(name)).unwrap();
        fs::write(long.join(name).join("in it"), vec![1; size * MB]).unwrap();
    }
    let scan = whole(&temp.0);
    assert_eq!(
        (scan.progress().bytes, scan.progress().denied),
        (6 * MB as u64, 0)
    );
    let [ete, dot, odd] = &scan.children(ROOT, 9)[..] else {
        panic!()
    };
    assert_eq!(
        (ete.name.as_str(), dot.name.as_str()),
        ("\u{E9}t\u{E9}", "dot.")
    );
    assert_eq!(odd.name, "\u{FFFD}x\u{FFFD}\u{4E2D}");
    let path = scan.path(odd.id).unwrap();
    assert!(path
        .file_name()
        .unwrap()
        .encode_wide()
        .eq(broken.encode_wide()));
    assert_eq!(path, temp.0.join(&broken));
    // Without the long form this would be the folder "dot".
    assert_eq!(scan.path(dot.id), Some(long.join("dot.")));
    for folder in [ete, dot, odd] {
        let file = scan.path(named(&scan, folder.id, "in it").id).unwrap();
        assert_eq!(fs::metadata(file).unwrap().len(), folder.size);
    }
}

#[test]
fn a_junction_is_not_followed() {
    let temp = Temp::new("junction");
    temp.file(r"real\file", MB);
    temp.file(r"scanned\own", 2 * MB);
    let scanned = temp.0.join("scanned");
    junction(&scanned.join("link"), &temp.0.join("real"));
    junction(&scanned.join("round"), &scanned);
    let scan = whole(&scanned);
    assert_eq!(
        (scan.progress().files, scan.progress().bytes),
        (1, 2 * MB as u64)
    );
    let link = named(&scan, ROOT, "link");
    assert_eq!(
        (link.kind, link.size, link.files, link.denied),
        (Kind::Folder, 0, 0, false)
    );
    assert!(scan.children(link.id, 9).is_empty());

    // The person's own choice is.
    let chosen = whole(&scanned.join("link"));
    assert_eq!(chosen.progress().bytes, MB as u64);
    let file = chosen.path(named(&chosen, ROOT, "file").id);
    assert_eq!(file, Some(scanned.join(r"link\file")));
}

/// NTFS only, where the temporary folder is on every computer this is tested on.
#[test]
fn a_file_with_several_names_counts_once() {
    let temp = Temp::new("links");
    temp.file(r"a\one", 5 * MB);
    temp.file(r"a\tiny", 4 * KB);
    for n in 0..5 {
        fs::create_dir(temp.0.join(n.to_string())).unwrap();
        for name in ["one", "tiny"] {
            let new = temp.0.join(format!(r"{n}\{name}"));
            fs::hard_link(temp.0.join("a").join(name), new).unwrap();
        }
    }
    let scan = whole(&temp.0);
    let p = scan.progress();
    // Every name is a file, one of each has the size.
    assert_eq!((p.files, p.bytes), (12, (5 * MB + 4 * KB) as u64));
}

#[test]
fn removing_afterwards() {
    let temp = Temp::new("after");
    temp.file(r"a\b\x", 3 * MB);
    temp.file(r"a\y", 2 * MB);
    temp.file("z", MB);
    let scan = whole(&temp.0);
    let a = named(&scan, ROOT, "a").id;
    let (b, y) = (named(&scan, a, "b").id, named(&scan, a, "y").id);
    let x = named(&scan, b, "x").id;
    scan.remove(ROOT);
    let sizes = || [ROOT, a].map(|i| scan.entry(i).map(|e| (e.size as usize / MB, e.files)));
    assert_eq!(sizes(), [Some((6, 3)), Some((5, 2))]);
    scan.remove(b);
    scan.remove(b);
    scan.remove(x);
    assert_eq!(sizes(), [Some((3, 2)), Some((2, 1))]);
    assert!([b, x]
        .iter()
        .all(|i| scan.entry(*i).is_none() && scan.path(*i).is_none()));
    assert_eq!(
        scan.children(a, 9).iter().map(|e| e.id).collect::<Vec<_>>(),
        [y]
    );
    scan.remove(a);
    assert_eq!(sizes(), [Some((1, 1)), None]);
    assert_eq!(scan.progress().bytes, MB as u64);
}

/// 20 folders with 10 in each, and a file in each of those, twice.
fn many(temp: &Temp) {
    for n in 0..200 {
        temp.file(&format!(r"gone\{}\{n}\file", n % 20), KB);
        temp.file(&format!(r"stays\{}\{n}\file", n % 20), KB);
    }
}

#[test]
fn removing_while_it_reads() {
    let temp = Temp::new("during");
    many(&temp);
    let alone = whole(&temp.0.join("stays")).progress();
    assert_eq!((alone.files, alone.folders), (200, 220));
    for pause in 0..15 {
        let scan = Scan::start(&temp.0).unwrap();
        let gone = loop {
            let found = scan
                .children(ROOT, 9)
                .into_iter()
                .find(|e| e.name == "gone");
            if let Some(gone) = found {
                break gone.id;
            }
        };
        std::thread::sleep(Duration::from_micros(pause * 300));
        scan.remove(gone);
        wait(&scan);
        assert!(scan.entry(gone).is_none());
        let p = scan.progress();
        assert_eq!((p.files, p.bytes, p.denied), (200, alone.bytes, 0));
    }
}

#[test]
fn the_folders_over_it_are_right_at_any_time() {
    let temp = Temp::new("sums");
    many(&temp);
    let scan = Scan::start(&temp.0).unwrap();
    loop {
        // What is read in between only makes it more.
        let before = scan.entry(ROOT).unwrap().files;
        let parts: u64 = scan.children(ROOT, 9).iter().map(|e| e.files).sum();
        let after = scan.entry(ROOT).unwrap().files;
        assert!(
            (before..=after).contains(&parts),
            "{before} {parts} {after}"
        );
        if scan.progress().done {
            break;
        }
    }
    assert_eq!(scan.progress().files, 400);
}

#[test]
fn stopping_keeps_what_is_known() {
    let temp = Temp::new("stop");
    many(&temp);
    let scan = Scan::start(&temp.0).unwrap();
    std::thread::sleep(Duration::from_millis(3));
    scan.stop();
    let then = scan.progress();
    assert!(then.done);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(scan.progress(), then);
    assert_eq!(scan.entry(ROOT).unwrap().files, then.files);

    let scan = Scan::start(&temp.0).unwrap();
    let began = Instant::now();
    drop(scan);
    assert!(
        began.elapsed() < Duration::from_secs(1),
        "{:?}",
        began.elapsed()
    );
}

/// The reason for a pause: with a folder open as the scan has it, the one over it stays where it is.
#[test]
fn an_open_folder_holds_the_one_over_it() {
    use std::os::windows::fs::OpenOptionsExt;
    let temp = Temp::new("held");
    fs::create_dir_all(temp.0.join(r"over\below")).unwrap();
    // To list it, with everything shared, and a folder may be opened.
    let mut how = fs::OpenOptions::new();
    how.access_mode(1).share_mode(7).custom_flags(0x0200_0000);
    let below = how.open(temp.0.join(r"over\below")).unwrap();
    assert!(fs::rename(temp.0.join("over"), temp.0.join("moved")).is_err());
    drop(below);
    fs::rename(temp.0.join("over"), temp.0.join("moved")).unwrap();
}
#[test]
fn a_folder_can_be_moved_during_a_pause() {
    let temp = Temp::new("pause");
    many(&temp);
    fs::create_dir(temp.0.join("scanned")).unwrap();
    let there = |name| temp.0.join("scanned").join(name);
    // Also shows that nothing else, a virus scanner for one, has the new files open.
    for name in ["gone", "stays"] {
        let began = Instant::now();
        while let Err(e) = fs::rename(temp.0.join(name), there(name)) {
            assert!(began.elapsed() < Duration::from_secs(20), "{e}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let alone = whole(&there("stays")).progress();
    let mut in_time = 0;
    for n in 0..20 {
        let scan = Scan::start(&temp.0.join("scanned")).unwrap();
        let gone = loop {
            if let Some(e) = scan
                .children(ROOT, 9)
                .into_iter()
                .find(|e| e.name == "gone")
            {
                break e.id;
            }
        };
        std::thread::sleep(Duration::from_micros(n * 100));
        let (pause, second) = (scan.pause(), scan.pause());
        let then = scan.progress();
        fs::rename(there("gone"), temp.0.join("gone")).unwrap();
        drop(second);
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(scan.progress(), then);
        in_time += u32::from(!then.done);
        scan.remove(gone);
        drop(pause);
        wait(&scan);
        let p = scan.progress();
        assert_eq!((p.files, p.bytes, p.denied), (200, alone.bytes, 0));
        fs::rename(temp.0.join("gone"), there("gone")).unwrap();
    }
    assert!(in_time > 0, "every scan was over before its pause");
}

#[test]
fn a_pause_holds_up_no_end() {
    fn is_send<T: Send>(t: T) -> T {
        t
    }
    let temp = Temp::new("paused-end");
    many(&temp);
    let quick = |what: &dyn Fn()| {
        let began = Instant::now();
        what();
        assert!(
            began.elapsed() < Duration::from_secs(1),
            "{:?}",
            began.elapsed()
        );
    };
    // Stopped, and the pause after or before the scan.
    quick(&|| {
        let scan = Scan::start(&temp.0).unwrap();
        let pause = scan.pause();
        scan.stop();
        assert!(scan.progress().done);
        drop(scan);
        drop(pause);
    });
    quick(&|| {
        let scan = Scan::start(&temp.0).unwrap();
        let pause = is_send(scan.pause());
        drop(scan);
        std::thread::spawn(move || drop(pause)).join().unwrap();
    });
    quick(&|| {
        let scan = Scan::start(&temp.0).unwrap();
        drop(scan.pause());
        drop(scan);
    });
    // One that is over has nothing to wait for, and stays so.
    let scan = whole(&temp.0);
    quick(&|| {
        let _pause = scan.pause();
        assert!(scan.progress().done);
    });
    assert_eq!(scan.progress().files, 400);
}

/// Whoever has this right on may read every folder. An administrator's Git Bash has it on for all that it starts.
fn without_the_right_to_back_up() {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
        .unwrap();
        // Without attributes it is off. A token that has no such right is left as it is.
        let mut off = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            ..Default::default()
        };
        LookupPrivilegeValueW(None, SE_BACKUP_NAME, &mut off.Privileges[0].Luid).unwrap();
        AdjustTokenPrivileges(token, false, Some(&off), 0, None, None).unwrap();
        CloseHandle(token).unwrap();
    }
}

/// Takes this test's own right to read a folder, and gives it back at the end.
struct Closed(PathBuf);

impl Closed {
    fn new(folder: PathBuf) -> Closed {
        without_the_right_to_back_up();
        // Everyone, by number: the name is another in each language.
        Closed::icacls(&folder, &["/deny", "*S-1-1-0:(RD)"]);
        Closed(folder)
    }

    fn icacls(folder: &Path, how: &[&str]) {
        assert!(Command::new("icacls")
            .arg(folder)
            .args(how)
            .output()
            .unwrap()
            .status
            .success());
    }
}

impl Drop for Closed {
    fn drop(&mut self) {
        Closed::icacls(&self.0, &["/remove:d", "*S-1-1-0"]);
    }
}

#[test]
fn a_folder_that_may_not_be_read_is_marked() {
    let temp = Temp::new("denied");
    temp.file(r"closed\file", MB);
    temp.file(r"open\file", MB);
    let _closed = Closed::new(temp.0.join("closed"));
    let scan = whole(&temp.0);
    assert_eq!(
        (scan.progress().denied, scan.progress().bytes),
        (1, MB as u64)
    );
    assert!(named(&scan, ROOT, "closed").denied && !named(&scan, ROOT, "open").denied);
    assert!(Scan::start(&temp.0.join("closed")).is_err());
}

#[test]
fn what_is_no_folder_is_an_error() {
    let temp = Temp::new("none");
    temp.file("file", KB);
    assert!(Scan::start(&temp.0.join("file")).is_err());
    assert!(Scan::start(&temp.0.join("nothing")).is_err());
    // One that is empty, with a separator at its end.
    let empty = temp.0.join("empty");
    fs::create_dir(&empty).unwrap();
    temp.file(r"empty\x", KB);
    let scan = whole(&empty.join(""));
    assert_eq!(
        scan.path(scan.children(ROOT, 9)[0].id),
        Some(empty.join("x"))
    );
}

/// Only its names are asked for, and it is stopped at once.
#[test]
fn a_whole_drive() {
    let scan = Scan::start(Path::new(r"C:\")).unwrap();
    let began = Instant::now();
    while scan.children(ROOT, 99).is_empty() && began.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(1));
    }
    scan.stop();
    let windows = named(&scan, ROOT, "Windows");
    assert_eq!(scan.path(windows.id), Some(PathBuf::from(r"C:\Windows")));
    assert_eq!(scan.entry(ROOT).unwrap().name, r"C:\");
}
