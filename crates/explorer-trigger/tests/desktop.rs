//! With the real File Explorer, worked by keys and clicks as a person would. These take the keyboard, the mouse and the screen
//! for some minutes, so they run only when asked for, one after another, on a computer nobody uses meanwhile:
//!
//! ```sh
//! cargo test -p explorer-trigger --test desktop -- --ignored --test-threads 1 --nocapture
//! ```
//!
//! They work only windows they opened, on files they made. A key somebody presses, or another window in front, ends the test.
//! No other program that shows files on Space may run.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::Once;
use std::time::{Duration, Instant};

use explorer_trigger::{Act, Options, Trigger, What};
use windows::core::{w, Interface, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::Ime::{ImmDisableIME, ImmGetDefaultIMEWnd};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const ON: Options = Options {
    on: true,
    hold: true,
};
/// What a person waits for a preview to come or go, and to follow.
const AT_ONCE: Duration = Duration::from_millis(200);
const FOLLOWS: Duration = Duration::from_millis(300);
/// Long enough for whatever is to happen, or not to.
const WHILE: Duration = Duration::from_millis(700);

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn nap(n: u64) {
    std::thread::sleep(ms(n));
}

fn until(what: &str, limit: Duration, done: impl Fn() -> bool) {
    let by = Instant::now() + limit;
    while !done() {
        assert!(Instant::now() < by, "{what}");
        nap(5);
    }
}

/// A tab of a window, as File Explorer has it.
struct Tab {
    page: IWebBrowser2,
    window: HWND,
    tab: HWND,
    view: IShellView,
    list: IFolderView2,
}

fn tabs() -> Vec<Tab> {
    let with_list = |(page, window, tab, view): (_, _, _, IShellView)| {
        let list = view.cast().ok()?;
        Some(Tab {
            page,
            window,
            tab,
            view,
            list,
        })
    };
    seats().into_iter().filter_map(with_list).collect()
}

/// Every tab, also one that shows no list of files: what goes from place to place in it, its window, itself, and its view.
fn seats() -> Vec<(IWebBrowser2, HWND, HWND, IShellView)> {
    let of = |windows: &IShellWindows, n: i32| -> windows::core::Result<_> {
        // SAFETY: on the thread that made them.
        unsafe {
            let page: IWebBrowser2 = windows.Item(&VARIANT::from(n))?.cast()?;
            let window = HWND(page.HWND()?.0 as _);
            let services: IServiceProvider = page.cast()?;
            let browser: IShellBrowser = services.QueryService(&SID_STopLevelBrowser)?;
            let view = browser.QueryActiveShellView()?;
            let mut tab = view.GetWindow()?;
            loop {
                match GetAncestor(tab, GA_PARENT) {
                    // It was closed meanwhile.
                    parent if parent.is_invalid() => return Err(E_FAIL.into()),
                    parent if parent == window => break,
                    parent => tab = parent,
                }
            }
            Ok((page, window, tab, view))
        }
    };
    // SAFETY: as above.
    unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).unwrap();
        let count = windows.Count().unwrap_or(0);
        (0..count).filter_map(|n| of(&windows, n).ok()).collect()
    }
}

impl Tab {
    /// Whether it shows this folder.
    fn is_of(&self, folder: &Path) -> bool {
        // SAFETY: as in `tabs`. The name is freed once it is read.
        let shown = unsafe {
            let of = |list: &IFolderView2| -> windows::core::Result<String> {
                let item: IShellItem = list.GetFolder()?;
                let name = item.GetDisplayName(SIGDN_FILESYSPATH)?;
                let path = name.to_string();
                CoTaskMemFree(Some(name.0.cast()));
                Ok(path?)
            };
            of(&self.list)
        };
        shown.is_ok_and(|shown| {
            Path::new(&shown.to_lowercase()) == Path::new(&folder.to_string_lossy().to_lowercase())
        })
    }

    /// Selects the one of this number and nothing else, and has the focus in the list.
    fn select(&self, n: i32) {
        self.try_select(n).unwrap();
        nap(250);
    }

    fn try_select(&self, n: i32) -> windows::core::Result<()> {
        let how = [
            SVSI_SELECT,
            SVSI_FOCUSED,
            SVSI_DESELECTOTHERS,
            SVSI_ENSUREVISIBLE,
        ];
        let how = how.into_iter().fold(0, |all, one| all | one.0);
        // SAFETY: as in `tabs`.
        unsafe {
            self.list.SelectItem(n, how as u32)?;
            self.view.UIActivate(SVUIA_ACTIVATE_FOCUS.0 as u32)
        }
    }

    fn add(&self, n: i32) {
        // SAFETY: as in `tabs`.
        unsafe { self.list.SelectItem(n, SVSI_SELECT.0 as u32).unwrap() };
    }

    fn nothing(&self) {
        // SAFETY: as in `tabs`.
        unsafe { self.list.SelectItem(-1, SVSI_DESELECTOTHERS.0 as u32) }.unwrap();
    }

    fn selected(&self) -> i32 {
        // SAFETY: as in `tabs`.
        unsafe { self.list.ItemCount(SVGIO_SELECTION).unwrap_or(0) }
    }

    fn first(&self) -> i32 {
        // SAFETY: as in `tabs`.
        unsafe { self.list.GetSelectedItem(0).unwrap_or(-1) }
    }

    fn items(&self) -> i32 {
        // SAFETY: as in `tabs`.
        unsafe { self.list.ItemCount(SVGIO_ALLVIEW).unwrap_or(0) }
    }
}

fn front() -> HWND {
    // SAFETY: only asks.
    unsafe { GetForegroundWindow() }
}

/// Windows lets only the program the last input was for do this, and one that sent input itself counts as that.
fn to_front(window: HWND) {
    let nothing = INPUT {
        r#type: INPUT_MOUSE,
        ..INPUT::default()
    };
    // SAFETY: a mouse that neither moves nor clicks; the window is one a test opened.
    unsafe {
        SendInput(&[nothing], size_of::<INPUT>() as i32);
        let _ = SetForegroundWindow(window);
    }
}

fn seen_tab(window: HWND) -> HWND {
    // SAFETY: only asks.
    let seen = unsafe { FindWindowExW(Some(window), None, w!("ShellTabWindowClass"), None) };
    seen.unwrap()
}

fn process(window: HWND) -> u32 {
    let mut process = 0;
    // SAFETY: writes the one number.
    unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    process
}

fn class(window: HWND) -> String {
    let mut name = [0; 64];
    // SAFETY: no more is written than there is room for.
    let length = unsafe { GetClassNameW(window, &mut name) };
    String::from_utf16_lossy(&name[..length as usize])
}

