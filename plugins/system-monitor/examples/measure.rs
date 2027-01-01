//! The window under FinalTools' own host, and what it costs.
//!
//!   measure open <exe> <seconds>     opens it and says its number
//!   measure remove <exe> <seconds>   the same of the window that comes up before it is removed
//!   measure start <exe> <times>      from the host's start of it to its second frame. Only for a build for tests
//!   measure cost <exe> <seconds> [open|minimized|restored]...  processor time and memory of each of these, or of all, then
//!                                    how long it takes to close
//!
//! One for tests takes its folders from the environment (src/trial.rs).
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ft_plugin_run::host::Record;
use ft_plugin_run::Run;
use windows::core::BOOL;
use windows::Win32::Foundation::*;
use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2};
use windows::Win32::System::Threading::*;
use windows::Win32::System::WindowsProgramming::QueryProcessCycleTime;
use windows::Win32::UI::WindowsAndMessaging::*;

fn window(pid: u32) -> HWND {
    unsafe extern "system" fn each(window: HWND, found: LPARAM) -> BOOL {
        // SAFETY: `found` is the pair below, which outlives `EnumWindows`.
        unsafe {
            let found = &mut *(found.0 as *mut (u32, HWND));
            let mut of = 0;
            GetWindowThreadProcessId(window, Some(&mut of));
            if of == found.0 && IsWindowVisible(window).as_bool() {
                found.1 = window;
            }
        }
        TRUE
    }
    let mut found = (pid, HWND::default());
    // SAFETY: as above.
    unsafe { EnumWindows(Some(each), LPARAM(&raw mut found as isize)).unwrap() };
    found.1
}

/// Seconds of processor time so far, millions of cycles, and the private working set in MB.
fn cost(process: HANDLE) -> (f64, f64, f64) {
    // SAFETY: the structures are of the sizes said and outlive the calls.
    unsafe {
        let mut times = [FILETIME::default(); 4];
        let [a, b, kernel, user] = &mut times;
        GetProcessTimes(process, a, b, kernel, user).unwrap();
        let time = |t: &FILETIME| {
            (u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)) as f64 / 1e7
        };
        let mut memory = PROCESS_MEMORY_COUNTERS_EX2::default();
        let size = size_of_val(&memory) as u32;
        K32GetProcessMemoryInfo(process, (&raw mut memory).cast(), size).unwrap();
        let mut cycles = 0;
        QueryProcessCycleTime(process, &mut cycles).unwrap();
        let private = memory.PrivateWorkingSetSize as f64 / 1048576.;
        (time(kernel) + time(user), cycles as f64 / 1e6, private)
    }
}

fn open(run: Run, seconds: u64) {
    println!("{}", run.pid());
    std::thread::sleep(Duration::from_secs(seconds));
    if window(run.pid()).is_invalid() {
        // The person closed it, or there was one already and that came forward.
        println!("it has no window");
    } else {
        run.quit();
    }
}

fn start(exe: &Path, times: usize) {
    assert!(times >= 2, "the first is not counted: at least 2");
    let mut all = Vec::new();
    for n in 0..times {
        // Of its own: Windows may not have got rid of the one before when the graphics driver is busy.
        let name = format!("system-monitor-start-{}-{n}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir(&folder).unwrap();
        std::env::set_var("SYSTEM_MONITOR_TRIAL", &folder);
        std::env::set_var("SYSTEM_MONITOR_DATA", folder.join("data"));
        let began = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_micros();
        let (run, _) = Run::open(exe, Record::Empty);
        let end = Instant::now() + Duration::from_secs(60);
        let ready = loop {
            let said = std::fs::read_to_string(folder.join("ready.txt")).unwrap_or_default();
            match said.trim().parse::<u128>() {
                Ok(ready) => break Some(ready),
                Err(_) if Instant::now() > end => break None,
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        };
        let Some(ready) = ready else {
            drop(run);
            let _ = std::fs::remove_dir_all(&folder);
            panic!("start {n}: no second frame in a minute. Is it one for tests?");
        };
        // The first one is not counted: the libraries come from the disk.
        if n > 0 {
            all.push((ready - began) as f64 / 1e3);
        }
        drop(run);
        std::thread::sleep(Duration::from_secs(1));
        let _ = std::fs::remove_dir_all(&folder);
    }
    println!("ms, in order: {all:.0?}");
    all.sort_by(f64::total_cmp);
    println!(
        "median {:.0}  worst {:.0}",
        all[all.len() / 2],
        all[all.len() - 1]
    );
}

fn measure(exe: &Path, seconds: u64, only: &[String]) {
    let cores = std::thread::available_parallelism().unwrap().get() as f64;
    let (run, _) = Run::open(exe, Record::Empty);
    let until = Instant::now() + Duration::from_secs(20);
    while window(run.pid()).is_invalid() {
        assert!(Instant::now() < until, "no window");
        std::thread::sleep(Duration::from_millis(20));
    }
    let own = window(run.pid());
    // SAFETY: calls by value. The handle ends with this process.
    let process = unsafe {
        let rights = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
        OpenProcess(rights, false, run.pid()).unwrap()
    };
    let all = ["open", "minimized", "restored"];
    let is_asked = |what: &&str| only.is_empty() || only.iter().any(|o| o == what);
    for what in all.into_iter().filter(is_asked) {
        // SAFETY: calls by value.
        match what {
            "minimized" => unsafe { ShowWindowAsync(own, SW_MINIMIZE).ok().unwrap() },
            "restored" => unsafe { ShowWindowAsync(own, SW_SHOWNOACTIVATE).ok().unwrap() },
            _ => {}
        }
        std::thread::sleep(Duration::from_secs(3));
        let (began, before) = (Instant::now(), cost(process));
        let mut most: f64 = 0.;
        while began.elapsed() < Duration::from_secs(seconds) {
            std::thread::sleep(Duration::from_millis(250));
            most = most.max(cost(process).2);
        }
        let (after, passed) = (cost(process), began.elapsed().as_secs_f64());
        println!(
            "{what:<10} {:.3}% of the computer ({cores} processors), {:.0} million cycles a second, {most:.1} MB",
            (after.0 - before.0) / passed / cores * 100.,
            (after.1 - before.1) / passed,
        );
    }
    let began = Instant::now();
    // SAFETY: a message without pointers; the handle lives.
    unsafe {
        PostMessageW(Some(own), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap();
        assert_eq!(WaitForSingleObject(process, 10_000), WAIT_OBJECT_0);
    }
    println!("closed     gone after {} ms", began.elapsed().as_millis());
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let exe: PathBuf = std::path::absolute(&args[1]).unwrap();
    let n = args[2].parse().unwrap();
    match args[0].as_str() {
        "open" => open(Run::open(&exe, Record::Empty).0, n),
        "remove" => {
            let mut run = Run::start(&exe, |_| ());
            run.tell(|h| h.removing());
            open(run, n);
        }
        "start" => start(&exe, n as usize),
        "cost" => measure(&exe, n, &args[3..]),
        other => panic!("{other}?"),
    }
}
