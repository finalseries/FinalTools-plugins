//! The windows: the ring itself, and what is said after. They live on a thread that does nothing else, so that a drag never
//! waits for work.

use std::cell::RefCell;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender};
use std::thread::JoinHandle;

use tiny_skia::Pixmap;
use windows::core::{implement, w, Ref, Result};
use windows::Win32::Foundation::{
    COLORREF, HWND, LPARAM, LRESULT, POINT, POINTL, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetMonitorInfoW,
    MonitorFromPoint, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER,
    BLENDFUNCTION, DIB_RGB_COLORS, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, OleInitialize, OleUninitialize, RegisterDragDrop,
    ReleaseStgMedium, RevokeDragDrop, CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK,
    DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::HiDpi::{
    GetDpiForMonitor, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Input::{
    GetRawInputData, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER,
    RIDEV_INPUTSINK, RIDEV_REMOVE, RID_INPUT, RIM_TYPEMOUSE,
};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::draw::{self, Colours};
use crate::{shape, Hears, Part, Say, MOST};

const CLASS: windows::core::PCWSTR = w!("FinalToolsDragRing");
/// There is something in the channel.
const TOLD: u32 = WM_APP;
/// The ring is of no use for what is dragged.
const AWAY: u32 = WM_APP + 1;
/// Timers of the two windows.
const COMES: usize = 1;
const GOES: usize = 2;
/// Milliseconds: from hardly seen to all of it in five of these.
const STEP: u32 = 15;
const STEPS: u8 = 5;
const DONE: u32 = 3_500;
const FAILED: u32 = 8_000;

pub enum Do {
    Say(Say),
    Dark(bool),
    End,
}

pub struct Link {
    window: isize,
    words: Sender<Do>,
    thread: Option<JoinHandle<()>>,
}

impl Link {
    pub fn tell(&self, what: Do) {
        if self.words.send(what).is_ok() {
            // SAFETY: the window's thread ends with this link; a number of none does nothing.
            let _ =
                unsafe { PostMessageW(Some(HWND(self.window as _)), TOLD, WPARAM(0), LPARAM(0)) };
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.tell(Do::End);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub fn start(hears: Box<dyn Hears>) -> io::Result<Link> {
    let (words, heard) = channel();
    let (ready, is_ready) = sync_channel(1);
    let thread = std::thread::spawn(move || {
        // SAFETY: the thread is new and has nothing of its own yet.
        match unsafe { open(hears, heard) } {
            Ok(target) => {
                let window = with(|s| s.ring);
                let _ = ready.send(Ok(window.0 as isize));
                // SAFETY: as above.
                unsafe { run(window, target) };
            }
            Err(e) => {
                let _ = ready.send(Err(io::Error::from(e)));
            }
        }
    });
    let window = is_ready
        .recv()
        .unwrap_or_else(|_| Err(io::ErrorKind::Other.into()))?;
    Ok(Link {
        window,
        words,
        thread: Some(thread),
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Hidden,
    /// There, but not to be seen: it may not be files that are dragged.
    Waits,
    Seen,
}

struct State {
    hears: Box<dyn Hears>,
    heard: Receiver<Do>,
    ring: HWND,
    /// What is said.
    pill: HWND,
    dark: bool,
    /// Where the button went down, with Ctrl.
    down: Option<POINT>,
    phase: Phase,
    /// The middle of the ring, and that of what is said after.
    middle: (i32, i32),
    scale: f32,
    files: Vec<PathBuf>,
    parts: Vec<Part>,
    chosen: Option<usize>,
    /// Of [`STEPS`].
    seen: u8,
}

thread_local!(static STATE: RefCell<Option<State>> = const { RefCell::new(None) });

/// Nothing in it may have Windows call one of these windows.
fn with<T>(what: impl FnOnce(&mut State) -> T) -> T {
    STATE.with_borrow_mut(|s| what(s.as_mut().expect("set before there is a window's message")))
}

/// # Safety
/// Once for a thread.
unsafe fn open(hears: Box<dyn Hears>, heard: Receiver<Do>) -> Result<IDropTarget> {
    // SAFETY: all of it is of this thread.
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(None)?;
        let module = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(hear),
            hInstance: module.into(),
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_HAND)?,
            ..WNDCLASSW::default()
        };
        // It is there already when a ring was here before.
        RegisterClassW(&class);
        let make = || {
            let how = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let module = Some(module.into());
            CreateWindowExW(
                how, CLASS, None, WS_POPUP, 0, 0, 1, 1, None, None, module, None,
            )
        };
        let (ring, pill) = (make()?, make()?);
        STATE.set(Some(State {
            hears,
            heard,
            ring,
            pill,
            dark: false,
            down: None,
            phase: Phase::Hidden,
            middle: (0, 0),
            scale: 1.0,
            files: Vec::new(),
            parts: Vec::new(),
            chosen: None,
            seen: 0,
        }));
        let target: IDropTarget = Target.into();
        RegisterDragDrop(ring, &target)?;
        listen(RIDEV_INPUTSINK, ring)?;
        Ok(target)
    }
}

/// # Safety
/// `ring` is of this thread.
unsafe fn listen(how: windows::Win32::UI::Input::RAWINPUTDEVICE_FLAGS, ring: HWND) -> Result<()> {
    let mouse = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 2,
        dwFlags: how,
        hwndTarget: ring,
    };
    // SAFETY: the list is there for the call.
    unsafe { RegisterRawInputDevices(&[mouse], size_of::<RAWINPUTDEVICE>() as u32) }
}

/// # Safety
/// After [`open`], on its thread.
unsafe fn run(ring: HWND, target: IDropTarget) {
    // SAFETY: as above.
    unsafe {
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        let _ = listen(RIDEV_REMOVE, HWND::default());
        let _ = RevokeDragDrop(ring);
        drop(target);
        let pill = with(|s| s.pill);
        let _ = DestroyWindow(pill);
        let _ = DestroyWindow(ring);
        STATE.set(None);
        OleUninitialize();
    }
}

unsafe extern "system" fn hear(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_INPUT => {
            if let Some(buttons) = mouse(HRAWINPUT(l.0 as _)) {
                moved(buttons);
            }
        }
        TOLD => {
            while let Ok(what) = with(|s| s.heard.try_recv()) {
                match what {
                    Do::Say(say) => tell(&say),
                    Do::Dark(dark) => with(|s| s.dark = dark),
                    // SAFETY: ends the loop of this thread.
                    Do::End => unsafe { PostQuitMessage(0) },
                }
            }
            return LRESULT(0);
        }
        AWAY => {
            hide();
            return LRESULT(0);
        }
        WM_TIMER if w.0 == COMES => {
            comes();
            return LRESULT(0);
        }
        WM_TIMER if w.0 == GOES => {
            quiet(window);
            return LRESULT(0);
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONUP if with(|s| s.pill) == window => {
            quiet(window);
            with(|s| s.hears.clicked());
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: as Windows gave it.
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// The buttons that went down or up with it. None if it was no mouse.
fn mouse(input: HRAWINPUT) -> Option<u32> {
    let mut raw = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    let head = size_of::<RAWINPUTHEADER>() as u32;
    // SAFETY: no more is written than there is room for, and what is read of it is what its kind says.
    unsafe {
        let got = GetRawInputData(
            input,
            RID_INPUT,
            Some((&raw mut raw).cast()),
            &mut size,
            head,
        );
        if got == u32::MAX || raw.header.dwType != RIM_TYPEMOUSE.0 {
            return None;
        }
        Some(raw.data.mouse.Anonymous.Anonymous.usButtonFlags.into())
    }
}

fn pointer() -> POINT {
    let mut at = POINT::default();
    // SAFETY: writes the point.
    let _ = unsafe { GetCursorPos(&mut at) };
    at
}

fn moved(buttons: u32) {
    // SAFETY: only asks.
    let is_swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    let (down, up) = if is_swapped {
        (RI_MOUSE_BUTTON_2_DOWN, RI_MOUSE_BUTTON_2_UP)
    } else {
        (RI_MOUSE_BUTTON_1_DOWN, RI_MOUSE_BUTTON_1_UP)
    };
    if buttons & down != 0 {
        // SAFETY: only asks.
        let held = |key: u16| unsafe { GetAsyncKeyState(key.into()) } < 0;
        let others = [VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN];
        let is_meant = held(VK_CONTROL.0) && !others.iter().any(|key| held(key.0));
        let at = is_meant.then(pointer);
        with(|s| s.down = at);
        return;
    }
    let phase = with(|s| s.phase);
    if buttons & up != 0 {
        with(|s| s.down = None);
        // Once it is seen, the drag says itself how it ends.
        if phase == Phase::Waits {
            hide();
        }
        return;
    }
    if phase == Phase::Waits {
        let (middle, scale) = with(|s| (s.middle, s.scale));
        let at = pointer();
        let far = ((at.x - middle.0) as f32).hypot((at.y - middle.1) as f32);
        if far > shape::OUTER * scale {
            hide();
        }
        return;
    }
    let Some(from) = with(|s| s.down) else {
        return;
    };
    let at = pointer();
    // SAFETY: only asks.
    let (x, y) = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
    if (at.x - from.x).abs() > x || (at.y - from.y).abs() > y {
        with(|s| s.down = None);
        wait_at(at);
    }
}

/// The ring is there from now on, though nobody sees it.
fn wait_at(at: POINT) {
    let (screen, scale) = screen(at);
    let side = draw::side(scale);
    let middle = shape::middle((at.x, at.y), side as i32 / 2, screen);
    let ring = with(|s| {
        (s.phase, s.middle, s.scale) = (Phase::Waits, middle, scale);
        s.ring
    });
    let Some(mut all) = Pixmap::new(side, side) else {
        return;
    };
    // Where there is nothing at all, a window is not hit.
    for dot in all.data_mut().as_chunks_mut::<4>().0 {
        dot[3] = 1;
    }
    show(ring, &all, middle, 255);
}

/// The part of a screen programs may use, and how large things are on it.
fn screen(at: POINT) -> ((i32, i32, i32, i32), f32) {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..MONITORINFO::default()
    };
    let (mut x, mut y) = (96, 96);
    // SAFETY: writes what is given here.
    unsafe {
        let monitor: HMONITOR = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
        let _ = GetMonitorInfoW(monitor, &mut info);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
    }
    let RECT {
        left,
        top,
        right,
        bottom,
    } = info.rcWork;
    ((left, top, right, bottom), x as f32 / 96.0)
}

fn hide() {
    let ring = with(|s| {
        s.phase = Phase::Hidden;
        s.files = Vec::new();
        s.parts = Vec::new();
        s.chosen = None;
        s.ring
    });
    // SAFETY: a window of this thread.
    unsafe {
        let _ = KillTimer(Some(ring), COMES);
        let _ = ShowWindow(ring, SW_HIDE);
    }
}

/// Draws the ring as it is now.
fn draw_ring() {
    let drawn = with(|s| {
        let labels: Vec<&str> = s.parts.iter().map(|p| p.label.as_str()).collect();
        let middle = format!("{} 个文件", s.files.len());
        let colours = Colours::of(s.dark);
        let map = draw::ring(&labels, s.chosen, &middle, colours, s.scale)?;
        Some((map, s.ring, s.middle, covers(s.seen)))
    });
    if let Some((map, ring, middle, covers)) = drawn {
        show(ring, &map, middle, covers);
    }
}

fn covers(seen: u8) -> u8 {
    (255 * u32::from(seen) / u32::from(STEPS)) as u8
}

fn comes() {
    let (ring, seen) = with(|s| {
        s.seen = (s.seen + 1).min(STEPS);
        (s.ring, s.seen)
    });
    let blend = blend(covers(seen));
    // SAFETY: a window of this thread; only how much of it is seen changes.
    unsafe {
        let _ = UpdateLayeredWindow(
            ring,
            None,
            None,
            None,
            None,
            None,
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
        if seen == STEPS {
            let _ = KillTimer(Some(ring), COMES);
        }
    }
}

fn blend(covers: u8) -> BLENDFUNCTION {
    BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        SourceConstantAlpha: covers,
        AlphaFormat: AC_SRC_ALPHA as u8,
        ..BLENDFUNCTION::default()
    }
}

/// Puts the picture into the window, with its middle there, over all others.
fn show(window: HWND, map: &Pixmap, middle: (i32, i32), covers: u8) {
    let (width, height) = (map.width() as i32, map.height() as i32);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            ..BITMAPINFOHEADER::default()
        },
        ..BITMAPINFO::default()
    };
    // SAFETY: what is made is taken down again, and as much is written as was asked for.
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut bits = std::ptr::null_mut();
        let made = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0);
        if let (Ok(picture), false) = (made, bits.is_null()) {
            let to = std::slice::from_raw_parts_mut(bits as *mut [u8; 4], map.pixels().len());
            for (to, [r, g, b, a]) in to.iter_mut().zip(map.data().as_chunks::<4>().0) {
                *to = [*b, *g, *r, *a];
            }
            let old = SelectObject(dc, picture.into());
            let at = POINT {
                x: middle.0 - width / 2,
                y: middle.1 - height / 2,
            };
            let size = SIZE {
                cx: width,
                cy: height,
            };
            let _ = UpdateLayeredWindow(
                window,
                None,
                Some(&at),
                Some(&size),
                Some(dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend(covers)),
                ULW_ALPHA,
            );
            SelectObject(dc, old);
            let _ = DeleteObject(picture.into());
        }
        let _ = DeleteDC(dc);
        let how = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
        let _ = SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, how);
    }
}

