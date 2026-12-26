//! The release program run by FinalTools' own host (`ft-plugin-run`), against a Roon Server that is part of the test: its
//! window comes up on the screen for a few seconds, shows what plays, does what is pressed, and ends with FinalTools.
//! Without a window it has its hotkeys.
#![cfg(windows)]

mod core;

use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use core::library::Library;
use core::{zone, Core, ID, TOKEN};
use ft_plugin_guest::core::protocol::SaveOutcome;
use ft_plugin_guest::core::strip::Act;
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};
use roon::kept::{Kept, Store};
use roon::keys::{Combo, Keys};
use serde_json::json;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, TRUE, WPARAM};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CHAR,
    WM_CLOSE, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
};

const SOON: Duration = Duration::from_secs(20);

/// The player's windows of this process: the person at this computer may have one open too.
fn windows(process: u32) -> Vec<HWND> {
    unsafe extern "system" fn each(window: HWND, all: LPARAM) -> BOOL {
        // SAFETY: `all` is the list below, which lives until `EnumWindows` returns.
        unsafe { (*(all.0 as *mut Vec<HWND>)).push(window) };
        TRUE
    }
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: the list outlives the call, and only `each` touches it meanwhile.
    unsafe { EnumWindows(Some(each), LPARAM(&raw mut all as isize)).unwrap() };
    all.retain(|window| {
        let (mut title, mut of) = ([0; 200], 0);
        // SAFETY: a window that is gone has no title and no process. The number outlives the call that writes it.
        let (len, seen) = unsafe {
            GetWindowThreadProcessId(*window, Some(&raw mut of));
            (
                GetWindowTextW(*window, &mut title),
                IsWindowVisible(*window),
            )
        };
        of == process
            && seen.as_bool()
            && String::from_utf16_lossy(&title[..len as usize]) == "Roon 播放器"
    });
    all
}