fn focused_class() -> String {
    let mut state = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..GUITHREADINFO::default()
    };
    // SAFETY: the structure says its size.
    let _ = unsafe { GetGUIThreadInfo(GetWindowThreadProcessId(front(), None), &mut state) };
    class(state.hwndFocus)
}

/// What has the focus while it is in a list of files.
const LIST: &str = "DirectUIHWND";

/// Whether the focus is where text is written.
fn is_field() -> bool {
    // SAFETY: on the thread that made it.
    let kind = unsafe {
        let automation: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_ALL).unwrap();
        let focused = automation.GetFocusedElement();
        focused.and_then(|f| f.CurrentControlType())
    };
    kind.is_ok_and(|kind| kind == UIA_EditControlTypeId)
}

/// In the window that has the focus, which is one a test opened.
fn input_method_off() {
    const WM_IME_CONTROL: u32 = 0x0283;
    const IMC_SETOPENSTATUS: usize = 6;
    let mut state = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..GUITHREADINFO::default()
    };
    // SAFETY: the structure says its size, and the message has only numbers in it.
    unsafe {
        let _ = GetGUIThreadInfo(GetWindowThreadProcessId(front(), None), &mut state);
        let to = ImmGetDefaultIMEWnd(state.hwndFocus);
        let what = WPARAM(IMC_SETOPENSTATUS);
        SendMessageTimeoutW(
            to,
            WM_IME_CONTROL,
            what,
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            500,
            None,
        );
    }
    nap(50);
}

/// A key came from a keyboard, not from here.
static SOMEBODY: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn look(code: i32, what: WPARAM, key: LPARAM) -> LRESULT {
    // SAFETY: Windows hands over such a structure with every key.
    let flags = unsafe { (*(key.0 as *const KBDLLHOOKSTRUCT)).flags };
    if code >= 0 && !flags.contains(LLKHF_INJECTED) {
        SOMEBODY.store(true, Ordering::Relaxed);
    }
    // SAFETY: as it came.
    unsafe { CallNextHookEx(None, code, what, key) }
}

fn look_out() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::thread::spawn(|| {
            // SAFETY: called on this thread, which has messages for as long as the tests run.
            unsafe {
                SetWindowsHookExW(WH_KEYBOARD_LL, Some(look), None, 0).unwrap();
                let mut message = MSG::default();
                while GetMessageW(&mut message, None, 0, 0).as_bool() {}
            }
        });
    });
}

/// Files, windows of File Explorer that show them, and what the trigger says.
struct Desk {
    folder: PathBuf,
    trigger: Option<Trigger>,
    acts: Receiver<Act>,
    mine: Vec<HWND>,
}

