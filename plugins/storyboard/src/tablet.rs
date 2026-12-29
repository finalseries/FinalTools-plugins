//! Whether the pen of a tablet comes as a pen. Unless 「使用 Windows Ink」 is on in the tablet's driver it comes as a mouse,
//! without how hard it is pressed. A mouse tells how far it went and a tablet where it is, so the two are told apart before
//! anything is drawn, and whoever draws with a mouse beside a tablet is left alone.

use std::cell::Cell;

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::Pointer::{GetPointerPenInfo, GetPointerType, POINTER_PEN_INFO};
use windows::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, GetRawInputDeviceList, RegisterRawInputDevices,
    HRAWINPUT, MOUSE_MOVE_ABSOLUTE, RAWINPUT, RAWINPUTDEVICE, RAWINPUTDEVICELIST, RAWINPUTHEADER,
    RIDEV_REMOVE, RIDI_DEVICENAME, RID_INPUT, RIM_TYPEMOUSE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetSystemMetrics, PEN_MASK_PRESSURE, POINTER_INPUT_TYPE, PT_PEN,
    SM_REMOTESESSION, WM_DEVICECHANGE, WM_INPUT, WM_MOUSEMOVE, WM_POINTERDOWN, WM_POINTERENTER,
    WM_POINTERUPDATE,
};

/// `DBT_DEVNODES_CHANGED`: something was plugged in or out. Every window is told.
const DEVICES_CHANGED: usize = 7;
/// So many moves in a row that no mouse made are a tablet's. Some come from programs that put the cursor somewhere.
const ENOUGH: u32 = 12;

/// Whose tablet it is, for each has the setting somewhere else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Maker {
    Wacom,
    /// And Gaomon, which has the same number.
    Huion,
    XpPen,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    /// A pen comes as a pen, with its pressure.
    Ink,
    /// It comes as a mouse.
    Mute(Maker),
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    /// There is no tablet.
    Alone,
    Listens,
    /// It was told that the pen is a mouse. Now it may become a pen.
    Told,
    Done,
}

/// Whose tablet there is, if any. Given is the device that moved the cursor, or none.
type Finds = fn(HANDLE) -> Option<Maker>;

/// Looks at the messages of a window until it knows.
pub struct Ear {
    window: HWND,
    finds: Finds,
    state: Cell<State>,
    /// The moves since the last one that a mouse or a finger made, and where the cursor was.
    strange: Cell<u32>,
    at: Cell<isize>,
    /// The device that told where it is in one of those moves.
    from: Cell<HANDLE>,
}

impl Ear {
    /// `minds`: whether anybody wants to know.
    pub fn new(window: HWND, minds: bool) -> Ear {
        Ear::with(window, minds, tablet)
    }

    fn with(window: HWND, minds: bool, finds: Finds) -> Ear {
        let ear = Ear {
            window,
            finds,
            state: Cell::new(if minds { State::Alone } else { State::Done }),
            strange: Cell::new(0),
            at: Cell::new(0),
            from: Cell::default(),
        };
        if minds {
            ear.look();
        }
        ear
    }

    /// Mice are only listened to while there is a tablet: some tell of themselves thousands of times in a second.
    fn look(&self) {
        let now = match (self.state.get(), (self.finds)(HANDLE::default()).is_some()) {
            (State::Alone, true) if listen(Some(self.window)) => State::Listens,
            (State::Listens, false) => {
                listen(None);
                State::Alone
            }
            _ => return,
        };
        self.anew();
        self.state.set(now);
    }

    /// What moved the cursor until now says nothing about what will.
    fn anew(&self) {
        self.strange.set(0);
        self.from.set(HANDLE::default());
    }

    fn becomes(&self, state: State) {
        if self.state.replace(state) == State::Listens {
            listen(None);
        }
    }

