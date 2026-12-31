//! The icon in the taskbar and the keys as a person has them (09): with a real mouse and a real keyboard, with a taskbar
//! that goes away and comes back, and as an administrator. The computer is taken for all of that, so only in a virtual
//! machine that can be set back:
//!
//!   set SM_RESTORABLE=1
//!   taskbar.exe --ignored --test-threads=1 --nocapture
#![cfg(all(windows, feature = "trial"))]

mod asks;
mod listener;
mod person;
mod sample;

use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use asks::{confirm, exe, is_asked, t};
use ft_plugin_run::Run;
use person::unseen::*;
use person::{find_unseen, only_where_it_can_be_set_back, pause, until, windows, Person, Place};
use person::{process_of, window_process, LONG};
use sample::{of_windows, Made};
use system_monitor::words::{self, Word};
use windows::core::{w, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::*;
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{Shell_NotifyIconGetRect, NOTIFYICONIDENTIFIER};
use windows::Win32::UI::WindowsAndMessaging::*;

const TWO: Duration = Duration::from_secs(2);
const TEN: Duration = Duration::from_secs(10);

fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// The sample processes, which are this program too.
#[test]
#[ignore = "only for the tests to start"]
fn sample() {
    sample::does();
}

fn opened(place: &Place, stays: bool) -> Person {
    only_where_it_can_be_set_back();
    let mut run = place.launch_with(exe(), Some(stays));
    run.tell(|h| h.open(None));
    Person::at(run)
}

// --- the person's hands ---

fn sends(all: &[INPUT]) {
    // SAFETY: the structures are of the length said.
    let sent = unsafe { SendInput(all, size_of::<INPUT>() as i32) };
    assert_eq!(sent as usize, all.len());
}

fn stroke(key: VIRTUAL_KEY, is_up: bool) -> INPUT {
    // SAFETY: a call by value.
    let scan = unsafe { MapVirtualKeyW(key.0.into(), MAPVK_VK_TO_VSC) } as u16;
    let far = [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_APPS, VK_LWIN].contains(&key);
    let mut how = KEYBD_EVENT_FLAGS(0);
    if is_up {
        how |= KEYEVENTF_KEYUP;
    }
    if far {
        how |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                wScan: scan,
                dwFlags: how,
                ..Default::default()
            },
        },
    }
}

/// All down in that order, and up again.
fn strikes(keys: &[VIRTUAL_KEY]) {
    let down = keys.iter().map(|k| stroke(*k, false));
    let up = keys.iter().rev().map(|k| stroke(*k, true));
    sends(&down.chain(up).collect::<Vec<_>>());
    pause(120);
}

/// Keys that are down until this is dropped, however that comes.
struct Held(Vec<VIRTUAL_KEY>);

impl Held {
    fn new(keys: &[VIRTUAL_KEY]) -> Held {
        let held = Held(keys.to_vec());
        sends(&keys.iter().map(|k| stroke(*k, false)).collect::<Vec<_>>());
        held
    }

    /// As a keyboard says it of the last one, over and over.
    fn again(&self) {
        sends(&[stroke(*self.0.last().unwrap(), false)]);
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let up: Vec<_> = self.0.iter().map(|k| stroke(*k, true)).collect();
        // SAFETY: the structures are of the length said. A test that is about to fail is not to end in the middle of that.
        let sent = unsafe { SendInput(&up, size_of::<INPUT>() as i32) };
        assert!(sent as usize == up.len() || std::thread::panicking());
    }
}

const COMBINATION: [VIRTUAL_KEY; 4] = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_F11];

/// Text as it comes from no key at all.
fn writes(text: &str) {
    for unit in text.encode_utf16() {
        let of = |flags| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wScan: unit,
                    dwFlags: KEYEVENTF_UNICODE | flags,
                    ..Default::default()
                },
            },
        };
        sends(&[of(KEYBD_EVENT_FLAGS(0)), of(KEYEVENTF_KEYUP)]);
        pause(10);
    }
}

fn clicks(at: POINT, with_right: bool) {
    let (down, up) = match with_right {
        true => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        false => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
    };
    // SAFETY: a call by value.
    unsafe { SetCursorPos(at.x, at.y).unwrap() };
    pause(60);
    let of = |flags| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    sends(&[of(down), of(up)]);
}

fn middle(of: RECT) -> POINT {
    POINT {
        x: (of.left + of.right) / 2,
        y: (of.top + of.bottom) / 2,
    }
}

fn front() -> HWND {
    // SAFETY: a call without arguments.
    unsafe { GetForegroundWindow() }
}

