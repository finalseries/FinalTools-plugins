//! A program and whatever it starts. They end with this process, whichever way that goes.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};
use std::sync::{Mutex, PoisonError};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenThread, ResumeThread, CREATE_SUSPENDED, THREAD_SUSPEND_RESUME,
};

pub(crate) struct Job(OwnedHandle);

impl Job {
    /// Starts it. It does nothing before it is in there: what a package manager puts on the `PATH` starts another one at once,
    /// which would stay outside.
    ///
    /// From the first one on, this process is in a job as well, and all it starts is in there from its first moment: whenever this
    /// process ends, there is nothing left of it, not even one that was not in its own job yet.
    pub fn start(command: &mut Command, flags: u32) -> io::Result<(Child, Job)> {
        Job::of_all()?;
        let mut child = command.creation_flags(flags | CREATE_SUSPENDED.0).spawn()?;
        let process = HANDLE(child.as_raw_handle());
        match Job::around(process).and_then(|job| resume(child.id()).map(|()| job)) {
            Ok(job) => Ok((child, job)),
            Err(why) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(why)
            }
        }
    }

    fn of_all() -> io::Result<&'static Job> {
        static ALL: Mutex<Option<&'static Job>> = Mutex::new(None);
        let mut all = ALL.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(job) = *all {
            return Ok(job);
        }
        // SAFETY: this is no handle that would have to be closed.
        let job = Job::around(unsafe { GetCurrentProcess() })?;
        // It is closed by the end of this process, and by nothing before.
        Ok(all.insert(Box::leak(Box::new(job))))
    }

    /// `process` is a handle that is open.
    fn around(process: HANDLE) -> io::Result<Job> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: the handle is owned at once. The limits live through the call, which is told their size. The process's
        // handle is open.
        unsafe {
            let job = CreateJobObjectW(None, None)?;
            let owned = OwnedHandle::from_raw_handle(job.0);
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )?;
            AssignProcessToJobObject(job, process)?;
            Ok(Job(owned))
        }
    }

    /// Ends all of them.
    pub fn stop(&self) {
        // SAFETY: it is open until this is dropped.
        let _ = unsafe { TerminateJobObject(HANDLE(self.0.as_raw_handle()), 1) };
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    #[test]
    fn whatever_is_started_is_in_there_from_its_first_moment() {
        let all = Job::of_all().unwrap();
        let mut child = Command::new("cmd.exe")
            .args(["/d", "/c", "exit"])
            .creation_flags(0x0800_0000 | CREATE_SUSPENDED.0)
            .spawn()
            .unwrap();
        let (process, job) = (child.as_raw_handle(), all.0.as_raw_handle());
        let mut is_in = false.into();
        // SAFETY: both are open, and the answer has its place.
        unsafe { IsProcessInJob(HANDLE(process), Some(HANDLE(job)), &mut is_in) }.unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(is_in.as_bool());
    }

    #[test]
    fn what_it_started_ends_with_it() {
        // The one that waits is started by the first, and has its output.
        let mut command = Command::new("cmd.exe");
        command.args(["/d", "/c", "ping -n 60 127.0.0.1"]);
        command.stdin(Stdio::null()).stdout(Stdio::piped());
        let (mut child, job) = Job::start(&mut command, 0x0800_0000).unwrap();
        let mut out = io::BufReader::new(child.stdout.take().unwrap());
        let mut line = Vec::new();
        while !line.contains(&b'1') {
            assert!(io::BufRead::read_until(&mut out, b'\n', &mut line).unwrap() > 0);
        }
        let when = Instant::now();
        job.stop();
        // Its end is heard when nobody has it open any more.
        io::Read::read_to_end(&mut out, &mut line).unwrap();
        assert!(!child.wait().unwrap().success());
        assert!(when.elapsed() < Duration::from_secs(20));
    }
}
