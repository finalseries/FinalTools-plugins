//! Processes to look at: this program itself, run again with what it is to do in its environment. Only those a test made
//! itself are ever ended.
#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::core::{w, Error, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    SetKernelObjectSecurity, DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const NO_WINDOW: u32 = 0x0800_0000;

/// A process that is ended when nobody needs it any more.
pub struct Sample {
    pub child: Child,
    pub to: Option<ChildStdin>,
    /// What it said last.
    said: String,
}

impl Sample {
    /// Waits until it is ready: it has said a line.
    pub fn new(does: &str) -> Sample {
        Sample::of(&std::env::current_exe().unwrap(), does)
    }

    pub fn of(exe: &Path, does: &str) -> Sample {
        Sample::with(exe, does, &[])
    }

    /// The more words, which mean nothing to it, are in its command line, and in its environment.
    pub fn with(exe: &Path, does: &str, more: &[&str]) -> Sample {
        let mut child = Command::new(exe)
            .args(["sample", "--exact", "--ignored", "--nocapture"])
            .args(more)
            .env("SAMPLE", does)
            .env("SAMPLE_MORE", more.concat())
            .creation_flags(NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let to = child.stdin.take();
        let said = String::new();
        let mut sample = Sample { child, to, said };
        sample.hears("ready");
        sample
    }

    /// One that has made another, and that.
    pub fn new_parent() -> (Sample, Grandchild) {
        let sample = Sample::new("parent");
        let child = sample.said.split("child ").nth(1).unwrap();
        let child = child.split(' ').next().unwrap().parse().unwrap();
        // While the one that made it still holds it, so that the number is its.
        // SAFETY: a call by value; the handle is closed once, by `Grandchild`.
        let held = unsafe { OpenProcess(PROCESS_TERMINATE, false, child) }.unwrap();
        (sample, Grandchild(held, child))
    }

    /// Reads what it says up to that.
    pub fn hears(&mut self, word: &str) {
        let from = self.child.stdout.as_mut().unwrap();
        let (mut all, mut one) = (Vec::new(), [0]);
        while !all.ends_with(word.as_bytes()) {
            from.read_exact(&mut one)
                .unwrap_or_else(|_| panic!("it did not say {word}"));
            all.push(one[0]);
        }
        self.said = String::from_utf8_lossy(&all).into_owned();
    }

    /// The port it listens at.
    pub fn port(&self) -> u16 {
        let port = self.said.split("port ").nth(1).unwrap();
        port.split(' ').next().unwrap().parse().unwrap()
    }

    pub fn tell(&mut self, word: &str) {
        let to = self.to.as_mut().unwrap();
        writeln!(to, "{word}").unwrap();
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    pub fn end(&mut self) {
        let _ = self.child.kill();
        self.child.wait().unwrap();
    }
}

/// A process made by a sample. It is ended by its handle: its number may be another's by then.
pub struct Grandchild(HANDLE, u32);

impl Grandchild {
    pub fn id(&self) -> u32 {
        self.1
    }
}

impl Drop for Grandchild {
    fn drop(&mut self) {
        // SAFETY: the process is the test's own, and the handle is closed once.
        unsafe {
            let _ = TerminateProcess(self.0, 0);
            let _ = CloseHandle(self.0);
        }
    }
}

impl Drop for Sample {
    fn drop(&mut self) {
        self.end();
    }
}

fn waits() {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).unwrap();
}

fn ready() {
    println!("ready");
    std::io::stdout().flush().unwrap();
}

/// What `SAMPLE` says, in the process that was made for it.
pub fn does() {
    let does = std::env::var("SAMPLE").unwrap_or_default();
    let (does, with) = does.split_once('=').unwrap_or((&does, ""));
    match does {
        // Run as a test, by somebody who runs all of them.
        "" => return,
        "waits" => {
            ready();
            waits();
        }
        "parent" => {
            #[expect(clippy::zombie_processes, reason = "it outlives this one")]
            let child = Command::new(std::env::current_exe().unwrap())
                .args(["sample", "--exact", "--ignored", "--nocapture"])
                .env("SAMPLE", "sleeps")
                .creation_flags(NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .spawn()
                .unwrap();
            println!("child {} ready", child.id());
            std::io::stdout().flush().unwrap();
            waits();
        }
        "changes" => {
            ready();
            waits();
            windows::core::link!("ntdll.dll" "system" fn RtlGetCurrentPeb() -> *mut PEB);
            let line = "CHANGED by itself".encode_utf16().chain([0]);
            let line: &mut [u16] = Vec::leak(line.collect());
            let bytes = size_of_val(line) as u16;
            // SAFETY: this process's own, which nobody else in it reads now; the new text is there until it ends.
            unsafe {
                let line_of = &raw mut (*(*RtlGetCurrentPeb()).ProcessParameters).CommandLine;
                line_of.write(UNICODE_STRING {
                    Length: bytes - 2,
                    MaximumLength: bytes,
                    Buffer: PWSTR(line.as_mut_ptr()),
                });
            }
            ready();
            waits();
        }
        // Its door is another's from the moment it hears whose: it ends then, and the door stays open.
        "listens" => {
            let door = std::net::TcpListener::bind(with).unwrap();
            println!("port {} ready", door.local_addr().unwrap().port());
            std::io::stdout().flush().unwrap();
            let mut line = String::new();
            std::io::stdin().read_line(&mut line).unwrap();
            if let Ok(to) = line.trim().parse() {
                hands_over(&door, to);
                ready();
                waits();
            }
        }
        "sleeps" => std::thread::sleep(Duration::from_secs(120)),
        "windows" => windows(with),
        "memory" => {
            ready();
            waits();
            let mut all = vec![0_u8; 500 << 20];
            all.iter_mut().step_by(4096).for_each(|b| *b = 1);
            std::hint::black_box(&all);
            ready();
            waits();
        }
        "writes" => {
            ready();
            waits();
            writes(with);
            ready();
            waits();
        }
        "sends" => {
            ready();
            waits();
            sends(with);
            ready();
            waits();
        }
        "busy" => {
            // The title of a window may come after the number.
            let (many, title) = with.split_once('|').unwrap_or((with, ""));
            let many: usize = many.parse().unwrap();
            // Windows would keep one without a window to a few slow processors.
            let fast = PROCESS_POWER_THROTTLING_STATE {
                Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
                StateMask: 0,
            };
            // SAFETY: the structure is of the length said and outlives the call.
            unsafe {
                SetProcessInformation(
                    GetCurrentProcess(),
                    ProcessPowerThrottling,
                    (&raw const fast).cast(),
                    size_of_val(&fast) as u32,
                )
                .unwrap();
            }
            for _ in 0..many {
                std::thread::spawn(|| loop {
                    std::hint::spin_loop();
                });
            }
            if !title.is_empty() {
                return windows(title);
            }
            ready();
            waits();
        }
        other => panic!("{other}?"),
    }
    // Without the summary of the tests, and at once.
    std::process::exit(0);
}

/// Gives that process a handle of the same.
fn hands_over(of: &std::net::TcpListener, to: u32) {
    use std::os::windows::io::AsRawSocket;
    let mut other = HANDLE::default();
    // SAFETY: the handles are open, and that of the process is closed when this process ends.
    unsafe {
        let to = OpenProcess(PROCESS_DUP_HANDLE, false, to).unwrap();
        DuplicateHandle(
            GetCurrentProcess(),
            HANDLE(of.as_raw_socket() as *mut _),
            to,
            &mut other,
            0,
            false,
            DUPLICATE_SAME_ACCESS,
        )
        .unwrap();
    }
}

/// 128 MB to a port, in blocks of so many bytes.
fn sends(with: &str) {
    let (port, block) = with.split_once('|').unwrap();
    let port: u16 = port.parse().unwrap();
    let block = vec![7_u8; block.parse().unwrap()];
    assert!(!block.is_empty());
    let mut to = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    let mut left = 128 << 20;
    while left > 0 {
        let long = block.len().min(left);
        to.write_all(&block[..long]).unwrap();
        left -= long;
    }
}

/// How much [`writes`] moves each way, in MB. `SM_MEGABYTES` is another number, for a disk that has nothing else to do.
pub fn megabytes() -> usize {
    let set = std::env::var("SM_MEGABYTES").ok();
    set.map_or(256, |n| n.parse().unwrap())
}

/// That to a file and back, not through the memory Windows keeps files in.
fn writes(path: &str) {
    use std::os::windows::fs::OpenOptionsExt;
    const NO_BUFFERING: u32 = 0x2000_0000;
    const PART: usize = 1 << 20;
    let mut all = vec![7_u8; PART * 2];
    let at = all.as_ptr().align_offset(4096);
    let part = &mut all[at..at + PART];
    let open = || {
        let mut open = std::fs::OpenOptions::new();
        open.custom_flags(NO_BUFFERING);
        open
    };
    // Never one that was there: the test removes it.
    let mut file = open().write(true).create_new(true).open(path).unwrap();
    (0..megabytes()).for_each(|_| file.write_all(part).unwrap());
    drop(file);
    let mut file = open().read(true).open(path).unwrap();
    (0..megabytes()).for_each(|_| file.read_exact(part).unwrap());
}

/// Windows where nobody sees them: visible to Windows, and far off every screen.
fn windows(of: &str) {
    unsafe extern "system" fn answer(at: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: what came is given on.
        unsafe { DefWindowProcW(at, m, w, l) }
    }
    // SAFETY: all outlive the calls; the windows belong to this thread and end with the process.
    unsafe {
        let own = GetModuleHandleW(None).unwrap();
        let class = WNDCLASSW {
            lpfnWndProc: Some(answer),
            hInstance: own.into(),
            lpszClassName: w!("SystemMonitorSample"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let is_hung = of == "hung";
        for title in of.split('|').filter(|t| !t.is_empty()) {
            let is_hidden = title == "hidden";
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("SystemMonitorSample"),
                &HSTRING::from(title),
                WS_POPUP,
                -30000,
                -30000,
                10,
                10,
                None,
                None,
                Some(own.into()),
                None,
            )
            .unwrap();
            if !is_hidden {
                let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            }
        }
        ready();
        if is_hung {
            waits();
            return;
        }
        std::thread::spawn(|| {
            waits();
            std::process::exit(0);
        });
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
    }
}

/// The path of a program of Windows' own: those are made many times faster than one that is looked at for viruses first.
pub fn of_windows(name: &str) -> String {
    let root = std::env::var("SystemRoot").unwrap();
    // The way the disk has it, as that is how it is shown: the variable can be in other letters.
    let path = std::fs::canonicalize(format!("{root}\\System32\\{name}")).unwrap();
    path.to_str()
        .unwrap()
        .trim_start_matches(r"\\?\")
        .to_owned()
}

/// A process that was made and has not run yet.
pub struct Made(PROCESS_INFORMATION);

// SAFETY: handles are the process's.
unsafe impl Send for Made {}
// SAFETY: as above, and none is changed or closed through a reference.
unsafe impl Sync for Made {}

impl Made {
    /// Always the same program with the same command line.
    pub fn new() -> Made {
        Made::of(&of_windows("where.exe"))
    }

    /// With that command line.
    pub fn of(line: &str) -> Made {
        Made::below(line, None).unwrap()
    }

    /// Windows has that one as what started it. None if that has ended.
    pub fn below(line: &str, parent: Option<&Made>) -> Option<Made> {
        let mut line: Vec<u16> = line.encode_utf16().chain([0]).collect();
        let mut start = STARTUPINFOEXW::default();
        start.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        let mut made = PROCESS_INFORMATION::default();
        let mut more = [0_usize; 32];
        let parent = parent.map(|p| p.0.hProcess);
        // SAFETY: all outlive the calls, and there is more room than one more thing to say needs; the handles are closed
        // once, by `drop`.
        unsafe {
            if let Some(parent) = &parent {
                let list = LPPROC_THREAD_ATTRIBUTE_LIST(more.as_mut_ptr().cast());
                let mut size = size_of_val(&more);
                InitializeProcThreadAttributeList(Some(list), 1, None, &mut size).unwrap();
                let of = PROC_THREAD_ATTRIBUTE_PARENT_PROCESS as usize;
                let (at, long) = (&raw const *parent, size_of::<HANDLE>());
                UpdateProcThreadAttribute(list, 0, of, Some(at.cast()), long, None, None).unwrap();
                start.lpAttributeList = list;
            }
            CreateProcessW(
                PCWSTR::null(),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_SUSPENDED | CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT,
                None,
                PCWSTR::null(),
                &start.StartupInfo,
                &mut made,
            )
            .map_err(|e| assert!(parent.is_some(), "{line:?}: {e}"))
            .ok()?;
        }
        Some(Made(made))
    }

    /// From now on nobody else may do more than look at it.
    pub fn may_only_be_seen(&self) {
        self.may_only_have(w!("D:(A;;0x101410;;;WD)"));
    }

    /// Not even wait for it, as Windows has it for its services.
    pub fn may_only_be_asked(&self) {
        self.may_only_have(w!("D:(A;;0x1000;;;WD)"));
    }

    fn may_only_have(&self, text: PCWSTR) {
        let mut of = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the process is this one's own; what Windows made of the text is freed once.
        unsafe {
            let version = SDDL_REVISION_1;
            ConvertStringSecurityDescriptorToSecurityDescriptorW(text, version, &mut of, None)
                .unwrap();
            SetKernelObjectSecurity(self.0.hProcess, DACL_SECURITY_INFORMATION, of).unwrap();
            LocalFree(Some(HLOCAL(of.0)));
        }
    }

    pub fn runs(&self) -> bool {
        // SAFETY: the handle lives.
        unsafe { WaitForSingleObject(self.0.hProcess, 0) == WAIT_TIMEOUT }
    }

    /// Ends it, as [`Made::end`], and this test keeps hold of it, so that nobody has its number.
    pub fn stops(&self) {
        // SAFETY: the process is this one's own, and the handle lives.
        unsafe {
            let _ = TerminateProcess(self.0.hProcess, 0);
            assert_eq!(WaitForSingleObject(self.0.hProcess, 10_000), WAIT_OBJECT_0);
        }
    }

    pub fn id(&self) -> u32 {
        self.0.dwProcessId
    }

    /// Ends it, and waits until it is gone: Windows takes its time.
    pub fn end(self) {
        self.stops();
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        // SAFETY: the process is this one's own, and the handles are closed once.
        unsafe {
            let _ = TerminateProcess(self.0.hProcess, 0);
            let _ = CloseHandle(self.0.hThread);
            let _ = CloseHandle(self.0.hProcess);
        }
    }
}

/// "重用程式": makes processes that do nothing and ends them, until enough of the numbers have been given again or the
/// time is over. Those that have one stay. Some other program may have got one and keep it.
pub fn again(numbers: &[u32], enough: usize, long: Duration) -> Vec<Made> {
    again_of(&of_windows("where.exe"), numbers, enough, long)
}

/// The same with a program of that command line.
pub fn again_of(line: &str, numbers: &[u32], enough: usize, long: Duration) -> Vec<Made> {
    let end = Instant::now() + long;
    let found = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while Instant::now() < end && found.lock().unwrap().len() < enough {
                    let made = Made::of(line);
                    if numbers.contains(&made.id()) {
                        found.lock().unwrap().push(made);
                    }
                }
            });
        }
    });
    found.into_inner().unwrap()
}