/// Another program, as far as Windows is concerned: a window that notes the letters it gets, and the key of
/// [`COMBINATION`].
struct Other {
    window: HWND,
    got: Arc<Mutex<String>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

thread_local! {
    static GOT: std::cell::RefCell<Option<Arc<Mutex<String>>>> = const { std::cell::RefCell::new(None) };
}

unsafe extern "system" fn notes(at: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let got = match message {
        WM_CHAR => Some(char::from_u32(w.0 as u32).unwrap_or('?').to_string()),
        WM_KEYDOWN | WM_SYSKEYDOWN if w.0 == usize::from(VK_F11.0) => Some("[F11]".to_owned()),
        _ => None,
    };
    if let Some(got) = got {
        GOT.with(|g| g.borrow().as_ref().unwrap().lock().unwrap().push_str(&got));
    }
    if message == WM_DESTROY {
        // SAFETY: a call by value.
        unsafe { PostQuitMessage(0) };
    }
    // SAFETY: what came is given on.
    unsafe { DefWindowProcW(at, message, w, l) }
}

impl Other {
    fn new() -> Other {
        let got = Arc::<Mutex<String>>::default();
        let (to, made) = channel();
        let own = got.clone();
        let thread = std::thread::spawn(move || {
            GOT.set(Some(own));
            // SAFETY: the class and the texts outlive the calls; the window is this thread's as long as that runs.
            unsafe {
                let instance = GetModuleHandleW(None).unwrap().into();
                let class = WNDCLASSW {
                    lpfnWndProc: Some(notes),
                    hInstance: instance,
                    lpszClassName: w!("SystemMonitorOther"),
                    ..Default::default()
                };
                RegisterClassW(&class);
                let window = CreateWindowExW(
                    WS_EX_TOPMOST,
                    w!("SystemMonitorOther"),
                    w!("another program"),
                    WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                    0,
                    0,
                    240,
                    160,
                    None,
                    None,
                    Some(instance),
                    None,
                );
                to.send(window.unwrap().0 as usize).unwrap();
                let mut message = MSG::default();
                while GetMessageW(&mut message, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        });
        let window = HWND(made.recv().unwrap() as *mut _);
        Other {
            window,
            got,
            thread: Some(thread),
        }
    }

    /// The person is there now, by a click into it.
    fn comes_first(&self) {
        until("the other window", LONG, || {
            clicks(POINT { x: 120, y: 110 }, false);
            pause(150);
            (front() == self.window).then_some(())
        });
    }
}

impl Drop for Other {
    fn drop(&mut self) {
        // SAFETY: a message without pointers.
        let _ = unsafe { PostMessageW(Some(self.window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        let _ = self.thread.take().map(std::thread::JoinHandle::join);
    }
}

// --- the taskbar ---

fn taskbar() -> Option<HWND> {
    // SAFETY: the text is written here.
    unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.ok()
}

/// Where Windows says that the icon is. None when there is none.
fn icon(resident: u32) -> Option<RECT> {
    let of = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: find_unseen(resident)?,
        uID: 1,
        ..Default::default()
    };
    // SAFETY: the structure is of the length said.
    unsafe { Shell_NotifyIconGetRect(&of) }.ok()
}

fn has_icon(resident: u32, is: bool, limit: Duration) {
    until(&format!("icon: {is}"), limit, || {
        (icon(resident).is_some() == is).then_some(())
    });
}

/// What a screen reader has of the taskbar.
struct Reads(IUIAutomation);

impl Reads {
    fn new() -> Reads {
        // SAFETY: calls by value.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            Reads(CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).unwrap())
        }
    }

    fn below(&self, window: HWND) -> Vec<IUIAutomationElement> {
        // SAFETY: a window that is gone gives an error.
        unsafe {
            let all = || {
                let root = self.0.ElementFromHandle(window)?;
                let any = self.0.CreateTrueCondition()?;
                let all = root.FindAll(TreeScope_Descendants, &any)?;
                (0..all.Length()?).map(|n| all.GetElement(n)).collect()
            };
            let all: windows::core::Result<Vec<_>> = all();
            all.unwrap_or_default()
        }
    }

    fn name(of: &IUIAutomationElement) -> String {
        // SAFETY: as above.
        unsafe { of.CurrentName() }.map_or_else(|_| String::new(), |n| String::from_utf16_lossy(&n))
    }

    /// The icons of this program, in the taskbar and among those that are hidden. These are shown for it.
    fn icons(&self) -> Vec<(String, RECT)> {
        let bar = taskbar().expect("a taskbar");
        let far = w!("TopLevelWindowForOverflowXamlIsland");
        // SAFETY: the texts are written here.
        let hidden = || unsafe {
            let window = FindWindowW(far, None).ok()?;
            IsWindowVisible(window).as_bool().then_some(window)
        };
        if hidden().is_none() {
            let shows = |e: &IUIAutomationElement| {
                // SAFETY: as above.
                let id = unsafe { e.CurrentAutomationId() }.unwrap_or_default();
                let is = id == "SystemTrayIcon" && {
                    let name = Self::name(e);
                    name.contains("hidden icons") || name.contains("隐藏的图标")
                };
                is.then(|| unsafe { e.CurrentBoundingRectangle() }.ok())
                    .flatten()
            };
            if let Some(at) = self.below(bar).iter().find_map(shows) {
                clicks(middle(at), false);
                pause(700);
            }
        }
        let mut all: Vec<_> = self.below(bar).iter().filter_map(Self::own).collect();
        if let Some(window) = hidden() {
            all.extend(self.below(window).iter().filter_map(Self::own));
        }
        all
    }

    /// If it is an icon of this program.
    fn own(e: &IUIAutomationElement) -> Option<(String, RECT)> {
        let name = Self::name(e);
        // SAFETY: a call without arguments.
        let rect = unsafe { e.CurrentBoundingRectangle() }.ok()?;
        let is_own = Self::is_icon(e) && name.contains(&*words::NAME.text());
        is_own.then_some((name, rect))
    }

    /// Of any program. The button of a window has another number.
    fn is_icon(e: &IUIAutomationElement) -> bool {
        // SAFETY: a call without arguments.
        unsafe { e.CurrentAutomationId() }.is_ok_and(|id| id == "NotifyItemIcon")
    }

    fn focused(&self) -> Option<IUIAutomationElement> {
        // SAFETY: a call without arguments.
        unsafe { self.0.GetFocusedElement() }.ok()
    }

    /// With nothing but the keyboard: to the taskbar, among those that are hidden if it is there, and along them.
    fn goes_to_icon(&self) {
        let bar = taskbar().expect("a taskbar");
        let is_shown = self.below(bar).iter().any(|e| Self::own(e).is_some());
        println!("on the taskbar itself: {is_shown}");
        // What is open of the hidden ones has the keyboard otherwise.
        strikes(&[VK_ESCAPE]);
        pause(500);
        strikes(&[VK_LWIN, VK_B]);
        let mut last = String::new();
        let mut along = [VK_RIGHT, VK_LEFT, VK_DOWN, VK_LEFT, VK_UP];
        until("the keyboard to come to the icon", LONG, || {
            pause(200);
            let at = self.focused()?;
            let name = Self::name(&at);
            if Self::own(&at).is_some() {
                return Some(());
            }
            println!("at {name:?}");
            let is_way = name.contains("hidden icons") || name.contains("隐藏的图标");
            if name == last {
                // It goes no further.
                along.rotate_left(1);
            }
            strikes(&[if is_way && !is_shown {
                VK_RETURN
            } else {
                along[0]
            }]);
            last = name;
            None
        });
    }

    /// Closed with Escape, and the keyboard is at the icon again.
    fn is_at_icon(&self) {
        until("the icon to have the keyboard", LONG, || {
            let at = self.focused()?;
            println!("at {:?}", Self::name(&at));
            pause(200);
            Self::own(&at).map(drop)
        });
    }

    fn icon(&self, says: Word) -> RECT {
        until(&t(says), LONG, || {
            let all = self.icons();
            let is = all.len() == 1 && all[0].0.contains(&t(says));
            is.then(|| all[0].1)
        })
    }

    fn menu(&self) -> (HWND, Vec<String>) {
        until("the menu", LONG, || {
            // SAFETY: the text is written here.
            let menu = unsafe { FindWindowW(w!("#32768"), None) }.ok()?;
            let all: Vec<_> = self.below(menu).iter().map(Self::name).collect();
            (all.len() == 3).then_some((menu, all))
        })
    }
}

fn is_gone(window: HWND) {
    until("it to go", LONG, || {
        // SAFETY: a call by value.
        (!unsafe { IsWindow(Some(window)) }.as_bool()).then_some(())
    });
}

/// SM-REQ-905, 906, 909 to 913: one icon, what it says, and all three ways of its menu, with the mouse and the keyboard.
#[test]
#[ignore = "only in a virtual machine"]
fn the_icon_is_there_and_leads_to_the_window() {
    let reads = Reads::new();
    let place = Place::new("icon");
    place.unwish("behind");
    let mut person = opened(&place, false);
    let resident = person.resident;
    assert!(icon(resident).is_none());
    person.presses(&t(words::SETTINGS));
    for _ in 0..2 {
        person.presses(&t(words::BACKGROUND));
        assert!(answers(person.run()));
        has_icon(resident, true, TWO);
        person.presses(&t(words::BACKGROUND));
        assert!(!answers(person.run()));
        has_icon(resident, false, TWO);
    }
    person.presses(&t(words::BACKGROUND));
    assert!(answers(person.run()));
    has_icon(resident, true, TWO);
    reads.icon(words::TRAY_OPEN);
    // SAFETY: a window that is there, by value.
    unsafe {
        let _ = ShowWindow(person.window, SW_MINIMIZE);
        pause(800);
        assert!(IsWindowVisible(person.window).as_bool() && IsIconic(person.window).as_bool());
    }

    let mut run = person.leaves();
    is_in_the_background(resident);
    let at = reads.icon(words::TRAY_BACKGROUND);
    // With the mouse.
    let began = Instant::now();
    clicks(middle(at), false);
    let person = came_first(run, began);
    run = person.leaves();
    clicks(middle(reads.icon(words::TRAY_BACKGROUND)), true);
    let (menu, all) = reads.menu();
    let three = [words::MENU_OPEN, words::MENU_BACKGROUND, words::MENU_END];
    assert_eq!(all, three.map(t));
    strikes(&[VK_ESCAPE]);
    is_gone(menu);
    // With the keyboard: closed, that is at the icon again, and from there it all goes on.
    reads.goes_to_icon();
    strikes(&[VK_APPS]);
    let (menu, _) = reads.menu();
    strikes(&[VK_ESCAPE]);
    is_gone(menu);
    reads.is_at_icon();
    strikes(&[VK_APPS]);
    let (menu, _) = reads.menu();
    strikes(&[VK_DOWN]);
    strikes(&[VK_DOWN]);
    let began = Instant::now();
    strikes(&[VK_RETURN]);
    is_gone(menu);
    let person = came_first(run, began);
    person.waits_for(&t(words::BACKGROUND_WHAT), LONG);
    // Also from the icon itself.
    run = person.leaves();
    reads.goes_to_icon();
    let began = Instant::now();
    strikes(&[VK_RETURN]);
    let person = came_first(run, began);
    // And all of it ends.
    clicks(middle(reads.icon(words::TRAY_OPEN)), true);
    let (menu, _) = reads.menu();
    strikes(&[VK_UP]);
    strikes(&[VK_RETURN]);
    is_gone(menu);
    is_gone_in(resident, seconds(5));
    is_gone_in(person.pid, seconds(1));
    assert!(reads.icons().is_empty());
}

/// What is on the screen there, 0xRRGGBB, and how wide it is. With `SM_SHOTS` it is kept as a picture in that folder.
fn shot(of: RECT, called: &str) -> (Vec<u32>, usize) {
    let (wide, high) = (of.right - of.left, of.bottom - of.top);
    let head = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: wide,
        biHeight: -high,
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    let mut all = vec![0_u32; (wide * high) as usize];
    // SAFETY: there is room for as many pixels as the size says; all that is made is deleted.
    unsafe {
        let screen = GetDC(None);
        let (surface, picture) = (
            CreateCompatibleDC(Some(screen)),
            CreateCompatibleBitmap(screen, wide, high),
        );
        let before = SelectObject(surface, picture.into());
        let from = Some(screen);
        BitBlt(surface, 0, 0, wide, high, from, of.left, of.top, SRCCOPY).unwrap();
        SelectObject(surface, before);
        let mut info = BITMAPINFO {
            bmiHeader: head,
            ..Default::default()
        };
        let to = Some(all.as_mut_ptr().cast());
        GetDIBits(
            surface,
            picture,
            0,
            high as u32,
            to,
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteObject(picture.into());
        let _ = DeleteDC(surface);
        ReleaseDC(None, screen);
    }
    all.iter_mut().for_each(|pixel| *pixel &= 0xff_ffff);
    if let Some(folder) = std::env::var_os("SM_SHOTS") {
        let mut file = b"BM".to_vec();
        for n in [
            54 + all.len() as u32 * 4,
            0,
            54,
            40,
            wide as u32,
            -high as u32,
        ] {
            file.extend(n.to_le_bytes());
        }
        file.extend([1, 0, 32, 0]);
        file.extend([0; 24]);
        file.extend(all.iter().flat_map(|pixel| pixel.to_le_bytes()));
        let _ = std::fs::write(std::path::Path::new(&folder).join(called), file);
    }
    (all, wide as usize)
}

/// Windows light or dark, as its settings have it.
const THEME: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const LIGHT: [&str; 2] = ["SystemUsesLightTheme", "AppsUseLightTheme"];

fn reg(args: &[&str]) -> Option<String> {
    let done = std::process::Command::new("reg.exe").args(args).output();
    let done = done.ok()?;
    let is_done = done.status.success();
    is_done.then(|| String::from_utf8_lossy(&done.stdout).into_owned())
}

/// What there is of each. Outside there is none when it cannot be read.
fn themes() -> Option<[Option<bool>; 2]> {
    let all = reg(&["query", THEME])?;
    Some(LIGHT.map(|name| {
        let all = all.lines().map(|line| line.split_whitespace());
        // Windows takes the names for the same whatever the size of their letters.
        let mut own = all.filter(|line| {
            let first = line.clone().next();
            first.is_some_and(|first| first.eq_ignore_ascii_case(name))
        });
        Some(own.next()?.last()? == "0x1")
    }))
}

fn has_theme(light: bool) {
    assert!(has_themes([Some(light); 2]));
}

/// Each as it is said to be, and none where there was none. Whether all of them are.
fn has_themes(all: [Option<bool>; 2]) -> bool {
    let mut is_done = true;
    for (name, light) in LIGHT.into_iter().zip(all) {
        let Some(light) = light else {
            let _ = reg(&["delete", THEME, "/v", name, "/f"]);
            continue;
        };
        let to = if light { "1" } else { "0" };
        let args = ["add", THEME, "/v", name, "/t", "REG_DWORD", "/d", to, "/f"];
        is_done &= reg(&args).is_some();
    }
    // SAFETY: the text outlives the call, which waits for nobody for long.
    unsafe {
        let of = LPARAM(w!("ImmersiveColorSet").as_ptr() as isize);
        let how = SMTO_ABORTIFHUNG;
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            of,
            how,
            1000,
            None,
        );
    }
    is_done && themes() == Some(all)
}

/// The colours of Windows as they were, which they are again when this is dropped.
struct Colours {
    light: [Option<bool>; 2],
    has_contrast: bool,
}

impl Colours {
    /// Nothing is changed when they cannot be read: that is not that there are none.
    fn now() -> Colours {
        Colours {
            light: themes().expect("the colours can be read"),
            has_contrast: is_contrast(),
        }
    }
}

impl Drop for Colours {
    fn drop(&mut self) {
        // The test may be breaking down already, and the rest is to be put back all the same.
        let mut is_done = true;
        if asks_contrast().is_none_or(|is| is != self.has_contrast) {
            is_done = sets_contrast(self.has_contrast).is_some();
            // Windows goes to a theme of its own first.
            pause(8000);
        }
        is_done &= has_themes(self.light);
        if !is_done {
            println!("the colours are not all as they were");
            assert!(std::thread::panicking());
        }
    }
}

fn is_contrast() -> bool {
    asks_contrast().unwrap()
}

fn has_contrast(on: bool) {
    sets_contrast(on).unwrap();
}

fn asks_contrast() -> Option<bool> {
    let mut how = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let to = Some((&raw mut how).cast());
    // SAFETY: the structure says its length and outlives the call.
    unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, how.cbSize, to, Default::default()) }
        .ok()?;
    Some(how.dwFlags.contains(HCF_HIGHCONTRASTON))
}

fn sets_contrast(on: bool) -> Option<()> {
    let mut how = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let to = Some((&raw mut how).cast());
    // SAFETY: the structure says its length and outlives the calls.
    unsafe {
        let size = how.cbSize;
        SystemParametersInfoW(SPI_GETHIGHCONTRAST, size, to, Default::default()).ok()?;
        how.dwFlags.0 &= !HCF_HIGHCONTRASTON.0;
        if on {
            how.dwFlags |= HCF_HIGHCONTRASTON;
        }
        let to = Some((&raw mut how).cast());
        SystemParametersInfoW(SPI_SETHIGHCONTRAST, size, to, SPIF_SENDCHANGE).ok()
    }
}

/// SM-REQ-914: light, dark and with a contrast theme, the icon and the menu are there to be seen within two seconds.
#[test]
#[ignore = "only in a virtual machine"]
fn the_icon_and_the_menu_have_the_colours_of_windows() {
    only_where_it_can_be_set_back();
    let reads = Reads::new();
    let place = Place::new("colours");
    let person = opened(&place, true);
    let resident = person.resident;
    has_icon(resident, true, TWO);
    let mut run = person.leaves();
    is_in_the_background(resident);
    let before = Colours::now();
    if before.has_contrast {
        // Light and dark are only to be seen without it.
        has_contrast(false);
        pause(8000);
    }
    // How bright it is, from 0 to 255.
    let bright = |c: &u32| ((c >> 16 & 255) * 3 + (c >> 8 & 255) * 6 + (c & 255)) / 10;
    // `changes` is what is done to the colours, and all is as it should be two seconds after it. Where the icon is does not
    // change by that, but Windows puts the hidden icons away when it leaves a contrast theme: they are shown again first.
    // None where the theme says whether it is dark: what matters is that it can be told from what is behind it.
    let looks = |name: &str, is_dark: Option<bool>, changes: &dyn Fn()| {
        let at = reads.icon(words::TRAY_BACKGROUND);
        changes();
        let began = Instant::now();
        until("the icon to be seen", TWO, || {
            let (all, _) = shot(at, &format!("icon-{name}.bmp"));
            // What is behind it is what most of it is.
            let mut each: Vec<_> = all.iter().map(bright).collect();
            each.sort_unstable();
            let behind = each[each.len() / 2];
            let far = |c: &&u32| c.abs_diff(behind) > 120;
            let is_right = is_dark.is_none_or(|is| (behind < 128) == is);
            (is_right && each.iter().filter(far).count() >= 8).then_some(())
        });
        println!("{name}: the icon after {:?}", began.elapsed());
        // The menu has its colours from when it opens. Opened when the two seconds are over, it has the new ones.
        std::thread::sleep(TWO.saturating_sub(began.elapsed()));
        clicks(middle(at), true);
        let (menu, _) = reads.menu();
        // It comes up slowly.
        pause(500);
        let mut of = RECT::default();
        // SAFETY: a window that is there, and room for where it is.
        unsafe { GetWindowRect(menu, &mut of) }.unwrap();
        let (all, wide) = shot(of, &format!("menu-{name}.bmp"));
        let row = &all[all.len() / 2 / wide * wide..][..wide];
        let behind = bright(&row[wide - 12]);
        let is_right = is_dark.is_none_or(|is| (behind < 128) == is);
        assert!(is_right, "{name}: {behind}");
        let seen = all.iter().filter(|c| bright(c).abs_diff(behind) > 120);
        assert!(seen.count() > 100);
        strikes(&[VK_ESCAPE]);
        is_gone(menu);
    };
    looks("dark", Some(true), &|| has_theme(false));
    looks("light", Some(false), &|| has_theme(true));
    looks("dark-again", Some(true), &|| has_theme(false));
    // Windows takes some seconds to change to it and back, with a picture of its own over all of it.
    has_contrast(true);
    pause(8000);
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        looks("contrast", None, &|| {});
    }));
    strikes(&[VK_ESCAPE]);
    has_contrast(false);
    pause(8000);
    // It goes back to a theme of Windows' own.
    looks("after-contrast", Some(true), &|| has_theme(false));
    drop(before);
    done.unwrap();
    quits(&mut run, resident);
}