impl Desk {
    fn new() -> Desk {
        look_out();
        // SAFETY: once for each test's thread, which ends with the test.
        unsafe {
            // Or the pointer would not go where Windows says that things are.
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        // Never one of the same name again: File Explorer remembers how the last one was sorted.
        static FOLDERS: AtomicU32 = AtomicU32::new(0);
        let folder = std::iter::repeat_with(|| FOLDERS.fetch_add(1, Ordering::Relaxed))
            .map(|n| std::env::temp_dir().join(format!("trigger-desk-{}-{n}", std::process::id())))
            .find(|f| match std::fs::create_dir(f) {
                Ok(()) => true,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
                Err(e) => panic!("{}: {e}", f.display()),
            })
            .unwrap();
        let file = |name: &str| std::fs::write(folder.join(name), name).unwrap();
        for name in ["a", "a/sub", "b", "c", "d", "bare"] {
            std::fs::create_dir(folder.join(name)).unwrap();
        }
        for name in ["alpha.txt", "b one.txt", "b two.md", "c.png", "d.zip"] {
            file(&format!("a/{name}"));
        }
        for name in [
            "a/sub/inner.txt",
            "b/b1.txt",
            "b/b2.txt",
            "c/c1.txt",
            "d/d1.txt",
        ] {
            file(name);
        }
        let (act, acts) = channel();
        let trigger = Trigger::start(ON, move |a| {
            let _ = act.send(a);
        });
        let desk = Desk {
            folder,
            trigger: Some(trigger.unwrap()),
            acts,
            mine: Vec::new(),
        };
        assert_eq!(desk.acts.recv_timeout(ms(2_000)), Ok(Act::Works(true)));
        desk
    }

    fn open(&mut self, name: &str) -> Tab {
        let before: Vec<_> = tabs().iter().map(|t| t.window).collect();
        let folder = self.folder.join(name);
        let path = HSTRING::from(folder.as_path());
        // SAFETY: strings that outlive the call.
        unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                w!("explorer.exe"),
                &path,
                None,
                SW_SHOWNORMAL,
            )
        };
        // Somebody else may open one too.
        let new = |t: &Tab| !before.contains(&t.window) && t.is_of(&folder);
        until("a window opens", ms(10_000), || tabs().iter().any(new));
        let tab = tabs().into_iter().find(new).unwrap();
        self.mine.push(tab.window);
        to_front(tab.window);
        until("it is in front", ms(3_000), || front() == tab.window);
        nap(900);
        // It may be another view by now.
        let tab = self.tab(tab.window);
        self.quiet();
        tab
    }

    /// Another tab in this window, of this folder. Not by the field for it: there some computers open a menu by themselves,
    /// which takes the keys.
    fn add_tab(&self, window: HWND, name: &str) -> Tab {
        let before = seen_tab(window);
        self.keys(&[VK_CONTROL, VK_T]);
        let folder = self.folder.join(name);
        let new = || {
            let tab = seen_tab(window);
            let mut all = seats().into_iter();
            all.find(|s| s.1 == window && s.2 == tab && tab != before)
        };
        until("a new tab", ms(5_000), || new().is_some());
        // It goes to its first place yet.
        nap(1_000);
        let to = VARIANT::from(windows::core::BSTR::from(folder.to_str().unwrap()));
        let no = VARIANT::default();
        let no = Some(&raw const no);
        // SAFETY: as in `tabs`.
        unsafe { new().unwrap().0.Navigate2(&to, no, no, no, no).unwrap() };
        let is_there = || {
            let tab = seen_tab(window);
            tabs().iter().any(|t| t.tab == tab && t.is_of(&folder))
        };
        until("it shows the folder", ms(5_000), is_there);
        nap(900);
        self.tab(window)
    }

    /// Until the field has the focus. Some computers open a menu there by themselves, over and over, and a Space in that
    /// pastes whatever whoever sits here has copied.
    fn in_field(&self) {
        let by = Instant::now() + ms(5_000);
        while !is_field() {
            assert!(Instant::now() < by, "no field has the focus");
            if focused_class() != LIST {
                self.press(VK_ESCAPE);
            }
            nap(40);
        }
    }

    /// Writes in a field of the window, takes it back, and goes back to the list.
    fn write_in_field(&self, tab: &Tab, text: &str) {
        self.in_field();
        input_method_off();
        for unit in text.encode_utf16() {
            self.in_field();
            self.unit(unit);
        }
        for _ in text.encode_utf16() {
            self.in_field();
            self.press(VK_BACK);
        }
        let by = Instant::now() + ms(5_000);
        while focused_class() != LIST {
            assert!(Instant::now() < by, "the list has the focus again");
            if is_field() {
                // Not while the menu is open; then once more.
                let _ = tab.try_select(1);
            } else {
                self.press(VK_ESCAPE);
            }
            nap(100);
        }
    }

    /// The tab that is seen.
    fn tab(&self, window: HWND) -> Tab {
        let seen = seen_tab(window);
        let mut all = tabs().into_iter();
        all.find(|t| t.window == window && t.tab == seen).unwrap()
    }

    /// With `alpha.txt` shown.
    fn showing(&mut self) -> Tab {
        let tab = self.open("a");
        tab.select(1);
        self.press(VK_SPACE);
        self.shows("alpha.txt", 1, AT_ONCE);
        tab
    }

    /// With Win: the shell needs a moment before it is let go.
    fn shell(&self, keys: &[VIRTUAL_KEY]) {
        self.guard();
        for key in keys {
            send(*key, false);
            nap(30);
        }
        for key in keys.iter().rev() {
            send(*key, true);
            nap(30);
        }
        assert!(let_go(), "a key stays down");
    }

    /// Only into a window of this test's.
    fn guard(&self) {
        assert!(
            !SOMEBODY.load(Ordering::Relaxed),
            "somebody uses the keyboard"
        );
        let front = front();
        // Or one that belongs to it. Not any of the same process: that may have windows of whoever sits here.
        // SAFETY: only asks.
        let owner = unsafe { GetAncestor(front, GA_ROOTOWNER) };
        let mine = self.mine.contains(&front) || self.mine.contains(&owner);
        assert!(mine, "another window is in front: {}", class(front));
    }

    fn press(&self, key: VIRTUAL_KEY) {
        self.keys(&[key]);
    }

    /// Down in this order, and up the other way round.
    fn keys(&self, keys: &[VIRTUAL_KEY]) {
        self.guard();
        for key in keys {
            send(*key, false);
        }
        for key in keys.iter().rev() {
            send(*key, true);
        }
    }

    /// Letters, digits and spaces as the keys they are on, with the input method off that whoever sits here may have.
    fn type_keys(&self, text: &str) {
        self.guard();
        input_method_off();
        for unit in text.encode_utf16() {
            // SAFETY: only asks. The low byte is the key, the high one what is held down with it.
            let key = unsafe { VkKeyScanW(unit) };
            assert_eq!(key & !0xFF, 0, "a key alone");
            self.press(VIRTUAL_KEY(key as u16));
            nap(25);
        }
    }

    /// Text as it is, for a field: the trigger does not hear of it, as no key is on its way. But a space is the key.
    fn write(&self, text: &str) {
        self.guard();
        input_method_off();
        for unit in text.encode_utf16() {
            self.unit(unit);
            nap(25);
        }
    }

    fn unit(&self, unit: u16) {
        self.guard();
        if unit == 0x20 {
            self.press(VK_SPACE);
            return;
        }
        for up in [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP] {
            input(KEYBDINPUT {
                wScan: unit,
                dwFlags: KEYEVENTF_UNICODE | up,
                ..KEYBDINPUT::default()
            });
        }
    }

    fn next(&self, limit: Duration) -> Option<(Act, Duration)> {
        let since = Instant::now();
        match self.acts.recv_timeout(limit + ms(1_500)) {
            Ok(act) => Some((act, since.elapsed())),
            Err(RecvTimeoutError::Timeout) => None,
            Err(e) => panic!("{e}"),
        }
    }

    fn shows(&self, name: &str, total: u32, limit: Duration) {
        let Some((act, after)) = self.next(limit) else {
            let (front, focus) = (class(front()), focused_class());
            panic!("nothing for {name}: {front} is in front, {focus} has the focus");
        };
        let Act::Show(item, all, _) = &act else {
            panic!("{act:?} for {name}");
        };
        assert_eq!((item.name.to_str(), *all), (Some(name), total));
        println!("  {name} after {after:?}");
        assert!(after <= limit, "{name} after {after:?}");
    }

    fn closes(&self, limit: Duration) {
        let (act, after) = self.next(limit).expect("it closes");
        assert_eq!(act, Act::Close);
        println!("  closed after {after:?}");
        assert!(after <= limit, "closed after {after:?}");
    }

    /// Nothing is said for a while.
    fn nothing(&self, what: &str) {
        match self.acts.recv_timeout(WHILE) {
            Err(RecvTimeoutError::Timeout) => {}
            said => panic!("{what}: {said:?}"),
        }
    }

    fn quiet(&self) {
        self.nothing("nothing was done");
    }
}

/// Something to drop on, in the corner of the screen.
struct Pad(u32);

impl Pad {
    fn new() -> Pad {
        let (tell, told) = channel();
        std::thread::spawn(move || {
            // SAFETY: a window of this thread's, which has its messages until it is told to end.
            unsafe {
                let style = WS_POPUP | WS_VISIBLE | WS_BORDER;
                let over = WS_EX_TOPMOST | WS_EX_NOACTIVATE;
                let (name, none) = (w!("STATIC"), w!(""));
                CreateWindowExW(
                    over, name, none, style, 0, 0, 300, 300, None, None, None, None,
                )
                .unwrap();
                tell.send(GetCurrentThreadId()).unwrap();
                let mut message = MSG::default();
                while GetMessageW(&mut message, None, 0, 0).as_bool() {
                    DispatchMessageW(&message);
                }
            }
        });
        Pad(told.recv().unwrap())
    }
}

