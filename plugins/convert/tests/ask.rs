//! What the release program asks in windows of its own: each is on a desktop of its own here, so it takes the keyboard from nobody.
#![cfg(windows)]

use std::io::{BufRead, BufReader, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use convert_core::To;
use ft_plugin_run::{build, workspace};
use windows::core::{BOOL, HSTRING, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GENERIC_ALL, HWND, LPARAM, RECT, TRUE, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::System::StationsAndDesktops::{CloseDesktop, CreateDesktopW};
use windows::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, TerminateProcess, WaitForSingleObject,
    CREATE_UNICODE_ENVIRONMENT, PROCESS_INFORMATION, STARTUPINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
    WM_KEYDOWN, WM_KEYUP,
};

/// Runs a test here again, in a process on a desktop of its own. None when that was done, and there the program, which was built
/// before: that takes as long as it takes.
fn aside(test: &str) -> Option<PathBuf> {
    const ASIDE: &str = "FT_ASIDE";
    if let Some(program) = std::env::var_os(ASIDE) {
        return Some(program.into());
    }
    let program = build("convert");
    let name = format!("ft-convert-{}-{test}", std::process::id());
    let exe = std::env::current_exe().unwrap();
    let line = format!("\"{}\" --exact {test} --nocapture", exe.display());
    let mut line: Vec<u16> = line.encode_utf16().chain([0]).collect();
    let mut on: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let mut environment: Vec<u16> = Vec::new();
    for (key, value) in std::env::vars_os().chain([(ASIDE.into(), program.into_os_string())]) {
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
    unsafe {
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
        let ended = WaitForSingleObject(process.hProcess, 120_000) == WAIT_OBJECT_0;
        if !ended {
            let _ = TerminateProcess(process.hProcess, 1);
        }
        GetExitCodeProcess(process.hProcess, &mut code).unwrap();
        let _ = CloseHandle(process.hThread);
        let _ = CloseHandle(process.hProcess);
        let _ = CloseDesktop(desktop);
        assert!(ended, "{test} did not end in two minutes");
    }
    assert_eq!(code, 0, "{test} failed on its own desktop");
    None
}

/// A window of a process that is seen.
fn window(pid: u32) -> Option<HWND> {
    unsafe extern "system" fn each(window: HWND, all: LPARAM) -> BOOL {
        // SAFETY: `all` is the list below, which lives until `EnumWindows` returns.
        unsafe { (*(all.0 as *mut Vec<HWND>)).push(window) };
        TRUE
    }
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: the list outlives the call, and only `each` touches it meanwhile. A desktop without a window is an error.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut all as isize)) };
    all.into_iter().find(|window| {
        let (mut owner, mut place) = (0, RECT::default());
        // SAFETY: what is written to is there, and a window that is gone has no owner.
        unsafe {
            GetWindowThreadProcessId(*window, Some(&mut owner));
            let _ = GetWindowRect(*window, &mut place);
            owner == pid && IsWindowVisible(*window).as_bool() && place.right > place.left
        }
    })
}

fn until<T>(what: &str, mut found: impl FnMut() -> Option<T>) -> T {
    let limit = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(found) = found() {
            return found;
        }
        assert!(Instant::now() < limit, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Ends with the test, whatever becomes of that.
struct Asked(Child);

impl Drop for Asked {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Asked {
    fn new(program: &Path, ask: &str) -> Asked {
        let child = Command::new(program)
            .arg("--ask")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn();
        let mut asked = Asked(child.unwrap());
        let file = workspace().join("testdata").join("photo.jpg");
        let order = serde_json::json!({ "ask": ask, "files": [file], "folder": "", "dark": true });
        let to = asked.0.stdin.as_mut().unwrap();
        // It hears of another theme at any time.
        write!(to, "{order}\nfalse\n").unwrap();
        asked
    }

    fn window(&self) -> HWND {
        until("there is no window", || window(self.0.id()))
    }

    /// All it says until it ends.
    fn says(&mut self) -> Vec<String> {
        let out = self.0.stdout.take().unwrap();
        let lines = BufReader::new(out).lines().map(Result::unwrap).collect();
        until("it does not end", || self.0.try_wait().unwrap());
        lines
    }
}

#[test]
fn a_card_says_what_is_to_be_done_and_is_gone() {
    let Some(program) = aside("a_card_says_what_is_to_be_done_and_is_gone") else {
        return;
    };
    for (ask, key, says) in [
        ("Size", 0x0D, Some(To::Scaled(60))),
        ("Size", 0x1B, None),
        ("Bytes", 0x1B, None),
    ] {
        let mut asked = Asked::new(&program, ask);
        let window = asked.window();
        for message in [WM_KEYDOWN, WM_KEYUP] {
            // SAFETY: nothing is given with it but the key.
            unsafe { PostMessageW(Some(window), message, WPARAM(key), LPARAM(1)) }.unwrap();
        }
        let said: Vec<To> = asked
            .says()
            .iter()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(said, Vec::from_iter(says), "{ask}");
    }
}

#[test]
fn the_window_for_a_colour_goes_when_it_is_closed_and_with_who_asked_for_it() {
    let Some(program) =
        aside("the_window_for_a_colour_goes_when_it_is_closed_and_with_who_asked_for_it")
    else {
        return;
    };
    let mut asked = Asked::new(&program, "Colour");
    // SAFETY: nothing is given with it.
    unsafe { PostMessageW(Some(asked.window()), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
    assert!(asked.says().is_empty());
    let mut asked = Asked::new(&program, "Colour");
    asked.window();
    drop(asked.0.stdin.take());
    assert!(asked.says().is_empty());
}