fn tell(say: &Say) {
    let (pill, middle, scale, dark) = with(|s| (s.pill, s.middle, s.scale, s.dark));
    if let Some(map) = draw::pill(say, Colours::of(dark), scale) {
        let at = POINT {
            x: middle.0,
            y: middle.1,
        };
        let (left, top, right, bottom) = screen(at).0;
        let half = (map.width() as i32 / 2, map.height() as i32 / 2);
        let fit = |at: i32, from: i32, to: i32| at.min(to).max(from);
        let at = (
            fit(at.x, left + half.0, right - half.0),
            fit(at.y, top + half.1, bottom - half.1),
        );
        show(pill, &map, at, 255);
    }
    let stays = match say {
        Say::Going(..) => None,
        Say::Done(_) => Some(DONE),
        Say::Failed(_) => Some(FAILED),
    };
    // SAFETY: a window of this thread.
    unsafe {
        let _ = KillTimer(Some(pill), GOES);
        if let Some(stays) = stays {
            SetTimer(Some(pill), GOES, stays, None);
        }
    }
}

fn quiet(pill: HWND) {
    // SAFETY: a window of this thread.
    unsafe {
        let _ = KillTimer(Some(pill), GOES);
        let _ = ShowWindow(pill, SW_HIDE);
    }
}