/// It is in front within a second, and can be used.
fn came_first(run: Run, began: Instant) -> Person {
    let resident = run.pid();
    let window = until("the window", LONG, || windows(resident).first().copied());
    let end = Instant::now() + TWO;
    while front() != window {
        let at = front();
        assert!(
            Instant::now() < end,
            "in front is one of {}",
            process_of(at)
        );
        pause(5);
    }
    let took = began.elapsed();
    let person = Person::at(run);
    let ready = began.elapsed();
    println!("in front after {took:?}, to be used after {ready:?}");
    assert_eq!(person.window, window);
    assert!(ready < seconds(1), "{ready:?}");
    person
}

/// Another Explorer takes the place of the one there is.
fn explorer_is_another() {
    only_where_it_can_be_set_back();
    let _again = ExplorerAgain;
    explorer_ends();
    explorer_comes_back();
}

fn explorer_ends() {
    // With another number than 1, which is how whoever does not want it back has it end.
    kills(process_of(taskbar().expect("a taskbar")));
    until("the taskbar to go", LONG, || {
        taskbar().is_none().then_some(())
    });
}

/// Windows starts it again by itself when it ended badly.
fn explorer_comes_back() {
    until("a taskbar", seconds(30), || {
        let bar = taskbar()?;
        // SAFETY: a call by value.
        unsafe { IsWindowVisible(bar) }.as_bool().then_some(())
    });
}

