//! The windows that ship, on a desktop of their own that nobody sees: whoever uses the computer meanwhile is in nobody's way.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use preview_window::desk::{Subject, What};
use preview_window::{tick, Order, Remote, Said, Setup, Windows};
use safe_read::Config;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WindowsProgramming::QueryThreadCycleTime;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WORKER: &str = env!("CARGO_BIN_EXE_preview-markdown-test-worker");

pub fn nap(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

#[track_caller]
pub fn until(what: &str, done: impl Fn() -> bool) -> Duration {
    let since = Instant::now();
    while !done() {
        assert!(since.elapsed() < Duration::from_secs(12), "{what}");
        nap(3);
    }
    since.elapsed()
}

/// This thread's windows are on it from now on, and it only finds those there.
fn aside() {
    // SAFETY: the name is there as long as the process, and the desktop as long as one of its threads is on it.
    unsafe {
        let all = 0x1000_0000;
        let how = DESKTOP_CONTROL_FLAGS(0);
        let name = w!("FinalTools.Preview.Test");
        let desktop = CreateDesktopW(name, None, None, how, all, None).unwrap();
        SetThreadDesktop(desktop).unwrap();
    }
}

pub struct Stage {
    pub folder: PathBuf,
    pub remote: Remote,
    thread: Option<JoinHandle<()>>,
    /// What the person likes so from now on, as it was told.
    #[allow(dead_code)]
    pub liked: Arc<Mutex<Vec<(String, i64)>>>,
    /// Let go of last: there is one desktop, and one folder.
    _alone: MutexGuard<'static, ()>,
}

impl Stage {
    pub fn new() -> Stage {
        static ALONE: Mutex<()> = Mutex::new(());
        // One that failed has cleaned up as well.
        let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        aside();
        let (give, given) = channel();
        let name = format!("preview-markdown-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let led = folder.join("led");
        // For as long as the process: there are not many.
        let open = format!("--open={}", led.display()).leak();
        let liked: Arc<Mutex<Vec<_>>> = Arc::default();
        let likes = liked.clone();
        let thread = std::thread::spawn(move || {
            aside();
            let mut config = Config::new(WORKER);
            config.arguments = vec!["--read".into()];
            config.ahead = false;
            let setup = Setup {
                config,
                make: Box::new(|new| {
                    if preview_markdown::body::is_markdown(new) {
                        preview_markdown::body::make(new)
                    } else {
                        preview_text::body::make(new)
                    }
                }),
                opener: WORKER.into(),
                open,
                said: Box::new(move |said| {
                    if let Said::Like(what, how) = said {
                        likes.lock().unwrap().push((what, how));
                    }
                }),
            };
            let (windows, remote) = Windows::new(setup).unwrap();
            give.send(remote).unwrap();
            windows.run().unwrap();
        });
        Stage {
            folder,
            remote: given.recv().unwrap(),
            thread: Some(thread),
            liked,
            _alone: alone,
        }
    }

    pub fn file(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.folder.join(name.replace('/', "\\"));
        std::fs::write(&path, content).unwrap();
        path
    }

    /// What was opened, a line each.
    #[allow(dead_code)]
    pub fn led(&self) -> String {
        std::fs::read_to_string(self.folder.join("led")).unwrap_or_default()
    }

    /// As when Space is pressed on it.
    pub fn choose(&self, path: &Path) {
        let name = path.file_name().unwrap();
        self.remote.tell(Order::Show {
            subject: Subject {
                what: What::File,
                path: Some(path.into()),
                name: name.into(),
                title: name.to_string_lossy().into_owned(),
                size: None,
                modified: None,
                id: Vec::new(),
            },
            total: 1,
            window: 0,
            spot: None,
            pressed: Some(tick()),
        });
    }

    /// The same, until all of it is there.
    #[track_caller]
    pub fn show(&self, path: &Path) -> Shown {
        self.choose(path);
        let name = path.file_name().unwrap().to_string_lossy();
        until(&name, || {
            Shown::find().is_some_and(|shown| {
                let says = shown.says();
                says.starts_with(&*name) && says.contains('%') && !says.contains("正在")
            })
        });
        let shown = Shown::find().unwrap();
        // From the first one on, so that no test has to wait for that where it measures, and what is around it is no news.
        shown.focus();
        shown
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        self.remote.end();
        let ended = self.thread.take().unwrap().join();
        let _ = std::fs::remove_dir_all(&self.folder);
        if !std::thread::panicking() {
            ended.unwrap();
        }
    }
}

#[derive(Clone, Copy)]
pub struct Shown {
    pub window: HWND,
    pub content: HWND,
}

fn title(window: HWND) -> String {
    let mut text = [0; 1_024];
    // SAFETY: no more is written than there is room for.
    let length = unsafe { GetWindowTextW(window, &mut text) };
    String::from_utf16_lossy(&text[..length as usize])
}

/// What is seen of a window, red first.
pub struct Look {
    pub size: (usize, usize),
    pub dots: Vec<[u8; 3]>,
}

impl Shown {
    pub fn find() -> Option<Shown> {
        let mut at = None;
        // SAFETY: only asks, and writes the one number.
        unsafe {
            while let Ok(window) = FindWindowExW(None, at, w!("FinalTools.Preview"), PCWSTR::null())
            {
                let mut process = 0;
                GetWindowThreadProcessId(window, Some(&mut process));
                if process == std::process::id() {
                    let name = w!("FinalTools.Preview.Content");
                    let content = FindWindowExW(Some(window), None, name, PCWSTR::null()).ok()?;
                    return Some(Shown { window, content });
                }
                at = Some(window);
            }
        }
        None
    }

    pub fn says(&self) -> String {
        title(self.content)
    }

    #[track_caller]
    pub fn becomes(&self, words: &str) -> Duration {
        until(&format!("{words} in {}", self.says()), || {
            self.says().contains(words)
        })
    }

    /// The names of the buttons that are seen.
    pub fn buttons(&self) -> Vec<(HWND, String)> {
        let (mut at, mut all) = (None, Vec::new());
        // SAFETY: only asks.
        unsafe {
            while let Ok(button) =
                FindWindowExW(Some(self.window), at, w!("Button"), PCWSTR::null())
            {
                if GetWindowLongW(button, GWL_STYLE) as u32 & WS_VISIBLE.0 != 0 {
                    all.push((button, title(button)));
                }
                at = Some(button);
            }
        }
        all
    }

    /// Without the mouse, and without the focus.
    #[track_caller]
    pub fn press(&self, name: &str) {
        let all = self.buttons();
        let button = all.iter().find(|(_, title)| title.starts_with(name));
        let (button, _) = button.unwrap_or_else(|| panic!("no {name}: {all:?}"));
        let what = WPARAM((BN_CLICKED as usize) << 16);
        let id = LPARAM(button.0 as isize);
        // SAFETY: as Windows says that a button was pressed.
        unsafe { SendMessageW(self.window, WM_COMMAND, Some(what), Some(id)) };
        nap(60);
    }

    pub fn wheel(&self, message: u32, notches: i16, ctrl: bool) {
        let mut at = POINT { x: 200, y: 200 };
        // SAFETY: the window is this process's, and the message says where the mouse is on the screen.
        unsafe {
            let _ = ClientToScreen(self.content, &mut at);
            let turned = usize::from((notches * 120) as u16) << 16 | if ctrl { 8 } else { 0 };
            let at = LPARAM((at.y << 16 | at.x & 0xFFFF) as isize);
            SendMessageW(self.content, message, Some(WPARAM(turned)), Some(at));
        }
        nap(30);
    }

    /// The content gets the focus. On this desktop it is nobody else's. The first time on a thread Windows waits two seconds
    /// there for what people write with, which is not on this desktop.
    pub fn focus(&self) {
        // SAFETY: only what is given and taken by the threads of this process.
        unsafe {
            let (own, theirs) = (
                GetCurrentThreadId(),
                GetWindowThreadProcessId(self.content, None),
            );
            let mut how = GUITHREADINFO {
                cbSize: size_of::<GUITHREADINFO>() as u32,
                ..GUITHREADINFO::default()
            };
            if GetGUIThreadInfo(theirs, &mut how).is_ok() && how.hwndFocus == self.content {
                return;
            }
            let _ = AttachThreadInput(own, theirs, true);
            // Whoever uses the computer may hold Ctrl right now. Nobody would tell this desktop that they let go of it.
            let _ = SetKeyboardState(&[0; 256]);
            let _ = SetFocus(Some(self.content));
            let _ = AttachThreadInput(own, theirs, false);
        }
    }

    /// As if it was pressed while the content has the focus.
    pub fn key(&self, key: VIRTUAL_KEY) {
        self.focus();
        let key = WPARAM(key.0.into());
        // SAFETY: the window is this process's.
        unsafe { PostMessageW(Some(self.content), WM_KEYDOWN, key, LPARAM(1)) }.unwrap();
        nap(60);
    }

    /// Has whatever changed be drawn now.
    pub fn drawn(&self) {
        // SAFETY: the window is this process's.
        unsafe {
            SendMessageW(self.content, WM_NULL, None, None);
            let _ = RedrawWindow(Some(self.content), None, None, RDW_UPDATENOW);
            SendMessageW(self.content, WM_NULL, None, None);
        }
    }

    /// The window gets this large, in dots of the screen.
    pub fn resize(&self, w: i32, h: i32) {
        let how = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: the window is this process's.
        unsafe { SetWindowPos(self.window, None, 0, 0, w, h, how) }.unwrap();
        nap(60);
    }

    /// How long the thread that draws was at work so far. What else the computer does meanwhile is not in that.
    pub fn worked(&self) -> Duration {
        let mut times = [FILETIME::default(); 4];
        // SAFETY: only asks, and the handle is closed.
        unsafe {
            let id = GetWindowThreadProcessId(self.content, None);
            let thread = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, id).unwrap();
            let [made, ended, system, own] = &mut times;
            let _ = GetThreadTimes(thread, made, ended, system, own);
            let _ = CloseHandle(thread);
        }
        time_of(times[2]) + time_of(times[3])
    }

    /// The same as [`Shown::worked`] to the point, in millions of what the processor counts by.
    pub fn cycles(&self) -> f64 {
        let mut count = 0;
        // SAFETY: only asks, and the handle is closed.
        unsafe {
            let id = GetWindowThreadProcessId(self.content, None);
            let thread = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, id).unwrap();
            let _ = QueryThreadCycleTime(thread, &mut count);
            let _ = CloseHandle(thread);
        }
        count as f64 / 1e6
    }

    pub fn look(&self, of: HWND) -> Look {
        // SAFETY: what is made is let go of, and no more is written than there is room for.
        unsafe {
            let mut inside = RECT::default();
            GetClientRect(of, &mut inside).unwrap();
            let (w, h) = (inside.right, inside.bottom);
            let mut dots = vec![[0_u8; 4]; (w * h) as usize];
            let screen = GetDC(None);
            let to = CreateCompatibleDC(Some(screen));
            let picture = CreateCompatibleBitmap(screen, w, h);
            let before = SelectObject(to, picture.into());
            // With what is drawn by other means than of old.
            assert!(PrintWindow(of, to, PRINT_WINDOW_FLAGS(1 | 2)).as_bool());
            SelectObject(to, before);
            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..BITMAPINFOHEADER::default()
                },
                ..BITMAPINFO::default()
            };
            let into = Some(dots.as_mut_ptr().cast());
            GetDIBits(to, picture, 0, h as u32, into, &mut info, DIB_RGB_COLORS);
            let _ = DeleteObject(picture.into());
            let _ = DeleteDC(to);
            ReleaseDC(None, screen);
            Look {
                size: (w as usize, h as usize),
                dots: dots.iter().map(|[b, g, r, _]| [*r, *g, *b]).collect(),
            }
        }
    }

    /// For somebody to look at, in the folder that `PREVIEW_PICTURES` names, if it names one.
    pub fn keep(&self, name: &str) {
        // An empty name would be the folder of the source.
        let folder = std::env::var_os("PREVIEW_PICTURES").filter(|name| !name.is_empty());
        let Some(folder) = folder else {
            return;
        };
        let look = self.look(self.window);
        let mut file = format!("P6 {} {} 255\n", look.size.0, look.size.1).into_bytes();
        file.extend(look.dots.iter().flatten());
        std::fs::write(Path::new(&folder).join(format!("{name}.ppm")), file).unwrap();
    }
}

