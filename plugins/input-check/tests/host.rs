//! The release program run by FinalTools' own host (`ft-plugin-run`), with its window on the screen for a few seconds. The test
//! puts it there, as FinalTools does under its input row. No input window is behind it, so nothing here has the keyboard.
#![cfg(windows)]

use std::time::{Duration, Instant};

use ft_plugin_guest::core::ui::{Event, Kind};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    IsWindow, IsWindowVisible, SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW,
};

const SOON: Duration = Duration::from_secs(20);

/// The window that the plug-in says is its panel, and whether all keys are for it.
fn named(action: &Action) -> Option<(HWND, bool)> {
    let Action::Ui(tree) = action else {
        return None;
    };
    match tree.root.kind {
        Kind::Window {
            window,
            height: 592,
            back: false,
            keys,
            action: None,
        } => Some((HWND(window as usize as *mut _), keys)),
        _ => panic!("{tree:?}"),
    }
}

/// Until it says so again, or has in `before`.
fn told(run: &mut Run, before: &[Action]) -> (HWND, bool) {
    let last = before.iter().rev().find_map(named);
    last.unwrap_or_else(|| named(&run.wait(SOON, |a| named(a).is_some())).unwrap())
}

fn press(run: &mut Run, key: &str) -> Vec<Action> {
    let key = Event::Key {
        key: key.into(),
        ctrl: false,
        alt: false,
        shift: false,
        win: false,
        held: false,
    };
    run.tell(|h| h.event(key))
}

fn seen(window: HWND) -> bool {
    // SAFETY: no pointers.
    unsafe { IsWindowVisible(window) }.as_bool()
}

#[test]
fn it_stands_in_the_panel_and_ends_with_it() {
    let exe = build("input-check");
    let began = Instant::now();
    let (mut run, actions) = Run::open(&exe, Record::Empty);
    let (window, keys) = told(&mut run, &actions);
    println!("the panel after {} ms", began.elapsed().as_millis());
    assert!(keys, "every key is to be tested");
    assert!(!seen(window), "only FinalTools shows it");
    let how = SWP_NOACTIVATE | SWP_SHOWWINDOW;
    // SAFETY: no pointers.
    unsafe { SetWindowPos(window, Some(HWND_TOPMOST), 40, 40, 980, 592, how) }.unwrap();
    // The keyboard never came to it: it takes no keys any more, and shows what there is.
    assert_eq!(told(&mut run, &[]), (window, false));
    println!("{:.1} MB", run.memory() as f64 / 1e6);

    // Enter goes on with it, and has FinalTools come to the front.
    let mut actions = press(&mut run, "enter");
    if !actions.iter().any(|a| matches!(a, Action::Front)) {
        actions.push(run.wait(SOON, |a| matches!(a, Action::Front)));
    }
    // Esc that no finger pressed is a way out.
    let actions = press(&mut run, "escape");
    let mut last = told(&mut run, &actions);
    while last.1 {
        last = told(&mut run, &[]);
    }
    assert_eq!(last, (window, false));

    run.tell(|h| h.close());
    run.quit();
    // SAFETY: no pointers.
    assert!(!unsafe { IsWindow(Some(window)) }.as_bool());
}