/// The program that is tested, by the name of its file.
const PLUGIN: &str = "system-monitor-plugin.exe";

/// How many handles this test and all that run of the plug-in have to the one of these that has most. The test has one itself.
///
/// Those of others are not counted: Windows keeps some for a while, and there is other software that opens every process there is
/// and takes many seconds to let go of two thousand.
///
/// An error is what kept it from being looked at, which says nothing about how many there are: it is to be asked again.
pub fn handles_of_ours(of: &[&Made]) -> windows::core::Result<u32> {
    windows::core::link!("ntdll.dll" "system" fn NtQuerySystemInformation(class: i32, to: *mut Entry, long: u32, needed: *mut u32) -> NTSTATUS);
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Entry {
        object: usize,
        pid: usize,
        handle: usize,
        access: u32,
        trace: u16,
        kind: u16,
        attributes: u32,
        rest: u32,
    }
    const EXTENDED_HANDLES: i32 = 64;
    // How many there are and something else come first, which are less than one of them.
    const HEAD: usize = 2 * size_of::<usize>();
    let mut table: Vec<Entry> = Vec::new();
    loop {
        table.resize(table.len() * 2 + (1 << 18), Entry::default());
        let long = size_of_val(&table[..]) as u32;
        // SAFETY: the place is as long as is said.
        let asked =
            unsafe { NtQuerySystemInformation(EXTENDED_HANDLES, table.as_mut_ptr(), long, &mut 0) };
        match asked {
            STATUS_INFO_LENGTH_MISMATCH => {}
            other => break other.ok().unwrap(),
        }
    }
    let count = table[0].object;
    let all = (0..count).map(|n| {
        // SAFETY: Windows has written so many of them there, one after another.
        unsafe {
            let first = table.as_ptr().byte_add(HEAD);
            first.add(n).read_unaligned()
        }
    });
    let all: Vec<_> = all.collect();
    let me = std::process::id() as usize;
    let own = of[0].0.hProcess.0 as usize;
    let of_process = all.iter().find(|e| e.pid == me && e.handle == own);
    let of_process = of_process.expect("the handle of this test").kind;

    let mut counts: HashMap<u32, u32> = of.iter().map(|m| (m.id(), 0)).collect();
    let mut opened: HashMap<usize, Option<HANDLE>> = HashMap::new();
    let ours = ours()?;
    // Whatever comes of it, what is opened is closed.
    let mut could = Ok(());
    let is_ours = |e: &&Entry| e.kind == of_process && ours.contains(&(e.pid as u32));
    for e in all.iter().filter(is_ours) {
        let from = *opened.entry(e.pid).or_insert_with(|| {
            open_ours(e.pid as u32).unwrap_or_else(|e| {
                could = Err(e);
                None
            })
        });
        let Some(from) = from else { continue };
        let mut same = HANDLE::default();
        // SAFETY: the handles live, but for that of the other process: without it this is an error. What is made here is closed
        // here.
        unsafe {
            let (to, right) = (GetCurrentProcess(), PROCESS_QUERY_LIMITED_INFORMATION.0);
            let handle = HANDLE(e.handle as *mut _);
            let how = Default::default();
            match DuplicateHandle(from, handle, to, &mut same, right, false, how) {
                Ok(()) => {
                    let pid = GetProcessId(same);
                    if pid == 0 {
                        could = Err(Error::from_thread());
                    }
                    counts.entry(pid).and_modify(|n| *n += 1);
                    CloseHandle(same).unwrap();
                }
                // It has let go of it, or has ended and has none any more.
                Err(e) if e.code() == ERROR_INVALID_HANDLE.to_hresult() => {}
                Err(_) if WaitForSingleObject(from, 0) == WAIT_OBJECT_0 => {}
                Err(e) => could = Err(e),
            }
        }
    }
    for from in opened.into_values().flatten() {
        // SAFETY: opened below, and closed once.
        unsafe { CloseHandle(from).unwrap() };
    }
    could?;
    assert!(counts.values().all(|n| *n > 0), "not all of them are found");
    Ok(counts.into_values().max().unwrap())
}

