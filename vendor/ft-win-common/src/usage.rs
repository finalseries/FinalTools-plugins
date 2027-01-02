//! What a program uses, as Windows tells it (04-preferences' REQ-461, REQ-464): its memory, its share of the processor, and
//! what its memory is made of. Everything here only reads, and needs no more rights than the person has.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ft_common::health::Has;
use windows::core::PWSTR;
use windows::Win32::Foundation::{SetLastError, ERROR_INVALID_PARAMETER, ERROR_SUCCESS, FILETIME, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{GetGuiResources, OpenProcess, GET_GUI_RESOURCES_FLAGS, PROCESS_ACCESS_RIGHTS, PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_VM_READ, WaitForSingleObject};

/// What one process uses at a moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    /// 申请的内存: the bytes that are the process's alone, in memory or not.
    pub claimed: u64,
    /// 实际占用: those of them that are in memory, which is what the Task Manager shows.
    pub used: u64,
    /// The time it had of all processors together since it started.
    pub cpu: Duration,
    /// When it started, as Windows counts: another process with its number has another.
    pub began: u64,
    pub pid: u32,
    /// When `cpu` was read.
    pub at: Option<Instant>,
}

/// What a process's own memory is made of, in bytes, and how much of other things it holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Anatomy {
    /// In blocks of [`LARGE`] or more, and in smaller ones.
    pub large: u64,
    pub small: u64,
    /// What its program files have for themselves.
    pub code: u64,
    /// What is in none of these.
    pub other: u64,
    /// The largest blocks, the largest first.
    pub largest: Vec<u64>,
    pub threads: u32,
    pub handles: u32,
    /// Windows, menus and the like, and what is drawn with.
    pub objects: u32,
}

/// A page of memory, on every processor this runs on.
const PAGE: usize = 4096;
/// A block this large is a large one.
pub const LARGE: u64 = 1 << 20;
/// How many of the largest are told.
pub const LARGEST: usize = 5;

/// A process that is there, by its number.
#[derive(Debug)]
struct Open(OwnedHandle);

impl Open {
    fn new(pid: u32, rights: PROCESS_ACCESS_RIGHTS) -> Option<Open> {
        if pid == 0 {
            return None;
        }
        // SAFETY: a call by value; the one handle it gives is owned at once.
        // https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-openprocess
        unsafe { OpenProcess(rights | PROCESS_SYNCHRONIZE, false, pid).ok().map(|h| Open(OwnedHandle::from_raw_handle(h.0))) }
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }

    /// Whether it ended, though somebody still holds it. What is read of one that ended says nothing.
    fn is_over(&self) -> bool {
        // SAFETY: the handle is owned throughout the call, which does not wait.
        // https://learn.microsoft.com/en-us/windows/win32/api/synchapi/nf-synchapi-waitforsingleobject
        unsafe { WaitForSingleObject(self.handle(), 0) == WAIT_OBJECT_0 }
    }

    /// When it started, and the time it had.
    fn times(&self) -> Option<(u64, Duration)> {
        let [made, _, kernel, user] = times(self.handle())?;
        Some((ticks(made), span(kernel) + span(user)))
    }

    /// What is its alone, and how much of that is in memory where this Windows says it.
    fn memory(&self) -> Option<(u64, Option<u64>)> {
        use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX, PROCESS_MEMORY_COUNTERS_EX2};
        // An older Windows takes the larger structure and fills less of it: what no process has is then still there.
        let mut more = PROCESS_MEMORY_COUNTERS_EX2 { PrivateWorkingSetSize: usize::MAX, ..Default::default() };
        // SAFETY: the handle is owned throughout both calls. Each fills the structure it is given, told by its size, or fails.
        // https://learn.microsoft.com/en-us/windows/win32/api/psapi/nf-psapi-getprocessmemoryinfo
        unsafe {
            if GetProcessMemoryInfo(self.handle(), std::ptr::from_mut(&mut more).cast(), size_of_val(&more) as u32).is_ok() {
                return Some((more.PrivateUsage as u64, Some(more.PrivateWorkingSetSize).filter(|used| *used != usize::MAX).map(|used| used as u64)));
            }
            let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
            GetProcessMemoryInfo(self.handle(), std::ptr::from_mut(&mut counters).cast(), size_of_val(&counters) as u32).ok()?;
            Some((counters.PrivateUsage as u64, None))
        }
    }

    /// The same counted page by page, for a Windows from before it says it.
    fn in_memory(&self) -> Option<u64> {
        use windows::Win32::System::ProcessStatus::QueryWorkingSet;
        // The first number is how many follow, each about one page.
        let mut room = 1 << 14;
        for _ in 0..8 {
            let mut pages = vec![0usize; room];
            // SAFETY: the handle is owned throughout the call, which writes no more than the bytes it is given.
            // https://learn.microsoft.com/en-us/windows/win32/api/psapi/nf-psapi-queryworkingset
            let all = unsafe { QueryWorkingSet(self.handle(), pages.as_mut_ptr().cast(), size_of_val(&pages[..]) as u32) }.is_ok();
            let there = pages[0];
            if all {
                // Bit 8 of a page says whether others may have it too.
                let own = pages[1..].iter().take(there).filter(|p| **p & (1 << 8) == 0).count();
                return Some((own * PAGE) as u64);
            }
            if there < pages.len() {
                return None;
            }
            // More may come between the two calls.
            room = there + there / 8 + 1;
        }
        None
    }
}

