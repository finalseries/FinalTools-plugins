//! ES-DE in our window: another program, whose window becomes a part of ours for as long as the panel is there.
//!
//! It is looked after on a thread of its own, since what is asked of its window waits for it. It ends with this process
//! whatever happens to that, but for the time in which it plays a game: the emulator is ES-DE's, and is not to be lost. Then it
//! gets its own window back.
//!
//! To start takes it seconds. So while the panel is put away it only sleeps: no part of it runs, nothing of it is seen or heard,
//! and it is back at once.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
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
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_F13};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::esde::Lean;

/// How long its window may take to come. It is there at once, unless the computer has much else to do.
const COMES: Duration = Duration::from_secs(20);
/// How often it is looked after.
const LOOKS: Duration = Duration::from_millis(250);
/// Out of sight for this long, it sleeps: it would go on to draw and to sound.
const UNSEEN: Duration = Duration::from_millis(900);
/// How long it may take to write down what it has to when it ends.
const ENDS: Duration = Duration::from_secs(5);
/// How long the end of our window waits until the other one is out of it.
const LEAVES: Duration = Duration::from_millis(700);

/// How long it sleeps before it ends after all: it has its memory, and that of the graphics card.
const SLEEPS: Duration = Duration::from_secs(30 * 60);
/// It takes the time for which it slept for one in which nobody touched it. After this long it may begin with its screen saver.
const DOZES: Duration = Duration::from_secs(20);
/// How long it may take to be there again. One that takes longer is started anew.
const WAKES: Duration = Duration::from_secs(3);
/// How long it is waited for what may have changed while it slept, before it is shown and that is still looked for.
const CHANGED: Duration = Duration::from_millis(150);
/// How long it may read its games before it is shown in any case.
const READS: Duration = Duration::from_secs(6);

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
    /// The panel was put away, and it sleeps.
    Asleep,
    /// The panel has another size, it slept for long, or there is something new for it to read: it ended for that.
    Away,
    /// The person ended it, or it ended by itself.
    Ended,
    /// It did not come.
    Failed,
}

/// What the thread that looks after it is told.
enum Word {
    /// It is to go. It is answered once it is out of our window.
    Go(Sender<()>),
    /// The panel is shown.
    Seen,
}

/// What is started, and how.
pub struct Start {
    pub program: PathBuf,
    /// Where it comes from sooner, if it does.
    pub lean: Option<Lean>,
}

/// ES-DE in our window. It goes when this is dropped.
pub struct Inside {
    words: Sender<Word>,
}

impl Inside {
    /// Starts it for this place, whose size it takes. `start` is asked on another thread. `shows` is given what it looks like,
    /// from time to time.
    pub fn start(
        start: impl FnOnce() -> Start + Send + 'static,
        nest: Nest,
        shows: impl Fn(RgbaImage) + Send + 'static,
        tell: impl Fn(News) + Send + 'static,
    ) -> Inside {
        let (words, hears) = channel();
        nest.hears(words.clone());
        std::thread::spawn(move || {
            let said = match Guest::start(start(), HWND(nest.own as _)) {
                Some(guest) => guest.stay(&nest, &hears, &shows, &tell),
                None => News::Failed,
            };
            nest.put(None);
            tell(said);
        });
        Inside { words }
    }
}

