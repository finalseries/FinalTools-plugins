//! ES-DE in our window: another program, whose window becomes a part of ours for as long as the panel is there.
//!
//! It is looked after on a thread of its own, since what is asked of its window waits for it. It ends with this process
//! whatever happens to that, but for the time in which it plays a game: the emulator is ES-DE's, and is not to be lost. Then it
//! gets its own window back.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use image::RgbaImage;
use windows::core::{w, BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

/// How long its window may take to come. It is there at once, unless the computer has much else to do.
const COMES: Duration = Duration::from_secs(20);
/// How often it is looked after.
const LOOKS: Duration = Duration::from_millis(250);
/// Out of sight for this long, it ends: it goes on to draw and to sound.
const UNSEEN: Duration = Duration::from_millis(900);
/// How long it may take to write down what it has to when it ends.
const ENDS: Duration = Duration::from_secs(5);
/// How long the end of our window waits until the other one is out of it.
const LEAVES: Duration = Duration::from_millis(700);

/// When pictures of it are taken, after it came: it may still read its games at first. Then it is one every now and then, for the
/// person may have given it another theme.
const PICTURES: [Duration; 2] = [Duration::from_secs(3), Duration::from_secs(8)];
const AGAIN: Duration = Duration::from_secs(30);
/// A picture that takes longer is not wanted any more.
const LATE: Duration = Duration::from_secs(5);

/// What is told of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    /// It is in the window.
    Here,
    /// The panel was put away or has another size, and it ended for that.
    Away,
    /// The person ended it, or it ended by itself.
    Ended,
    /// It did not come.
    Failed,
}

/// ES-DE in our window. It goes when this is dropped.
pub struct Inside {
    ends: Sender<Sender<()>>,
}

impl Inside {
    /// Starts `program` for this place, whose size it takes. `shows` is given what it looks like, from time to time.
    pub fn start(
        program: &Path,
        nest: Nest,
        shows: impl Fn(RgbaImage) + Send + 'static,
        tell: impl Fn(News) + Send + 'static,
    ) -> Inside {
        let (ends, end) = channel();
        let program = program.to_path_buf();
        std::thread::spawn(move || {
            let said = match Guest::start(&program, HWND(nest.own as _)) {
                Some(guest) => guest.stay(&nest, &end, &shows, &tell),
                None => News::Failed,
            };
            nest.child.store(0, Ordering::Release);
            tell(said);
        });
        Inside { ends }
    }
}

impl Drop for Inside {
    /// Our window may go right after: what is in it would go with it.
    fn drop(&mut self) {
        let (out, is_out) = channel();
        if self.ends.send(out).is_ok() {
            let _ = is_out.recv_timeout(LEAVES);
        }
    }
}

/// A handle that is closed.
struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: it is ours, and nobody uses it after this.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct Guest {
    process: Handle,
    number: u32,
    /// What ends it with us. What it starts is not in it.
    tie: Handle,
    size: (i32, i32),
}

/// How large the inner part of a window is.
fn inner(window: HWND) -> (i32, i32) {
    let mut r = RECT::default();
    // SAFETY: only asks.
    let _ = unsafe { GetClientRect(window, &mut r) };
    (r.right, r.bottom)
}

/// What a window of another program shows. None when that is nothing but one colour, as before it has drawn anything.
fn picture(window: HWND) -> Option<RgbaImage> {
    /// With what the graphics card drew.
    const ALL: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);
    let (wide, high) = inner(window);
    if wide < 1 || high < 1 {
        return None;
    }
    let mut points = vec![0u8; wide as usize * high as usize * 4];
    // SAFETY: what is made is let go of in turn, and there is room for as many points as are asked for.
    let done = unsafe {
        let screen = GetDC(None);
        let on = CreateCompatibleDC(Some(screen));
        let bits = CreateCompatibleBitmap(screen, wide, high);
        let was = SelectObject(on, bits.into());
        let printed = PrintWindow(window, on, ALL).as_bool();
        SelectObject(on, was);
        let mut how = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: wide,
                // From the top.
                biHeight: -high,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let to = points.as_mut_ptr().cast();
        let lines = GetDIBits(on, bits, 0, high as u32, Some(to), &mut how, DIB_RGB_COLORS);
        let _ = DeleteObject(bits.into());
        let _ = DeleteDC(on);
        ReleaseDC(None, screen);
        printed && lines == high
    };
    let (points, _) = points.as_chunks_mut::<4>();
    for point in points.iter_mut() {
        *point = [point[2], point[1], point[0], 255];
    }
    let first = *points.first()?;
    let differs = |p: &&[u8; 4]| p.iter().zip(first).any(|(a, b)| a.abs_diff(b) > 24);
    let much = points.iter().filter(differs).count() > points.len() / 50;
    let points = points.as_flattened().to_vec();
    (done && much).then(|| RgbaImage::from_raw(wide as u32, high as u32, points))?
}

