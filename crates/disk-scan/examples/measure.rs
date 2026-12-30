//! Reads a drive or folder, changes nothing, and says how long it took and what is largest:
//! `measure <path> [seconds]`

use std::path::Path;
use std::time::{Duration, Instant};

use disk_scan::{Entry, Kind, Scan, ROOT};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes, GetSystemTimes};

fn main() -> std::io::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let Some(path) = args.next() else {
        eprintln!("measure <path> [seconds]");
        std::process::exit(2);
    };
    let most = args
        .next()
        .and_then(|s| s.to_str()?.parse().ok())
        .unwrap_or(50);

    let (began, before) = (Instant::now(), processor());
    let scan = Scan::start(Path::new(&path))?;
    let mut slowest = Duration::ZERO;
    while !scan.progress().done && began.elapsed() < Duration::from_secs(most) {
        std::thread::sleep(Duration::from_millis(100));
        // As the panel does.
        let asked = Instant::now();
        scan.children(ROOT, 50);
        slowest = slowest.max(asked.elapsed());
    }
    let whole = scan.progress().done;
    let took = began.elapsed();
    let (idle, all) = processor();
    let busy = 100.0 - 100.0 * (idle - before.0) as f64 / (all - before.1).max(1) as f64;
    scan.stop();

    let p = scan.progress();
    println!("{:.1} s of processor time", own_time());
    println!("{} in {took:.1?}", if whole { "all" } else { "stopped" });
    println!(
        "{} files, {} folders, {} denied",
        p.files, p.folders, p.denied
    );
    println!("{:.1} GB, {} MB of memory", gb(p.bytes), memory() >> 20);
    println!("longest wait for an answer {slowest:.1?}, processor {busy:.0}% busy (all programs)");
    for Entry {
        kind,
        name,
        size,
        files,
        denied,
        ..
    } in scan.children(ROOT, 15)
    {
        let name = if kind == Kind::Small {
            "(small files)"
        } else {
            &name
        };
        println!(
            "{:9.2} GB {files:>9}  {name}{}",
            gb(size),
            if denied { " (denied)" } else { "" }
        );
    }
    let began = Instant::now();
    drop(scan);
    println!("ended in {:.1?}", began.elapsed());
    Ok(())
}

fn gb(bytes: u64) -> f64 {
    bytes as f64 / f64::from(1 << 30)
}

/// The time all processors had nothing to do, and all of their time.
fn processor() -> (u64, u64) {
    let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
    // SAFETY: the call writes the three structures.
    let _ = unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) };
    // That of the kernel has the idle time in it.
    (number(idle), number(kernel) + number(user))
}

/// Seconds all threads of this program worked.
fn own_time() -> f64 {
    let [mut made, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: the call writes the four structures.
    let _ = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut made,
            &mut ended,
            &mut kernel,
            &mut user,
        )
    };
    (number(kernel) + number(user)) as f64 / 1e7
}

fn number(t: FILETIME) -> u64 {
    u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)
}

fn memory() -> usize {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of_val(&counters) as u32;
    // SAFETY: the call fills the larger of the two structures it takes, told apart by the size.
    let _ = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            std::ptr::from_mut(&mut counters).cast(),
            size,
        )
    };
    counters.PrivateUsage
}
