//! The process that asks a disk, under a plug-in that FinalTools' own host runs: it is heard, given up when it is late, and
//! gone with the plug-in.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::Run;
use windows::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};

/// `examples/hosted.rs`, which cargo builds along with the tests.
fn exe() -> PathBuf {
    // How deep below it the tests are is for each version of cargo to say.
    let here = std::env::current_exe().unwrap();
    let mut all = here.ancestors().map(|f| f.join("examples/hosted.exe"));
    all.find(|exe| exe.exists()).expect("cargo built it")
}

/// The words of the first notice that begins so.
fn notice(run: &mut Run, seen: Vec<Action>, begins: &str) -> Vec<String> {
    let is = |a: &Action| matches!(a, Action::Notify { text, .. } if text.starts_with(begins));
    let action = seen.into_iter().find(|a| is(a));
    match action.unwrap_or_else(|| run.wait(Duration::from_secs(60), is)) {
        Action::Notify { text, .. } => text.split(' ').map(String::from).collect(),
        other => panic!("{other:?}"),
    }
}

fn runs(pid: u32) -> bool {
    // SAFETY: the handle is closed once, after its only use.
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else {
            return false;
        };
        let runs = WaitForSingleObject(process, 0) == WAIT_TIMEOUT;
        let _ = CloseHandle(process);
        runs
    }
}

/// The number the worker that never answers has written down.
fn pid(folder: &Path) -> Option<u32> {
    std::fs::read_to_string(folder.join("pid"))
        .ok()?
        .parse()
        .ok()
}

#[test]
fn each_disk_is_heard_or_says_why_not() {
    let (mut run, seen) = Run::open(&exe(), Record::Empty);
    let said = notice(&mut run, seen, "disks");
    let [all, read, known] = [1, 2, 3].map(|i| said[i].parse::<usize>().unwrap());
    println!("{all} disks, {read} read, {known} said why not");
    assert!(all > 0);
    assert_eq!(read + known, all);
    run.quit();
}

#[test]
fn one_that_never_answers_is_given_up_and_gone() {
    let (mut run, _) = Run::open(&exe(), Record::Empty);
    let seen = run.tell(|h| h.input("late"));
    let said = notice(&mut run, seen, "gone");
    assert_eq!(said[1], "true", "{said:?}");
    println!("gone after {} ms", said[2]);
    run.quit_and(|folder| assert!(!pid(folder).is_some_and(runs)));
}

#[test]
fn closing_leaves_nobody_behind() {
    let (mut run, _) = Run::open(&exe(), Record::Empty);
    let seen = run.tell(|h| h.input("stuck"));
    notice(&mut run, seen, "up");
    run.quit_and(|folder| {
        // Its job is closed by the end of the plug-in, and Windows then ends it, which nobody waits for.
        let (pid, began) = (pid(folder).expect("the worker had started"), Instant::now());
        while runs(pid) {
            assert!(
                began.elapsed() < Duration::from_secs(2),
                "it is still there"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        println!("gone {:?} after the plug-in", began.elapsed());
    });
}