/// The same on a thread of its own: it waits for the other program, which may have much to do and is not to be ended for that.
fn take_picture(window: HWND) -> Receiver<Option<RgbaImage>> {
    let (gives, picture) = channel();
    let window = window.0 as isize;
    std::thread::spawn(move || {
        let _ = gives.send(self::picture(HWND(window as _)));
    });
    picture
}

impl Guest {
    fn start(program: &Path, own: HWND) -> Option<Guest> {
        let size = inner(own);
        if size.0 < 100 || size.1 < 100 {
            return None;
        }
        let name: Vec<u16> = program.as_os_str().encode_wide().chain([0]).collect();
        let folder = program.parent()?.as_os_str().encode_wide();
        let folder: Vec<u16> = folder.chain([0]).collect();
        // Its size is not written to its settings, nor is the other.
        let rest = format!("\" --resolution {} {} --no-update-check", size.0, size.1);
        let mut line = vec![u16::from(b'"')];
        line.extend(program.as_os_str().encode_wide());
        line.extend(rest.encode_utf16().chain([0]));
        let begin = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            // Its window is not seen before it is in ours.
            dwFlags: STARTF_USESHOWWINDOW,
            wShowWindow: SW_HIDE.0 as u16,
            ..Default::default()
        };
        let mut made = PROCESS_INFORMATION::default();
        // SAFETY: every string ends with a zero and lives through the call, and what is made is closed once.
        unsafe {
            let tie = Handle(CreateJobObjectW(None, None).ok()?);
            let how = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
            limit(&tie, how)?;
            let mut begins = |how| {
                CreateProcessW(
                    PCWSTR(name.as_ptr()),
                    Some(PWSTR(line.as_mut_ptr())),
                    None,
                    None,
                    false,
                    CREATE_SUSPENDED | how,
                    None,
                    PCWSTR(folder.as_ptr()),
                    &begin,
                    &mut made,
                )
            };
            // What ends with whoever started us, and lets nothing out of that, has it too.
            begins(CREATE_BREAKAWAY_FROM_JOB)
                .or_else(|_| begins(PROCESS_CREATION_FLAGS(0)))
                .ok()?;
            let (process, thread) = (Handle(made.hProcess), Handle(made.hThread));
            let tied = AssignProcessToJobObject(tie.0, process.0);
            if tied.is_err() || ResumeThread(thread.0) == u32::MAX {
                let _ = TerminateProcess(process.0, 1);
                return None;
            }
            // The games it starts come to the front.
            let _ = AllowSetForegroundWindow(made.dwProcessId);
            Some(Guest {
                process,
                number: made.dwProcessId,
                tie,
                size,
            })
        }
    }

    fn is_over(&self, within: Duration) -> bool {
        // SAFETY: only asks.
        unsafe { WaitForSingleObject(self.process.0, within.as_millis() as u32) == WAIT_OBJECT_0 }
    }

    /// What is asked of its window waits for its thread. One that does not answer for this long ends, and what waits goes on. It
    /// is watched until this is asked whether it had to end.
    fn watch(&self, within: Duration) -> impl FnOnce() -> bool {
        let watch = self.watcher(within);
        move || {
            let Some((done, watcher)) = watch else {
                return false;
            };
            drop(done);
            watcher.join().unwrap_or(false)
        }
    }

    fn watcher(&self, within: Duration) -> Option<(Sender<()>, JoinHandle<bool>)> {
        let mut own = HANDLE::default();
        // SAFETY: another handle to the same process, which is closed by the thread that has it.
        unsafe {
            let us = GetCurrentProcess();
            DuplicateHandle(
                us,
                self.process.0,
                us,
                &mut own,
                0,
                false,
                DUPLICATE_SAME_ACCESS,
            )
            .ok()?;
        }
        let own = own.0 as isize;
        let (done, is_done) = channel::<()>();
        let watcher = std::thread::spawn(move || {
            let process = Handle(HANDLE(own as _));
            let late = is_done.recv_timeout(within) == Err(RecvTimeoutError::Timeout);
            if late {
                // SAFETY: the handle is this thread's.
                let _ = unsafe { TerminateProcess(process.0, 1) };
            }
            late
        });
        Some((done, watcher))
    }

    /// From its first moment to its last.
    fn stay(
        self,
        nest: &Nest,
        end: &Receiver<Sender<()>>,
        shows: &impl Fn(RgbaImage),
        tell: &impl Fn(News),
    ) -> News {
        let (own, place) = (HWND(nest.own as _), HWND(nest.place as _));
        let begun = Instant::now();
        let window = loop {
            if let Some(window) = self.window() {
                break window;
            }
            if !matches!(end.try_recv(), Err(TryRecvError::Empty)) {
                return News::Away;
            }
            if begun.elapsed() > COMES || self.is_over(Duration::from_millis(4)) {
                return News::Failed;
            }
        };
        let had_to_end = self.watch(COMES);
        // SAFETY: windows that are asked and told; one that is gone does nothing.
        let frame = unsafe { GetWindowLongPtrW(window, GWL_STYLE) };
        // SAFETY: as above.
        unsafe {
            // First a part of a window by its kind, and then of this one: the other way its title stays.
            let bare = (frame & !((WS_POPUP | WS_CAPTION | WS_THICKFRAME | WS_SYSMENU).0 as isize))
                & !((WS_MINIMIZEBOX | WS_MAXIMIZEBOX).0 as isize);
            SetWindowLongPtrW(window, GWL_STYLE, bare | WS_CHILD.0 as isize);
            if SetParent(window, Some(place)).is_err() {
                return News::Failed;
            }
            self.place(window, SWP_FRAMECHANGED | SWP_SHOWWINDOW);
            self.place(place, SWP_SHOWWINDOW);
        }
        if had_to_end() || self.is_over(Duration::ZERO) {
            return News::Failed;
        }
        nest.child.store(window.0 as isize, Ordering::Release);
        tell(News::Here);
        let mut unseen: Option<Instant> = None;
        let here = Instant::now();
        let mut pictures = PICTURES.into_iter();
        let mut next = pictures.next().unwrap_or(AGAIN);
        let mut taken: Option<(Instant, Receiver<Option<RgbaImage>>)> = None;
        loop {
            match end.recv_timeout(LOOKS) {
                Err(RecvTimeoutError::Timeout) => {}
                Ok(out) => {
                    self.leave(nest, window, frame, Some(out));
                    return News::Away;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    self.leave(nest, window, frame, None);
                    return News::Away;
                }
            }
            if self.is_over(Duration::ZERO) {
                return News::Ended;
            }
            // SAFETY: only asks.
            let seen = unsafe { IsWindowVisible(own) }.as_bool();
            let since = *unseen.get_or_insert_with(Instant::now);
            if seen {
                unseen = None;
            }
            // While a game runs it only waits, and is wanted again.
            let done = !seen && since.elapsed() > UNSEEN || seen && inner(own) != self.size;
            if done && !self.plays() {
                self.leave(nest, window, frame, None);
                return News::Away;
            }
            // It makes itself a little wider while a game runs.
            if inner(window) != self.size && !self.plays() {
                self.place(window, SET_WINDOW_POS_FLAGS(0));
            }
            if let Some((since, picture)) = &taken {
                match picture.try_recv() {
                    Err(TryRecvError::Empty) => {}
                    done => {
                        // What comes late may be of something else.
                        let good = since.elapsed() < LATE;
                        done.ok()
                            .flatten()
                            .filter(|_| good)
                            .into_iter()
                            .for_each(shows);
                        taken = None;
                    }
                }
            } else if seen && here.elapsed() > next && !self.plays() {
                next = pictures.next().unwrap_or(here.elapsed() + AGAIN);
                taken = Some((Instant::now(), take_picture(window)));
            }
        }
    }

    fn place(&self, window: HWND, more: SET_WINDOW_POS_FLAGS) {
        let how = more | SWP_NOACTIVATE | SWP_NOZORDER | SWP_ASYNCWINDOWPOS;
        // SAFETY: a window that is told.
        let _ = unsafe { SetWindowPos(window, None, 0, 0, self.size.0, self.size.1, how) };
    }

    /// Its window, which was not shown yet. It makes others before it, to ask for what the graphics card can do.
    fn window(&self) -> Option<HWND> {
        struct Looks(u32, Option<HWND>);
        unsafe extern "system" fn each(window: HWND, looks: LPARAM) -> BOOL {
            // SAFETY: what `EnumWindows` was given below, which waits for this.
            unsafe {
                let looks = &mut *(looks.0 as *mut Looks);
                let mut of = 0;
                GetWindowThreadProcessId(window, Some(&mut of));
                let mut title = [0; 8];
                let long = GetWindowTextW(window, &mut title);
                if of == looks.0 && long == 5 && String::from_utf16_lossy(&title[..5]) == "ES-DE" {
                    looks.1 = Some(window);
                }
                looks.1.is_none().into()
            }
        }
        let mut looks = Looks(self.number, None);
        // SAFETY: it lives through the call.
        let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut looks as isize)) };
        looks.1
    }

    /// Whether it started something that still runs: a game.
    fn plays(&self) -> bool {
        // SAFETY: what is made is closed, and the entry is as large as it says.
        unsafe {
            let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return false;
            };
            let all = Handle(all);
            let mut one = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut there = Process32FirstW(all.0, &mut one).is_ok();
            while there {
                if one.th32ParentProcessID == self.number {
                    return true;
                }
                there = Process32NextW(all.0, &mut one).is_ok();
            }
            false
        }
    }

    /// Out of our window, and to its end; but with a game it stays, in a window as it has by itself.
    fn leave(self, nest: &Nest, window: HWND, frame: isize, out: Option<Sender<()>>) {
        let plays = self.plays();
        let had_to_end = self.watch(ENDS);
        // SAFETY: windows that are told, and our own process's things.
        unsafe {
            let _ = ShowWindowAsync(HWND(nest.place as _), SW_HIDE);
            // Not without waiting: it would be seen on the desktop for a moment.
            let _ = ShowWindow(window, SW_HIDE);
            let _ = SetParent(window, None);
            SetWindowLongPtrW(window, GWL_STYLE, frame & !(WS_VISIBLE.0 as isize));
            if plays {
                let how = SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_ASYNCWINDOWPOS;
                let mut r = RECT {
                    left: 0,
                    top: 0,
                    right: self.size.0,
                    bottom: self.size.1,
                };
                let _ = AdjustWindowRectEx(
                    &mut r,
                    WINDOW_STYLE(frame as u32),
                    false,
                    WINDOW_EX_STYLE(0),
                );
                let (wide, high) = (r.right - r.left, r.bottom - r.top);
                let _ = SetWindowPos(window, Some(HWND_BOTTOM), 60, 60, wide, high, how);
            }
            had_to_end();
            // From here on it ends by itself, or stays: this process may be gone before it has written everything down.
            let _ = limit(&self.tie, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK);
            if !plays {
                let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            if let Some(out) = out {
                let _ = out.send(());
            }
            if !plays && !self.is_over(ENDS) {
                let _ = TerminateProcess(self.process.0, 1);
            }
        }
    }
}

