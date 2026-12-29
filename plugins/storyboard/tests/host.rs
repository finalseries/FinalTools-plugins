//! The release program run by FinalTools' own host (`ft-plugin-run`), with a window on the screen for a few seconds.
#![cfg(windows)]

use std::fs;
use std::io::Read;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use ft_plugin_run::host::Record;
use ft_plugin_run::{build, Run};
use serde_json::{json, Value};
use windows::core::{BOOL, HSTRING, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GENERIC_ALL, HWND, LPARAM, POINT, RECT, TRUE, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::StationsAndDesktops::{CloseDesktop, CreateDesktopW};
use windows::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, TerminateProcess, WaitForSingleObject,
    CREATE_UNICODE_ENVIRONMENT, PROCESS_INFORMATION, STARTUPINFOW,
};
use windows::Win32::UI::Controls::{
    CreateSyntheticPointerDevice, DestroySyntheticPointerDevice, POINTER_FEEDBACK_NONE,
    POINTER_TYPE_INFO, POINTER_TYPE_INFO_0,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::Pointer::{
    InjectSyntheticPointerInput, POINTER_FLAGS, POINTER_FLAG_DOWN, POINTER_FLAG_INCONTACT,
    POINTER_FLAG_INRANGE, POINTER_FLAG_UP, POINTER_FLAG_UPDATE, POINTER_INFO, POINTER_PEN_INFO,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClientRect, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
    PostMessageW, SendMessageTimeoutW, SetForegroundWindow, SetWindowPos, HWND_TOPMOST,
    PEN_FLAG_BARREL, PEN_FLAG_ERASER, PEN_FLAG_INVERTED, PEN_FLAG_NONE, PEN_MASK_PRESSURE, PT_PEN,
    SMTO_NORMAL, SWP_NOMOVE, SWP_NOSIZE, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NULL,
};

/// One window at a time, for the pen goes to the one in front.
static SCREEN: Mutex<()> = Mutex::new(());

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
        seen.as_bool() && owner == pid && title == "分镜速写板"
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

/// Starts it with a folder for the boards that is not the person's.
fn start() -> (Run, HWND, PathBuf) {
    // SAFETY: before this process has a window.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let exe = build("storyboard");
    let mut boards = PathBuf::new();
    let began = Instant::now();
    let mut run = Run::start(&exe, |folder| {
        boards = folder.join("boards");
        // One was open before, so it begins with a blank board and not with the one to look at.
        let last = boards.join("gone.ftboard");
        let settings = json!({ "folder": boards, "last": last }).to_string();
        fs::write(folder.join("settings.json"), settings).unwrap();
    });
    run.tell(|h| h.open(Some(Record::Empty)));
    let window = until("window", || windows(run.pid()).first().copied());
    println!("window after {} ms", began.elapsed().as_millis());
    std::thread::sleep(Duration::from_millis(500));
    keeps_up(window);
    (run, window, boards)
}

/// Waits until the program answers at once, five times one after the other. The first pictures and the first stroke take
/// it long on a slow computer, and Windows keeps only the ends of a stroke when the next one begins before it was read.
fn keeps_up(window: HWND) {
    let mut quick = 0;
    until("quick answer", || {
        let asked = Instant::now();
        // SAFETY: a message without pointers, which asks for nothing.
        let answer = unsafe {
            SendMessageTimeoutW(
                window,
                WM_NULL,
                WPARAM(0),
                LPARAM(0),
                SMTO_NORMAL,
                5000,
                None,
            )
        };
        let soon = answer.0 != 0 && asked.elapsed() < Duration::from_millis(20);
        quick = if soon { quick + 1 } else { 0 };
        (quick == 5).then_some(())
    });
}

/// About the middle of the picture, in the window's pixels, and how many of them are one of a usual screen.
fn middle(window: HWND) -> (i32, i32, f32) {
    let mut client = RECT::default();
    // SAFETY: the window is there, and the rectangle outlives the call.
    let scale = unsafe {
        GetClientRect(window, &mut client).unwrap();
        GetDpiForWindow(window) as f32 / 96.
    };
    // The picture is nearly all of the window, a little above its middle.
    let y = client.bottom as f32 / 2. - 40. * scale;
    ((client.right as f32 / 2.) as i32, y as i32, scale)
}

/// The marks of all shots of the only board in a folder.
fn marks(boards: &Path) -> Vec<Value> {
    let files: Vec<_> = fs::read_dir(boards)
        .unwrap()
        .map(|f| f.unwrap().path())
        .collect();
    assert_eq!(files.len(), 1, "{files:?}");
    let mut zip = zip::ZipArchive::new(fs::File::open(&files[0]).unwrap()).unwrap();
    let mut text = String::new();
    zip.by_name("board.json")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    let board: Value = serde_json::from_str(&text).unwrap();
    let shots = board["shots"].as_array().unwrap().iter();
    shots
        .flat_map(|s| s["first"]["marks"].as_array().unwrap().clone())
        .collect()
}

/// Runs one of the tests here again, in a process whose windows are on a desktop of their own. The window comes to the
/// front, so on the person's desktop it would get what they type and where their mouse is, and draw something else.
/// False in that process, which is to do the test.
fn aside(test: &str) -> bool {
    const ASIDE: &str = "FT_ASIDE";
    if std::env::var_os(ASIDE).is_some() {
        return false;
    }
    let name = format!("ft-storyboard-{}", std::process::id());
    let exe = std::env::current_exe().unwrap();
    let line = format!("\"{}\" --exact {test} --nocapture", exe.display());
    let mut line: Vec<u16> = line.encode_utf16().chain([0]).collect();
    let mut on: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let mut environment: Vec<u16> = Vec::new();
    for (key, value) in std::env::vars_os().chain([(ASIDE.into(), "1".into())]) {
        environment.extend(key.encode_wide().chain([u16::from(b'=')]));
        environment.extend(value.encode_wide().chain([0]));
    }
    environment.push(0);
    let start = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        lpDesktop: PWSTR(on.as_mut_ptr()),
        ..Default::default()
    };
    let mut process = PROCESS_INFORMATION::default();
    let mut code = 1;
    // SAFETY: what the calls are given outlives them, and the handles are closed once, after the process has ended.
    let ended = unsafe {
        let name = HSTRING::from(name);
        let desktop =
            CreateDesktopW(&name, None, None, Default::default(), GENERIC_ALL.0, None).unwrap();
        CreateProcessW(
            None,
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            true,
            CREATE_UNICODE_ENVIRONMENT,
            Some(environment.as_ptr().cast()),
            None,
            &start,
            &mut process,
        )
        .unwrap();
        // The program is built already.
        let ended = WaitForSingleObject(process.hProcess, 120_000) == WAIT_OBJECT_0;
        if !ended {
            let _ = TerminateProcess(process.hProcess, 1);
        }
        GetExitCodeProcess(process.hProcess, &mut code).unwrap();
        let _ = CloseHandle(process.hThread);
        let _ = CloseHandle(process.hProcess);
        let _ = CloseDesktop(desktop);
        ended
    };
    assert!(ended, "{test} did not end in two minutes");
    assert_eq!(code, 0, "{test} failed on its own desktop");
    true
}