fn until<T>(what: &str, mut found: impl FnMut() -> Option<T>) -> T {
    let limit = Instant::now() + SOON;
    loop {
        if let Some(found) = found() {
            return found;
        }
        assert!(Instant::now() < limit, "no {what} in {SOON:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn post(window: HWND, message: u32, w: usize, l: isize) {
    // SAFETY: a message without pointers.
    unsafe { PostMessageW(Some(window), message, WPARAM(w), LPARAM(l)).unwrap() };
}

/// Does FinalTools' part for a while, which is to keep the records it is given.
fn go_on(run: &mut Run, mut actions: Vec<Action>) {
    let until = Instant::now() + Duration::from_millis(500);
    while Instant::now() < until {
        for action in std::mem::take(&mut actions) {
            if let Action::Save { request, .. } = action {
                actions.extend(run.tell(|h| h.saved(request, SaveOutcome::Saved)));
            }
        }
        std::thread::sleep(Duration::from_millis(20));
        // The host looks at what came when it has something to say.
        actions.extend(run.tell(|h| h.theme(false)));
    }
}

/// Presses the big button in the middle of the left side.
fn press_main(window: HWND) {
    // SAFETY: no pointers.
    let scale = unsafe { GetDpiForWindow(window) } as f32 / 96.;
    let at = ((415. * scale) as isize) << 16 | (160. * scale) as isize;
    for (message, button) in [(WM_MOUSEMOVE, 0), (WM_LBUTTONDOWN, 1), (WM_LBUTTONUP, 0)] {
        post(window, message, button, at);
    }
}

#[test]
fn it_plays_searches_and_ends() {
    // SAFETY: before this process has a window.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let exe = build("roon");
    let core = Core::new();
    let kept = Kept {
        server: Some(ID.into()),
        at: Some(core.at()),
        tokens: [(ID.into(), TOKEN.into())].into(),
        ..Kept::default()
    };
    // What the server was asked for, until each connection's end, which is an empty one.
    let (say, asked) = channel::<String>();
    std::thread::spawn(move || {
        let songs = [("繁體", "A", "專輯", 1, "1"), ("简体", "A", "专辑", 1, "2")];
        let mut library = Library::new(&songs);
        loop {
            let (mut guest, zones) = core.listener(json!([zone(1, "playing", "歌", 30)]));
            while let Some(request) = guest.next() {
                let method = request.name.rsplit('/').next().unwrap().to_string();
                match method.as_str() {
                    "subscribe_queue" => {
                        guest.go_on(&request, "Subscribed", json!({"items": []}));
                    }
                    "get_image" => {
                        let photo = include_bytes!("../../../testdata/photo.jpg");
                        guest.picture(&request, photo);
                    }
                    "browse" | "load" => {
                        let body = request.json();
                        let answer = library.answer(&method, body);
                        guest.complete(&request, "Success", answer);
                        for text in library.searched.drain(..) {
                            say.send(format!("search {text}")).unwrap();
                        }
                        continue;
                    }
                    "control" => {
                        guest.complete(&request, "Success", None);
                        let paused = json!({"zones_changed": [zone(1, "paused", "歌", 30)]});
                        guest.go_on(&zones, "Changed", paused);
                    }
                    _ => guest.complete(&request, "Success", None),
                }
                say.send(method).unwrap();
            }
            say.send(String::new()).unwrap();
        }
    });
    // The next one that is as it should be. All that come before it have the same time together.
    let next = |what: &str, is: &dyn Fn(&str) -> bool| {
        let limit = Instant::now() + SOON;
        loop {
            match asked.recv_timeout(limit.saturating_duration_since(Instant::now())) {
                Ok(one) if is(&one) => return one,
                Ok(_) if Instant::now() < limit => {}
                _ => panic!("no {what} in {SOON:?}"),
            }
        }
    };
    let wait = |what: &str| drop(next(what, &|one| one == what));

    let began = Instant::now();
    let (mut run, actions) = Run::open(&exe, Record::Data(kept.write()));
    let process = run.pid();
    let own = || windows(process).pop();
    let window = until("window", own);
    println!("window after {} ms", began.elapsed().as_millis());
    wait("get_image");
    println!("the cover after {} ms", began.elapsed().as_millis());
    go_on(&mut run, actions);
    // Chosen again it is the same window.
    run.tell(|h| h.close());
    let actions = run.tell(|h| h.open(Some(Record::Data(kept.write()))));
    // The button is there once the window was drawn with the zone.
    go_on(&mut run, actions);
    assert_eq!(windows(process), [window]);
    press_main(window);
    wait("control");
    for unit in "专辑".encode_utf16() {
        post(window, WM_CHAR, unit.into(), 1);
    }
    let mut both = ["one", "other"].map(|_| next("search", &|one| one.starts_with("search ")));
    both.sort();
    assert_eq!(both, ["search 专辑", "search 專輯"]);
    println!("open: {:.1} MB", run.memory() as f64 / 1e6);

    // FinalTools hears of it when the window is closed. The process stays, and what plays is still shown over its input box
    // and can be paused there.
    post(window, WM_CLOSE, 0, 0);
    run.wait(SOON, |a| matches!(a, Action::Close));
    let is_strip = |a: &Action| matches!(a, Action::Strip(Some((s, _))) if s.title == "歌");
    run.wait(SOON, is_strip);
    let play = Act::Pressed {
        button: "play".into(),
    };
    run.tell(|h| h.strip(play));
    wait("control");
    until("end of the window", || own().is_none().then_some(()));
    // What drew it goes too.
    let closed = until("memory given back", || {
        let memory = run.memory();
        (memory < 80_000_000).then_some(memory)
    });
    println!("closed: {:.1} MB", closed as f64 / 1e6);

    // It comes again, and ends with FinalTools.
    run.tell(|h| h.open(Some(Record::Data(kept.write()))));
    until("second window", own);
    run.quit();
    wait("");
    until("end of the window", || own().is_none().then_some(()));

    // Also when it was closed only just before.
    let (mut run, _) = Run::open(&exe, Record::Data(kept.write()));
    let process = run.pid();
    let window = until("third window", || windows(process).pop());
    wait("get_image");
    post(window, WM_CLOSE, 0, 0);
    run.wait(SOON, |a| matches!(a, Action::Close));
    run.quit();
    wait("");
}

/// Whether this process could have the hotkey, which it gives back at once.
fn free(combo: Combo) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS,
    };
    // SAFETY: no pointers. Both calls are on this thread, to which the hotkey belongs in between.
    unsafe {
        let mods = HOT_KEY_MODIFIERS(combo.mods);
        let got = RegisterHotKey(None, 1, mods, combo.key.into()).is_ok();
        got && UnregisterHotKey(None, 1).is_ok()
    }
}

#[test]
fn its_hotkeys_are_there_from_the_start_and_go_with_it() {
    let exe = build("roon");
    // No keyboard has it.
    let next = "Ctrl+Alt+Shift+Win+F22";
    let combo = Combo::read(next).unwrap();
    let keys = Keys {
        next: next.into(),
        ..Keys::default()
    };
    let kept = Kept {
        keys,
        ..Kept::default()
    };
    assert!(free(combo));
    let mut run = Run::start(&exe, |folder| {
        assert!(Store::new(folder.into()).write(&kept));
    });
    // It has them before it hears of anything. To look any sooner would be to take them from it.
    run.tell(|h| h.theme(false));
    assert!(!free(combo));
    let memory = run.memory() >> 10;
    println!("private memory in the background: {memory} KB");
    assert!(memory < 10 << 10);
    run.quit();
    assert!(free(combo));
}