/// Has Explorer there again when it goes, however the test ends.
struct ExplorerAgain;

impl Drop for ExplorerAgain {
    fn drop(&mut self) {
        if taskbar().is_none() {
            let _ = std::process::Command::new("explorer.exe").spawn();
        }
    }
}

/// SM-EDGE-901.
#[test]
#[ignore = "only in a virtual machine"]
fn a_new_taskbar_has_one_icon() {
    let reads = Reads::new();
    let place = Place::new("explorer");
    let person = opened(&place, true);
    let resident = person.resident;
    has_icon(resident, true, TWO);
    let mut run = Some(person.leaves());
    is_in_the_background(resident);
    for n in 0..5 {
        explorer_is_another();
        let began = Instant::now();
        has_icon(resident, true, TEN);
        println!("{n}: the icon is back after {:?}", began.elapsed());
        pause(1500);
        assert_eq!(reads.icons().len(), 1);
        // The other times with a window.
        if n == 2 {
            presses_icon(resident);
            let person = Person::at(run.take().unwrap());
            explorer_is_another();
            has_icon(resident, true, TEN);
            run = Some(person.leaves());
        }
    }
    quits(run.as_mut().unwrap(), resident);
    // Where there is none, there never is one.
    let mut person = opened(&place, false);
    let resident = person.resident;
    explorer_is_another();
    pause(3000);
    assert!(icon(resident).is_none());
    quits(person.run(), resident);
}

