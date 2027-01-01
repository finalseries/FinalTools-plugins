//! The release program run by FinalTools' own host (`ft-plugin-run`), with a window on the screen for a few seconds.
#![cfg(windows)]

use std::fs;
use std::time::{Duration, Instant};

use ft_plugin_run::host::Record;
use ft_plugin_run::{build, Run};
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, TRUE, WPARAM};
use windows::Win32::Graphics::Gdi::{RedrawWindow, RDW_INVALIDATE, RDW_UPDATENOW};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClientRect, GetWindowTextW, IsWindowVisible, PostMessageW, WM_CHAR,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
};

/// The windows whose title has `what`.
fn windows(what: &str) -> Vec<HWND> {
    unsafe extern "system" fn each(window: HWND, all: LPARAM) -> BOOL {
        // SAFETY: `all` is the list below, which lives until `EnumWindows` returns.
        unsafe { (*(all.0 as *mut Vec<HWND>)).push(window) };
        TRUE
    }
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: the list outlives the call, and only `each` touches it meanwhile.
    unsafe { EnumWindows(Some(each), LPARAM(&raw mut all as isize)).unwrap() };
    let titled = |window: &HWND| {
        let mut title = [0; 200];
        // SAFETY: a window that is gone has no title.
        let (len, seen) = unsafe {
            (
                GetWindowTextW(*window, &mut title),
                IsWindowVisible(*window),
            )
        };
        seen.as_bool() && String::from_utf16_lossy(&title[..len as usize]).contains(what)
    };
    all.retain(titled);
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

fn post(window: HWND, message: u32, w: usize, l: isize) {
    // SAFETY: a message without pointers.
    unsafe { PostMessageW(Some(window), message, WPARAM(w), LPARAM(l)).unwrap() };
}

#[test]
fn a_window_opens_and_what_is_typed_outlives_the_end() {
    // SAFETY: before this process has a window.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let exe = build("editor");
    // The person at this computer may have one open.
    let others = windows("文件编辑器");
    let own = || {
        windows("文件编辑器")
            .into_iter()
            .filter(|w| !others.contains(w))
    };
    let began = Instant::now();
    let (mut run, _) = Run::open(&exe, Record::Empty);
    let window = until("window", || own().next());
    println!("window after {} ms", began.elapsed().as_millis());
    // Chosen again it is the same window.
    run.tell(|h| h.close());
    run.tell(|h| h.open(Some(Record::Empty)));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(own().collect::<Vec<_>>(), [window]);
    println!("{:.1} MB", run.memory() as f64 / 1e6);

    // 新建 Markdown.
    let mut client = RECT::default();
    // SAFETY: the window is there, and the rectangle outlives the call.
    let scale = unsafe {
        GetClientRect(window, &mut client).unwrap();
        GetDpiForWindow(window) as f32 / 96.
    };
    let x = client.right as f32 / 2. - 10. * scale;
    let at = ((client.bottom as f32 / 2. - 17. * scale) as isize) << 16 | x as isize;
    for (message, button) in [(WM_MOUSEMOVE, 0), (WM_LBUTTONDOWN, 1), (WM_LBUTTONUP, 0)] {
        post(window, message, button, at);
    }
    until("new document", || {
        windows("未命名 - 文件编辑器")
            .contains(&window)
            .then_some(())
    });
    // The title is set as the document is made, a frame before it is drawn; and GPUI takes what is typed only for what
    // is drawn. So it is drawn before the typing. The call returns once the window has painted.
    // SAFETY: the window is there, and nothing is pointed to.
    unsafe {
        RedrawWindow(Some(window), None, None, RDW_INVALIDATE | RDW_UPDATENOW)
            .ok()
            .unwrap()
    };
    for unit in "没存的字".encode_utf16() {
        post(window, WM_CHAR, unit.into(), 1);
    }
    until("change", || {
        windows("● 未命名").contains(&window).then_some(())
    });
    run.quit_and(|folder| {
        let drafts = fs::read_dir(folder.join("drafts")).unwrap();
        let drafts: Vec<_> = drafts
            .map(|d| fs::read_to_string(d.unwrap().path()).unwrap())
            .collect();
        assert_eq!(drafts.len(), 1);
        assert!(drafts[0].contains("没存的字"), "{drafts:?}");
    });
}
