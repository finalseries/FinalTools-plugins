//! The release program run by FinalTools' own host (`ft-plugin-run`), against a Roon Server that is part of the test: its
//! window comes up on the screen for a few seconds, shows what plays, does what is pressed, and ends with FinalTools. The
//! test puts it on the screen, as FinalTools does over its input window. Without a window the plug-in has its hotkeys.
#![cfg(windows)]

mod core;

use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use core::library::Library;
use core::{zone, Core, ID, TOKEN};
use ft_plugin_guest::core::blocks::{Kind as Block, Style};
use ft_plugin_guest::core::protocol::SaveOutcome;
use ft_plugin_guest::core::settings::Value;
use ft_plugin_guest::core::strip::Act;
use ft_plugin_guest::core::ui::{Event, Kind};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};
use roon::kept::{Kept, Look, Store};
use roon::keys::{Combo, Keys};
use serde_json::json;
use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, TRUE, WPARAM};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GetClientRect, GetWindowTextW, GetWindowThreadProcessId, IsWindow,
    IsWindowVisible, PostMessageW, SendMessageW, SetWindowPos, ShowWindow, HWND_TOPMOST,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, WM_CLOSE, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_QUERYENDSESSION,
};

const SOON: Duration = Duration::from_secs(20);

/// The windows of its own of this process, not the one in the panel: the person at this computer may have one open too.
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
            && String::from_utf16_lossy(&title[..len as usize]) == "音乐"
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

/// The title of what is shown over the input box. It is told once, and not again until it is another.
#[derive(Default)]
struct Strip(Option<String>);

impl Strip {
    fn hear(&mut self, action: &Action) {
        if let Action::Strip(strip) = action {
            self.0 = strip.as_ref().map(|s| {
                let layout = s.0.layout.as_ref().expect("blocks, for this host");
                let mut title = String::new();
                layout.root.visit(&mut |n| {
                    if let Block::Text { text, style } = &n.kind {
                        if *style == Style::Title {
                            title.clone_from(text);
                        }
                    }
                });
                title
            });
        }
    }
}

/// Does FinalTools' part for a while, which is to keep the records it is given, and until the plug-in names the window that
/// is its panel, which is put on the screen.
fn go_on(run: &mut Run, mut actions: Vec<Action>, strip: &mut Strip) -> HWND {
    let (until, limit) = (Duration::from_millis(500), Instant::now() + SOON);
    let (mut until, mut named) = (Instant::now() + until, None);
    loop {
        for action in std::mem::take(&mut actions) {
            strip.hear(&action);
            match action {
                Action::Save { request, .. } => {
                    actions.extend(run.tell(|h| h.saved(request, SaveOutcome::Saved)));
                }
                Action::Ui(tree) => {
                    let Kind::Window { window, height, .. } = tree.root.kind else {
                        panic!("{tree:?}")
                    };
                    let window = HWND(window as usize as *mut _);
                    if named.is_none() {
                        put(window, height as f32);
                        until = Instant::now() + Duration::from_millis(500);
                    }
                    named = Some(window);
                }
                _ => {}
            }
        }
        if let Some(window) = named.filter(|_| Instant::now() > until) {
            return window;
        }
        assert!(Instant::now() < limit, "no panel in {SOON:?}");
        std::thread::sleep(Duration::from_millis(20));
        // The host looks at what came when it has something to say.
        actions.extend(run.tell(|h| h.theme(false)));
    }
}

fn scale(window: HWND) -> f32 {
    // SAFETY: no pointers.
    let dpi = unsafe { GetDpiForWindow(window) };
    dpi as f32 / 96.
}

/// Where FinalTools would have it.
fn put(window: HWND, high: f32) {
    assert!(!seen(window), "only FinalTools shows it");
    let (scale, how) = (scale(window), SWP_NOACTIVATE | SWP_SHOWWINDOW);
    let (wide, high) = ((980. * scale) as i32, (high * scale) as i32);
    // SAFETY: no pointers.
    unsafe { SetWindowPos(window, Some(HWND_TOPMOST), 40, 40, wide, high, how) }.unwrap();
}