impl Drop for Inside {
    /// Our window may go right after: what is in it would go with it.
    fn drop(&mut self) {
        let (out, is_out) = channel();
        if self.words.send(Word::Go(out)).is_ok() {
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
    with: Start,
}

/// What became of it while it slept.
enum Slept {
    /// It is in our window again. What may have changed is still looked for when that takes long.
    Woke(Option<Receiver<bool>>),
    Ended,
    /// It is to go, and whoever wants that is to be told.
    Goes(Option<Sender<()>>),
}

/// Whether nothing is heard for now, or why it is to go.
fn hear(word: Result<Word, RecvTimeoutError>) -> Result<(), Option<Sender<()>>> {
    match word {
        Ok(Word::Go(out)) => Err(Some(out)),
        Err(RecvTimeoutError::Disconnected) => Err(None),
        Ok(Word::Seen) | Err(RecvTimeoutError::Timeout) => Ok(()),
    }
}

#[link(name = "ntdll", kind = "raw-dylib")]
extern "system" {
    /// Every thread of a process stands still until the other one. They are not in the kit, and as old as Windows XP.
    fn NtSuspendProcess(process: HANDLE) -> i32;
    fn NtResumeProcess(process: HANDLE) -> i32;
}

/// What it would find if it started now, told by a thread of its own: a drive may take long to answer.
fn stamp(program: &Path) -> Receiver<u64> {
    let (gives, stamp) = channel();
    let program = program.to_path_buf();
    std::thread::spawn(move || {
        let _ = gives.send(crate::esde::stamp(&program));
    });
    stamp
}

/// Whether that is another one by now, told by a thread of its own as well.
fn changed(before: Receiver<u64>, now: impl FnOnce() -> u64 + Send + 'static) -> Receiver<bool> {
    let (gives, changed) = channel();
    std::thread::spawn(move || {
        let before = before.recv();
        let _ = gives.send(before.is_ok_and(|before| before != now()));
    });
    changed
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
    fn start(with: Start, own: HWND) -> Option<Guest> {
        let program = &with.program;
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
        line.extend(rest.encode_utf16());
        if let Some(lean) = &with.lean {
            // It is there before its own first picture would be.
            line.extend(" --no-splash --home \"".encode_utf16());
            line.extend(lean.home.as_os_str().encode_wide());
            line.push(u16::from(b'"'));
        }
        line.push(0);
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
                with,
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
        words: &Receiver<Word>,
        shows: &impl Fn(RgbaImage),
        tell: &impl Fn(News),
    ) -> News {
        let own = HWND(nest.own as _);
        let begun = Instant::now();
        let window = loop {
            if let Some(window) = self.window() {
                break window;
            }
            if !matches!(words.try_recv(), Err(TryRecvError::Empty) | Ok(Word::Seen)) {
                return News::Away;
            }
            if begun.elapsed() > COMES || self.is_over(Duration::from_millis(4)) {
                return News::Failed;
            }
        };
        // SAFETY: only asks.
        let frame = unsafe { GetWindowLongPtrW(window, GWL_STYLE) };
        let had_to_end = self.watch(COMES);
        let is_in = self.nestle(nest, window, frame);
        if had_to_end() || !is_in || self.is_over(Duration::ZERO) {
            return News::Failed;
        }
        // It is black until it has read everything.
        let begun = Instant::now();
        while self.with.lean.as_ref().is_some_and(|l| !l.is_ready()) && begun.elapsed() < READS {
            if let Err(out) = hear(words.recv_timeout(Duration::from_millis(10))) {
                self.leave(nest, window, frame, out);
                return News::Away;
            }
            if self.is_over(Duration::ZERO) {
                return News::Ended;
            }
        }
        self.show(nest, window);
        tell(News::Here);
        let mut unseen: Option<Instant> = None;
        let here = Instant::now();
        let mut pictures = PICTURES.into_iter();
        let mut next = pictures.next().unwrap_or(AGAIN);
        let mut taken: Option<(Instant, Receiver<Option<RgbaImage>>)> = None;
        let mut late: Option<Receiver<bool>> = None;
        let mut stale = false;
        loop {
            if let Err(out) = hear(words.recv_timeout(LOOKS)) {
                self.leave(nest, window, frame, out);
                return News::Away;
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
            let (rests, other) = (!seen && since.elapsed() > UNSEEN, inner(own) != self.size);
            if (rests || seen && other) && !self.plays() {
                // While it is not known what changed, it is not to be taken for the same from here on.
                let slept = match rests && !other && late.is_none() {
                    true => self.sleep(nest, window, frame, words, tell),
                    false => Slept::Goes(None),
                };
                match slept {
                    Slept::Woke(still) => {
                        tell(News::Here);
                        late = still;
                        unseen = None;
                        // One that was begun waited for it, and is of something in between.
                        taken = None;
                        next = here.elapsed() + AGAIN;
                        continue;
                    }
                    Slept::Ended => return News::Away,
                    Slept::Goes(out) => {
                        self.leave(nest, window, frame, out);
                        return News::Away;
                    }
                }
            }
            match late.as_ref().map(Receiver::try_recv) {
                None | Some(Err(TryRecvError::Empty)) => {}
                Some(said) => (late, stale) = (None, said == Ok(true)),
            }
            // Not in the middle of a game.
            if stale && !self.plays() {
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

    /// Makes its window a part of ours, which is not seen yet. Whether it is.
    fn nestle(&self, nest: &Nest, window: HWND, frame: isize) -> bool {
        // First a part of a window by its kind, and then of this one: the other way its title stays.
        let bare = (frame & !((WS_POPUP | WS_CAPTION | WS_THICKFRAME | WS_SYSMENU).0 as isize))
            & !((WS_MINIMIZEBOX | WS_MAXIMIZEBOX).0 as isize);
        // SAFETY: windows that are told; one that is gone does nothing.
        let is_in = unsafe {
            SetWindowLongPtrW(window, GWL_STYLE, bare | WS_CHILD.0 as isize);
            SetParent(window, Some(HWND(nest.place as _))).is_ok()
        };
        if is_in {
            self.place(window, SWP_FRAMECHANGED | SWP_SHOWWINDOW);
        }
        is_in
    }

    /// Lets it be seen, and have the keyboard.
    fn show(&self, nest: &Nest, window: HWND) {
        self.place(HWND(nest.place as _), SWP_SHOWWINDOW);
        nest.put(Some(window));
    }

    /// Takes its window out of ours, to where no window is ever seen, or to the desktop.
    fn take_out(&self, nest: &Nest, window: HWND, frame: isize, to: Option<HWND>) {
        nest.put(None);
        // SAFETY: windows that are told.
        unsafe {
            let _ = ShowWindowAsync(HWND(nest.place as _), SW_HIDE);
            // Not without waiting: it would be seen on the desktop for a moment.
            let _ = ShowWindow(window, SW_HIDE);
            let _ = SetParent(window, to);
            SetWindowLongPtrW(window, GWL_STYLE, frame & !(WS_VISIBLE.0 as isize));
        }
    }

    /// Stands still until the panel is seen again. Its window may not be in ours for that, which would wait for it, nor on the
    /// desktop: there are programs that tell every window something, and wait for all of them.
    fn sleep(
        &self,
        nest: &Nest,
        window: HWND,
        frame: isize,
        words: &Receiver<Word>,
        tell: &impl Fn(News),
    ) -> Slept {
        let had_to_end = self.watch(ENDS);
        self.take_out(nest, window, frame, Some(HWND_MESSAGE));
        if had_to_end() {
            return Slept::Ended;
        }
        // It answered just now, between two of its pictures: it is not in the middle of writing down how long a game was played.
        // SAFETY: the process is ours to stop.
        if unsafe { NtSuspendProcess(self.process.0) } < 0 {
            return Slept::Goes(None);
        }
        let begun = Instant::now();
        let before = stamp(&self.with.program);
        tell(News::Asleep);
        let own = HWND(nest.own as _);
        let out = loop {
            // SAFETY: only asks.
            if unsafe { IsWindowVisible(own) }.as_bool() {
                break None;
            }
            if self.is_over(Duration::ZERO) {
                return Slept::Ended;
            }
            match hear(words.recv_timeout(LOOKS)) {
                Ok(()) if begun.elapsed() < SLEEPS => {}
                Ok(()) => break Some(None),
                Err(out) => break Some(out),
            }
        };
        // SAFETY: as above. It was stopped once.
        unsafe { NtResumeProcess(self.process.0) };
        if let Some(out) = out {
            return Slept::Goes(out);
        }
        if inner(own) != self.size {
            return Slept::Goes(None);
        }
        let program = self.with.program.clone();
        let changed = changed(before, move || crate::esde::stamp(&program));
        let had_to_end = self.watch(WAKES);
        if begun.elapsed() > DOZES {
            stir(window);
        }
        let is_in = self.nestle(nest, window, frame);
        if had_to_end() || !is_in || self.is_over(Duration::ZERO) {
            return Slept::Ended;
        }
        let late = match changed.recv_timeout(CHANGED) {
            Ok(true) => return Slept::Goes(None),
            Ok(false) => None,
            Err(_) => Some(changed),
        };
        self.show(nest, window);
        Slept::Woke(late)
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
        self.take_out(nest, window, frame, None);
        // SAFETY: windows that are told, and our own process's things.
        unsafe {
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

/// Ends the screen saver that it begins with when it slept for long. That comes with its first picture, and goes with any key:
/// this one is on no keyboard that is made today, and nothing else of ES-DE's listens to it.
fn stir(window: HWND) {
    const KEY: WPARAM = WPARAM(VK_F13.0 as usize);
    const DOWN: isize = 1 | 0x64 << 16;
    // SAFETY: a window that is told. It answers once for every picture.
    unsafe {
        for _ in 0..3 {
            SendMessageW(window, WM_NULL, None, None);
        }
        let _ = PostMessageW(Some(window), WM_KEYDOWN, KEY, LPARAM(DOWN));
        let _ = PostMessageW(Some(window), WM_KEYUP, KEY, LPARAM(DOWN | 0xc000_0000));
        for _ in 0..2 {
            SendMessageW(window, WM_NULL, None, None);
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
    with: Arc<With>,
}

/// What our window has to know of it.
#[derive(Default)]
struct With {
    /// Its window, while it is there.
    child: AtomicIsize,
    /// Who is told that ours is shown.
    words: Mutex<Option<Sender<Word>>>,
}

impl Nest {
    /// In our window, which hands the keyboard on whenever it gets it. None when Windows does not let it.
    pub fn new(own: u64) -> Option<Nest> {
        let own = HWND(own as usize as _);
        let with = Arc::new(With::default());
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
            let given = Arc::into_raw(with.clone());
            if !SetWindowSubclass(own, Some(passes), ID, given as usize).as_bool() {
                drop(Arc::from_raw(given));
                return None;
            }
            Some(Nest {
                own: own.0 as isize,
                place: place.0 as isize,
                with,
            })
        }
    }

    fn hears(&self, words: Sender<Word>) {
        let last = self.with.words.lock();
        *last.unwrap_or_else(PoisonError::into_inner) = Some(words);
    }

    fn put(&self, child: Option<HWND>) {
        let child = child.map_or(0, |c| c.0 as isize);
        self.with.child.store(child, Ordering::Release);
    }

    /// The keyboard is in ours already.
    pub fn pass_keys(&self) {
        let child = HWND(self.with.child.load(Ordering::Acquire) as _);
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
    with: usize,
) -> LRESULT {
    let with = with as *const With;
    // SAFETY: `with` lives until the window's last message, and that one has what Windows says it has.
    unsafe {
        let said = DefSubclassProc(own, message, w, l);
        match message {
            WM_SETFOCUS => {
                let child = HWND((*with).child.load(Ordering::Acquire) as _);
                if !child.is_invalid() {
                    let _ = SetFocus(Some(child));
                }
            }
            WM_WINDOWPOSCHANGED if (*(l.0 as *const WINDOWPOS)).flags.contains(SWP_SHOWWINDOW) => {
                let words = (*with).words.lock();
                if let Some(words) = &*words.unwrap_or_else(PoisonError::into_inner) {
                    let _ = words.send(Word::Seen);
                }
            }
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(own, Some(passes), ID);
                drop(Arc::from_raw(with));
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

    fn of(name: &str) -> PathBuf {
        PathBuf::from(std::env::var_os(name).unwrap())
    }

    /// The one in `FT_ES_DE`, with what is the plug-in's in `FT_INTO`.
    fn start() -> Start {
        let (program, home) = (of("FT_ES_DE"), of("FT_INTO").join("es-de"));
        Start {
            lean: Lean::make(&program, &home),
            program,
        }
    }

    /// What comes, while this thread's windows get what is for them.
    fn wait<T>(comes: &Receiver<T>, within: Duration) -> Option<T> {
        let begun = Instant::now();
        while begun.elapsed() < within {
            let mut one = MSG::default();
            // SAFETY: what is for the windows of this thread.
            unsafe {
                while PeekMessageW(&mut one, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&one);
                }
            }
            if let Ok(what) = comes.recv_timeout(Duration::from_millis(2)) {
                return Some(what);
            }
        }
        None
    }

    #[test]
    fn what_changed_is_told_however_long_it_takes() {
        for (now, differs) in [(1, false), (2, true)] {
            let (gives, before) = channel();
            let changed = changed(before, move || {
                std::thread::sleep(Duration::from_millis(40));
                now
            });
            assert!(changed.recv_timeout(Duration::from_millis(5)).is_err());
            gives.send(1).unwrap();
            assert_eq!(changed.recv_timeout(Duration::from_secs(5)), Ok(differs));
        }
    }

    /// Writes what it looks like to the folder in `FT_INTO`.
    #[test]
    #[ignore = "starts the ES-DE in FT_ES_DE"]
    fn it_has_a_picture() {
        let folder = crate::kept::Folder::new(&of("FT_INTO"));
        let nest = Nest::new(window().0 as usize as u64).unwrap();
        let (shows, shown) = channel();
        let shows = move |picture| drop(shows.send(picture));
        let inside = Inside::start(start, nest, shows, |_| {});
        let picture = wait(&shown, Duration::from_secs(25)).unwrap();
        folder.put_es_de(&picture).unwrap();
        assert_eq!(picture.dimensions(), (1470, 828));
        drop(inside);
    }

    /// The panel is put away and comes again. `FT_ES_DE` is one that may be written to. What it looks like afterwards is in
    /// `FT_INTO`. With `FT_LONG` it sleeps for that many seconds.
    #[test]
    #[ignore = "starts the ES-DE in FT_ES_DE"]
    fn it_sleeps_while_the_panel_is_away_and_is_back_at_once() {
        let own = window();
        let nest = Nest::new(own.0 as usize as u64).unwrap();
        let (tells, told) = channel();
        let begin = |tells: Sender<News>| {
            let tell = move |said| tells.send(said).unwrap_or_default();
            (
                Instant::now(),
                Inside::start(start, nest.clone(), |_| {}, tell),
            )
        };
        let show = |on| {
            // SAFETY: a window of this thread.
            let _ = unsafe { ShowWindow(own, if on { SW_SHOWNA } else { SW_HIDE }) };
            Instant::now()
        };
        let soon = Duration::from_secs(15);
        let (begun, inside) = begin(tells.clone());
        assert_eq!(wait(&told, soon), Some(News::Here));
        println!("there after {:?}", begun.elapsed());
        let child = || HWND(nest.with.child.load(Ordering::Acquire) as _);
        let window = child();
        let (_, never) = channel::<()>();
        let long = std::env::var("FT_LONG").map_or(1, |l| l.parse().unwrap());
        for (n, long) in [1, 1, 1, long].into_iter().enumerate() {
            wait(&never, Duration::from_secs(1));
            show(false);
            assert_eq!(wait(&told, soon), Some(News::Asleep));
            // SAFETY: only asks.
            assert!(child().is_invalid() && !unsafe { IsWindowVisible(window) }.as_bool());
            wait(&never, Duration::from_secs(long));
            let begun = show(true);
            assert_eq!(wait(&told, soon), Some(News::Here));
            println!("back after {:?}", begun.elapsed());
            assert_eq!(child(), window);
            wait(&never, Duration::from_millis(300));
            let picture = picture(window).expect("it draws");
            picture
                .save(of("FT_INTO").join(format!("back-{n}.png")))
                .unwrap();
        }

        // Something new: it is another one then.
        show(false);
        assert_eq!(wait(&told, soon), Some(News::Asleep));
        wait(&never, Duration::from_millis(300));
        let lists = of("FT_ES_DE").with_file_name("ES-DE").join("gamelists");
        std::fs::create_dir_all(lists.join("a-test")).unwrap();
        std::fs::write(lists.join("a-test/gamelist.xml"), "<gameList/>").unwrap();
        show(true);
        assert_eq!(wait(&told, soon), Some(News::Away));
        std::fs::remove_dir_all(lists.join("a-test")).unwrap();
        drop(inside);

        // It ends from its sleep.
        let (_, inside) = begin(tells);
        assert_eq!(wait(&told, soon), Some(News::Here));
        show(false);
        assert_eq!(wait(&told, soon), Some(News::Asleep));
        let begun = Instant::now();
        drop(inside);
        println!("out after {:?}", begun.elapsed());
        assert!(begun.elapsed() < LEAVES);
        assert_eq!(wait(&told, soon), Some(News::Away));
    }
}
