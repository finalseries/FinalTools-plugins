//! The windows on a thread of the test's, and what of them can be seen from outside.
#![allow(dead_code)]

pub mod hands;
pub mod reader;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use preview_window::body::{Area, Body, Words};
use preview_window::desk::{Rules, Subject, What};
use preview_window::{tick, Order, Painter, Remote, Said, Setup, Style, Windows};
use safe_read::{Config, Content};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWM_CLOAKED_APP};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetGuiResources, GR_GDIOBJECTS, GR_USEROBJECTS,
};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WORKER: &str = env!("CARGO_BIN_EXE_preview-window-test-worker");

pub const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

pub fn nap(n: u64) {
    std::thread::sleep(ms(n));
}

pub fn until(what: &str, limit: Duration, done: impl Fn() -> bool) {
    let by = Instant::now() + limit;
    while !done() {
        assert!(Instant::now() < by, "{what}");
        nap(5);
    }
}

/// Shows the words of a file. Those that start with `size:` are a picture of that size.
struct Shown(Words, Option<(u32, u32)>);

impl Shown {
    fn of(content: &Content) -> Shown {
        let last = content.parts.last();
        let line = last.map(|p| String::from_utf8_lossy(p).into_owned());
        let line = line.unwrap_or_default();
        let size = line.strip_prefix("size:").and_then(|s| s.split_once('x'));
        let size = size.and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
        Shown(Words::new(vec![(Style::Plain, line)]), size)
    }
}

impl Body for Shown {
    fn natural(&self) -> Option<(u32, u32)> {
        self.1
    }

    fn draw(&self, to: &Painter, area: Area) {
        if let Some((w, h)) = self.1 {
            let by = (area.w / w as f32).min(area.h / h as f32).min(1.0);
            let (w, h) = (w as f32 * by, h as f32 * by);
            let at = Area {
                x: area.x + (area.w - w) / 2.0,
                y: area.y + (area.h - h) / 2.0,
                w,
                h,
            };
            to.fill(at, to.look.on);
        }
        self.0.draw(to, area);
    }

    fn says(&self) -> String {
        self.0.says()
    }

    fn more(&mut self, content: &Content) {
        *self = Shown::of(content);
    }
}

pub struct Stage {
    folder: PathBuf,
    remote: Remote,
    said: Receiver<Said>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// The window the selection is in.
    pub source: isize,
}

/// Whether it is there for Windows, but its own program has nobody see it yet.
fn is_cloaked(window: HWND) -> bool {
    let mut how = 0_u32;
    // SAFETY: only asks, and writes the one number.
    let asked = unsafe {
        let to = (&raw mut how).cast();
        DwmGetWindowAttribute(window, DWMWA_CLOAKED, to, size_of::<u32>() as u32)
    };
    asked.is_ok() && how & DWM_CLOAKED_APP != 0
}

impl Stage {
    pub fn new() -> Stage {
        // SAFETY: once is enough, and more do nothing.
        let _ =
            unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let named = |n| format!("preview-window-{}-{n}", std::process::id());
        let mut folders = (0..).map(|n| std::env::temp_dir().join(named(n)));
        let made = |f: &PathBuf| match std::fs::create_dir(f) {
            Ok(()) => true,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
            Err(e) => panic!("{}: {e}", f.display()),
        };
        let folder = folders.find(made).unwrap();
        let (say, said) = channel();
        let (give, given) = channel();
        let thread = std::thread::spawn(move || {
            let mut config = Config::new(WORKER);
            config.arguments = vec!["--read".into()];
            config.ahead = false;
            let setup = Setup {
                config,
                make: Box::new(|new| Box::new(Shown::of(new.content))),
                opener: WORKER.into(),
                open: "--open",
                said: Box::new(move |s| {
                    let _ = say.send(s);
                }),
            };
            let (windows, remote) = Windows::new(setup).unwrap();
            give.send(remote).unwrap();
            windows.run().unwrap();
        });
        Stage {
            folder,
            remote: given.recv().unwrap(),
            said,
            thread: Some(thread),
            source: 0,
        }
    }