/// The rest of SM-EDGE-901: for two minutes there is no Explorer at all.
#[test]
#[ignore = "only in a virtual machine, takes three minutes"]
fn without_a_taskbar_it_stays() {
    let place = Place::new("no-explorer");
    let person = opened(&place, true);
    let resident = person.resident;
    has_icon(resident, true, TWO);
    let mut run = person.leaves();
    is_in_the_background(resident);
    let again = ExplorerAgain;
    // The way out for whoever looks into Explorer: it is not started again.
    // SAFETY: a message without pointers.
    unsafe { PostMessageW(taskbar(), WM_USER + 436, WPARAM(0), LPARAM(0)).unwrap() };
    until("the taskbar to go", LONG, || {
        taskbar().is_none().then_some(())
    });
    let end = Instant::now() + seconds(120);
    while Instant::now() < end {
        assert!(is_there(resident) && windows(resident).is_empty());
        assert!(taskbar().is_none(), "Windows made one by itself");
        pause(500);
    }
    assert!(taskbar().is_none());
    drop(again);
    explorer_comes_back();
    has_icon(resident, true, TEN);
    quits(&mut run, resident);
}

/// SM-EDGE-902.
#[test]
#[ignore = "only in a virtual machine, takes three minutes"]
fn without_an_icon_there_is_a_window() {
    let place = Place::new("no-icon");
    let person = opened(&place, true);
    let resident = person.resident;
    has_icon(resident, true, TWO);
    let mut run = person.leaves();
    is_in_the_background(resident);
    place.wish("icon-fails");
    explorer_is_another();
    let began = Instant::now();
    let window = until("a window", seconds(75), || {
        windows(resident).first().copied()
    });
    println!("a window after {:?}", began.elapsed());
    assert!(began.elapsed() > seconds(50));
    assert!(front() != window);
    // It is made like any other, and goes there before there is anything in it.
    until("only in the taskbar", seconds(1), || {
        // SAFETY: a call by value.
        unsafe { IsIconic(window) }.as_bool().then_some(())
    });
    assert!(front() != window);
    let mut person = Person::at(run);
    // Nothing is drawn as long as nobody can see it.
    // SAFETY: a call by value.
    let _ = unsafe { ShowWindow(window, SW_RESTORE) };
    person.waits_for(&t(words::BACKGROUND_NOTICE), LONG);
    let took = person.closes();
    assert!(took < seconds(5));

    // It is tried again the next time, and a window that is open stays as it is.
    let mut second = opened(&place, true);
    let resident = second.resident;
    pause(3000);
    assert!(!second.finds(&t(words::BACKGROUND_NOTICE)));
    second.waits_for(&t(words::BACKGROUND_NOTICE), seconds(75));
    second.presses(&t(words::SETTINGS));
    let is = words::NOW_IS.with(&[&words::BACKGROUND_FAILED.text()]);
    second.waits_for(&is, LONG);
    // Chosen anew, it is there again.
    place.unwish("icon-fails");
    second.presses(&t(words::BACKGROUND));
    answers(second.run());
    second.presses(&t(words::BACKGROUND));
    answers(second.run());
    has_icon(resident, true, TWO);
    // What was read out last stays where it was, for whoever wants to hear it again.
    until("the notice to go", LONG, || {
        let mut all = second.things().into_iter();
        let is_there = all.any(|thing| {
            thing.kind != UIA_StatusBarControlTypeId
                && thing.name.contains(&t(words::BACKGROUND_NOTICE))
        });
        (!is_there).then_some(())
    });
    run = second.leaves();
    is_in_the_background(resident);
    quits(&mut run, resident);
    person = opened(&place, false);
    person.closes();
}