    /// Each message of the window, before anybody else has it.
    pub fn hears(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<News> {
        let state = self.state.get();
        match message {
            _ if state == State::Done => {}
            WM_POINTERENTER | WM_POINTERUPDATE | WM_POINTERDOWN => {
                if has_pressure((w.0 & 0xffff) as u32) {
                    self.becomes(State::Done);
                    return Some(News::Ink);
                }
                self.anew();
            }
            WM_DEVICECHANGE if w.0 == DEVICES_CHANGED => self.look(),
            WM_INPUT if state == State::Listens => match moved(l) {
                Some(Moved::By) => self.anew(),
                Some(Moved::To(from)) => self.from.set(from),
                None => {}
            },
            WM_MOUSEMOVE if state == State::Listens && self.at.replace(l.0) != l.0 => {
                // SAFETY: only asks.
                let front = unsafe { GetForegroundWindow() } == self.window;
                // Mice are only told to the window in front.
                if !front {
                    self.anew();
                    return None;
                }
                self.strange.set(self.strange.get() + 1);
                if self.strange.get() >= ENOUGH {
                    // It may have been pulled out meanwhile.
                    let maker = (self.finds)(self.from.get());
                    self.anew();
                    self.becomes(maker.map_or(State::Alone, |_| State::Told));
                    return maker.map(News::Mute);
                }
            }
            _ => {}
        }
        None
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        self.becomes(State::Done);
    }
}

/// Has the mice told to a window, or to none.
fn listen(window: Option<HWND>) -> bool {
    let mice = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 2,
        dwFlags: window.map_or(RIDEV_REMOVE, |_| Default::default()),
        hwndTarget: window.unwrap_or_default(),
    };
    // SAFETY: the size is the structure's, which outlives the call.
    unsafe { RegisterRawInputDevices(&[mice], size_of::<RAWINPUTDEVICE>() as u32).is_ok() }
}

enum Moved {
    /// So far, as a mouse tells it.
    By,
    /// There, as a tablet does. Which one is not known of what a program sends.
    To(HANDLE),
}

fn moved(input: LPARAM) -> Option<Moved> {
    let mut raw = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    // SAFETY: no more is written than there is room for, and the type says that it is a mouse's.
    unsafe {
        let read = GetRawInputData(
            HRAWINPUT(input.0 as _),
            RID_INPUT,
            Some((&raw mut raw).cast()),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        );
        if read == 0 || read == u32::MAX || raw.header.dwType != RIM_TYPEMOUSE.0 {
            return None;
        }
        let mouse = raw.data.mouse;
        if mouse.usFlags.0 & MOUSE_MOVE_ABSOLUTE.0 != 0 {
            return Some(Moved::To(raw.header.hDevice));
        }
        (mouse.lLastX != 0 || mouse.lLastY != 0).then_some(Moved::By)
    }
}

/// Whether it is a pen that tells how hard it is pressed.
fn has_pressure(id: u32) -> bool {
    let mut kind = POINTER_INPUT_TYPE::default();
    let mut info = POINTER_PEN_INFO::default();
    // SAFETY: both outlive the calls that write them.
    let pen = unsafe {
        GetPointerType(id, &mut kind).is_ok()
            && kind == PT_PEN
            && GetPointerPenInfo(id, &mut info).is_ok()
    };
    pen && presses(&info)
}

/// Some pens do not tell it. They draw as if they were pressed half.
fn presses(info: &POINTER_PEN_INFO) -> bool {
    info.penMask & PEN_MASK_PRESSURE != 0
}

/// The tablet that moved the cursor, or that is there, or one of which only the driver is seen.
fn tablet(from: HANDLE) -> Option<Maker> {
    // The mouse of a computer far away tells where it is, too.
    // SAFETY: only asks.
    if unsafe { GetSystemMetrics(SM_REMOTESESSION) } != 0 {
        return None;
    }
    let made = name(from).and_then(|name| maker(&name));
    made.or_else(|| only(devices().iter().filter_map(|name| maker(name))))
        .or_else(|| driver().then_some(Maker::Other))
}

/// The one that made all of them. When there are more, nobody knows whose pen it is.
fn only(mut makers: impl Iterator<Item = Maker>) -> Option<Maker> {
    let first = makers.next()?;
    Some(if makers.all(|m| m == first) {
        first
    } else {
        Maker::Other
    })
}

/// The names of what one types, points and draws with.
fn devices() -> Vec<String> {
    let size = size_of::<RAWINPUTDEVICELIST>() as u32;
    let mut count = 0;
    // SAFETY: without a list only the count is written; then the list has room for as many as are told.
    let all = unsafe {
        GetRawInputDeviceList(None, &mut count, size);
        let mut all = vec![RAWINPUTDEVICELIST::default(); count as usize + 8];
        count = all.len() as u32;
        let got = GetRawInputDeviceList(Some(all.as_mut_ptr()), &mut count, size);
        all.truncate(if got == u32::MAX { 0 } else { got as usize });
        all
    };
    all.iter().filter_map(|d| name(d.hDevice)).collect()
}