/// When the process started and ended, and the time it had in Windows and of its own.
fn times(process: HANDLE) -> Option<[FILETIME; 4]> {
    use windows::Win32::System::Threading::GetProcessTimes;
    let [mut made, mut over, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: the handle is its owner's throughout the call, which writes the four times.
    // https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-getprocesstimes
    unsafe { GetProcessTimes(process, &mut made, &mut over, &mut kernel, &mut user) }.ok()?;
    Some([made, over, kernel, user])
}

fn ticks(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}

fn span(t: FILETIME) -> Duration {
    Duration::from_nanos(ticks(t).saturating_mul(100))
}

/// What [`Open::in_memory`] asks of a process.
const COUNTS: PROCESS_ACCESS_RIGHTS = PROCESS_ACCESS_RIGHTS(PROCESS_QUERY_INFORMATION.0 | PROCESS_VM_READ.0);

/// A process somebody named by its number, which is nobody else's while this is held.
#[derive(Clone, Debug)]
pub struct Member {
    pid: u32,
    /// None where it may not be asked, or was gone already.
    process: Option<Arc<Open>>,
}

impl Member {
    pub fn of(pid: u32) -> Member {
        Member { pid, process: Open::new(pid, PROCESS_QUERY_LIMITED_INFORMATION).map(Arc::new) }
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Whether it ended. One that only may not be asked is there.
    pub fn is_gone(&self) -> bool {
        self.process.as_ref().map_or_else(|| is_gone(self.pid), |p| p.is_over())
    }

    /// What it has for itself, which takes less than [`Member::read`].
    pub fn has(&self) -> Option<Has> {
        let process = self.process.as_ref()?;
        let has = self.memory(process)?;
        (!process.is_over()).then_some(has)
    }

    fn memory(&self, process: &Open) -> Option<Has> {
        let (claimed, used) = process.memory()?;
        let used = match used {
            Some(used) => used,
            None => Open::new(self.pid, COUNTS)?.in_memory()?,
        };
        Some(Has { claimed, used })
    }

    /// The program it runs and its folder, where that is told.
    pub fn program(&self) -> Option<PathBuf> {
        program(self.process.as_ref()?)
    }

    /// What it uses; none when it is gone or may not be asked.
    pub fn read(&self) -> Option<Reading> {
        let (pid, process) = (self.pid, self.process.as_ref()?);
        let Has { claimed, used } = self.memory(process)?;
        let ((began, cpu), at) = (process.times()?, Some(Instant::now()));
        (!process.is_over()).then_some(Reading { claimed, used, cpu, began, pid, at })
    }
}

/// Whether no process `pid` runs any more. One that only may not be asked is there.
fn is_gone(pid: u32) -> bool {
    if pid == 0 {
        return true;
    }
    // SAFETY: a call by value; the one handle it gives is owned at once.
    match unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid).map(|h| Open(OwnedHandle::from_raw_handle(h.0))) } {
        Ok(process) => process.is_over(),
        Err(e) => e.code() == ERROR_INVALID_PARAMETER.to_hresult(),
    }
}

/// What `read` says of all these processes together. One that ended meanwhile counts for nothing; one that runs and cannot be read
/// leaves the sum unknown, and so does there being none.
pub fn total<T: Copy + std::ops::Add<Output = T>>(all: &[Member], read: impl Fn(&Member) -> Option<T>) -> Option<T> {
    let mut sum = None;
    for one in all {
        match read(one) {
            Some(more) => sum = Some(sum.map_or(more, |sum| sum + more)),
            None if one.is_gone() => {}
            None => return None,
        }
    }
    sum
}

