//! Starting a program that talks over its standard input and output, and holding it: two anonymous pipes, only those
//! two handles inherited, and a job that ends it with this program. The screenshot helper and the plug-ins are started
//! this way.

use std::fs::File;
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::IO::CancelSynchronousIo;

/// The pair returned by CreateProcessW. Never reopen a PID or look up the
/// program by name. Keep the handle until the exit has been observed.
pub struct Process {
    handle: OwnedHandle,
    id: u32,
}

impl Process {
    pub fn new(handle: OwnedHandle, id: u32) -> Self {
        Self { handle, id }
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn exited(&self) -> bool {
        self.wait(Some(Duration::ZERO))
    }

    /// Whether it has ended, waiting for that up to `limit`, or for good without one.
    pub fn wait(&self, limit: Option<Duration>) -> bool {
        use windows::Win32::{
            Foundation::WAIT_OBJECT_0,
            System::Threading::{WaitForSingleObject, INFINITE},
        };
        let limit = limit.map_or(INFINITE, |d| {
            // The largest number means no limit at all to Windows.
            u32::try_from(d.as_millis())
                .unwrap_or(INFINITE)
                .min(INFINITE - 1)
        });
        // SAFETY: the process handle is owned throughout the wait.
        unsafe { WaitForSingleObject(HANDLE(self.handle.as_raw_handle()), limit) == WAIT_OBJECT_0 }
    }

    /// What it ended with; none while it runs, or when Windows does not say.
    pub fn exit_code(&self) -> Option<u32> {
        use windows::Win32::System::Threading::GetExitCodeProcess;
        if !self.exited() {
            return None;
        }
        let mut code = 0;
        // SAFETY: the process handle is owned throughout the call, which writes one number.
        // https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-getexitcodeprocess
        unsafe { GetExitCodeProcess(HANDLE(self.handle.as_raw_handle()), &mut code) }.ok()?;
        Some(code)
    }

    /// The bytes of memory that are its alone; none once it ended.
    pub fn memory(&self) -> Option<u64> {
        use windows::Win32::System::ProcessStatus::{
            GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
        };
        let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
        let size = size_of_val(&counters) as u32;
        // SAFETY: the process handle is owned throughout the call, which fills the larger of the two
        // structures it takes, told apart by the size.
        // https://learn.microsoft.com/en-us/windows/win32/api/psapi/nf-psapi-getprocessmemoryinfo
        unsafe {
            GetProcessMemoryInfo(
                HANDLE(self.handle.as_raw_handle()),
                std::ptr::from_mut(&mut counters).cast(),
                size,
            )
        }
        .ok()?;
        (!self.exited()).then_some(counters.PrivateUsage as u64)
    }

    /// Asks Windows to end it. It has ended once [`Process::exited`] says so.
    pub fn kill(&self) -> io::Result<()> {
        use windows::Win32::System::Threading::TerminateProcess;
        // SAFETY: exclusively the process we created, whose handle is owned.
        // https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-terminateprocess
        unsafe { TerminateProcess(HANDLE(self.handle.as_raw_handle()), 1)? };
        Ok(())
    }
}

/// A program just started, with this side's ends of its two pipes.
pub struct Started {
    pub process: Process,
    /// What it writes to its standard output.
    pub incoming: File,
    /// What it reads from its standard input.
    pub outgoing: Writer,
}

/// Starts `path`, an absolute path that is also passed as lpApplicationName: no
/// shell, PATH lookup or working-directory search. `line` is its whole command
/// line, NUL terminated. It works in `folder`, or in this program's without one,
/// and gets no console window. It is in `job` from its first instruction.
/// `writer` names the thread that writes to it.
pub fn start(
    path: &Path,
    mut line: Vec<u16>,
    folder: Option<&Path>,
    job: Option<&Job>,
    writer: &str,
) -> io::Result<Started> {
    use windows::{
        core::{HSTRING, PCWSTR, PWSTR},
        Win32::System::Threading::{
            CreateProcessW, CREATE_NO_WINDOW, EXTENDED_STARTUPINFO_PRESENT, PROCESS_INFORMATION,
        },
    };
    // Windows stops reading either text at its first NUL: a path with one inside
    // names another program, and a line with one loses the rest of its arguments.
    let ends_first = line.iter().position(|&c| c == 0) == line.len().checked_sub(1);
    let whole = |p: &Path| p.is_absolute() && p.as_os_str().encode_wide().all(|c| c != 0);
    if !whole(path) || !folder.is_none_or(whole) || line.is_empty() || !ends_first {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let (input, outgoing) = pipe()?;
    let (incoming, output) = pipe()?;
    // Before the program: nothing below can fail once it runs, so none is left
    // running with nobody holding it.
    let outgoing = Writer::start(outgoing, writer)?;
    let folder = folder.map(|f| HSTRING::from(f.as_os_str()));
    let folder = folder
        .as_ref()
        .map_or(PCWSTR::null(), |f| PCWSTR(f.as_ptr()));
    let process = with_startup(input, output, job, |startup| {
        let mut info = PROCESS_INFORMATION::default();
        // SAFETY: the application is an absolute path, line is mutable and NUL
        // terminated, and folder is null or a string that outlives the call.
        // with_startup owns the attributes and both child ends.
        // Both returned handles are immediately owned here.
        // https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-createprocessw
        unsafe {
            CreateProcessW(
                &HSTRING::from(path.as_os_str()),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                true,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW,
                None,
                folder,
                &startup.StartupInfo,
                &mut info,
            )?;
            let _thread = OwnedHandle::from_raw_handle(info.hThread.0);
            Ok(Process::new(
                OwnedHandle::from_raw_handle(info.hProcess.0),
                info.dwProcessId,
            ))
        }
    })?;
    Ok(Started {
        process,
        incoming,
        outgoing,
    })
}

/// Makes the read or write `thread` waits in fail. Nothing happens to one that is not
/// waiting just now, so whoever wants it gone asks until it is.
pub fn interrupt<T>(thread: &JoinHandle<T>) {
    // SAFETY: the handle is the thread's own, open while it is borrowed.
    let _ = unsafe { CancelSynchronousIo(HANDLE(thread.as_raw_handle())) };
}

/// Synchronous handles suitable for std::fs::File, the read end first. Neither
/// end inherits until [`start`] marks the two it gives the child.
pub fn pipe() -> io::Result<(File, File)> {
    use windows::Win32::System::Pipes::CreatePipe;
    let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
    // SAFETY: on success each of the two returned handles has one owner.
    // https://learn.microsoft.com/en-us/windows/win32/api/namedpipeapi/nf-namedpipeapi-createpipe
    unsafe {
        CreatePipe(&mut read, &mut write, None, 0)?;
        Ok((
            File::from_raw_handle(read.0),
            File::from_raw_handle(write.0),
        ))
    }
}

/// Anonymous pipe writes can block indefinitely when the peer stops reading.
/// A thread writes, so its owner's timers, incoming messages and stop are
/// independent of that backpressure. Each process has its own writer and
/// bounded queue, never reused on restart.
#[derive(Clone)]
pub struct Writer(Arc<Writing>);

struct Writing {
    /// Gone once it was stopped.
    queue: Mutex<Option<SyncSender<Vec<u8>>>>,
    /// What still waits in it is not to be written.
    stopped: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

fn write_queued(queue: Receiver<Vec<u8>>, mut pipe: File, stopped: &AtomicBool) {
    for bytes in queue {
        if stopped.load(Ordering::Acquire) || pipe.write_all(&bytes).is_err() {
            break;
        }
    }
}

impl Writer {
    pub fn start(pipe: File, name: &str) -> io::Result<Self> {
        let (tx, rx) = sync_channel::<Vec<u8>>(9);
        let stopped = Arc::new(AtomicBool::new(false));
        let seen = stopped.clone();
        let thread = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || write_queued(rx, pipe, &seen))?;
        let queue = Mutex::new(Some(tx));
        Ok(Self(Arc::new(Writing {
            queue,
            stopped,
            thread,
        })))
    }

    fn queue(&self) -> MutexGuard<'_, Option<SyncSender<Vec<u8>>>> {
        self.0.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Nobody reads any more: the thread ends, also out of a write that a program
    /// which holds the other end would keep waiting for ever. What was queued is
    /// lost. Waits for that, which takes a moment.
    pub fn stop(&self) {
        self.0.stopped.store(true, Ordering::Release);
        *self.queue() = None;
        while !self.0.thread.is_finished() {
            interrupt(&self.0.thread);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Never waits: `WouldBlock` when the queue is full, `BrokenPipe` once the
    /// child no longer reads or this was stopped.
    pub fn enqueue(&self, bytes: Vec<u8>) -> io::Result<()> {
        let queue = self.queue();
        let queue = queue.as_ref().ok_or(io::ErrorKind::BrokenPipe)?;
        queue.try_send(bytes).map_err(|e| match e {
            TrySendError::Disconnected(_) => io::ErrorKind::BrokenPipe.into(),
            TrySendError::Full(_) => io::ErrorKind::WouldBlock.into(),
        })
    }
}

/// Keep the attribute storage, handle arrays and both inheritable ends alive
/// only through CreateProcessW. The job is assigned, never inherited.
/// https://learn.microsoft.com/windows/win32/api/processthreadsapi/nf-processthreadsapi-updateprocthreadattribute
fn with_startup<T>(
    input: File,
    output: File,
    job: Option<&Job>,
    create: impl FnOnce(&windows::Win32::System::Threading::STARTUPINFOEXW) -> io::Result<T>,
) -> io::Result<T> {
    use windows::Win32::{
        Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT},
        System::Threading::{
            DeleteProcThreadAttributeList, InitializeProcThreadAttributeList,
            UpdateProcThreadAttribute, LPPROC_THREAD_ATTRIBUTE_LIST,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST,
            STARTF_USESTDHANDLES, STARTUPINFOEXW, STARTUPINFOW,
        },
    };

    struct Attributes(LPPROC_THREAD_ATTRIBUTE_LIST);
    impl Drop for Attributes {
        fn drop(&mut self) {
            // SAFETY: constructed only after successful initialization.
            unsafe { DeleteProcThreadAttributeList(self.0) }
        }
    }
    let handles = [
        HANDLE(input.as_raw_handle()),
        HANDLE(output.as_raw_handle()),
    ];
    let jobs = job.map(|j| [HANDLE(j.0.as_raw_handle())]);
    let count = 1 + u32::from(jobs.is_some());
    let mut size = 0;
    // SAFETY: the first call just queries the required byte count.
    unsafe {
        let _ = InitializeProcThreadAttributeList(None, count, None, &mut size);
    }
    if size == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
    let list = LPPROC_THREAD_ATTRIBUTE_LIST(storage.as_mut_ptr().cast());
    // SAFETY: aligned storage of at least size bytes. The guard is dropped
    // before the backing allocation and before either array of handles.
    unsafe { InitializeProcThreadAttributeList(Some(list), count, None, &mut size)? };
    let _guard = Attributes(list);
    let add = |key: u32, values: &[HANDLE]| {
        // SAFETY: both callers pass arrays living through deletion of the list.
        unsafe {
            UpdateProcThreadAttribute(
                list,
                0,
                key as usize,
                Some(values.as_ptr().cast()),
                size_of_val(values),
                None,
                None,
            )
        }
    };
    add(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handles)?;
    if let Some(jobs) = &jobs {
        add(PROC_THREAD_ATTRIBUTE_JOB_LIST, jobs)?;
    }
    for handle in handles {
        // SAFETY: only the two child ends, owned here until create returns.
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT)? };
    }
    create(&STARTUPINFOEXW {
        StartupInfo: STARTUPINFOW {
            cb: size_of::<STARTUPINFOEXW>() as u32,
            dwFlags: STARTF_USESTDHANDLES,
            hStdInput: handles[0],
            hStdOutput: handles[1],
            hStdError: HANDLE::default(),
            ..Default::default()
        },
        lpAttributeList: list,
    })
}

/// Every process started in it, and what those start, ends when it is dropped:
/// with this program, however that ends.
pub struct Job(OwnedHandle);

impl Job {
    pub fn new() -> io::Result<Self> {
        Self::with(false)
    }