fn with_keys(place: &Place) -> Person {
    let person = opened(place, true);
    person.presses(&t(words::SETTINGS));
    person.presses(&t(words::SHORTCUT));
    chooses_rare(&person);
    person.waits_for(&words::SHORTCUT_DONE.with(&[RARE_NAME]), LONG);
    // Until it is kept.
    pause(1500);
    person
}

/// SM-REQ-909, 931: from another program the window comes to the front, and nothing else happens.
#[test]
#[ignore = "only in a virtual machine"]
fn the_keys_bring_the_window_to_the_front() {
    let place = Place::new("strikes");
    place.unwish("behind");
    let person = with_keys(&place);
    let (resident, own) = (person.resident, person.pid);
    let other = Other::new();
    other.comes_first();
    // It is open, and behind.
    let began = Instant::now();
    strikes(&COMBINATION);
    until("the window in front", seconds(1), || {
        (front() == person.window).then_some(())
    });
    println!("it was open: in front after {:?}", began.elapsed());
    // It is in front already.
    strikes(&COMBINATION);
    pause(500);
    assert_eq!((front(), process_of(front())), (person.window, own));
    // It is only in the task bar.
    // SAFETY: a call by value.
    let _ = unsafe { ShowWindow(person.window, SW_MINIMIZE) };
    other.comes_first();
    strikes(&COMBINATION);
    until("the window in front", seconds(1), || {
        (front() == person.window).then_some(())
    });
    let mut run = person.leaves();
    for n in 0..3 {
        is_in_the_background(resident);
        pause(300);
        other.comes_first();
        let began = Instant::now();
        // The last time they are held down for five seconds.
        let held = (n == 2).then(|| Held::new(&COMBINATION));
        if held.is_none() {
            strikes(&COMBINATION);
        }
        let person = came_first(run, began);
        if let Some(held) = held {
            let end = Instant::now() + seconds(5);
            while Instant::now() < end {
                held.again();
                pause(33);
                assert_eq!(windows(resident).len(), 1);
            }
            assert_eq!(window_process(resident), Some(person.pid));
        }
        run = person.leaves();
    }
    assert_eq!(*other.got.lock().unwrap(), "", "nobody else has got them");
    quits(&mut run, resident);
}

/// SM-REQ-932: a question that is asked is not answered by them, and what is pressed at once does not count.
#[test]
#[ignore = "only in a virtual machine"]
fn the_keys_answer_no_question() {
    let place = Place::new("strikes-question");
    place.unwish("behind");
    let mut person = with_keys(&place);
    let resident = person.resident;
    let target = Made::of(&of_windows("where.exe"));
    let other = Other::new();
    person.presses(&t(words::PROCESSES));
    asks::asks(&person, target.id(), words::END_PROCESS);
    let cancel = t(words::CANCEL);
    person.waits_at(&cancel);
    pause(1000);
    for n in 0..5 {
        other.comes_first();
        pause(600);
        strikes(&COMBINATION);
        until("the window in front", seconds(1), || {
            (front() == person.window).then_some(())
        });
        // The keyboard is where it was: at first at the answer that does nothing, and then where the last click was.
        if n == 0 {
            person.waits_at(&cancel);
        }
        let at = person.place_of(&confirm(1));
        pause(80);
        clicks(middle(at), false);
        pause(300);
        assert!(is_asked(&person) && target.runs());
        other.comes_first();
        pause(600);
        strikes(&COMBINATION);
        person.waits_at(&confirm(1));
        assert!(is_asked(&person) && target.runs());
    }
    person.goes_to(&cancel);
    // Down since before.
    other.comes_first();
    let held = Held::new(&[VK_RETURN]);
    strikes(&COMBINATION);
    until("the window in front", seconds(1), || {
        (front() == person.window).then_some(())
    });
    person.goes_to(&confirm(1));
    let end = Instant::now() + TWO;
    while Instant::now() < end {
        held.again();
        pause(33);
    }
    assert!(is_asked(&person) && target.runs());
    drop(held);
    pause(300);
    assert!(is_asked(&person) && target.runs());
    // The menu does not take it away either (SM-REQ-910).
    chooses(resident, 1);
    pause(500);
    assert!(is_asked(&person) && target.runs());
    quits(person.run(), resident);
    target.end();
}

/// Whether whoever is signed in is at the computer, and not somebody whom Windows asks who it is.
fn is_unlocked() -> bool {
    // SAFETY: what is given is as long as it says and is let go of once.
    unsafe {
        let (mut given, mut size) = (PWSTR::null(), 0);
        let own = WTS_CURRENT_SESSION;
        WTSQuerySessionInformationW(None, own, WTSSessionInfoEx, &mut given, &mut size).unwrap();
        assert!(size as usize >= size_of::<WTSINFOEXW>());
        let info = given.0.cast::<WTSINFOEXW>().read_unaligned();
        WTSFreeMemory(given.0.cast());
        info.Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_UNLOCK as i32
    }
}