fn program(process: &Open) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::Threading::{QueryFullProcessImageNameW, PROCESS_NAME_WIN32};
    let mut text = vec![0u16; 1 << 15];
    let mut length = text.len() as u32;
    // SAFETY: the handle is owned throughout the call, which writes no more than `length` characters.
    // https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-queryfullprocessimagenamew
    unsafe { QueryFullProcessImageNameW(process.handle(), PROCESS_NAME_WIN32, PWSTR(text.as_mut_ptr()), &mut length) }.ok()?;
    Some(std::ffi::OsString::from_wide(text.get(..length as usize)?).into())
}

/// What the memory of process `pid` is made of, which takes up to some tens of milliseconds; none where not all of it was seen, or
/// where that is no longer the one that [`Reading::began`] then.
pub fn anatomy(pid: u32, began: u64) -> Option<Anatomy> {
    let process = Open::new(pid, PROCESS_QUERY_INFORMATION)?;
    if process.times()?.0 != began {
        return None;
    }
    // It goes on meanwhile: what does not add up is looked at again.
    let found = (0..3).find_map(|_| parts(&process).transpose()).and_then(Result::ok)?;
    let threads = threads(pid)?;
    (!process.is_over()).then_some(Anatomy { threads, ..found })
}

/// How much of this memory of a program file is the process's alone: what it wrote to, unless the file has that part for all who use
/// it to write to together.
fn own_pages(process: &Open, base: usize, size: usize) -> Option<u64> {
    use windows::Win32::System::ProcessStatus::{QueryWorkingSetEx, PSAPI_WORKING_SET_EX_INFORMATION};
    let mut pages: Vec<PSAPI_WORKING_SET_EX_INFORMATION> = (base..base + size).step_by(PAGE).map(|at| PSAPI_WORKING_SET_EX_INFORMATION { VirtualAddress: at as *mut _, ..Default::default() }).collect();
    // SAFETY: the handle is owned throughout the call, which fills in the list it is given, told by its size in bytes. Each answer is
    // also one number, in which bit 15 says that others may have the page too, whether or not it is in memory (bit 0).
    // https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-psapi_working_set_ex_block
    unsafe {
        QueryWorkingSetEx(process.handle(), pages.as_mut_ptr().cast(), size_of_val(&pages[..]) as u32).ok()?;
        let is_own = |p: &&PSAPI_WORKING_SET_EX_INFORMATION| p.VirtualAttributes.Flags & (1 << 15) == 0;
        Some((pages.iter().filter(is_own).count() * PAGE) as u64)
    }
}

/// One look at all of it, without the threads. `Ok(None)` when what was seen is more than there is; an error when it could not be
/// seen.
fn parts(process: &Open) -> Result<Option<Anatomy>, ()> {
    use windows::Win32::System::Memory::{VirtualQueryEx, MEMORY_BASIC_INFORMATION, MEM_COMMIT, MEM_IMAGE, MEM_PRIVATE};
    use windows::Win32::System::Threading::{GetProcessHandleCount, GR_GDIOBJECTS, GR_USEROBJECTS};
    let (mut blocks, mut code) = (Vec::<(usize, u64)>::new(), 0u64);
    let (mut at, mut region) = (0usize, MEMORY_BASIC_INFORMATION::default());
    loop {
        // SAFETY: the handle is owned throughout the calls. Each asks about an address of the other process, which is read by
        // nobody here, and writes one structure.
        // https://learn.microsoft.com/en-us/windows/win32/api/memoryapi/nf-memoryapi-virtualqueryex
        if unsafe { VirtualQueryEx(process.handle(), Some(at as *const _), &mut region, size_of_val(&region)) } == 0 {
            // Past the last address it is this that is wrong with the question.
            if io::Error::last_os_error().raw_os_error() != Some(ERROR_INVALID_PARAMETER.0 as i32) {
                return Err(());
            }
            break;
        }
        let (base, size) = (region.AllocationBase as usize, region.RegionSize);
        if region.State == MEM_COMMIT {
            if region.Type == MEM_PRIVATE {
                // The parts of one block follow each other.
                match blocks.last_mut().filter(|(of, _)| *of == base) {
                    Some((_, bytes)) => *bytes += size as u64,
                    None => blocks.push((base, size as u64)),
                }
            } else if region.Type == MEM_IMAGE {
                code += own_pages(process, region.BaseAddress as usize, size).ok_or(())?;
            }
        }
        let Some(next) = (region.BaseAddress as usize).checked_add(size).filter(|next| *next > at) else { break };
        at = next;
    }
    let (large, small, largest) = sorted(blocks.into_iter().map(|(_, bytes)| bytes).collect());
    let mut handles = 0;
    // SAFETY: the handle is owned throughout the call, which writes one number.
    unsafe { GetProcessHandleCount(process.handle(), &mut handles) }.map_err(drop)?;
    let objects = objects(process, GR_GDIOBJECTS)? + objects(process, GR_USEROBJECTS)?;
    let (claimed, _) = process.memory().ok_or(())?;
    Ok(claimed.checked_sub(large + small + code).map(|other| Anatomy { large, small, code, other, largest, threads: 0, handles, objects }))
}