    /// One a process may start another outside of, by asking for it
    /// (`CREATE_BREAKAWAY_FROM_JOB`). Without asking, what it starts stays in.
    pub fn leavable() -> io::Result<Self> {
        Self::with(true)
    }

    fn with(breakaway: bool) -> io::Result<Self> {
        use windows::Win32::System::JobObjects::{
            CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        // https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-jobobject_basic_limit_information
        // SAFETY: no name or inheritable security attributes. Transfer the one
        // handle to RAII before setting the limit, including on the failure path.
        unsafe {
            let handle = CreateJobObjectW(None, None)?;
            let owned = OwnedHandle::from_raw_handle(handle.0);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if breakaway {
                info.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_BREAKAWAY_OK;
            }
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&info).cast(),
                size_of_val(&info) as u32,
            )?;
            Ok(Self(owned))
        }
    }

    /// Whether the process with this number is in it. Not when it is gone or cannot be asked.
    pub fn has(&self, pid: u32) -> bool {
        use windows::Win32::System::JobObjects::IsProcessInJob;
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        // https://learn.microsoft.com/en-us/windows/win32/api/jobapi/nf-jobapi-isprocessinjob
        // SAFETY: the process handle is owned until the end of the block, and the job handle throughout the call.
        unsafe {
            let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
            let process = OwnedHandle::from_raw_handle(process.0);
            let mut inside = windows::core::BOOL(0);
            IsProcessInJob(HANDLE(process.as_raw_handle()), Some(HANDLE(self.0.as_raw_handle())), &mut inside).is_ok() && inside.as_bool()
        }
    }

