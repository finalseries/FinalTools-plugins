//! What Windows is asked for.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Duration;

use ft_plugin_guest::outlive;
use windows::core::{BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::{FILETIME, HANDLE, SYSTEMTIME};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JobObjectBasicProcessIdList,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, TerminateProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

#[path = "../../../shared/dpapi.rs"]
mod dpapi;

/// Encrypted for the person's Windows account.
pub fn protect(plain: &[u8]) -> Option<Vec<u8>> {
    dpapi::crypt(plain, |from, to| {
        // SAFETY: `from` is valid through the call, and `to` is let go by `crypt`.
        unsafe { CryptProtectData(from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, to) }
    })
}

pub fn unprotect(kept: &[u8]) -> Option<Vec<u8>> {
    dpapi::crypt(kept, |from, to| {
        // SAFETY: as above.
        unsafe { CryptUnprotectData(from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, to) }
    })
}

/// A program and all it starts: they end with this.
pub struct Job(#[allow(dead_code)] OwnedHandle);

impl Job {
    pub fn around(process: &Child) -> io::Result<Job> {
        let job = job(process)?;
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: the structure is the one its class takes, with its size; the job is open.
        unsafe {
            SetInformationJobObject(
                HANDLE(job.as_raw_handle()),
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&limits).cast(),
                size_of_val(&limits) as u32,
            )?;
        }
        Ok(Job(job))
    }
}

/// A new job with `process` in it, and whatever that starts from now on.
fn job(process: &Child) -> io::Result<OwnedHandle> {
    // SAFETY: a job without a name, owned at once; the process handle is open as long as `process`.
    unsafe {
        let job = CreateJobObjectW(None, PCWSTR::null())?;
        let owned = OwnedHandle::from_raw_handle(job.0);
        AssignProcessToJobObject(job, HANDLE(process.as_raw_handle()))?;
        Ok(owned)
    }
}

/// A program in a console window and all it starts. They go on without this, until they are told to end.
pub struct Console(OwnedHandle);

impl Console {
    pub fn around(process: &Child) -> io::Result<Console> {
        job(process).map(Console)
    }

    /// Ends what runs in the window, which closes it. A browser that was started from there is the person's and stays: it
    /// is not a console program.
    pub fn end(&self) {
        // One may be about to start another.
        for _ in 0..20 {
            let running = self.programs();
            if running.is_empty() {
                return;
            }
            for process in running {
                // SAFETY: the handle is open and was opened for this. Zero, so that no terminal keeps the window for an error.
                let _ = unsafe { TerminateProcess(HANDLE(process.as_raw_handle()), 0) };
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    /// The console programs that are in it.
    fn programs(&self) -> Vec<OwnedHandle> {
        let job = HANDLE(self.0.as_raw_handle());
        // Two counts of 32 bits, then the ids. What there is no room for is there the next time.
        let mut list = [0usize; 1 + 1024];
        // SAFETY: the buffer is as large as is said and aligned for the ids. An error leaves what fits, or zeros.
        let _ = unsafe {
            QueryInformationJobObject(
                Some(job),
                JobObjectBasicProcessIdList,
                list.as_mut_ptr().cast(),
                size_of_val(&list) as u32,
                None,
            )
        };
        let count = list[0] >> 32;
        let ids = list[1..].iter().take(count);
        ids.filter_map(|id| {
            let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE;
            // SAFETY: a plain open; the handle is owned at once.
            let process = unsafe {
                let process = OpenProcess(access, false, *id as u32).ok()?;
                OwnedHandle::from_raw_handle(process.0)
            };
            let mut inside = BOOL(0);
            // SAFETY: both handles are open. The id may be another process's by now, which this one is not.
            unsafe { IsProcessInJob(HANDLE(process.as_raw_handle()), Some(job), &mut inside) }
                .ok()?;
            (inside.as_bool() && for_console(&image(&process)?).unwrap_or(false)).then_some(process)
        })
        .collect()
    }
}

/// The file a process runs.
fn image(process: &OwnedHandle) -> Option<PathBuf> {
    let mut name = [0u16; 1024];
    let mut length = name.len() as u32;
    // SAFETY: the buffer is as long as is said, and the handle is open.
    unsafe {
        QueryFullProcessImageNameW(
            HANDLE(process.as_raw_handle()),
            PROCESS_NAME_WIN32,
            PWSTR(name.as_mut_ptr()),
            &mut length,
        )
        .ok()?;
    }
    let name = String::from_utf16(name.get(..length as usize)?).ok()?;
    Some(name.into())
}

/// Whether a program is one that runs in a console, as its header says.
fn for_console(program: &Path) -> io::Result<bool> {
    /// Where the header's place is said, the subsystem's place in it, and the one that is a console.
    const HEADER: u64 = 0x3c;
    const SUBSYSTEM: u64 = 4 + 20 + 68;
    const CONSOLE: u16 = 3;
    let mut file = File::open(program)?;
    let (mut at, mut subsystem) = ([0; 4], [0; 2]);
    file.seek(SeekFrom::Start(HEADER))?;
    file.read_exact(&mut at)?;
    file.seek(SeekFrom::Start(
        u64::from(u32::from_le_bytes(at)) + SUBSYSTEM,
    ))?;
    file.read_exact(&mut subsystem)?;
    Ok(u16::from_le_bytes(subsystem) == CONSOLE)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_console_program_is_told_from_one_with_windows() {
        let root = std::env::var_os("SystemRoot").unwrap();
        let system = Path::new(&root).join("System32");
        assert!(for_console(&system.join("cmd.exe")).unwrap());
        assert!(!for_console(&system.join("rundll32.exe")).unwrap());
    }
}