/// What a process has for itself in the memory, in bytes.
fn private(process: HANDLE) -> usize {
    let mut how = PROCESS_MEMORY_COUNTERS_EX2::default();
    // SAFETY: the structure says how long it is.
    unsafe {
        let size = size_of_val(&how) as u32;
        let _ = GetProcessMemoryInfo(process, (&raw mut how).cast(), size);
    }
    how.PrivateWorkingSetSize.max(how.PrivateUsage)
}

/// Those that read for this one, and are there now.
fn readers() -> Vec<u32> {
    let mut all = Vec::new();
    // SAFETY: the structure says how long it is, and the snapshot is closed.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap();
        let mut one = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..PROCESSENTRY32W::default()
        };
        let mut next = Process32FirstW(snapshot, &mut one);
        while next.is_ok() {
            if one.th32ParentProcessID == std::process::id() {
                all.push(one.th32ProcessID);
            }
            next = Process32NextW(snapshot, &mut one);
        }
        let _ = CloseHandle(snapshot);
    }
    all
}

/// What this process and those that read for it have, in MB.
pub fn memory() -> (usize, usize) {
    // SAFETY: only asks, and the handles are closed.
    unsafe {
        let own = private(GetCurrentProcess());
        let others = readers().into_iter().filter_map(|id| {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
            let has = private(process);
            let _ = CloseHandle(process);
            Some(has)
        });
        (own >> 20, others.sum::<usize>() >> 20)
    }
}

fn time_of(time: FILETIME) -> Duration {
    let all = u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    Duration::from_nanos(all * 100)
}

/// How long each of those that read for this one was at work, as long as it is there.
pub fn busy() -> HashMap<u32, Duration> {
    let mut all = HashMap::new();
    for id in readers() {
        // SAFETY: only asks, and the handle is closed.
        unsafe {
            let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) else {
                continue;
            };
            let mut times = [FILETIME::default(); 4];
            let [made, ended, system, own] = &mut times;
            let _ = GetProcessTimes(process, made, ended, system, own);
            let _ = CloseHandle(process);
            all.insert(id, time_of(*system) + time_of(*own));
        }
    }
    all
}
