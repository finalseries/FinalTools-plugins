//! The release program run by FinalTools' own host (`ft-plugin-run`), with a window on the screen for a few seconds.
#![cfg(windows)]

use std::time::{Duration, Instant};

use ft_plugin_run::host::Record;
use ft_plugin_run::{build, Run};
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, TRUE};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextW, IsWindowVisible};

/// The windows with the plug-in's name.
fn windows() -> Vec<HWND> {
    unsafe extern "system" fn each(window: HWND, all: LPARAM) -> BOOL {
        // SAFETY: `all` is the list below, which lives until `EnumWindows` returns.
        unsafe { (*(all.0 as *mut Vec<HWND>)).push(window) };
        TRUE
    }
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: the list outlives the call, and only `each` touches it meanwhile.
    unsafe { EnumWindows(Some(each), LPARAM(&raw mut all as isize)).unwrap() };
    all.retain(|window| {
        let mut title = [0; 200];
        // SAFETY: a window that is gone has no title.
        let (len, seen) = unsafe {
            (
                GetWindowTextW(*window, &mut title),
                IsWindowVisible(*window),
            )
        };
        let title = String::from_utf16_lossy(&title[..len as usize]);
        seen.as_bool() && title == input_check::app::TITLE
    });
    all
}

#[test]
fn a_window_opens_once_and_ends_when_told() {
    let exe = build("input-check");
    // The person at this computer may have one open.
    let others = windows();
    let own = || -> Vec<HWND> {
        let all = windows().into_iter();
        all.filter(|w| !others.contains(w)).collect()
    };
    let began = Instant::now();
    let (mut run, _) = Run::open(&exe, Record::Empty);
    while own().is_empty() {
        assert!(began.elapsed().as_secs() < 20, "no window in 20 seconds");
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("window after {} ms", began.elapsed().as_millis());
    let first = own();
    // Chosen again it is the same window.
    run.tell(|h| h.close());
    run.tell(|h| h.open(Some(Record::Empty)));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!((own(), first.len()), (first, 1));
    println!("{:.1} MB", run.memory() as f64 / 1e6);
    run.quit();
    assert!(own().is_empty());
}