fn name(device: HANDLE) -> Option<String> {
    let mut name = [0u16; 512];
    let mut len = name.len() as u32;
    let to = Some(name.as_mut_ptr().cast());
    // SAFETY: there is room for as many letters as `len` says. A device that is gone, or none, is an error.
    let got = unsafe { GetRawInputDeviceInfoW(Some(device), RIDI_DEVICENAME, to, &mut len) };
    Some(String::from_utf16_lossy(name.get(..got as usize)?))
}

/// By the number that is in the name of a device: `HID#VID_056A&PID_0027…`, or `…_VID&0002056A_PID&…` by Bluetooth.
fn maker(device: &str) -> Option<Maker> {
    let device = device.to_ascii_uppercase();
    let after = &device[device.find("VID")? + 3..];
    let number = match after.strip_prefix('_') {
        Some(number) => number.get(..4),
        None => after.strip_prefix('&')?.get(4..8),
    };
    match number? {
        "056A" => Some(Maker::Wacom),
        "256C" => Some(Maker::Huion),
        "28BD" => Some(Maker::XpPen),
        _ => None,
    }
}

/// Whether a tablet's own driver is there.
fn driver() -> bool {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let root = std::path::Path::new(&root);
    root.join("System32").join("Wintab32.dll").exists()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use windows::core::w;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::Controls::{
        CreateSyntheticPointerDevice, DestroySyntheticPointerDevice, POINTER_FEEDBACK_NONE,
        POINTER_TYPE_INFO, POINTER_TYPE_INFO_0,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    use windows::Win32::UI::Input::Pointer::{
        InjectSyntheticPointerInput, POINTER_FLAG_INRANGE, POINTER_FLAG_UPDATE, POINTER_INFO,
        POINTER_PEN_INFO,
    };
    use windows::Win32::UI::WindowsAndMessaging::*;

    use super::*;

    #[test]
    fn a_tablet_is_known_by_its_number() {
        for (device, want) in [
            (
                r"\\?\HID#VID_056A&PID_0027&MI_00&Col01#8&1b2c&0&0000#{4d1e55b2}",
                Some(Maker::Wacom),
            ),
            (
                r"\\?\HID#{00001124-0000-1000-8000-00805f9b34fb}_VID&0002056a_PID&0357#8&1#{4d1e}",
                Some(Maker::Wacom),
            ),
            (
                r"\\?\HID#vid_256c&pid_006d&mi_01#7&2#{4d1e}",
                Some(Maker::Huion),
            ),
            (
                r"\\?\HID#VID_28BD&PID_0914#6&3#{378de44c}",
                Some(Maker::XpPen),
            ),
            // Another number, and the same one where it says something else.
            (r"\\?\HID#VID_046D&PID_056A#6&3#{378de44c}", None),
            (r"\\?\ACPI#MSFT0001#4&5#{884b96c3}", None),
            (r"\\?\HID#VID", None),
            (r"\\?\HID#VID&056A", None),
        ] {
            assert_eq!(maker(device), want, "{device}");
        }
    }

    #[test]
    fn with_tablets_of_two_makers_nobody_knows_whose_pen_it_is() {
        use Maker::*;
        for (all, want) in [
            (&[][..], None),
            (&[Wacom, Wacom], Some(Wacom)),
            (&[Wacom, XpPen, Wacom], Some(Other)),
        ] {
            assert_eq!(only(all.iter().copied()), want, "{all:?}");
        }
        assert_eq!(name(HANDLE::default()), None);
    }

    /// Windows' own pen says that it has a pressure whatever it is told, so the test below has none without.
    #[test]
    fn a_pen_without_pressure_is_not_what_was_missing() {
        let pen = |mask| POINTER_PEN_INFO {
            penMask: mask,
            pressure: 512,
            ..Default::default()
        };
        assert!(!presses(&pen(PEN_MASK_NONE)));
        assert!(!presses(&pen(PEN_MASK_TILT_X | PEN_MASK_TILT_Y)));
        assert!(presses(&pen(PEN_MASK_PRESSURE | PEN_MASK_TILT_X)));
    }

    /// What came to the window until nothing did for a moment.
    fn news(ear: &Ear) -> Vec<News> {
        let mut all = Vec::new();
        let mut last = Instant::now();
        while last.elapsed() < Duration::from_millis(60) {
            let mut message = MSG::default();
            // SAFETY: the message outlives the calls, and the window is this thread's.
            unsafe {
                if PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    if message.hwnd == ear.window {
                        all.extend(ear.hears(message.message, message.wParam, message.lParam));
                    }
                    DispatchMessageW(&message);
                    last = Instant::now();
                } else {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }
        all
    }

    /// Windows' own mouse and pen, on a window of Windows' own. They take the pointer, so it runs where nobody sits: in CI,
    /// or with `FT_PEN=1`.
    #[test]
    fn a_tablet_a_mouse_and_a_pen_are_told_apart() {
        let is = |name, value| std::env::var_os(name).is_some_and(|v| v == value);
        if !is("CI", "true") && !is("FT_PEN", "1") {
            println!("skipped: it takes the pointer. FT_PEN=1 runs it");
            return;
        }
        // SAFETY: what the calls are given outlives them, and the window and the pen go at the end.
        unsafe {
            let window = CreateWindowExW(
                WS_EX_TOPMOST,
                w!("STATIC"),
                w!("tablet"),
                // Without this one it lets the mouse through.
                WS_POPUP | WS_VISIBLE | WINDOW_STYLE(0x100),
                100,
                100,
                400,
                400,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let (wide, high) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            let send = |dx, dy, flags| {
                let mi = MOUSEINPUT {
                    dx,
                    dy,
                    dwFlags: flags,
                    ..Default::default()
                };
                let input = INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 { mi },
                };
                assert_eq!(SendInput(&[input], size_of::<INPUT>() as i32), 1);
                std::thread::sleep(Duration::from_millis(4));
            };
            let to = |x: i32, y: i32| {
                let part = |v: i32, whole: i32| (v * 65536 + whole / 2) / whole;
                send(
                    part(x, wide),
                    part(y, high),
                    MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE,
                );
            };
            // A click brings it to the front.
            to(200, 200);
            send(0, 0, MOUSEEVENTF_LEFTDOWN);
            send(0, 0, MOUSEEVENTF_LEFTUP);
            let _ = SetForegroundWindow(window);
            let none = Ear::with(window, true, |_| None);
            news(&none);
            assert_eq!(GetForegroundWindow(), window, "the window is not in front");

            // Each move is taken out by itself, for Windows makes one of those that wait.
            let tablet = |ear: &Ear| -> Vec<News> {
                let all = (0..20).flat_map(|n| {
                    to(150 + n * 5, 200);
                    news(ear)
                });
                all.collect()
            };
            // Nobody has a tablet, or nobody wants to know.
            assert_eq!(tablet(&none), []);
            drop(none);
            let quiet = Ear::with(window, false, |_| Some(Maker::Wacom));
            assert_eq!(tablet(&quiet), []);
            drop(quiet);

            let ear = Ear::with(window, true, |_| Some(Maker::Wacom));
            ear.from.set(HANDLE(1 as _));
            for n in 0..40 {
                send(if n % 8 < 4 { 3 } else { -3 }, 0, MOUSEEVENTF_MOVE);
                assert_eq!(news(&ear), [], "a mouse is no tablet");
            }
            assert!(
                ear.from.get().is_invalid(),
                "the tablet from before is forgotten"
            );
            assert_eq!(tablet(&ear), [News::Mute(Maker::Wacom)]);
            assert_eq!(tablet(&ear), [], "once is enough");

            let pen = CreateSyntheticPointerDevice(PT_PEN, 1, POINTER_FEEDBACK_NONE).unwrap();
            let mut all = Vec::new();
            for n in 0..5 {
                let pointer = POINTER_INFO {
                    pointerType: PT_PEN,
                    pointerFlags: POINTER_FLAG_INRANGE | POINTER_FLAG_UPDATE,
                    ptPixelLocation: POINT {
                        x: 200 + n * 5,
                        y: 220,
                    },
                    ..Default::default()
                };
                let pen_info = POINTER_PEN_INFO {
                    pointerInfo: pointer,
                    penMask: PEN_MASK_PRESSURE,
                    ..Default::default()
                };
                let info = POINTER_TYPE_INFO {
                    r#type: PT_PEN,
                    Anonymous: POINTER_TYPE_INFO_0 { penInfo: pen_info },
                };
                InjectSyntheticPointerInput(pen, &[info]).unwrap();
                all.extend(news(&ear));
            }
            assert_eq!(all, [News::Ink]);
            DestroySyntheticPointerDevice(pen);
            let _ = DestroyWindow(window);
        }
    }
}
