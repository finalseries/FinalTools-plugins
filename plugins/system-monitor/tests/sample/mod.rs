//! Processes to look at: this program itself, run again with what it is to do in its environment. Only those a test made
//! itself are ever ended.
#![allow(dead_code)]

use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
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
            let many: usize = with.parse().unwrap();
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
            ready();
            waits();
        }
        other => panic!("{other}?"),
    }
    // Without the summary of the tests, and at once.
    std::process::exit(0);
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

/// 256 MB to a file and back, not through the memory Windows keeps files in.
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
    let mut file = open()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
        .unwrap();
    (0..256).for_each(|_| file.write_all(part).unwrap());
    drop(file);
    let mut file = open().read(true).open(path).unwrap();
    (0..256).for_each(|_| file.read_exact(part).unwrap());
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

/// A process that was made and has not run yet.
pub struct Made(PROCESS_INFORMATION);

// SAFETY: handles are the process's.
unsafe impl Send for Made {}

impl Made {
    /// Always the same program with the same command line. One of Windows' own: those are made many times faster than one
    /// that is looked at for viruses first.
    pub fn new() -> Made {
        let root = std::env::var("SystemRoot").unwrap();
        Made::of(&format!("{root}\\System32\\where.exe"))
    }

    /// With that command line.
    pub fn of(line: &str) -> Made {
        let mut line: Vec<u16> = line.encode_utf16().chain([0]).collect();
        let start = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            ..Default::default()
        };
        let mut made = PROCESS_INFORMATION::default();
        // SAFETY: all outlive the call; the handles are closed once, by `drop`.
        unsafe {
            CreateProcessW(
                PCWSTR::null(),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_SUSPENDED | CREATE_NO_WINDOW,
                None,
                PCWSTR::null(),
                &start,
                &mut made,
            )
            .unwrap();
        }
        Made(made)
    }

    pub fn id(&self) -> u32 {
        self.0.dwProcessId
    }

    /// Ends it, and waits until it is gone: Windows takes its time.
    pub fn end(self) {
        // SAFETY: the process is this one's own, and the handle lives.
        unsafe {
            let _ = TerminateProcess(self.0.hProcess, 0);
            assert_eq!(WaitForSingleObject(self.0.hProcess, 10_000), WAIT_OBJECT_0);
        }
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
    let end = Instant::now() + long;
    let found = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while Instant::now() < end && found.lock().unwrap().len() < enough {
                    let made = Made::new();
                    if numbers.contains(&made.id()) {
                        found.lock().unwrap().push(made);
                    }
                }
            });
        }
    });
    found.into_inner().unwrap()
}