impl Drop for Pad {
    fn drop(&mut self) {
        // SAFETY: a thread of this test's.
        let _ = unsafe { PostThreadMessageW(self.0, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
}

/// Brings back what Win+D put away. Not with those keys: of the windows that come back one may be an administrator's, and
/// Windows gives no key from here to that, not even the one that lets go of Win.
fn toggle_desktop() {
    // SAFETY: on a thread that may call it.
    unsafe {
        let shell: IShellDispatch4 = CoCreateInstance(&Shell, None, CLSCTX_ALL).unwrap();
        shell.ToggleDesktop().unwrap();
    }
}

/// Whether Windows takes a key for one that is down.
fn is_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: only asks.
    unsafe { GetAsyncKeyState(key.0.into()) < 0 }
}

/// Nothing stays down for whoever uses the keyboard next. The shell takes Win for itself with some keys, and then the one that
/// lets go of it may get lost.
fn let_go() -> bool {
    let all = [
        VK_LWIN, VK_CONTROL, VK_MENU, VK_SHIFT, VK_SPACE, VK_D, VK_F4, VK_DOWN,
    ];
    if is_down(VK_LBUTTON) {
        mouse(MOUSEEVENTF_LEFTUP);
    }
    for _ in 0..20 {
        let down: Vec<_> = all.into_iter().filter(|k| is_down(*k)).collect();
        if down.is_empty() {
            return true;
        }
        println!("  still down: {down:?}");
        // Win alone would open the start menu.
        send(VK_NONAME, false);
        send(VK_NONAME, true);
        for key in down {
            send(key, true);
        }
        nap(50);
    }
    false
}

impl Drop for Desk {
    fn drop(&mut self) {
        let_go();
        self.trigger = None;
        // SAFETY: only asks, and closes windows this opened.
        let left = || unsafe {
            // By its class: the desktop may be among them for a while, and to close that is to shut the computer down.
            let all = self.mine.iter().filter(|w| class(**w) == "CabinetWClass");
            all.inspect(|w| {
                let _ = PostMessageW(Some(**w), WM_CLOSE, WPARAM(0), LPARAM(0));
            })
            .count()
        };
        for _ in 0..10 {
            if left() == 0 {
                break;
            }
            nap(400);
        }
        if left() > 0 {
            println!("  A WINDOW IS LEFT OPEN");
        }
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn input(key: KEYBDINPUT) {
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: key },
    };
    // SAFETY: the size is the structure's.
    unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
}

fn send(key: VIRTUAL_KEY, up: bool) {
    let far = [
        VK_LEFT, VK_UP, VK_RIGHT, VK_DOWN, VK_LWIN, VK_HOME, VK_END, VK_DELETE,
    ];
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    if far.contains(&key) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    // SAFETY: only asks.
    let code = unsafe { MapVirtualKeyW(key.0.into(), MAPVK_VK_TO_VSC) } as u16;
    input(KEYBDINPUT {
        wVk: key,
        wScan: code,
        dwFlags: flags,
        ..KEYBDINPUT::default()
    });
}

fn mouse(flags: MOUSE_EVENT_FLAGS) {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                ..MOUSEINPUT::default()
            },
        },
    };
    // SAFETY: the size is the structure's.
    unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
}

/// As a mouse moves it, step by step: for a pointer that is only put somewhere nothing is dragged.
fn point(x: i32, y: i32) {
    // SAFETY: only asks, and the size is the structure's.
    unsafe {
        let part = |at: i32, first, size| {
            let (first, size) = (GetSystemMetrics(first), GetSystemMetrics(size));
            // The middle of the point, in 65,536ths of all the screens.
            (((at - first) as i64 * 65_536 + 32_768) / i64::from(size)) as i32
        };
        let mi = MOUSEINPUT {
            dx: part(x, SM_XVIRTUALSCREEN, SM_CXVIRTUALSCREEN),
            dy: part(y, SM_YVIRTUALSCREEN, SM_CYVIRTUALSCREEN),
            dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
            ..MOUSEINPUT::default()
        };
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 { mi },
        };
        SendInput(&[input], size_of::<INPUT>() as i32);
    }
    nap(15);
}

/// The middles of the parts of a window that are of this kind and class, from left to right.
fn parts(window: HWND, kind: UIA_CONTROLTYPE_ID, class: &str) -> Vec<(i32, i32)> {
    // SAFETY: on the thread that made them.
    unsafe {
        let automation: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_ALL).unwrap();
        let root = automation.ElementFromHandle(window).unwrap();
        let of = automation
            .CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(kind.0))
            .unwrap();
        let all = root.FindAll(TreeScope_Descendants, &of).unwrap();
        let mut found = Vec::new();
        for n in 0..all.Length().unwrap() {
            let part = all.GetElement(n).unwrap();
            let name = part.CurrentClassName().unwrap_or_default();
            let at = part.CurrentBoundingRectangle().unwrap_or_default();
            if String::from_utf16_lossy(&name) == class && at.right > at.left {
                found.push(((at.left + at.right) / 2, (at.top + at.bottom) / 2));
            }
        }
        found.sort_unstable();
        found
    }
}

#[test]
#[ignore = "takes the keyboard and the screen"]
fn keys_open_follow_and_close() {
    let mut desk = Desk::new();
    let tab = desk.showing();
    desk.press(VK_SPACE);
    desk.closes(AT_ONCE);
    desk.press(VK_SPACE);
    desk.shows("alpha.txt", 1, AT_ONCE);

    desk.press(VK_DOWN);
    desk.shows("b one.txt", 1, FOLLOWS);
    for _ in 0..30 {
        send(VK_DOWN, false);
        nap(33);
    }
    send(VK_DOWN, true);
    let mut last = None;
    while let Ok(Act::Show(item, ..)) = desk.acts.recv_timeout(FOLLOWS) {
        last = Some(item);
    }
    let last = last.expect("it follows");
    assert_eq!(last.name, "d.zip");
    assert_eq!(
        last.what,
        What::File,
        "though File Explorer opens it as a folder"
    );
    let path = desk.folder.join("a").join("d.zip");
    assert_eq!(last.path, Some(path.into_os_string()));

    tab.select(1);
    desk.shows("alpha.txt", 1, FOLLOWS);
    tab.add(3);
    let (act, _) = desk.next(FOLLOWS).unwrap();
    assert_eq!(act, Act::Total(2));
    tab.nothing();
    desk.nothing("what is shown stays");
    desk.press(VK_SPACE);
    desk.closes(AT_ONCE);
    // The list selects the one with the focus for that key.
    tab.nothing();
    nap(300);
    desk.press(VK_SPACE);
    desk.nothing("nothing is selected");

    for key in [VK_ESCAPE, VK_F5, VK_F11, VK_F11] {
        tab.select(1);
        desk.press(VK_SPACE);
        desk.shows("alpha.txt", 1, AT_ONCE);
        desk.press(key);
        if key != VK_ESCAPE {
            desk.nothing("that key is File Explorer's");
            nap(500);
            desk.press(VK_ESCAPE);
        }
        desk.closes(AT_ONCE);
    }
    // Enter closes, and only File Explorer opens the folder.
    tab.select(0);
    desk.press(VK_SPACE);
    desk.shows("sub", 1, AT_ONCE);
    desk.press(VK_RETURN);
    desk.closes(AT_ONCE);
    nap(700);
    assert_eq!(desk.tab(tab.window).items(), 1);
}