/// What blocks of these sizes come to, the large and the small, and the largest of all.
fn sorted(mut sizes: Vec<u64>) -> (u64, u64, Vec<u64>) {
    sizes.sort_unstable_by(|a, b| b.cmp(a));
    let (large, small) = sizes.split_at(sizes.partition_point(|s| *s >= LARGE));
    let (large, small) = (large.iter().sum(), small.iter().sum());
    sizes.truncate(LARGEST);
    (large, small, sizes)
}

/// How many of these things it holds to draw with or to show. Having none is told from not being told. `process` was opened with
/// the right this needs; a program that never came near a window, started without a console, is then answered with the error below.
fn objects(process: &Open, kind: GET_GUI_RESOURCES_FLAGS) -> Result<u32, ()> {
    // SAFETY: the handle is owned throughout the call; the last error is this thread's own.
    // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getguiresources
    let (all, error) = unsafe {
        SetLastError(ERROR_SUCCESS);
        (GetGuiResources(process.handle(), kind), io::Error::last_os_error())
    };
    let none = [ERROR_SUCCESS, ERROR_INVALID_PARAMETER].map(|e| Some(e.0 as i32));
    if all == 0 && !none.contains(&error.raw_os_error()) { Err(()) } else { Ok(all) }
}

/// How many threads process `pid` has.
fn threads(pid: u32) -> Option<u32> {
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    // SAFETY: the handle is owned at once and throughout the calls; the structure says its size, as they ask for.
    // https://learn.microsoft.com/en-us/windows/win32/api/tlhelp32/nf-tlhelp32-createtoolhelp32snapshot
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let all = OwnedHandle::from_raw_handle(all.0);
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(HANDLE(all.as_raw_handle()), &mut entry).is_ok();
        while more {
            if entry.th32ProcessID == pid {
                return Some(entry.cntThreads);
            }
            more = Process32NextW(HANDLE(all.as_raw_handle()), &mut entry).is_ok();
        }
    }
    None
}

/// The memory this computer has for programs, in bytes, as the Task Manager counts it.
pub fn installed() -> Option<u64> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: the structure says its size, as the call asks for, and is written within it.
    // https://learn.microsoft.com/en-us/windows/win32/api/sysinfoapi/nf-sysinfoapi-globalmemorystatusex
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(status.ullTotalPhys)
}

/// How many processors the computer has: what all of them could do in a second is so many seconds.
pub fn processors() -> u32 {
    use windows::Win32::System::Threading::{GetActiveProcessorCount, ALL_PROCESSOR_GROUPS};
    // SAFETY: a call by value.
    unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) }.max(1)
}

/// The processes in `job`.
pub(crate) fn members(job: HANDLE) -> io::Result<Vec<Member>> {
    use windows::Win32::System::JobObjects::IsProcessInJob;
    let is_in = |m: &Member| -> io::Result<bool> {
        // One that may not be asked is taken at its number: nothing of it is read, and it is missing unless it is gone.
        let Some(process) = &m.process else { return Ok(true) };
        let mut inside = windows::core::BOOL(0);
        // SAFETY: both handles are owned throughout the call, which writes one answer.
        // https://learn.microsoft.com/en-us/windows/win32/api/jobapi/nf-jobapi-isprocessinjob
        unsafe { IsProcessInJob(process.handle(), Some(job), &mut inside) }?;
        Ok(inside.as_bool())
    };
    // One that ended since may have left its number to another that is not in it.
    let mut all = Vec::new();
    for member in numbers(job)?.into_iter().map(Member::of) {
        if is_in(&member)? {
            all.push(member);
        }
    }
    Ok(all)
}