/// This test, and all that run of the plug-in that it has started, or that those have.
fn ours() -> windows::core::Result<Vec<u32>> {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    let mut one = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut plugins = Vec::new();
    // SAFETY: the structure is of the length said; the handle is closed by `Owned`.
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let list = windows::core::Owned::new(list);
        let mut next = Process32FirstW(*list, &mut one);
        while next.is_ok() {
            let name = one.szExeFile.split(|unit| *unit == 0).next();
            if String::from_utf16_lossy(name.unwrap()).eq_ignore_ascii_case(PLUGIN) {
                plugins.push((one.th32ProcessID, one.th32ParentProcessID));
            }
            next = Process32NextW(*list, &mut one);
        }
        // Any other end of it is not the end of the list.
        next.or_else(|e| match e.code() == ERROR_NO_MORE_FILES.to_hresult() {
            true => Ok(()),
            false => Err(e),
        })?;
    }
    let mut ours = vec![std::process::id()];
    let mut n = 0;
    while n < ours.len() {
        let below = plugins.iter().filter(|(_, parent)| *parent == ours[n]);
        let below: Vec<u32> = below.map(|(pid, _)| *pid).collect();
        ours.extend(below);
        n += 1;
    }
    Ok(ours)
}

/// One of [`ours`], so that its handles can be looked at. None where it has ended since: nobody has that number.
fn open_ours(pid: u32) -> windows::core::Result<Option<HANDLE>> {
    let rights = PROCESS_DUP_HANDLE | PROCESS_SYNCHRONIZE;
    // SAFETY: the handle is closed by whoever asks.
    match unsafe { OpenProcess(rights, false, pid) } {
        Err(e) if e.code() == ERROR_INVALID_PARAMETER.to_hresult() => Ok(None),
        opened => opened.map(Some),
    }
}