/// # Safety
/// The job is one of ours.
unsafe fn limit(tie: &Handle, how: JOB_OBJECT_LIMIT) -> Option<()> {
    let mut all = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    all.BasicLimitInformation.LimitFlags = how;
    let long = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
    let all = (&raw const all).cast::<c_void>();
    // SAFETY: it is as long as it says.
    unsafe { SetInformationJobObject(tie.0, JobObjectExtendedLimitInformation, all, long) }.ok()
}

const ID: usize = 2;

/// Where ES-DE is in our window.
#[derive(Clone)]
pub struct Nest {
    own: isize,
    /// What it stands in. What we draw is not in our window but over it, so that this one has to be drawn by itself.
    place: isize,
    /// Its window, while it is there.
    child: Arc<AtomicIsize>,
}

impl Nest {
    /// In our window, which hands the keyboard on whenever it gets it. None when Windows does not let it.
    pub fn new(own: u64) -> Option<Nest> {
        let own = HWND(own as usize as _);
        let child = Arc::new(AtomicIsize::new(0));
        // SAFETY: the window is this thread's; what it is given is taken back when it goes, or here when it was not taken. The
        // other one goes with it.
        unsafe {
            let place = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOPARENTNOTIFY,
                w!("STATIC"),
                w!(""),
                WS_CHILD | WS_CLIPCHILDREN,
                0,
                0,
                1,
                1,
                Some(own),
                None,
                None,
                None,
            )
            .ok()?;
            SetLayeredWindowAttributes(place, COLORREF(0), 255, LWA_ALPHA).ok()?;
            let given = Arc::into_raw(child.clone());
            if !SetWindowSubclass(own, Some(passes), ID, given as usize).as_bool() {
                drop(Arc::from_raw(given));
                return None;
            }
            Some(Nest {
                own: own.0 as isize,
                place: place.0 as isize,
                child,
            })
        }
    }

    /// The keyboard is in ours already.
    pub fn pass_keys(&self) {
        let child = HWND(self.child.load(Ordering::Acquire) as _);
        // SAFETY: only for a window that is a part of ours, on our window's thread.
        unsafe {
            if !child.is_invalid() && GetForegroundWindow() == HWND(self.own as _) {
                let _ = SetFocus(Some(child));
            }
        }
    }

    /// Whether our window can be seen.
    pub fn is_seen(&self) -> bool {
        // SAFETY: only asks.
        unsafe { IsWindowVisible(HWND(self.own as _)) }.as_bool()
    }
}

