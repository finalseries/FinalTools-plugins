//! The canvas as the release program opens it: from the panel, in a process of its own. Its window is on a desktop of its own
//! as well, so it takes the foreground from nobody.
#![cfg(windows)]

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::time::{Duration, Instant};

use ft_plugin_guest::core::ui::Event;
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};
use own_window::beside::{tell, Place};
use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::{CloseHandle, GENERIC_ALL, WAIT_OBJECT_0};
use windows::Win32::System::StationsAndDesktops::{CloseDesktop, CreateDesktopW};
use windows::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, TerminateProcess, WaitForSingleObject,
    CREATE_UNICODE_ENVIRONMENT, PROCESS_INFORMATION, STARTUPINFOW,
};

/// Runs a test here again, in a process on a desktop of its own. Whether that was done, and so nothing is left to do.
fn aside(test: &str) -> bool {
    const ASIDE: &str = "FT_ASIDE";
    if std::env::var_os(ASIDE).is_some() {
        return false;
    }
    let name = format!("ft-imagegen-{}", std::process::id());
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

fn is_there(folder: &Path) -> bool {
    tell(&Place {
        plugin: "imagegen",
        folder: folder.into(),
    })
}

#[test]
fn the_canvas_outlives_the_panel_and_goes_with_the_plug_in() {
    // Built before the time is counted.
    let exe = build("imagegen");
    if aside("the_canvas_outlives_the_panel_and_goes_with_the_plug_in") {
        return;
    }
    let mut folder = None;
    let mut run = Run::start(&exe, |f| folder = Some(f.to_path_buf()));
    let folder = folder.unwrap();
    run.tell(|h| h.open(Some(Record::Empty)));
    assert!(!is_there(&folder));
    let started = Instant::now();
    let id = "canvas".into();
    run.tell(|h| h.event(Event::Clicked { id }));
    // Nothing is in the panel, so it goes once the canvas is there.
    let up = Duration::from_secs(20);
    run.wait(up, |a| matches!(a, Action::Close));
    println!("the canvas is there after {:?}", started.elapsed());
    run.quit_and(|own| {
        assert_eq!(own, folder);
        std::thread::sleep(Duration::from_secs(1));
        assert!(is_there(own), "it does not end with the panel");
        assert!(own.join("canvas").is_dir() && own.join("shared.bin").is_file());
    });
    // The folder went with the test's plug-in.
    assert!(!folder.exists());
    let end = Instant::now() + Duration::from_secs(20);
    while is_there(&folder) {
        assert!(Instant::now() < end, "it stays without its plug-in");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!folder.exists(), "nothing makes it again");
}