fn seen(window: HWND) -> bool {
    // SAFETY: no pointers.
    unsafe { IsWindowVisible(window) }.as_bool()
}

/// FinalTools closes the panel.
fn close(run: &mut Run, window: HWND) {
    // SAFETY: no pointers.
    let _ = unsafe { ShowWindow(window, SW_HIDE) };
    run.tell(|h| h.close());
}

fn is_there(window: HWND) -> bool {
    // SAFETY: no pointers.
    unsafe { IsWindow(Some(window)) }.as_bool()
}

/// Presses the big button under the cover.
fn press_main(window: HWND) {
    let scale = scale(window);
    let at = ((437. * scale) as isize) << 16 | (204. * scale) as isize;
    for (message, button) in [(WM_MOUSEMOVE, 0), (WM_LBUTTONDOWN, 1), (WM_LBUTTONUP, 0)] {
        post(window, message, button, at);
    }
}

/// How wide what is in the window is, as its screen has it.
fn width(window: HWND) -> i32 {
    let mut inside = RECT::default();
    // SAFETY: the number outlives the call that writes it.
    unsafe { GetClientRect(window, &mut inside) }.unwrap();
    (inside.right as f32 / scale(window)).round() as i32
}

/// The small window gets its list and loses it again, each time bit by bit.
fn unfolds(window: HWND) {
    until("size", || (width(window) == 320).then_some(()));
    // Beside "close", in the corner of the small one, and in the row over the list.
    for (x, y, to) in [(277., 15., 760), (661., 28., 320)] {
        let scale = scale(window);
        // The row may still be on its way there.
        std::thread::sleep(Duration::from_millis(300));
        let at = ((y * scale) as isize) << 16 | (x * scale) as isize;
        // The corner's buttons are there only while the pointer is on the window.
        post(window, WM_MOUSEMOVE, 0, at);
        std::thread::sleep(Duration::from_millis(300));
        let start = Instant::now();
        post(window, WM_LBUTTONDOWN, 1, at);
        post(window, WM_LBUTTONUP, 0, at);
        let mut all = vec![width(window)];
        while *all.last().unwrap() != to {
            assert!(start.elapsed() < SOON, "{to}: {all:?}");
            std::thread::sleep(Duration::from_millis(1));
            let now = width(window);
            if all.last() != Some(&now) {
                all.push(now);
            }
        }
        println!("to {to} in {} ms: {all:?}", start.elapsed().as_millis());
        let widens = to == 760;
        assert!(all.windows(2).all(|w| (w[0] < w[1]) == widens), "{all:?}");
        if own_window::hosted::moves() {
            assert!(all.len() > 4, "{all:?}");
        }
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
        // No test asks lrclib.net for the words of its songs.
        look: Look {
            lyrics: false,
            ..Look::default()
        },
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
    let mut strip = Strip::default();
    let window = go_on(&mut run, actions, &mut strip);
    println!("the panel after {} ms", began.elapsed().as_millis());
    wait("get_image");
    println!("the cover after {} ms", began.elapsed().as_millis());
    // Opened again it is the same window.
    close(&mut run, window);
    let actions = run.tell(|h| h.open(Some(Record::Data(kept.write()))));
    // The button is there once the window was drawn with the zone.
    assert_eq!(go_on(&mut run, actions, &mut strip), window);
    assert_eq!(own(), None);
    press_main(window);
    wait("control");
    run.tell(|h| h.input("专辑"));
    let mut both = ["one", "other"].map(|_| next("search", &|one| one.starts_with("search ")));
    both.sort();
    assert_eq!(both, ["search 专辑", "search 專輯"]);
    println!("open: {:.1} MB", run.memory() as f64 / 1e6);

    // Out of the panel into a small window of its own, and the panel closes.
    let small = Event::Key {
        key: "m".into(),
        ctrl: true,
        alt: false,
        shift: true,
        win: false,
        held: false,
    };
    run.tell(|h| h.event(small));
    run.wait(SOON, |a| {
        strip.hear(a);
        matches!(a, Action::Close)
    });
    let its_own = until("small window", own);
    unfolds(its_own);
    close(&mut run, window);

    // The process stays when that is closed too, and what plays is still shown over the input box and can be paused there.
    post(its_own, WM_CLOSE, 0, 0);
    until("end of the small window", || own().is_none().then_some(()));
    while strip.0.as_deref() != Some("歌") {
        run.wait(SOON, |a| {
            strip.hear(a);
            matches!(a, Action::Strip(_))
        });
    }
    let play = Act::Pressed {
        button: "play".into(),
    };
    run.tell(|h| h.strip(play));
    wait("control");
    // What was in the panel goes when nobody comes back to it, and all that drew it.
    let limit = Instant::now() + Duration::from_secs(60);
    while is_there(window) || run.memory() >= 80_000_000 {
        let there = is_there(window);
        assert!(
            Instant::now() < limit,
            "{} bytes, the window {there}",
            run.memory()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    println!("closed: {:.1} MB", run.memory() as f64 / 1e6);

    // It comes again, and ends with FinalTools.
    let actions = run.tell(|h| h.open(Some(Record::Data(kept.write()))));
    let window = go_on(&mut run, actions, &mut strip);
    run.quit();
    wait("");
    assert!(!is_there(window));

    // Also when it was closed only just before.
    let (mut run, actions) = Run::open(&exe, Record::Data(kept.write()));
    let window = go_on(&mut run, actions, &mut strip);
    wait("get_image");
    close(&mut run, window);
    run.quit();
    wait("");
}

/// Asks the process as Windows does before it ends. None while it has no window for that.
fn asks_to_end(process: u32) -> Option<()> {
    let mut window = None;
    loop {
        let mut of = 0;
        // SAFETY: the title and the number outlive the calls. The message has no pointers.
        unsafe {
            window = FindWindowExW(None, window, PCWSTR::null(), roon::ENDS).ok();
            GetWindowThreadProcessId(window?, Some(&raw mut of));
            if of == process {
                assert_eq!(SendMessageW(window?, WM_QUERYENDSESSION, None, None).0, 1);
                return Some(());
            }
        }
    }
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
    // Its settings are there without a player, and what is set is kept, by FinalTools and by itself.
    let page = |seen: &[Action]| {
        let pages = seen.iter().rev().find_map(|a| match a {
            Action::Settings { page, .. } => Some(page.clone()),
            _ => None,
        });
        pages.expect("a page")
    };
    let seen = run.tell(|h| h.open_settings(1, Some(Record::Data(kept.write()))));
    assert!(page(&seen).row("key.next").is_some());
    let classic = Value::Chosen("classic".into());
    let seen = run.tell(|h| assert_eq!(h.set("strip", classic), None));
    assert!(page(&seen).trouble.is_none());
    let saved = seen.iter().any(|a| matches!(a, Action::Save { .. }));
    assert!(saved && !free(combo), "it has its hotkey as before");
    // Without its last key, and with it again.
    run.tell(|h| assert_eq!(h.set("key.next", Value::Text(String::new())), None));
    assert!(free(combo));
    run.tell(|h| assert_eq!(h.set("key.next", Value::Text(next.to_lowercase())), None));
    assert!(!free(combo));
    run.tell(|h| h.close_settings());
    // Windows is about to end: it answers, and goes on for as long as that takes.
    until("window that hears of it", || asks_to_end(run.pid()));
    run.tell(|h| h.theme(true));
    assert!(!free(combo));
    run.quit();
    assert!(free(combo));
}
