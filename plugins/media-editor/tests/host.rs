//! The release program run by FinalTools' own host (`ft-plugin-run`), with a window on the screen for a moment.
#![cfg(windows)]

use std::time::{Duration, Instant};

use ft_plugin_run::host::Record;
use ft_plugin_run::{build, Run};
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, TRUE, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
};

/// The windows of a process that are seen and have the plug-in's title.
fn windows(pid: u32) -> Vec<HWND> {
    unsafe extern "system" fn each(window: HWND, all: LPARAM) -> BOOL {
        // SAFETY: `all` is the list below, which lives until `EnumWindows` returns.
        unsafe { (*(all.0 as *mut Vec<HWND>)).push(window) };
        TRUE
    }
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: the list outlives the call, and only `each` touches it meanwhile. A desktop without a window is an error.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut all as isize)) };
    all.retain(|window| {
        let (mut title, mut owner) = ([0; 200], 0);
        // SAFETY: a window that is gone has no title and no owner.
        let (len, seen) = unsafe {
            GetWindowThreadProcessId(*window, Some(&mut owner));
            (
                GetWindowTextW(*window, &mut title),
                IsWindowVisible(*window),
            )
        };
        let title = String::from_utf16_lossy(&title[..len as usize]);
        seen.as_bool() && owner == pid && title == "图片与视频编辑"
    });
    all
}

fn until<T>(what: &str, mut found: impl FnMut() -> Option<T>) -> T {
    let limit = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(found) = found() {
            return found;
        }
        assert!(Instant::now() < limit, "no {what} in 20 seconds");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn it_has_one_window_however_often_it_is_chosen() {
    let exe = build("media-editor");
    let began = Instant::now();
    let mut run = Run::start(&exe, |_| ());
    run.tell(|h| h.open(Some(Record::Empty)));
    let window = until("window", || windows(run.pid()).first().copied());
    println!("window after {} ms", began.elapsed().as_millis());
    run.tell(|h| h.close());
    run.tell(|h| h.open(Some(Record::Empty)));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(windows(run.pid()), [window]);
    println!("{:.1} MB", run.memory() as f64 / 1e6);
    // SAFETY: a message without pointers.
    unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap() };
    until("end of the window", || {
        windows(run.pid()).is_empty().then_some(())
    });
}