#[test]
#[ignore = "takes the keyboard and the screen"]
fn a_space_that_is_held_shows_only_so_long() {
    let mut desk = Desk::new();
    let tab = desk.open("a");
    tab.select(1);
    for (held, closes) in [(450, false), (750, true)] {
        desk.guard();
        send(VK_SPACE, false);
        desk.shows("alpha.txt", 1, AT_ONCE);
        nap(held - 100);
        send(VK_SPACE, true);
        if !closes {
            desk.nothing("it was a press");
            desk.press(VK_SPACE);
        }
        desk.closes(AT_ONCE);
    }
}

#[test]
#[ignore = "takes the keyboard and the screen"]
fn renaming_and_typing_are_left_alone() {
    let mut desk = Desk::new();
    let tab = desk.showing();
    for n in 0..20 {
        for key in [VK_ESCAPE, VK_RETURN] {
            desk.press(VK_F2);
            until("a field", ms(2_000), || focused_class() == "Edit");
            nap(20 + n * 7);
            desk.press(key);
            nap(120);
        }
    }
    desk.press(VK_F2);
    until("a field", ms(2_000), || focused_class() == "Edit");
    desk.write("x y");
    desk.press(VK_ESCAPE);
    desk.nothing("a file was renamed");

    for field in [[VK_MENU, VK_D], [VK_CONTROL, VK_F]] {
        desk.keys(&field);
        nap(500);
        // Spaces alone are not looked for, which would lead away from the folder.
        desk.write_in_field(&tab, "  ");
        desk.nothing("a field in the window");
    }

    // Looking for a file by its name.
    tab.select(3);
    desk.shows("b two.md", 1, FOLLOWS);
    desk.type_keys("b one");
    // From one to the other with every letter, and to this one in the end.
    let mut last = None;
    while let Ok(act) = desk.acts.recv_timeout(ms(250)) {
        last = Some(act);
    }
    let Some(Act::Show(item, 1, _)) = last else {
        panic!("{last:?}");
    };
    assert_eq!(item.name, "b one.txt");
    desk.press(VK_SPACE);
    desk.nothing("one letter more");
    nap(700);
    desk.press(VK_SPACE);
    desk.closes(AT_ONCE);
    desk.type_keys("b");
    desk.press(VK_UP);
    nap(100);
    desk.press(VK_SPACE);
    desk.next(AT_ONCE).expect("an arrow key ends the typing");
    desk.type_keys("b");
    nap(80);
    desk.press(VK_ESCAPE);
    while let Some((act, _)) = desk.next(AT_ONCE) {
        if act == Act::Close {
            return;
        }
    }
    panic!("Esc closes at any time");
}

#[test]
#[ignore = "takes the keyboard and the screen"]
fn with_other_keys_and_the_mouse_down_nothing_happens() {
    let mut desk = Desk::new();
    let tab = desk.showing();
    for with in [VK_CONTROL, VK_SHIFT] {
        desk.press(with);
        desk.keys(&[with, VK_SPACE]);
        nap(100);
    }
    tab.select(1);
    desk.nothing("other keys were down");

    // A menu.
    desk.keys(&[VK_SHIFT, VK_F10]);
    nap(1_000);
    desk.press(VK_ESCAPE);
    desk.nothing("a menu closed");

    // A file that is dragged, and a frame around some.
    let item = parts(tab.window, UIA_ListItemControlTypeId, "UIItem");
    let (x, y) = item[item.len() / 2];
    let mut at = RECT::default();
    // SAFETY: only asks.
    unsafe { GetWindowRect(tab.window, &mut at).unwrap() };
    for (x, y) in [(x, y), (at.right - 60, at.bottom - 120)] {
        point(x, y);
        mouse(MOUSEEVENTF_LEFTDOWN);
        nap(60);
        for n in 1..12 {
            point(x - n * 4, y - n * 5);
        }
        nap(100);
        desk.press(VK_ESCAPE);
        nap(150);
        mouse(MOUSEEVENTF_LEFTUP);
        nap(200);
    }
    while let Ok(act) = desk.acts.recv_timeout(WHILE) {
        assert!(!matches!(act, Act::Close), "it was the mouse's");
    }
}