#[test]
fn what_is_drawn_outlives_the_end() {
    let _alone = SCREEN.lock();
    build("storyboard");
    if aside("what_is_drawn_outlives_the_end") {
        return;
    }
    let (mut run, window, boards) = start();
    // Chosen again it is the same window.
    run.tell(|h| h.close());
    run.tell(|h| h.open(Some(Record::Empty)));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(windows(run.pid()), [window]);
    println!("{:.1} MB", run.memory() as f64 / 1e6);

    let (x, y, scale) = middle(window);
    let post = |message, button, step: i32| {
        let far = (step as f32 * 2. * scale) as i32;
        let at = LPARAM(((y as isize) << 16) | (x + far) as isize);
        // SAFETY: a message without pointers.
        unsafe { PostMessageW(Some(window), message, WPARAM(button), at).unwrap() };
    };
    post(WM_MOUSEMOVE, 0, 0);
    post(WM_LBUTTONDOWN, 1, 0);
    for step in 1..30 {
        post(WM_MOUSEMOVE, 1, step);
        std::thread::sleep(Duration::from_millis(4));
    }
    let lifted = Instant::now();
    post(WM_LBUTTONUP, 0, 29);
    std::thread::sleep(Duration::from_millis(100));
    keeps_up(window);
    println!("{:.1} MB with a stroke", run.memory() as f64 / 1e6);
    // Before the two seconds after which it is saved by itself, or this says nothing about the end.
    let after = lifted.elapsed();
    assert!(after < Duration::from_millis(1800), "too slow: {after:?}");
    run.quit_and(|_| {
        let marks = marks(&boards);
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0]["kind"], "pen");
        assert!(marks[0]["dots"].as_array().unwrap().len() > 30);
    });
}