    pub fn at(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    pub fn file(&self, name: &str, line: &str) -> PathBuf {
        let path = self.at(name);
        std::fs::write(&path, line).unwrap();
        path
    }

    pub fn set(&self, rules: Rules) {
        self.remote.tell(Order::Rules(rules));
    }

    pub fn order(&self, order: Order) {
        self.remote.tell(order);
    }

    fn tell(&self, path: &Path, total: u32, pressed: Option<u32>) {
        self.remote.tell(Order::Show {
            subject: Subject {
                what: if path.is_dir() {
                    What::Folder
                } else {
                    What::File
                },
                path: Some(path.into()),
                name: path.file_name().map_or_else(OsString::new, Into::into),
                title: name(path),
                size: None,
                modified: None,
                id: Vec::new(),
            },
            total,
            window: self.source,
            spot: None,
            pressed,
        });
    }

    /// As when Space is pressed on it.
    pub fn show(&self, path: &Path, total: u32) {
        self.tell(path, total, Some(tick()));
    }

    /// As when Space is pressed on one of Windows' own, which File Explorer calls so.
    pub fn show_own(&self, id: &str, title: &str) {
        self.remote.tell(Order::Show {
            subject: Subject {
                what: What::Other,
                path: None,
                name: id.into(),
                title: title.into(),
                size: None,
                modified: None,
                id: id.encode_utf16().collect(),
            },
            total: 1,
            window: self.source,
            spot: None,
            pressed: Some(tick()),
        });
    }

    /// As when it is selected while a preview is open.
    pub fn follow(&self, path: &Path, total: u32) {
        self.tell(path, total, None);
    }

    /// As when Space is pressed once more.
    pub fn close(&self) {
        let before = self.windows().len();
        let began = Instant::now();
        self.gone();
        until("it closes", ms(1_000), || self.windows().len() < before);
        assert!(began.elapsed() <= ms(200), "{:?}", began.elapsed());
    }

    /// Nothing is to follow the selection any more.
    pub fn gone(&self) {
        self.remote.tell(Order::Close);
    }

    /// The window that hears for the others.
    pub fn hub(&self) -> HWND {
        let mut at = None;
        loop {
            // SAFETY: only asks, and writes the one number.
            unsafe {
                let name = w!("FinalTools.Preview.Hub");
                let found = FindWindowExW(None, at, name, PCWSTR::null()).unwrap();
                let mut process = 0;
                GetWindowThreadProcessId(found, Some(&mut process));
                if process == std::process::id() {
                    return found;
                }
                at = Some(found);
            }
        }
    }

    /// All there are of this process's.
    pub fn windows(&self) -> Vec<HWND> {
        let mut all = Vec::new();
        let mut at = None;
        // SAFETY: only asks.
        while let Ok(found) =
            unsafe { FindWindowExW(None, at, w!("FinalTools.Preview"), PCWSTR::null()) }
        {
            let mut process = 0;
            // SAFETY: only asks, and writes the one number.
            let seen = unsafe {
                GetWindowThreadProcessId(found, Some(&mut process));
                IsWindowVisible(found).as_bool() && !is_cloaked(found)
            };
            if process == std::process::id() && seen {
                all.push(found);
            }
            at = Some(found);
        }
        all.sort_by_key(|w| w.0 as isize);
        all
    }

    /// The only one, as soon as it is there.
    pub fn one(&self) -> HWND {
        until("a window", ms(3_000), || !self.windows().is_empty());
        let all = self.windows();
        assert_eq!(all.len(), 1);
        all[0]
    }

    pub fn sees(&self, window: HWND, words: &[&str], limit: Duration) {
        let by = Instant::now() + limit;
        loop {
            let says = says(window);
            if words.iter().all(|w| says.contains(w)) {
                return;
            }
            assert!(Instant::now() < by, "{words:?} in {says:?}");
            nap(5);
        }
    }

    /// Those that are seen, where they are.
    pub fn buttons(&self, window: HWND) -> Vec<(RECT, String)> {
        children(window, w!("Button"))
            .into_iter()
            // SAFETY: only asks.
            .filter(|b| unsafe { IsWindowVisible(*b) }.as_bool() || small(window))
            .map(|b| (rect(b), title(b)))
            .collect()
    }

    pub fn button(&self, window: HWND, name: &str) -> HWND {
        let all = children(window, w!("Button"));
        let found = all.iter().find(|b| title(**b).starts_with(name));
        *found.unwrap_or_else(|| panic!("{name} in {:?}", self.buttons(window)))
    }

    /// Without the mouse, and without the focus.
    pub fn press(&self, window: HWND, name: &str) {
        click(window, self.button(window, name));
    }

    /// If the window and the button are there still.
    pub fn try_press(&self, window: HWND, name: &str) {
        let all = children(window, w!("Button"));
        if let Some(button) = all.into_iter().find(|b| title(*b).starts_with(name)) {
            click(window, button);
        }
    }

    pub fn heard(&self, limit: Duration) -> Option<Said> {
        self.said.recv_timeout(limit).ok()
    }

    /// How many processes there are that read.
    pub fn readers(&self) -> usize {
        let mut count = 0;
        // SAFETY: the structure says how long it is, and the snapshot is closed.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap();
            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..PROCESSENTRY32W::default()
            };
            let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
            while more {
                let end = entry.szExeFile.iter().position(|c| *c == 0).unwrap();
                let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
                let mine = entry.th32ParentProcessID == std::process::id();
                count += usize::from(mine && name == "preview-window-test-worker.exe");
                more = Process32NextW(snapshot, &mut entry).is_ok();
            }
            let _ = CloseHandle(snapshot);
        }
        count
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

fn click(window: HWND, button: HWND) {
    let id = LPARAM(button.0 as isize);
    let what = WPARAM((BN_CLICKED as usize) << 16);
    // SAFETY: as Windows says that a button was pressed.
    unsafe { SendMessageW(window, WM_COMMAND, Some(what), Some(id)) };
}

pub fn front() -> HWND {
    // SAFETY: only asks.
    unsafe { GetForegroundWindow() }
}

/// How much of GDI and how many windows and the like this process has.
pub fn used() -> (u32, u32) {
    // SAFETY: only asks.
    unsafe {
        let this = GetCurrentProcess();
        (
            GetGuiResources(this, GR_GDIOBJECTS),
            GetGuiResources(this, GR_USEROBJECTS),
        )
    }
}

fn small(window: HWND) -> bool {
    // SAFETY: only asks.
    unsafe { IsIconic(window) }.as_bool()
}

pub fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

pub fn children(window: HWND, class: PCWSTR) -> Vec<HWND> {
    let mut all = Vec::new();
    // SAFETY: only asks.
    while let Ok(found) =
        unsafe { FindWindowExW(Some(window), all.last().copied(), class, PCWSTR::null()) }
    {
        all.push(found);
    }
    all
}

pub fn title(window: HWND) -> String {
    let mut text = [0; 2_048];
    // SAFETY: no more is written than there is room for.
    let length = unsafe { GetWindowTextW(window, &mut text) };
    String::from_utf16_lossy(&text[..length as usize])
}

/// What a screen reader has of the content.
pub fn says(window: HWND) -> String {
    let content = children(window, w!("FinalTools.Preview.Content"));
    content.first().map(|c| title(*c)).unwrap_or_default()
}

pub fn rect(window: HWND) -> RECT {
    let mut at = RECT::default();
    // SAFETY: only asks.
    let _ = unsafe { GetWindowRect(window, &mut at) };
    at
}

/// Where the inside of a window is on the screen.
pub fn inside(window: HWND) -> RECT {
    let (mut at, mut corner) = (RECT::default(), POINT::default());
    // SAFETY: only asks.
    unsafe {
        GetClientRect(window, &mut at).unwrap();
        ClientToScreen(window, &mut corner).unwrap();
    }
    RECT {
        left: corner.x,
        top: corner.y,
        right: corner.x + at.right,
        bottom: corner.y + at.bottom,
    }
}

/// What is on the screen there in a window: from its upper edge, or from its lower one if `y` is less than 0.
pub fn dot(window: HWND, x: i32, y: i32) -> u32 {
    let at = inside(window);
    let y = if y < 0 { at.bottom + y } else { at.top + y };
    // SAFETY: only asks, and lets go of what it asks.
    unsafe {
        let screen = GetDC(None);
        let is = GetPixel(screen, at.left + x, y).0;
        ReleaseDC(None, screen);
        is
    }
}

pub const COMPUTER: &str = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";
pub const BIN: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";

const COLOURS: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");

/// Whether programs are light.
pub fn colours() -> bool {
    let (mut light, mut size) = (1_u32, 4);
    // SAFETY: writes the one number.
    let _ = unsafe {
        let to = Some((&raw mut light).cast());
        let name = w!("AppsUseLightTheme");
        RegGetValueW(
            HKEY_CURRENT_USER,
            COLOURS,
            name,
            RRF_RT_REG_DWORD,
            None,
            to,
            Some(&mut size),
        )
    };
    light != 0
}

pub fn set_colours(light: bool) {
    let to = u32::from(light);
    // SAFETY: the number and the names outlive the calls.
    unsafe {
        let from = Some((&raw const to).cast());
        let name = w!("AppsUseLightTheme");
        RegSetKeyValueW(HKEY_CURRENT_USER, COLOURS, name, REG_DWORD.0, from, 4)
            .ok()
            .unwrap();
        let what = LPARAM(w!("ImmersiveColorSet").as_ptr() as isize);
        let how = SMTO_ABORTIFHUNG;
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            what,
            how,
            200,
            None,
        );
    }
}

