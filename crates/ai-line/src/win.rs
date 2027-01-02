//! What is asked of Windows: a program that ends with all it started, and the day.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};

use windows::core::PCWSTR;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{
    OpenThread, ResumeThread, CREATE_SUSPENDED, THREAD_SUSPEND_RESUME,
};

/// A program and all it starts: they end with this.
pub struct Job(#[allow(dead_code)] OwnedHandle);

impl Job {
    /// Starts it in a job of its own. It does nothing before it is in there: one that is started through a batch file
    /// starts another at once, which would stay outside.
    pub fn start(command: &mut Command, flags: u32) -> io::Result<(Child, Job)> {
        let mut process = command.creation_flags(flags | CREATE_SUSPENDED.0).spawn()?;
        match Job::around(&process).and_then(|job| resume(process.id()).map(|()| job)) {
            Ok(job) => Ok((process, job)),
            Err(why) => {
                let _ = process.kill();
                Err(why)
            }
        }
    }

    fn around(process: &Child) -> io::Result<Job> {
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

/// Lets a process go on that was started suspended, and so has one thread.
fn resume(process: u32) -> io::Result<()> {
    // SAFETY: each handle is owned at once, and the structure says how long it is.
    unsafe {
        let threads = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)?;
        let _owned = OwnedHandle::from_raw_handle(threads.0);
        let mut thread = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut more = Thread32First(threads, &mut thread);
        while more.is_ok() {
            if thread.th32OwnerProcessID == process {
                let handle = OpenThread(THREAD_SUSPEND_RESUME, false, thread.th32ThreadID)?;
                let _owned = OwnedHandle::from_raw_handle(handle.0);
                return match ResumeThread(handle) {
                    u32::MAX => Err(io::Error::last_os_error()),
                    _ => Ok(()),
                };
            }
            more = Thread32Next(threads, &mut thread);
        }
    }
    Err(io::ErrorKind::NotFound.into())
}

/// The day on the wall: year, month and day.
pub fn today() -> [u16; 3] {
    // SAFETY: it only gives a structure back.
    let now = unsafe { GetLocalTime() };
    [now.wYear, now.wMonth, now.wDay]
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn a_program_ends_with_its_job_and_so_does_what_it_started() {
        use std::io::{BufRead, BufReader, Read};
        let mut command = Command::new("cmd");
        // The inner one says a word and then waits for far longer than this test does.
        command
            .raw_arg("/d /c cmd /d /c \"echo here& ping -n 60 127.0.0.1 >nul& echo late\"")
            .stdout(std::process::Stdio::piped());
        let (mut process, job) = Job::start(&mut command, 0x0800_0000).unwrap();
        let mut said = BufReader::new(process.stdout.take().unwrap());
        let mut line = String::new();
        said.read_line(&mut line).unwrap();
        assert_eq!(line.trim(), "here");
        let began = Instant::now();
        drop(job);
        // All that hold the other end are gone when it ends.
        let mut rest = String::new();
        said.read_to_string(&mut rest).unwrap();
        assert!(rest.is_empty() && began.elapsed() < Duration::from_secs(20));
        process.wait().unwrap();
    }
}