/// A pen made by Windows draws, with its pressure, erases with its other end, and holds the picture with its button. It is
/// as if somebody held one to the screen, so it runs where nobody sits: in CI, or with `FT_PEN=1`.
#[test]
fn a_pen_draws_with_its_pressure() {
    if std::env::var_os("CI").is_none() && std::env::var_os("FT_PEN").is_none() {
        println!("skipped: it takes the pointer. FT_PEN=1 runs it");
        return;
    }
    let _alone = SCREEN.lock();
    let (run, window, boards) = start();
    let (x, y, _) = middle(window);
    let mut origin = POINT { x, y };
    // SAFETY: the window is there, and the place outlives the call.
    let pen = unsafe {
        let _ = SetForegroundWindow(window);
        SetWindowPos(
            window,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE,
        )
        .unwrap();
        ClientToScreen(window, &mut origin).unwrap();
        CreateSyntheticPointerDevice(PT_PEN, 1, POINTER_FEEDBACK_NONE).unwrap()
    };
    let touch = |flags: POINTER_FLAGS, step: i32, pressure: u32, end: u32| {
        let info = POINTER_PEN_INFO {
            pointerInfo: POINTER_INFO {
                pointerType: PT_PEN,
                pointerFlags: flags,
                ptPixelLocation: POINT {
                    x: origin.x + step * 3,
                    y: origin.y,
                },
                ..Default::default()
            },
            penFlags: end,
            penMask: PEN_MASK_PRESSURE,
            pressure,
            ..Default::default()
        };
        let info = POINTER_TYPE_INFO {
            r#type: PT_PEN,
            Anonymous: POINTER_TYPE_INFO_0 { penInfo: info },
        };
        // SAFETY: the pen is there, and what it does outlives the call.
        unsafe { InjectSyntheticPointerInput(pen, &[info]).unwrap() };
        std::thread::sleep(Duration::from_millis(8));
    };
    // Not all of the line is erased, for then there would be nothing in the file.
    for (end, steps) in [
        (PEN_FLAG_NONE, 20),
        (PEN_FLAG_INVERTED | PEN_FLAG_ERASER, 6),
        (PEN_FLAG_BARREL, 20),
    ] {
        let on = POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT;
        // It comes near, as a real one does, and goes away again: a pen is turned around in the air.
        touch(
            POINTER_FLAG_INRANGE | POINTER_FLAG_UPDATE,
            0,
            0,
            end & PEN_FLAG_INVERTED,
        );
        touch(on | POINTER_FLAG_DOWN, 0, 100, end);
        for step in 1..=steps {
            touch(on | POINTER_FLAG_UPDATE, step, 100 + step as u32 * 40, end);
        }
        touch(
            POINTER_FLAG_INRANGE | POINTER_FLAG_UP,
            steps,
            0,
            end & PEN_FLAG_INVERTED,
        );
        touch(POINTER_FLAG_UPDATE, steps, 0, PEN_FLAG_NONE);
        std::thread::sleep(Duration::from_millis(100));
        keeps_up(window);
    }
    // SAFETY: nobody uses it any more.
    unsafe { DestroySyntheticPointerDevice(pen) };
    run.quit_and(|_| {
        let marks = marks(&boards);
        let pressures = |mark: &Value| -> Vec<i64> {
            let dots = mark["dots"].as_array().unwrap().chunks(3);
            dots.map(|d| d[2].as_i64().unwrap()).collect()
        };
        for mark in &marks {
            println!("{} {:?}", mark["kind"], pressures(mark));
        }
        // A mouse would have 500 everywhere. The window may not be in front, and still has all of the first stroke.
        let pen = pressures(&marks[0]);
        assert!(pen.len() > 10);
        assert!(pen[0] < 150 && *pen.iter().max().unwrap() > 700);
        let kinds: Vec<_> = marks.iter().map(|m| m["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["pen", "erase"]);
    });
}