#[implement(IDropTarget)]
struct Target;

fn files(data: &IDataObject) -> Vec<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let what = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    // SAFETY: what is given is of the kind asked for, and is given back.
    unsafe {
        let Ok(mut medium) = data.GetData(&what) else {
            return Vec::new();
        };
        let list = HDROP(medium.u.hGlobal.0);
        let count = DragQueryFileW(list, u32::MAX, None);
        let all = (0..count).map(|n| {
            let length = DragQueryFileW(list, n, None) as usize;
            let mut name = vec![0; length + 1];
            let got = DragQueryFileW(list, n, Some(&mut name)) as usize;
            PathBuf::from(std::ffi::OsString::from_wide(&name[..got.min(length)]))
        });
        let all = all.collect();
        ReleaseStgMedium(&mut medium);
        all
    }
}

/// What is said to who they are dragged from: never that they were moved, or it would delete them.
fn answer(effect: *mut DROPEFFECT, takes: bool) {
    // SAFETY: OLE gives a place that is read and written.
    unsafe {
        let Some(effect) = effect.as_mut() else {
            return;
        };
        let can = |what: DROPEFFECT| effect.0 & what.0 != 0;
        *effect = match () {
            () if takes && can(DROPEFFECT_COPY) => DROPEFFECT_COPY,
            () if takes && can(DROPEFFECT_LINK) => DROPEFFECT_LINK,
            () => DROPEFFECT_NONE,
        };
    }
}