#[test]
#[ignore = "takes the keyboard and the screen"]
fn places_and_tabs_are_followed() {
    let mut desk = Desk::new();
    let tab = desk.showing();
    let go = |to: &str| {
        let to = VARIANT::from(windows::core::BSTR::from(
            desk.folder.join(to).to_str().unwrap(),
        ));
        let no = VARIANT::default();
        let no = Some(&raw const no);
        // SAFETY: as in `tabs`.
        unsafe { tab.page.Navigate2(&to, no, no, no, no).unwrap() };
    };
    go("a/sub");
    desk.closes(ms(900));
    let inner = desk.tab(tab.window);
    inner.select(0);
    desk.press(VK_SPACE);
    desk.shows("inner.txt", 1, AT_ONCE);
    // Up again: File Explorer selects the folder it comes from.
    desk.keys(&[VK_MENU, VK_UP]);
    desk.shows("sub", 1, ms(900));
    desk.press(VK_SPACE);
    desk.closes(AT_ONCE);

    // A second tab, with something selected, and a third without.
    let window = tab.window;
    let mut others = Vec::new();
    for name in ["b", "c"] {
        others.push(desk.add_tab(window, name));
    }
    others[1].nothing();
    desk.keys(&[VK_CONTROL, VK_2]);
    nap(500);
    others[0].select(0);
    desk.keys(&[VK_CONTROL, VK_1]);
    nap(500);
    let first = desk.tab(window);
    first.select(1);
    desk.press(VK_SPACE);
    desk.shows("alpha.txt", 1, AT_ONCE);
    others[0].add(1);
    desk.nothing("in a tab that is not seen");
    desk.keys(&[VK_CONTROL, VK_2]);
    desk.shows("b1.txt", 2, FOLLOWS + ms(60));
    desk.keys(&[VK_CONTROL, VK_3]);
    desk.closes(FOLLOWS + ms(60));

    // Closed, with a tab next to it that has something selected.
    desk.keys(&[VK_CONTROL, VK_2]);
    nap(500);
    desk.press(VK_SPACE);
    desk.shows("b1.txt", 2, AT_ONCE);
    desk.keys(&[VK_CONTROL, VK_W]);
    desk.closes(FOLLOWS);
    desk.quiet();

    // One that is not seen is closed: nothing. The one that is seen is dragged out: the end.
    desk.keys(&[VK_CONTROL, VK_1]);
    nap(500);
    desk.press(VK_SPACE);
    desk.shows("alpha.txt", 1, AT_ONCE);
    let heads = parts(window, UIA_TabItemControlTypeId, "ListViewItem");
    let last = *heads.last().unwrap();
    point(last.0, last.1);
    let tabs_of = || tabs().iter().filter(|t| t.window == window).count();
    let there = tabs_of();
    mouse(MOUSEEVENTF_MIDDLEDOWN);
    mouse(MOUSEEVENTF_MIDDLEUP);
    until("it is closed", ms(2_000), || tabs_of() < there);
    desk.nothing("a tab that is not seen");
    desk.add_tab(window, "c");
    desk.keys(&[VK_CONTROL, VK_1]);
    nap(500);
    while desk.acts.try_recv().is_ok() {}
    desk.press(VK_SPACE);
    desk.shows("alpha.txt", 1, AT_ONCE);
    let before: Vec<_> = tabs().iter().map(|t| t.window).collect();
    let (x, y) = parts(window, UIA_TabItemControlTypeId, "ListViewItem")[0];
    // Over a window of this test's: another one may be an administrator's, and would not hear that the button is let go.
    let pad = Pad::new();
    point(x, y);
    mouse(MOUSEEVENTF_LEFTDOWN);
    nap(300);
    for n in 1..=12 {
        point(x + n, y + n / 2);
        nap(20);
    }
    for n in 1..=40 {
        point(x + (100 - x) * n / 40, y + (100 - y) * n / 40);
        nap(12);
    }
    nap(800);
    mouse(MOUSEEVENTF_LEFTUP);
    nap(700);
    nap(800);
    drop(pad);
    for tab in tabs() {
        if !before.contains(&tab.window) && tab.is_of(&desk.folder.join("a")) {
            desk.mine.push(tab.window);
        }
    }
    assert_eq!(desk.mine.len(), 2, "it is a window of its own");
    let said: Vec<_> = desk.acts.try_iter().collect();
    assert_eq!(said, [Act::Close], "dragged out");
}

#[test]
#[ignore = "takes the keyboard and the screen"]
fn a_window_out_of_sight_takes_the_preview_along() {
    let mut desk = Desk::new();
    let tab = desk.showing();
    let window = tab.window;
    let back = |desk: &Desk| {
        // SAFETY: a window this opened.
        unsafe {
            let _ = ShowWindowAsync(window, SW_RESTORE);
        }
        to_front(window);
        until("it is in front", ms(3_000), || front() == window);
        nap(500);
        desk.nothing("it does not come back");
        tab.select(1);
        desk.press(VK_SPACE);
        desk.shows("alpha.txt", 1, AT_ONCE);
    };
    // SAFETY: a window this opened.
    let _ = unsafe { ShowWindowAsync(window, SW_MINIMIZE) };
    desk.closes(FOLLOWS);
    back(&desk);
    desk.shell(&[VK_LWIN, VK_D]);
    desk.closes(FOLLOWS);
    nap(300);
    toggle_desktop();
    nap(1_200);
    back(&desk);

    // On another desktop it is not seen either, and is there still.
    desk.shell(&[VK_LWIN, VK_CONTROL, VK_D]);
    desk.nothing("another desktop");
    let mut hidden = 0_u32;
    let to = (&raw mut hidden).cast();
    // SAFETY: writes the one number.
    unsafe { DwmGetWindowAttribute(window, DWMWA_CLOAKED, to, 4).unwrap() };
    // Only a desktop this made is closed.
    assert_ne!(hidden, 0);
    desk.mine.push(front());
    desk.shell(&[VK_LWIN, VK_CONTROL, VK_F4]);
    desk.mine.pop();
    desk.nothing("and back");
    until("it is in front", ms(3_000), || front() == window);
    desk.press(VK_DOWN);
    desk.shows("b one.txt", 1, FOLLOWS);
    // SAFETY: a window this opened.
    unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap() };
    desk.closes(FOLLOWS + ms(200));
}

#[test]
#[ignore = "takes the keyboard and the screen"]
fn only_the_window_that_was_asked_is_followed() {
    let mut desk = Desk::new();
    let first = desk.showing();
    // The same folder again.
    let second = desk.open("a");
    second.select(1);
    second.select(2);
    desk.nothing("another window");
    desk.press(VK_SPACE);
    desk.shows("b one.txt", 1, AT_ONCE);
    first.select(3);
    desk.nothing("the first one is left");
    second.select(1);
    desk.shows("alpha.txt", 1, FOLLOWS);
}

fn threads(process: u32) -> Vec<HANDLE> {
    let mut found = Vec::new();
    // SAFETY: the structure says how long it is; the handles are closed by the caller, the snapshot here.
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).unwrap();
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..THREADENTRY32::default()
        };
        let mut more = Thread32First(all, &mut entry).is_ok();
        while more {
            if entry.th32OwnerProcessID == process {
                found.extend(OpenThread(
                    THREAD_SUSPEND_RESUME | THREAD_QUERY_LIMITED_INFORMATION,
                    false,
                    entry.th32ThreadID,
                ));
            }
            more = Thread32Next(all, &mut entry).is_ok();
        }
        let _ = CloseHandle(all);
    }
    found
}

/// Threads that stand still. They go on when this is dropped, whatever became of the test.
struct Hung(Vec<(HANDLE, bool)>);

impl Hung {
    fn new(threads: Vec<HANDLE>) -> Hung {
        let mut hung = Hung(Vec::with_capacity(threads.len()));
        for thread in threads {
            // SAFETY: open until this is dropped.
            let stands = unsafe { SuspendThread(thread) } != u32::MAX;
            hung.0.push((thread, stands));
        }
        hung
    }
}

impl Drop for Hung {
    fn drop(&mut self) {
        for (thread, stands) in &self.0 {
            // SAFETY: open until here.
            unsafe {
                if *stands {
                    ResumeThread(*thread);
                }
                let _ = CloseHandle(*thread);
            }
        }
    }
}