/// SM-EDGE-911, locked and asleep. Whoever looks after the virtual machine presses the keys from outside, as a keyboard
/// does: every ten seconds from when it says so until it ends. With `SM_SLEEPS` it is to be asleep for a while instead.
#[test]
#[ignore = "only in a virtual machine, with somebody at its keyboard"]
fn a_locked_computer_shows_nothing_and_one_that_was_asleep_goes_on() {
    only_where_it_can_be_set_back();
    let place = Place::new("locked");
    let person = with_keys(&place);
    let resident = person.resident;
    let mut run = person.leaves();
    is_in_the_background(resident);
    if std::env::var_os("SM_SLEEPS").is_some() {
        println!("SLEEPS");
        let (mut last, limit) = (std::time::SystemTime::now(), seconds(900));
        until("the computer to wake up", limit, || {
            let now = std::time::SystemTime::now();
            let gap = now.duration_since(last).unwrap_or_default();
            last = now;
            (gap > seconds(30)).then(|| println!("asleep for {gap:?}"))
        });
        assert!(is_there(resident) && windows(resident).is_empty());
        // Windows is to be set so that it does not ask who it is then.
        until("the desktop", LONG, || is_unlocked().then_some(()));
        // From the first moment that there is somebody to press anything.
        let began = Instant::now();
        strikes(&COMBINATION);
        let person = Person::at(run);
        println!("a window {:?} after it was awake", began.elapsed());
        assert!(began.elapsed() < seconds(5));
        has_icon(resident, true, TWO);
        run = person.leaves();
        quits(&mut run, resident);
        return;
    }
    println!("PRESS");
    until("the keys", seconds(300), || {
        windows(resident).first().copied()
    });
    let person = Person::at(run);
    run = person.leaves();
    is_in_the_background(resident);
    let mut locks = std::process::Command::new("rundll32.exe");
    locks.arg("user32.dll,LockWorkStation").status().unwrap();
    until("the lock", LONG, || (!is_unlocked()).then_some(()));
    println!("LOCKED");
    let end = Instant::now() + seconds(90);
    let mut came = None;
    while Instant::now() < end {
        assert!(!is_unlocked(), "the lock went away");
        assert!(is_there(resident));
        if came.is_none() && !windows(resident).is_empty() {
            came = Some(Instant::now());
            println!("a window, behind the lock");
        }
        let at_front = process_of(front());
        assert!(at_front != resident && Some(at_front) != window_process(resident));
        pause(100);
    }
    println!("still locked; a window came: {}", came.is_some());
    quits(&mut run, resident);
}

/// SM-EDGE-911: in the background it does not stand in the way of signing out, and it is an end as it should be. The
/// folder is `SM_PLACE` and stays, for whoever looks into it afterwards.
#[test]
#[ignore = "only in a virtual machine, ends the session"]
fn signing_out_is_not_held_up() {
    only_where_it_can_be_set_back();
    let at = std::env::var_os("SM_PLACE").expect("SM_PLACE");
    let place = Place::that_stays(at.into());
    let person = with_keys(&place);
    let resident = person.resident;
    let _run = person.leaves();
    is_in_the_background(resident);
    println!("SIGNS OUT");
    let ends = std::process::Command::new("shutdown.exe")
        .arg("/l")
        .status();
    assert!(ends.unwrap().success());
    pause(60_000);
    panic!("the session is still there");
}

fn is_elevated() -> bool {
    system_monitor::system::is_elevated()
}

/// SM-REQ-923, 924, and the first of the automatic checks as far as FinalTools has it (C2): to be run as an administrator.
#[test]
#[ignore = "only in a virtual machine, as an administrator"]
fn an_administrators_has_no_icon_and_does_not_stay() {
    only_where_it_can_be_set_back();
    assert!(is_elevated());
    let place = Place::new("elevated");
    for n in 0..15 {
        let person = opened(&place, true);
        let resident = person.resident;
        person.waits_for(&t(words::ADMINISTRATOR_ENDS), LONG);
        assert!(icon(resident).is_none());
        let began = Instant::now();
        match n % 3 {
            0 => person.post(WM_CLOSE, 0, 0),
            1 => person.post(WM_SYSCOMMAND, SC_CLOSE as usize, 0),
            _ => {
                let window = person.window;
                // SAFETY: a window that is there.
                let _ = unsafe { SetForegroundWindow(window) };
                // Nobody else's window is closed instead.
                until("the window in front", TWO, || {
                    (front() == window).then_some(())
                });
                strikes(&[VK_MENU, VK_F4]);
            }
        }
        is_gone_in(resident, seconds(5));
        assert!(!is_there(person.pid));
        println!("{n}: ended after {:?}", began.elapsed());
        pause(300);
        assert!(windows(resident).is_empty());
    }
    // Started with FinalTools, it is not there at all.
    let run = place.launch_with(exe(), Some(true));
    is_gone_in(run.pid(), seconds(5));
}

/// A process whose end can be seen after the one that started it is gone, too.
struct OfWindow(u32, HANDLE);

impl OfWindow {
    fn new(pid: u32) -> Option<OfWindow> {
        // SAFETY: a call by value; the handle is closed below.
        let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }.ok()?;
        Some(OfWindow(pid, handle))
    }

    fn is_gone_in(&self, limit: Duration) -> bool {
        // SAFETY: the handle is open.
        unsafe { WaitForSingleObject(self.1, limit.as_millis() as u32) == WAIT_OBJECT_0 }
    }
}

impl Drop for OfWindow {
    fn drop(&mut self) {
        // SAFETY: opened above, and closed once.
        let _ = unsafe { CloseHandle(self.1) };
    }
}

