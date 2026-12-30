//! The window beside the results of FinalTools, as that program has it: hidden, or shown where no screen is. It takes neither
//! the screen nor the focus.
#![cfg(windows)]

mod common;

use common::*;
use preview_window::desk::{Subject, What};
use preview_window::{Order, Said};
use windows::core::w;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::*;

fn asks(stage: &Stage, number: u32, name: &str) {
    let subject = Subject {
        what: What::File,
        path: Some(stage.at(name).into()),
        name: name.into(),
        title: name.into(),
        size: None,
        modified: None,
        id: Vec::new(),
    };
    stage.order(Order::Beside {
        number,
        dark: false,
        subject,
    });
}

/// The window that is said to show this.
fn shown(stage: &Stage, number: u32) -> HWND {
    match stage.heard(ms(5_000)) {
        Some(Said::Beside { number: n, window }) if n == number => HWND(window as _),
        said => panic!("{number}: {said:?}"),
    }
}

/// The same, after what was said of those before it, which may have been seen if this test was held up meanwhile.
fn shown_at_last(stage: &Stage, number: u32) -> HWND {
    loop {
        match stage.heard(ms(5_000)) {
            Some(Said::Beside { number: n, .. }) if n < number => {}
            Some(Said::Beside { number: n, window }) if n == number => return HWND(window as _),
            said => panic!("{number}: {said:?}"),
        }
    }
}

fn is_visible(window: HWND) -> bool {
    // SAFETY: only asks.
    unsafe { IsWindowVisible(window) }.as_bool()
}

/// As FinalTools does it.
fn place(window: HWND, w: i32, h: i32) {
    let how = SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS | SWP_SHOWWINDOW | SWP_NOZORDER;
    // SAFETY: only asks for it.
    unsafe { SetWindowPos(window, None, -9_000, -9_000, w, h, how) }.unwrap();
}

#[test]
fn it_says_what_it_shows_and_nothing_is_left_of_it() {
    let stage = Stage::new();
    stage.file("slow.txt", "slow wait=2000");
    stage.file("first.txt", "first");
    stage.file("last.txt", "last");
    asks(&stage, 1, "first.txt");
    let window = shown(&stage, 1);
    assert!(says(window).contains("first"));
    assert!(!is_visible(window), "FinalTools shows it");
    let before = front();
    place(window, 460, 500);
    until("it is seen", ms(3_000), || is_visible(window));
    assert_eq!(front(), before);

    // What is seen stays until there is something of another. That only the last of many is read is tested with the app.
    asks(&stage, 2, "slow.txt");
    asks(&stage, 3, "slow.txt");
    asks(&stage, 4, "slow.txt");
    assert!(!says(window).is_empty(), "it is never empty");
    asks(&stage, 5, "last.txt");
    assert_eq!(shown_at_last(&stage, 5), window);
    assert!(says(window).contains("last"));
    // A card is something as well.
    asks(&stage, 6, "nowhere.txt");
    assert_eq!(shown(&stage, 6), window);
    let at = rect(window);
    assert_eq!((at.right - at.left, at.bottom - at.top), (460, 500));
    assert_eq!(stage.heard(ms(600)), None, "each is said once");

    asks(&stage, 7, "slow.txt");
    stage.order(Order::BesideOver);
    until("it is hidden", ms(500), || !is_visible(window));
    // Seven were asked for, and that.
    assert_eq!(stage.heard(ms(2_000)), Some(Said::Empty(8)));
    until("no reader is left", ms(2_000), || stage.readers() == 0);
    assert_eq!(says(window), "");

    asks(&stage, 8, "first.txt");
    assert_eq!(shown(&stage, 8), window, "the same is used again");
    assert!(!is_visible(window));
}

#[test]
fn it_is_another_one_than_the_others() {
    let stage = Stage::new();
    stage.file("a.txt", "a");
    asks(&stage, 1, "a.txt");
    let window = shown(&stage, 1);
    // SAFETY: only asks.
    let parent = unsafe { GetAncestor(window, GA_PARENT) };
    // SAFETY: only asks.
    assert_eq!(parent, unsafe { GetDesktopWindow() });
    // What the selection does is nothing to it.
    stage.gone();
    assert_eq!(stage.heard(ms(300)), None);
    assert!(says(window).contains('a'));
    // Nor is it closed by what closes a window.
    // SAFETY: as any program may.
    unsafe { SendMessageW(window, WM_CLOSE, None, None) };
    assert_eq!(stage.heard(ms(300)), None);
    let all = children(window, w!("FinalTools.Preview.Content"));
    assert_eq!(all.len(), 1);
    assert!(stage.buttons(window).is_empty(), "nothing is around a text");
}
