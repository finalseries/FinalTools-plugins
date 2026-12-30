//! The release program run by FinalTools' own host (`ft-plugin-run`). Its window is on a desktop of its own, so it takes the
//! foreground from nobody. Nothing is asked of a service.
#![cfg(windows)]

use std::os::windows::ffi::OsStrExt;
use std::time::{Duration, Instant};

use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};
use windows::core::{BOOL, HSTRING, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GENERIC_ALL, HWND, LPARAM, TRUE, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::System::StationsAndDesktops::{CloseDesktop, CreateDesktopW};
use windows::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, OpenProcess, TerminateProcess, WaitForSingleObject,
    CREATE_UNICODE_ENVIRONMENT, PROCESS_INFORMATION, PROCESS_SYNCHRONIZE, STARTUPINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
};

/// Runs a test here again, in a process on a desktop of its own. Whether that was done, and so nothing is left to do.
fn aside(test: &str) -> bool {
    const ASIDE: &str = "FT_ASIDE";
    if std::env::var_os(ASIDE).is_some() {
        return false;
    }
    let name = format!("ft-imagegen-{}-{test}", std::process::id());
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
    true
}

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
        seen.as_bool() && owner == pid && title == "AI 生图"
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

/// What a version with a panel left with FinalTools.
fn old() -> Vec<u8> {
    let json = br#"{"v":2,"lane":"key","key":"sk-12345678","model":"","size":"auto","quality":"low","entries":[]}"#;
    [&(json.len() as u32).to_le_bytes()[..], json].concat()
}

#[test]
fn it_is_one_window_and_takes_over_what_the_panel_kept() {
    // Built before the time is counted.
    let exe = build("imagegen");
    if aside("it_is_one_window_and_takes_over_what_the_panel_kept") {
        return;
    }
    let began = Instant::now();
    let (mut run, actions) = Run::open(&exe, Record::Data(old()));
    // FinalTools has it no more, and there is no panel.
    assert!(
        matches!(&actions[..], [Action::Save { bytes, .. }] if bytes.is_empty()),
        "{actions:?}"
    );
    let window = until("window", || windows(run.pid()).first().copied());
    println!("window after {} ms", began.elapsed().as_millis());
    assert_eq!(run.tell(|h| h.input("一只猫")), []);

    // Chosen again it is the same window.
    run.tell(|h| h.close());
    assert_eq!(run.tell(|h| h.open(Some(Record::Empty))), []);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(windows(run.pid()), [window]);
    run.quit_and(|own| {
        assert!(own.join("wallet.bin").is_file() && own.join("canvas").is_dir());
    });
}

#[test]
fn the_program_ends_with_its_window() {
    let exe = build("imagegen");
    if aside("the_program_ends_with_its_window") {
        return;
    }
    let (run, _) = Run::open(&exe, Record::Empty);
    let window = until("window", || windows(run.pid()).first().copied());
    // SAFETY: a message without pointers, and the handle is closed once, after the wait.
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, false, run.pid()).unwrap();
        PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap();
        let ended = WaitForSingleObject(process, 20_000) == WAIT_OBJECT_0;
        let _ = CloseHandle(process);
        assert!(ended, "it goes on without its window");
    }
}