/// The numbers of the processes in `job`.
fn numbers(job: HANDLE) -> io::Result<Vec<u32>> {
    use windows::Win32::Foundation::ERROR_MORE_DATA;
    use windows::Win32::System::JobObjects::{JobObjectBasicProcessIdList, QueryInformationJobObject};
    // Two numbers of four bytes, how many there are and how many follow, then those.
    let mut list = vec![0usize; 64];
    loop {
        // SAFETY: the job's handle is its owner's throughout the call, which writes no more than the bytes it is given.
        // https://learn.microsoft.com/en-us/windows/win32/api/jobapi2/nf-jobapi2-queryinformationjobobject
        let asked = unsafe { QueryInformationJobObject(Some(job), JobObjectBasicProcessIdList, list.as_mut_ptr().cast(), size_of_val(&list[..]) as u32, None) };
        match asked {
            Ok(()) => {
                // SAFETY: the two numbers are within the list, which is aligned for more than them.
                let [_, there] = unsafe { list.as_ptr().cast::<[u32; 2]>().read() };
                return Ok(list[8 / size_of::<usize>()..].iter().take(there as usize).map(|pid| *pid as u32).collect());
            }
            Err(e) if e.code() == ERROR_MORE_DATA.to_hresult() && list.len() < 1 << 16 => list = vec![0; list.len() * 4],
            Err(e) => return Err(e.into()),
        }
    }
}