/// The fourth of the automatic checks: a hundred steps in any order, and there is always a way in or no program.
#[test]
#[ignore = "only in a virtual machine, takes half an hour"]
fn there_is_a_way_in_or_no_program() {
    only_where_it_can_be_set_back();
    let set = std::env::var("SM_SEED").ok().and_then(|n| n.parse().ok());
    let mut seed: u64 = set.unwrap_or_else(|| std::process::id().into());
    println!("SM_SEED={seed}");
    seed = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut any = |below: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % below
    };
    let place = Place::new("any-order");
    let mut stays = true;
    let mut run: Option<Run> = None;
    let mut fails = false;
    // Those of this program so far.
    let mut had: Vec<OfWindow> = Vec::new();
    for n in 0..100 {
        let step = any(12);
        let was = run.as_ref().map(Run::pid);
        let what = match (step, was) {
            (_, None) => {
                let mut new = place.launch_with(exe(), Some(stays));
                new.tell(|h| h.open(None));
                run = Some(new);
                "starts"
            }
            (0..=2, Some(resident)) => {
                presses_icon(resident);
                "opens"
            }
            (3..=5, Some(resident)) => {
                for window in windows(resident) {
                    // SAFETY: a message without pointers.
                    let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                }
                "closes"
            }
            (6..=7, Some(_)) => {
                // By FinalTools, as when the person presses there.
                stays = !stays;
                let run = run.as_mut().unwrap();
                run.offer(|h| h.stays(stays), TWO);
                "changes"
            }
            (8, Some(resident)) => {
                chooses(resident, 2);
                "ends"
            }
            (9..=10, Some(_)) => {
                explorer_is_another();
                "another taskbar"
            }
            (_, Some(_)) => {
                fails = !fails;
                match fails {
                    true => place.wish("icon-fails"),
                    false => place.unwish("icon-fails"),
                }
                "the icon"
            }
        };
        let resident = run.as_ref().unwrap().pid();
        // As long as it waits for an icon it has a minute for that.
        let limit = seconds(if fails { 80 } else { 15 });
        let began = Instant::now();
        let mut notes = || {
            let new = window_process(resident).filter(|new| had.iter().all(|h| h.0 != *new));
            had.extend(new.and_then(OfWindow::new));
        };
        // A window that is about to close is no way in.
        for _ in 0..12 {
            notes();
            pause(100);
        }
        until(&format!("{n}: a way in after “{what}”"), limit, || {
            notes();
            let is = !is_there(resident)
                || !windows(resident).is_empty()
                // Only a new one fails: one from before is there still, and leads in.
                || icon(resident).is_some();
            is.then_some(())
        });
        println!(
            "{n}: {what}, stays {stays}, icon fails {fails}: {:?}",
            began.elapsed()
        );
        if !is_there(resident) {
            for one in had.drain(..) {
                assert!(one.is_gone_in(TWO), "{n}: its window's process is there");
            }
            run = None;
        }
    }
    if let Some(mut run) = run {
        let resident = run.pid();
        quits(&mut run, resident);
    }
}

/// The second of the automatic checks (SM-REQ-928, 939): what is asked of Windows about the keyboard, by either process from
/// its start on. `SM_MINUTES` is how long it is in the background, ten if that is not said.
#[test]
#[ignore = "only in a virtual machine, takes ten minutes"]
fn nobody_listens_to_the_keyboard() {
    only_where_it_can_be_set_back();
    let reads = Reads::new();
    // One that does both is noted.
    let spy = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["spies", "--exact", "--ignored", "--nocapture"])
        .env(SPIES, "1")
        .stdin(std::process::Stdio::piped())
        .spawn();
    let mut spy = Spy(spy.unwrap());
    let heard = listener::Listener::at(spy.0.id());
    // It has waited for that.
    drop(spy.0.stdin.take());
    pause(3000);
    let listener::Heard { asked: all, .. } = heard.ends();
    drop(spy);
    println!("the spy: {all:?}");
    assert!(all.iter().any(listener::Asked::is_hook_of_the_keyboard));
    assert!(all.iter().any(listener::Asked::is_keyboard_from_afar));

    let place = Place::new("listens");
    place.unwish("behind");
    // It does nothing before it is heard.
    place.wish("waits");
    let mut run = place.launch_with(exe(), Some(true));
    let heard = listener::Listener::at(run.pid());
    place.unwish("waits");
    run.tell(|h| h.open(None));
    let person = Person::at(run);
    let resident = person.resident;
    let first = person.pid;
    for page in [
        words::PROCESSES,
        words::PERFORMANCE,
        words::STARTUP,
        words::SERVICES,
        words::LINKS,
        words::PRIVACY,
        words::ABOUT,
        words::SETTINGS,
    ] {
        person.presses(&t(page));
        pause(500);
    }
    person.presses(&t(words::SHORTCUT));
    chooses_rare(&person);
    person.waits_for(&words::SHORTCUT_DONE.with(&[RARE_NAME]), LONG);
    pause(1500);
    let other = Other::new();
    other.comes_first();
    let secret = "7f3a9c52typedelsewhere";
    writes(secret);
    until("the letters", LONG, || {
        (*other.got.lock().unwrap() == secret).then_some(())
    });
    let run = person.leaves();
    is_in_the_background(resident);
    let minutes = std::env::var("SM_MINUTES").ok();
    let minutes = minutes.and_then(|m| m.parse().ok()).unwrap_or(10);
    let end = Instant::now() + seconds(minutes * 60);
    while Instant::now() < end {
        other.comes_first();
        writes(secret);
        pause(20_000);
    }
    clicks(middle(reads.icon(words::TRAY_BACKGROUND)), false);
    let mut person = Person::at(run);
    let second = person.pid;
    person.presses(&t(words::ABOUT));
    pause(1000);
    quits(person.run(), resident);
    let listener::Heard {
        asked: all,
        processes,
    } = heard.ends();
    println!("this program: {all:?}, of {processes:?}");
    for of in [resident, first, second] {
        assert!(processes.contains(&of), "{of} was not heard");
    }
    assert!(all.iter().all(|a| !a.is_hook_of_the_keyboard()));
    assert!(all.iter().all(|a| !a.is_keyboard_from_afar()));
    // Nor is it anywhere in what is kept.
    for name in place.all_files() {
        let bytes = std::fs::read(&name).unwrap();
        let wide: Vec<u8> = secret.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let has = |of: &[u8]| bytes.windows(of.len()).any(|part| part == of);
        assert!(!has(secret.as_bytes()) && !has(&wide), "{name:?}");
        if name
            .file_name()
            .is_none_or(|n| n != "settings.json" && n != "settings.previous.json")
        {
            assert!(!has(RARE_NAME.as_bytes()), "{name:?}");
        }
    }
}

/// Says to [`spies`] that it is meant.
const SPIES: &str = "SM_SPIES";

/// The program that does it, which is not to stay however the test ends.
struct Spy(std::process::Child);

impl Drop for Spy {
    fn drop(&mut self) {
        let _ = self.0.kill().and_then(|()| self.0.wait());
    }
}

/// A program that listens to the keyboard wherever the person is, in both ways.
#[test]
#[ignore = "only for the tests to start"]
fn spies() {
    // It never ends by itself, so all the tests of this file in a row are not to come to it.
    if std::env::var_os(SPIES).is_none() {
        return;
    }
    only_where_it_can_be_set_back();
    listener::spies();
}