unsafe extern "system" fn passes(
    own: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    child: usize,
) -> LRESULT {
    let child = child as *const AtomicIsize;
    // SAFETY: `child` lives until the window's last message.
    unsafe {
        let said = DefSubclassProc(own, message, w, l);
        match message {
            WM_SETFOCUS => {
                let child = HWND((*child).load(Ordering::Acquire) as _);
                if !child.is_invalid() {
                    let _ = SetFocus(Some(child));
                }
            }
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(own, Some(passes), ID);
                drop(Arc::from_raw(child));
            }
            _ => {}
        }
        said
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Outside of every screen: nobody sees it.
    fn window() -> HWND {
        let how = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let (at, kind) = (-30000, WS_POPUP | WS_VISIBLE);
        // SAFETY: a window of a kind that Windows has, which goes with the thread.
        unsafe {
            CreateWindowExW(
                how,
                w!("STATIC"),
                w!(""),
                kind,
                at,
                at,
                1470,
                828,
                None,
                None,
                None,
                None,
            )
            .unwrap()
        }
    }

    #[test]
    fn a_window_of_one_colour_is_no_picture() {
        assert!(picture(window()).is_none());
        assert!(picture(HWND::default()).is_none());
    }

    /// Writes what it looks like to the folder in `FT_INTO`.
    #[test]
    #[ignore = "starts the ES-DE in FT_ES_DE"]
    fn it_has_a_picture() {
        let of = |name| {
            std::env::var_os(name)
                .map(std::path::PathBuf::from)
                .unwrap()
        };
        let folder = crate::kept::Folder::new(&of("FT_INTO"));
        let nest = Nest::new(window().0 as usize as u64).unwrap();
        let (shows, shown) = channel();
        let (tells, _told) = channel();
        let inside = Inside::start(
            &of("FT_ES_DE"),
            nest,
            move |picture| drop(shows.send(picture)),
            move |said| tells.send(said).unwrap_or_default(),
        );
        let begun = Instant::now();
        let picture = loop {
            let mut one = MSG::default();
            // SAFETY: what is for the windows of this thread.
            unsafe {
                while PeekMessageW(&mut one, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&one);
                }
            }
            if let Ok(picture) = shown.recv_timeout(Duration::from_millis(10)) {
                break picture;
            }
            assert!(begun.elapsed() < Duration::from_secs(25));
        };
        folder.put_es_de(&picture).unwrap();
        assert_eq!(picture.dimensions(), (1470, 828));
        drop(inside);
    }
}