#[test]
#[ignore = "takes the keyboard and the screen"]
fn one_that_hangs_is_given_up_and_nothing_comes_of_it_later() {
    let mut desk = Desk::new();
    let tab = desk.open("a");
    tab.select(1);
    let its = process(tab.window);
    // SAFETY: only asks.
    let shell = process(unsafe { GetShellWindow() });
    assert_ne!(its, shell, "the desktop would hang too");
    let hung = Hung::new(threads(its));
    desk.press(VK_SPACE);
    let said = desk.acts.recv_timeout(ms(3_000));
    drop(hung);
    assert_eq!(said, Err(RecvTimeoutError::Timeout));
    nap(500);
    desk.nothing("it is too late");
    until("it answers", ms(5_000), || tab.selected() == 1);
    nap(300);
    desk.press(VK_SPACE);
    desk.shows("alpha.txt", 1, AT_ONCE);
}

/// File Explorer takes its time to come to the front, and no window is there meanwhile.
#[test]
#[ignore = "takes the keyboard and the screen"]
fn a_space_waits_for_a_window_that_is_on_its_way() {
    let mut desk = Desk::new();
    let other = desk.open("b");
    let tab = desk.open("a");
    let its = process(tab.window);
    // SAFETY: only asks.
    let shell = process(unsafe { GetShellWindow() });
    assert!(
        its != shell && its != process(other.window),
        "they would hang too"
    );
    let _pad = Pad::new();
    tab.select(1);
    // It stands still for so long, and `then` is done while nothing is in front.
    let coming = |hangs: u64, then: &dyn Fn()| {
        to_front(other.window);
        until("the other one", ms(3_000), || front() == other.window);
        nap(400);
        while desk.acts.try_recv().is_ok() {}
        desk.guard();
        let hung = Hung::new(threads(its));
        let began = Instant::now();
        to_front(tab.window);
        until("nothing is in front", ms(200), || front().is_invalid());
        then();
        nap(hangs.saturating_sub(began.elapsed().as_millis() as u64));
        assert!(
            front().is_invalid(),
            "it is the time in between that counts"
        );
        drop(hung);
    };
    let space = || {
        send(VK_SPACE, false);
        nap(40);
        send(VK_SPACE, true);
    };
    let tap = |key| {
        send(key, false);
        send(key, true);
    };
    for hangs in [100, 300, 500] {
        coming(hangs, &space);
        desk.shows("alpha.txt", 1, AT_ONCE);
        desk.press(VK_SPACE);
        desk.closes(AT_ONCE);
    }

    coming(1_000, &space);
    desk.nothing("it is too late");
    for key in [VK_SHIFT, VK_CONTROL, VK_ESCAPE] {
        coming(300, &|| {
            space();
            nap(40);
            tap(key);
        });
        desk.nothing("another key came after it");
    }
    for after in [0, 40] {
        coming(300, &|| {
            point(100, 100);
            nap(40);
            send(VK_SPACE, false);
            nap(after);
            mouse(MOUSEEVENTF_MIDDLEDOWN);
            // Nobody is quicker than that.
            nap(30);
            mouse(MOUSEEVENTF_MIDDLEUP);
            send(VK_SPACE, true);
        });
        desk.nothing("a click came after it");
    }
    coming(300, &|| {
        send(VK_SHIFT, false);
        space();
        send(VK_SHIFT, true);
    });
    desk.nothing("another key was down");
    coming(300, &|| {
        tap(VK_B);
        nap(100);
        space();
    });
    desk.nothing("somebody types");

    // The focus goes back to where it was in the window, which is a field.
    to_front(tab.window);
    until("it is in front", ms(3_000), || front() == tab.window);
    desk.keys(&[VK_MENU, VK_D]);
    desk.in_field();
    coming(300, &space);
    desk.nothing("a field has the focus");
}

/// The computer is so busy that the keys are heard only long after they were typed.
#[test]
#[ignore = "takes the keyboard and the screen"]
fn a_letter_counts_however_late_it_is_heard() {
    let mut desk = Desk::new();
    let tab = desk.open("a");
    tab.select(1);
    for (first, opens) in [(VK_B, false), (VK_HOME, true)] {
        nap(1_500);
        desk.guard();
        input_method_off();
        let ears = threads(std::process::id()).into_iter();
        let (ears, others): (Vec<_>, _) = ears.partition(|t| name(*t) == "explorer-trigger");
        drop(Hung(others.into_iter().map(|t| (t, false)).collect()));
        assert_eq!(ears.len(), 1);
        let hung = Hung::new(ears);
        send(first, false);
        send(first, true);
        nap(400);
        send(VK_SPACE, false);
        send(VK_SPACE, true);
        nap(500);
        drop(hung);
        if opens {
            desk.shows("sub", 1, AT_ONCE);
        } else {
            desk.nothing("it is one letter more");
        }
    }
}

fn name(thread: HANDLE) -> String {
    // SAFETY: the handle is open, and the name is given back.
    unsafe {
        let name = GetThreadDescription(thread).unwrap();
        let text = name.to_string().unwrap();
        LocalFree(Some(HLOCAL(name.0.cast())));
        text
    }
}

#[test]
#[ignore = "takes the keyboard and the screen"]
fn the_first_is_the_first_that_is_seen_and_nothing_is_touched() {
    let mut desk = Desk::new();
    let many = desk.folder.join("many");
    std::fs::create_dir(&many).unwrap();
    for n in 0..5_000 {
        std::fs::File::create(many.join(format!("f{n:04}.txt"))).unwrap();
    }
    // SAFETY: only asks.
    let clipboard = unsafe { GetClipboardSequenceNumber() };
    let tab = desk.open("many");
    until("all are there", ms(10_000), || tab.items() == 5_000);
    tab.select(3_000);
    // SAFETY: as in `tabs`.
    let focused = || unsafe { tab.list.GetFocusedItem().unwrap() };
    let before = (focused(), tab.selected());
    desk.press(VK_SPACE);
    desk.shows("f3000.txt", 1, AT_ONCE);
    desk.press(VK_SPACE);
    desk.closes(AT_ONCE);
    assert_eq!((focused(), tab.selected()), before);
    desk.keys(&[VK_CONTROL, VK_A]);
    nap(1_000);
    desk.press(VK_SPACE);
    desk.shows("f0000.txt", 5_000, AT_ONCE);
    desk.press(VK_SPACE);
    desk.closes(AT_ONCE);

    // Sorted the other way, in groups, and on the heading of one.
    let tab = desk.open("a");
    let named = PROPERTYKEY {
        fmtid: windows::core::GUID::from_u128(0xb725f130_47ef_101a_a5f1_02608c9eebac),
        pid: 10,
    };
    let kind = PROPERTYKEY { pid: 4, ..named };
    let down = SORTCOLUMN {
        propkey: named,
        direction: SORT_DESCENDING,
    };
    // SAFETY: as in `tabs`.
    unsafe {
        tab.list.SetSortColumns(&[down]).unwrap();
        nap(300);
        tab.list.SetGroupBy(&kind, true).unwrap();
    }
    nap(700);
    tab.select(1);
    tab.add(2);
    tab.add(3);
    nap(200);
    // SAFETY: as in `tabs`.
    let first = unsafe {
        let item: IShellItem = tab.list.GetItem(1).unwrap();
        item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING)
            .unwrap()
            .to_string()
            .unwrap()
    };
    desk.press(VK_SPACE);
    desk.shows(&first, 3, AT_ONCE);
    tab.select(0);
    while desk.acts.recv_timeout(WHILE).is_ok() {}
    desk.press(VK_UP);
    nap(200);
    for key in [VK_SPACE, VK_ESCAPE] {
        desk.press(key);
    }
    desk.nothing("the heading of a group");
    // SAFETY: as in `tabs`; only asks.
    unsafe {
        let _ = tab.list.SetGroupBy(&PROPERTYKEY::default(), true);
        assert_eq!(GetClipboardSequenceNumber(), clipboard);
    }
}