fn monitor() -> MONITORINFO {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..MONITORINFO::default()
    };
    // SAFETY: the structure says how long it is.
    unsafe {
        let at = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
        GetMonitorInfoW(at, &mut info).unwrap();
    }
    info
}

pub fn screen() -> RECT {
    monitor().rcMonitor
}

pub fn work() -> RECT {
    monitor().rcWork
}

pub fn units(n: i32) -> i32 {
    // SAFETY: only asks.
    n * unsafe { GetDpiForSystem() } as i32 / 96
}

/// The window as it looks on the screen, in a file of the folder that `PREVIEW_PICTURES` names, if it names one.
pub fn picture(window: HWND, name: &str) {
    let Some(folder) = std::env::var_os("PREVIEW_PICTURES") else {
        return;
    };
    let at = rect(window);
    let (w, h) = (at.right - at.left, at.bottom - at.top);
    let mut dots = vec![0_u8; (w * h * 4) as usize];
    let head = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        biHeight: -h,
        biPlanes: 1,
        biBitCount: 32,
        ..BITMAPINFOHEADER::default()
    };
    // SAFETY: the dots are as many as the head says, and what is made is let go of.
    unsafe {
        let screen = GetDC(None);
        let to = CreateCompatibleDC(Some(screen));
        let picture = CreateCompatibleBitmap(screen, w, h);
        let before = SelectObject(to, picture.into());
        let _ = BitBlt(to, 0, 0, w, h, Some(screen), at.left, at.top, SRCCOPY);
        SelectObject(to, before);
        let mut info = BITMAPINFO {
            bmiHeader: head,
            ..BITMAPINFO::default()
        };
        let into = Some(dots.as_mut_ptr().cast());
        GetDIBits(to, picture, 0, h as u32, into, &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(picture.into());
        let _ = DeleteDC(to);
        ReleaseDC(None, screen);
    }
    let mut file = b"BM".to_vec();
    file.extend((54 + dots.len() as u32).to_le_bytes());
    file.extend([0, 0, 0, 0, 54, 0, 0, 0, 40, 0, 0, 0]);
    file.extend(w.to_le_bytes());
    file.extend((-h).to_le_bytes());
    file.extend([1, 0, 32, 0]);
    file.extend([0; 24]);
    file.extend(dots);
    std::fs::write(Path::new(&folder).join(format!("{name}.bmp")), file).unwrap();
}