/// Which part the pointer is on.
fn under() -> Option<usize> {
    let at = pointer();
    with(|s| {
        let x = (at.x - s.middle.0) as f32 / s.scale;
        let y = (at.y - s.middle.1) as f32 / s.scale;
        shape::at(x, y, s.parts.len())
    })
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let files = files(data.ok()?);
        let ring = with(|s| {
            s.parts = match files.is_empty() {
                true => Vec::new(),
                false => s.hears.offers(&files),
            };
            s.parts.truncate(MOST);
            s.files = files;
            s.chosen = None;
            s.seen = 1;
            if !s.parts.is_empty() {
                s.phase = Phase::Seen;
            }
            s.ring
        });
        let takes = with(|s| s.phase == Phase::Seen);
        answer(effect, takes);
        // SAFETY: a window of this thread.
        unsafe {
            if takes {
                draw_ring();
                SetTimer(Some(ring), COMES, STEP, None);
            } else {
                // Not at once: it is asked right now.
                let _ = PostMessageW(Some(ring), AWAY, WPARAM(0), LPARAM(0));
            }
        }
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let takes = with(|s| s.phase == Phase::Seen);
        answer(effect, takes);
        let under = under();
        if takes && with(|s| std::mem::replace(&mut s.chosen, under) != under) {
            draw_ring();
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        hide();
        Ok(())
    }

    fn Drop(
        &self,
        _: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let under = under();
        let chosen = with(|s| {
            let id = s.parts.get(under?)?.id;
            Some((std::mem::take(&mut s.files), id))
        });
        answer(effect, chosen.is_some());
        hide();
        if let Some((files, id)) = chosen {
            with(|s| s.hears.chosen(files, id));
        }
        Ok(())
    }
}