#[test]
#[ignore = "takes the keyboard and the screen"]
fn what_was_selected_when_the_key_came_is_what_counts() {
    let mut desk = Desk::new();
    let tab = desk.open("a");
    tab.select(0);
    tab.nothing();
    nap(300);
    // The focus alone goes on, and the Space selects what has it.
    desk.keys(&[VK_CONTROL, VK_DOWN]);
    nap(300);
    desk.press(VK_SPACE);
    desk.nothing("nothing was selected");
    assert_eq!(
        (tab.selected(), tab.first()),
        (1, 1),
        "File Explorer had the key"
    );
    desk.press(VK_SPACE);
    desk.shows("alpha.txt", 1, AT_ONCE);
}

/// With whatever input method is on. Without one, letters are letters.
#[test]
#[ignore = "takes the keyboard and the screen, and is about an input method that writes Chinese"]
fn an_input_method_keeps_its_keys() {
    let mut desk = Desk::new();
    let tab = desk.showing();
    for _ in 0..3 {
        desk.press(VK_N);
        nap(60);
        desk.press(VK_I);
        nap(1_500);
        desk.press(VK_ESCAPE);
        nap(300);
        desk.press(VK_N);
        nap(60);
        desk.press(VK_I);
        nap(1_500);
        desk.press(VK_SPACE);
        nap(300);
    }
    desk.nothing("words are chosen");
    tab.select(1);
    nap(200);
    desk.press(VK_ESCAPE);
    desk.closes(AT_ONCE);
}

/// A thousand letters into a window of this test's, fifty a second: every one comes, in order, and as soon with the trigger
/// as without.
#[test]
#[ignore = "takes the keyboard and the screen"]
fn typing_is_not_held_up() {
    look_out();
    let trigger = Trigger::start(ON, |_| ()).unwrap();
    // SAFETY: the window is this thread's, which has its messages below. No input method makes other letters of these.
    let window = unsafe {
        let _ = ImmDisableIME(0);
        CreateWindowExW(
            WS_EX_TOPMOST,
            w!("EDIT"),
            w!(""),
            WS_POPUP | WS_VISIBLE | WS_BORDER | WINDOW_STYLE(ES_MULTILINE as u32),
            200,
            200,
            400,
            200,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    };
    to_front(window);
    until("it is in front", ms(3_000), || front() == window);
    let round = |on: bool| -> Vec<Duration> {
        trigger.set(Options { on, ..ON });
        nap(300);
        let mut times = Vec::new();
        for n in 0..500_u16 {
            let somebody = SOMEBODY.load(Ordering::Relaxed);
            assert!(!somebody, "somebody uses the keyboard");
            assert!(front() == window, "in front: {}", class(front()));
            // Letters and spaces.
            let key = match n % 7 {
                6 => VK_SPACE,
                _ => VIRTUAL_KEY(0x41 + n % 26),
            };
            let began = Instant::now();
            send(key, false);
            send(key, true);
            let mut came = false;
            while began.elapsed() < ms(20) {
                let mut message = MSG::default();
                // SAFETY: this thread's messages.
                while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                    if message.message == WM_KEYDOWN {
                        assert_eq!(message.wParam.0, usize::from(key.0));
                        assert!(!std::mem::replace(&mut came, true), "twice");
                        times.push(began.elapsed());
                    }
                    // SAFETY: to a window of this thread's.
                    unsafe { DispatchMessageW(&message) };
                }
                std::hint::spin_loop();
            }
            assert!(came, "a key is missing");
        }
        times.sort_unstable();
        times
    };
    let (mut without, mut with) = (Vec::new(), Vec::new());
    for _ in 0..2 {
        without.extend(round(false));
        with.extend(round(true));
    }
    // SAFETY: this thread's own.
    let _ = unsafe { DestroyWindow(window) };
    for times in [&mut without, &mut with] {
        times.sort_unstable();
        let at = |of: usize| times[times.len() * of / 1_000];
        println!(
            "  half {:?}, 99.9 % {:?}, most {:?}",
            at(500),
            at(999),
            times.last()
        );
    }
    let (without, with) = (without[999], with[999]);
    assert!(with <= without + ms(10), "{with:?} and {without:?}");
}

#[test]
#[ignore = "takes the keyboard and the screen"]
fn the_desktop_is_a_list_too() {
    let mut desk = Desk::new();
    let tab = desk.open("a");
    desk.shell(&[VK_LWIN, VK_D]);
    nap(900);
    let class = class(front());
    assert!(["Progman", "WorkerW"].contains(&class.as_str()), "{class}");
    desk.mine.push(front());
    desk.press(VK_HOME);
    nap(300);
    desk.press(VK_SPACE);
    let said = desk.next(AT_ONCE);
    desk.press(VK_ESCAPE);
    let closed = desk.next(AT_ONCE);
    toggle_desktop();
    desk.mine.pop();
    nap(900);
    let _ = tab;
    // What the person has there is nobody's business.
    let (Some((Act::Show(_, 1, _), after)), Some((Act::Close, _))) = (said, closed) else {
        panic!("it does not open and close");
    };
    println!("  after {after:?}");
    assert!(after <= AT_ONCE);
}