/// The processor time of every process that is or was in `job`.
pub(crate) fn job_time(job: HANDLE) -> io::Result<Duration> {
    use windows::Win32::System::JobObjects::{JobObjectBasicAccountingInformation, QueryInformationJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION};
    let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
    // SAFETY: the job's handle is its owner's throughout the call, which fills the structure it is given.
    unsafe { QueryInformationJobObject(Some(job), JobObjectBasicAccountingInformation, std::ptr::from_mut(&mut info).cast(), size_of_val(&info) as u32, None)? };
    let ticks = info.TotalUserTime.saturating_add(info.TotalKernelTime).max(0) as u64;
    Ok(Duration::from_nanos(ticks.saturating_mul(100)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, PoisonError};

    /// They measure the one process they run in: one after the other.
    static ALONE: Mutex<()> = Mutex::new(());

    fn read(pid: u32) -> Option<Reading> {
        Member::of(pid).read()
    }

    fn claimed(pid: u32) -> Option<u64> {
        Member::of(pid).has().map(|has| has.claimed)
    }

    #[test]
    fn the_largest_blocks_may_be_small_ones() {
        assert_eq!(sorted(vec![1, LARGE - 1, 3]), (0, LARGE + 3, vec![LARGE - 1, 3, 1]));
        assert_eq!(sorted(vec![5, LARGE, 4, 3 * LARGE, 2, 6]), (4 * LARGE, 17, vec![3 * LARGE, LARGE, 6, 5, 4]));
        assert_eq!(sorted(Vec::new()), (0, 0, Vec::new()));
    }

    #[test]
    fn this_process_tells_what_it_uses() {
        let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        let pid = std::process::id();
        let before = read(pid).unwrap();
        assert!(before.used > 0 && before.used <= before.claimed + (64 << 20), "{before:?}");
        // Written to, so that it is in memory.
        let block = vec![7u8; 64 << 20];
        let after = read(pid).unwrap();
        assert!(after.claimed >= before.claimed + (60 << 20) && after.used >= before.used + (60 << 20), "{before:?} {after:?}");
        assert!(claimed(pid).unwrap() >= before.claimed + (60 << 20));
        assert_eq!(block[1 << 20], 7);
        // Work takes time of a processor, however long it has to wait for one.
        let (t, mut n) = (Instant::now(), 0u64);
        while read(pid).unwrap().cpu < before.cpu + Duration::from_millis(50) {
            assert!(t.elapsed() < Duration::from_secs(60), "{n}");
            (0..1_000_000).for_each(|_| n = std::hint::black_box(n + 1));
        }
        assert!(before.pid == pid && before.began > 0 && read(pid).unwrap().began == before.began);
        assert_eq!((read(0), claimed(0)), (None, None));
        assert!(Member::of(pid).program().unwrap().is_absolute());
        assert!(installed().unwrap() > 1 << 29 && processors() >= 1);
    }

    /// What an older Windows would be asked for comes to the same.
    #[test]
    fn the_pages_counted_are_what_windows_says() {
        let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        let process = Open::new(std::process::id(), COUNTS).unwrap();
        let (_, Some(says)) = process.memory().unwrap() else { return };
        let counted = process.in_memory().unwrap();
        assert!(says.abs_diff(counted) < 24 << 20, "{says} and {counted}");
    }

    /// A program without a window has none of what one is drawn with, and that is no failure, with a console or without.
    #[test]
    fn having_nothing_to_draw_with_is_told() {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        use windows::Win32::System::Threading::DETACHED_PROCESS;
        for flags in [0, DETACHED_PROCESS.0] {
            let mut other = Command::new("cmd").args(["/c", "set /p x="]).stdin(Stdio::piped()).stdout(Stdio::null()).creation_flags(flags).spawn().unwrap();
            let pid = other.id();
            let found = anatomy(pid, read(pid).unwrap().began);
            drop(other.stdin.take());
            other.wait().unwrap();
            assert!(found.as_ref().is_some_and(|a| a.threads > 0 && a.objects == 0), "{flags} {found:?}");
        }
    }

    /// One that cannot be read is not left out of a sum, unless it is over.
    #[test]
    fn a_sum_is_of_all_that_run() {
        let own = std::process::id();
        let mut other = std::process::Command::new("cmd").args(["/c", "exit"]).spawn().unwrap();
        other.wait().unwrap();
        // It is held here, and over all the same.
        let over = other.id();
        assert!(!is_gone(own) && is_gone(over) && is_gone(0));
        assert_eq!((read(over), claimed(over)), (None, None));
        assert!(anatomy(over, 0).is_none());
        let only = |m: &Member| (m.pid() == own).then_some(5);
        let sum = |pids: &[u32], read: &dyn Fn(&Member) -> Option<u64>| total(&pids.iter().map(|p| Member::of(*p)).collect::<Vec<_>>(), read);
        assert_eq!(sum(&[own, over, 0], &only), Some(5));
        assert_eq!(sum(&[own], &|_| None), None);
        assert_eq!((sum(&[over], &only), sum(&[], &only)), (None, None));
    }

    /// What a program wrote to in its own file's memory is its alone, also once that is closed to writing again and out of memory.
    #[test]
    fn what_was_written_to_in_a_program_file_counts() {
        use windows::Win32::System::Memory::{VirtualProtect, PAGE_PROTECTION_FLAGS, PAGE_READONLY};
        use windows::Win32::System::{ProcessStatus::K32EmptyWorkingSet, Threading::GetCurrentProcess};
        const SIZE: usize = 4 << 20;
        static mut BLOCK: [u8; SIZE] = [1; SIZE];
        let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        let pid = std::process::id();
        let began = read(pid).unwrap().began;
        let code = || anatomy(pid, began).unwrap().code;
        let at = &raw mut BLOCK as *mut u8;
        let before = code();
        // SAFETY: the block is this test's alone, and is writable again before anybody else could write to its pages' ends.
        unsafe {
            (0..SIZE).step_by(PAGE).for_each(|i| at.add(i).write_volatile(2));
            let written = code();
            let (from, size) = (at.add(PAGE), SIZE - 2 * PAGE);
            let mut was = PAGE_PROTECTION_FLAGS::default();
            VirtualProtect(from.cast(), size, PAGE_READONLY, &mut was).unwrap();
            let closed = code();
            K32EmptyWorkingSet(GetCurrentProcess()).unwrap();
            let out = code();
            VirtualProtect(from.cast(), size, was, &mut was).unwrap();
            assert!(written >= before + (SIZE - (64 << 10)) as u64 && written < before + 2 * SIZE as u64, "{before} {written}");
            assert!(closed.abs_diff(written) < 256 << 10 && out.abs_diff(written) < 256 << 10, "{written} {closed} {out}");
        }
    }

    #[test]
    fn a_large_block_is_told_from_the_small_ones() {
        let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        let pid = std::process::id();
        let began = read(pid).unwrap().began;
        assert!(anatomy(pid, began + 1).is_none(), "another process that got its number");
        let before = anatomy(pid, began).unwrap();
        let block = vec![1u8; 96 << 20];
        let after = anatomy(pid, began).unwrap();
        assert!(after.large >= before.large + (90 << 20), "{before:?} {after:?}");
        assert!(after.largest[0] >= 96 << 20 && after.largest.len() <= LARGEST && after.largest.is_sorted_by(|a, b| a >= b));
        assert!(after.threads >= 1 && after.handles > 0 && after.code > 0);
        assert!(after.large + after.small + after.code + after.other <= claimed(pid).unwrap() + (16 << 20), "{after:?}");
        assert_eq!(block[9], 1);
    }
}