    /// The processes in it now, each held; none when Windows does not say.
    pub fn members(&self) -> Vec<crate::usage::Member> {
        crate::usage::members(HANDLE(self.0.as_raw_handle())).unwrap_or_default()
    }

    /// The processor time of every process that is or was in it.
    pub fn cpu(&self) -> Option<Duration> {
        crate::usage::job_time(HANDLE(self.0.as_raw_handle())).ok()
    }

    /// Asks Windows to end every process in it now. The job stays usable.
    pub fn end(&self) -> io::Result<()> {
        use windows::Win32::System::JobObjects::TerminateJobObject;
        // SAFETY: the job handle is owned throughout the call.
        // https://learn.microsoft.com/en-us/windows/win32/api/jobapi2/nf-jobapi2-terminatejobobject
        unsafe { TerminateJobObject(HANDLE(self.0.as_raw_handle()), 1)? };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    /// A program every Windows has, given a command that echoes one line.
    fn cmd(rest: &str) -> (std::path::PathBuf, Vec<u16>) {
        let path = Path::new(&std::env::var_os("SystemRoot").unwrap()).join(r"System32\cmd.exe");
        let line = format!("\"{}\" {rest}\0", path.display());
        (path, line.encode_utf16().collect())
    }

    fn wait(process: &Process) {
        assert!(
            process.wait(Some(Duration::from_secs(10))),
            "the process did not end"
        );
    }

    #[test]
    fn a_job_knows_the_processes_in_it() {
        let (path, line) = cmd("/d /q /c set /p x=");
        let (job, other) = (Job::new().unwrap(), Job::new().unwrap());
        let child = start(&path, line, None, Some(&job), "test-writer").unwrap();
        assert!(job.has(child.process.id()) && !other.has(child.process.id()));
        assert!(!job.has(std::process::id()) && !job.has(0));
        job.end().unwrap();
    }

    #[test]
    fn a_job_tells_who_is_in_it_and_what_they_took() {
        // The first starts a second, which waits for a line.
        let (path, line) = cmd("/d /q /c cmd.exe /d /q /c set /p x=");
        let job = Job::new().unwrap();
        assert!(job.members().is_empty());
        let child = start(&path, line, None, Some(&job), "test-writer").unwrap();
        let t = std::time::Instant::now();
        while job.members().len() < 2 {
            assert!(t.elapsed() < Duration::from_secs(10), "{:?}", job.members());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(job.members().iter().any(|m| m.pid() == child.process.id()));
        job.end().unwrap();
        wait(&child.process);
        assert!(job.cpu().is_some(), "also once all are gone");
    }

    #[test]
    fn a_started_program_reads_and_writes_the_two_pipes() {
        // Expanded after the line is read, whatever x is in this environment.
        let (path, line) = cmd("/d /q /v:on /c set /p x=& echo got !x!");
        let mut started = start(&path, line, None, None, "test-writer").unwrap();
        started.outgoing.enqueue(b"hello\r\n".to_vec()).unwrap();
        let mut said = String::new();
        // Ends only because the parent kept no copy of the child's end.
        started.incoming.read_to_string(&mut said).unwrap();
        assert!(said.contains("got hello"), "{said:?}");
        wait(&started.process);
    }

    #[test]
    fn a_process_tells_its_memory_while_it_runs_and_its_code_after() {
        let (path, line) = cmd("/d /q /c set /p x=& exit 7");
        let started = start(&path, line, None, None, "test-writer").unwrap();
        assert_eq!(started.process.exit_code(), None);
        let memory = started.process.memory().unwrap();
        assert!((64 << 10..1 << 30).contains(&memory), "{memory}");
        started.outgoing.enqueue(b"\r\n".to_vec()).unwrap();
        wait(&started.process);
        assert_eq!(started.process.exit_code(), Some(7));
        assert_eq!(started.process.memory(), None);
    }

    #[test]
    fn a_writer_ends_though_somebody_holds_the_pipe_and_reads_nothing() {
        let (held, outgoing) = pipe().unwrap();
        let writer = Writer::start(outgoing, "test-writer").unwrap();
        for _ in 0..3 {
            writer.enqueue(vec![0; 1 << 20]).unwrap();
        }
        std::thread::sleep(Duration::from_millis(50));
        assert!(!writer.0.thread.is_finished(), "it waits in the write");
        writer.stop();
        assert!(writer.0.thread.is_finished());
        let refused = writer.enqueue(vec![0]).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::BrokenPipe);
        // One that waits for something to write ends as well.
        let (_held, outgoing) = pipe().unwrap();
        Writer::start(outgoing, "test-writer").unwrap().stop();
        drop(held);
    }

    #[test]
    fn what_waits_when_a_writer_is_stopped_is_not_written() {
        use std::io::Read;
        for stopped in [false, true] {
            let (mut incoming, outgoing) = pipe().unwrap();
            let (tx, rx) = sync_channel(2);
            tx.send(b"a".to_vec()).unwrap();
            tx.send(b"b".to_vec()).unwrap();
            drop(tx);
            write_queued(rx, outgoing, &AtomicBool::new(stopped));
            let mut got = Vec::new();
            incoming.read_to_end(&mut got).unwrap();
            assert_eq!(got, if stopped { &b""[..] } else { b"ab" });
        }
    }

    #[test]
    fn it_works_in_the_folder_it_is_given() {
        let (path, line) = cmd("/d /c cd");
        let folder = path.parent().unwrap().join("drivers");
        let mut started = start(&path, line, Some(&folder), None, "test-writer").unwrap();
        let mut said = String::new();
        started.incoming.read_to_string(&mut said).unwrap();
        assert!(
            said.trim()
                .eq_ignore_ascii_case(&folder.display().to_string()),
            "{said:?}"
        );
    }

    #[test]
    fn dropping_or_ending_the_job_or_killing_ends_a_program_that_waits() {
        let (dropped, ended) = (Job::new().unwrap(), Job::leavable().unwrap());
        // Waits for input that never comes.
        let (path, line) = cmd("/d /q /c set /p x=");
        let begin = |job| start(&path, line.clone(), None, job, "test-writer").unwrap();
        let (first, second, killed) = (begin(Some(&dropped)), begin(Some(&ended)), begin(None));
        assert!(!first.process.wait(Some(Duration::from_millis(20))));
        assert!(!second.process.exited() && !killed.process.exited());
        assert_ne!(first.process.id(), killed.process.id());
        killed.process.kill().unwrap();
        wait(&killed.process);
        assert!(!second.process.exited());
        ended.end().unwrap();
        wait(&second.process);
        assert!(!first.process.exited());
        drop(dropped);
        wait(&first.process);
    }

    #[test]
    fn a_relative_path_or_a_text_windows_would_cut_short_starts_nothing() {
        let (path, line) = cmd("/c exit");
        let mut cut = path.clone().into_os_string();
        cut.push("\0.txt");
        let twice = [&line[..], &line[..]].concat();
        let path = path.as_path();
        for (path, line, folder) in [
            (Path::new("cmd.exe"), line.clone(), None),
            (Path::new(&cut), line.clone(), None),
            (path, line[..line.len() - 1].to_vec(), None),
            (path, twice, None),
            (path, Vec::new(), None),
            (path, line.clone(), Some(Path::new("drivers"))),
            (path, line.clone(), Some(Path::new(&cut))),
        ] {
            let error = start(path, line, folder, None, "test-writer")
                .err()
                .unwrap();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        }
        let missing = Path::new(r"C:\no such folder\none.exe");
        assert!(start(missing, line, None, None, "test-writer").is_err());
    }

    #[test]
    fn a_blocked_writer_does_not_hold_its_owner() {
        let (_reader, writer) = pipe().unwrap();
        let writer = Writer::start(writer, "test-writer").unwrap();
        let error = (0..32)
            .find_map(|_| writer.enqueue(vec![0; 65536]).err())
            .unwrap();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    }

    #[test]
    fn job_is_non_inheritable_and_kills_on_last_close() {
        for (job, breakaway) in [
            (Job::new().unwrap(), false),
            (Job::leavable().unwrap(), true),
        ] {
            check_job(&job, breakaway);
        }
    }

    fn check_job(job: &Job, breakaway: bool) {
        use windows::Win32::{
            Foundation::{GetHandleInformation, HANDLE_FLAG_INHERIT},
            System::JobObjects::{
                JobObjectExtendedLimitInformation, QueryInformationJobObject,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            },
        };
        let handle = HANDLE(job.0.as_raw_handle());
        let mut flags = 0;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // SAFETY: query the job created by this test, into matching storage.
        unsafe {
            GetHandleInformation(handle, &mut flags).unwrap();
            QueryInformationJobObject(
                Some(handle),
                JobObjectExtendedLimitInformation,
                std::ptr::from_mut(&mut info).cast(),
                size_of_val(&info) as u32,
                None,
            )
            .unwrap();
        }
        assert_eq!(flags & HANDLE_FLAG_INHERIT.0, 0);
        let flags = info.BasicLimitInformation.LimitFlags;
        assert!(flags.contains(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE));
        assert_eq!(flags.contains(JOB_OBJECT_LIMIT_BREAKAWAY_OK), breakaway);
        let (input, _writer) = pipe().unwrap();
        let (_reader, output) = pipe().unwrap();
        with_startup(input, output, Some(job), |_| Ok(())).unwrap();
    }

    #[test]
    fn startup_only_marks_child_pipe_ends_inheritable() {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::{
            Foundation::{GetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT},
            System::Threading::{STARTF_USESTDHANDLES, STARTUPINFOEXW},
        };
        let (input, writer) = pipe().unwrap();
        let (reader, output) = pipe().unwrap();
        let expected = [
            HANDLE(input.as_raw_handle()),
            HANDLE(output.as_raw_handle()),
        ];
        let parent = [
            HANDLE(reader.as_raw_handle()),
            HANDLE(writer.as_raw_handle()),
        ];
        with_startup(input, output, None, |startup| {
            let info = &startup.StartupInfo;
            assert_eq!(info.cb as usize, size_of::<STARTUPINFOEXW>());
            assert_eq!(info.dwFlags, STARTF_USESTDHANDLES);
            assert_eq!([info.hStdInput, info.hStdOutput], expected);
            assert!(info.hStdError.0.is_null());
            assert!(!startup.lpAttributeList.is_invalid());
            for h in expected.into_iter().chain(parent) {
                let mut flags = 0;
                // SAFETY: all four pipe ends are still open.
                unsafe { GetHandleInformation(h, &mut flags)? };
                assert_eq!(flags & HANDLE_FLAG_INHERIT.0 != 0, expected.contains(&h));
            }
            Ok(())
        })
        .unwrap();
    }
}
