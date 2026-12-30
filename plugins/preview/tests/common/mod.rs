//! The preview's windows, seen from outside: they are another process's.
#![allow(dead_code)]

pub(super) mod folder;

use std::time::{Duration, Instant};

use ft_plugin_guest::core::settings::{Kind, Page, Value};
use ft_plugin_guest::core::ui::Tree;
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::Run;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWM_CLOAKED_APP};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const SOON: Duration = Duration::from_secs(10);

/// The UI can arrive on either side of the host's Done message.
pub fn tree(run: &mut Run, received: &[Action], enough: impl Fn(&Tree) -> bool) {
    let matches = |a: &Action| matches!(a, Action::Ui(tree) if enough(tree));
    if !received.iter().any(matches) {
        run.wait(SOON, matches);
    }
}

/// Sets a row of the settings' page, as 我的扩展 does, and says what that page is then.
pub fn set(run: &mut Run, id: &str, value: Value) -> Page {
    let mut last = None;
    let opened = run.tell(|h| h.open_settings(1, Some(Record::Empty)));
    let set = run.tell(|h| assert_eq!(h.set(id, value), None, "{id}"));
    for action in opened.into_iter().chain(set) {
        if let Action::Settings { page, .. } = action {
            last = Some(page);
        }
    }
    run.tell(|h| h.close_settings());
    let page = Page::clone(&last.expect("a page"));
    assert_eq!(page.trouble, None);
    page
}

pub fn switch(run: &mut Run, id: &str, on: bool) {
    let page = set(run, id, Value::On(on));
    assert_eq!(page.row(id).unwrap().kind, Kind::Switch { on });
}

pub fn nap(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

#[track_caller]
pub fn until(what: &str, limit: Duration, done: impl Fn() -> bool) {
    let by = Instant::now() + limit;
    while !done() {
        assert!(Instant::now() < by, "{what}");
        nap(5);
    }
}

/// Those of this process that are seen.
pub fn windows(of: u32) -> Vec<HWND> {
    all(None, w!("FinalTools.Preview"))
        .into_iter()
        .filter(|window| {
            let mut process = 0;
            // SAFETY: only asks, and writes the one number.
            unsafe {
                GetWindowThreadProcessId(*window, Some(&mut process));
                process == of && is_seen(*window)
            }
        })
        .collect()
}

/// Not one that is there for Windows, but that its own program has nobody see yet.
pub fn is_seen(window: HWND) -> bool {
    let mut how = 0_u32;
    // SAFETY: only asks, and writes the one number.
    unsafe {
        // First this: it is cloaked before it is shown, so what is shown by now has its cloak, if it is to have one.
        if !IsWindowVisible(window).as_bool() {
            return false;
        }
        let to = (&raw mut how).cast();
        let asked = DwmGetWindowAttribute(window, DWMWA_CLOAKED, to, size_of::<u32>() as u32);
        !(asked.is_ok() && how & DWM_CLOAKED_APP != 0)
    }
}

pub(super) fn all(within: Option<HWND>, class: PCWSTR) -> Vec<HWND> {
    let mut all = Vec::new();
    // SAFETY: only asks.
    while let Ok(found) =
        unsafe { FindWindowExW(within, all.last().copied(), class, PCWSTR::null()) }
    {
        all.push(found);
    }
    all
}

/// What a window of another process says it is called. That one answers itself, as `GetWindowText` would not have it do for a
/// window within a window.
fn text(window: HWND) -> String {
    let mut text = [0_u16; 2_048];
    let (w, l) = (WPARAM(text.len()), LPARAM(text.as_mut_ptr() as isize));
    let mut length = 0;
    // SAFETY: no more is written than there is room for. One that is gone or busy says nothing.
    unsafe {
        let how = SMTO_ABORTIFHUNG;
        SendMessageTimeoutW(window, WM_GETTEXT, w, l, how, 500, Some(&mut length));
    }
    String::from_utf16_lossy(&text[..length.min(text.len())])
}

/// All of the content in words.
pub fn says(window: HWND) -> String {
    let content = all(Some(window), w!("FinalTools.Preview.Content"));
    content.first().map(|c| text(*c)).unwrap_or_default()
}

/// The window of this process that says all of this.
#[track_caller]
pub fn shows(of: u32, words: &[&str]) -> HWND {
    let by = Instant::now() + SOON;
    loop {
        let all: Vec<_> = windows(of).into_iter().map(|w| (w, says(w))).collect();
        let found = all
            .iter()
            .find(|(_, s)| words.iter().all(|w| s.contains(w)));
        if let Some((window, _)) = found {
            return *window;
        }
        assert!(Instant::now() < by, "{words:?} in {all:?}");
        nap(5);
    }
}

/// What the buttons are called that there are.
pub fn buttons(window: HWND) -> Vec<String> {
    let all = all(Some(window), w!("Button"));
    all.into_iter()
        .map(text)
        .filter(|name| !name.is_empty())
        .collect()
}

/// Presses the button that is called so, without the mouse.
#[track_caller]
pub fn press(window: HWND, name: &str) {
    let all = all(Some(window), w!("Button"));
    let button = all.iter().find(|b| text(**b).starts_with(name));
    let id = LPARAM(button.expect(name).0 as isize);
    let what = WPARAM((BN_CLICKED as usize) << 16);
    // SAFETY: as Windows says that a button was pressed.
    unsafe { SendMessageW(window, WM_COMMAND, Some(what), Some(id)) };
}
