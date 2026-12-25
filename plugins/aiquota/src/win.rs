//! What Windows is asked for. All of the plug-in's `unsafe` is here.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command};

use ft_plugin_guest::outlive;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{FILETIME, HANDLE, SYSTEMTIME};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

/// A program and all it starts: they end with this.
pub struct Job(#[allow(dead_code)] OwnedHandle);

impl Job {
    pub fn around(process: &Child) -> io::Result<Job> {
        // SAFETY: a job without a name, owned at once; the structure is the one its class takes; the process handle is open
        // as long as `process`.
        unsafe {
            let job = CreateJobObjectW(None, PCWSTR::null())?;
            let owned = OwnedHandle::from_raw_handle(job.0);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&limits).cast(),
                size_of_val(&limits) as u32,
            )?;
            AssignProcessToJobObject(job, HANDLE(process.as_raw_handle()))?;
            Ok(Job(owned))
        }
    }
}

/// The clock on the wall at `unix` seconds: year, month, day, hour and minute.
pub fn local(unix: u64) -> Option<[u16; 5]> {
    /// Seconds from 1601 to 1970, and a second in a `FILETIME`.
    const BEFORE: u64 = 11_644_473_600;
    const SECOND: u64 = 10_000_000;
    let ticks = unix.checked_add(BEFORE)?.checked_mul(SECOND)?;
    let ticks = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut there, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: each is given a structure of its own to read and one to write.
    unsafe {
        FileTimeToSystemTime(&ticks, &mut there).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &there, &mut here).ok()?;
    }
    Some([here.wYear, here.wMonth, here.wDay, here.wHour, here.wMinute])
}

/// Starts what is to go on when the plug-in ends, or at least starts it where whoever runs the plug-in forbids that.
pub fn outliving(command: &mut Command, flags: u32) -> io::Result<Child> {
    let first = outlive(command, flags).spawn();
    first.or_else(|_| command.creation_flags(flags).spawn())
}

/// Opens an address in the person's browser, which goes on when the plug-in ends.
pub fn browse(url: &str) {
    if !url.starts_with("https://") {
        return;
    }
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let system = Path::new(&root).join("System32");
    let mut command = Command::new(system.join("rundll32.exe"));
    // It reads the rest of its line as the address, quotes and all.
    command.raw_arg("url.dll,FileProtocolHandler").raw_arg(url);
    let _ = outliving(command.current_dir(system), 0);
}
