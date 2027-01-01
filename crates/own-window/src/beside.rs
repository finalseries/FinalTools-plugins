//! The panel and the window beside each other: two processes of one program. The panel's ends with it, so the window is a
//! process of its own, which FinalTools does not end. There is one at most. While it is there it has an event with a name,
//! and the panel sets that when it has something for it.

use std::ffi::OsString;
use std::mem::size_of;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::{outlive, Remote};
use lang::tr;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    CreateEventW, OpenEventW, OpenProcess, QueryFullProcessImageNameW, SetEvent,
    WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
use windows_core::{HSTRING, PWSTR};

/// A plug-in's folder, with the plug-in's id.
#[derive(Clone, Debug)]
pub struct Place {
    pub plugin: &'static str,
    pub folder: PathBuf,
}

/// What starts the program as the window. The plug-in's folder and FinalTools' program come after it.
pub const WINDOW: &str = "--window";

/// How long a window may take to come up.
const UP: Duration = Duration::from_secs(10);
/// What was typed before the panel opened is on its way for about this long.
const TYPED: Duration = Duration::from_millis(200);

/// Closed when it is dropped.
struct Handle(HANDLE);

// SAFETY: the handles of events may be used from any thread.
unsafe impl Send for Handle {}
// SAFETY: as above.
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: it is valid, and nothing uses it any more.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// One for each folder, so that a FinalTools run for work on it has its own.
fn name(place: &Place) -> HSTRING {
    let path = place.folder.to_string_lossy().to_lowercase();
    // FNV-1a, which is the same in every version of the program.
    let hash = path.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    HSTRING::from(format!("Local\\FinalTools.{}.{hash:016x}", place.plugin))
}

/// Tells the window that there is something for it. Whether there is a window.
pub fn tell(place: &Place) -> bool {
    // SAFETY: the name lives through the call, and the handle is closed when it is dropped. The window may come to the
    // front, which FinalTools let this process do.
    unsafe {
        let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, &name(place)).map(Handle) else {
            return false;
        };
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        SetEvent(event.0).is_ok()
    }
}

/// The window's side: `each` is called on a thread of its own whenever it is told. None when there is another window.
/// It counts as gone once what comes back is dropped.
pub fn listen(place: &Place, each: impl Fn() + Send + 'static) -> Option<Listening> {
    if tell(place) {
        return None;
    }
    // SAFETY: the name lives through the call, and nothing is between it and the look at how it went.
    let (event, how) = unsafe {
        let event = CreateEventW(None, false, false, &name(place));
        (event, GetLastError())
    };
    let event = Arc::new(Handle(event.ok()?));
    // Another one was started at the same time, and was first.
    if how == ERROR_ALREADY_EXISTS {
        tell(place);
        return None;
    }
    let gone = Arc::new(AtomicBool::new(false));
    let (own, over) = (event.clone(), gone.clone());
    let thread = std::thread::spawn(move || loop {
        // SAFETY: the thread keeps the handle open.
        unsafe { WaitForSingleObject(own.0, INFINITE) };
        if over.load(Ordering::Relaxed) {
            return;
        }
        each();
    });
    Some(Listening {
        event,
        gone,
        thread: Some(thread),
    })
}

pub struct Listening {
    event: Arc<Handle>,
    gone: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.gone.store(true, Ordering::Relaxed);
        // SAFETY: the handle is open. The thread lets go of it then.
        let told = unsafe { SetEvent(self.event.0) }.is_ok();
        // As long as the thread has the event, who looks for a window finds one. `each` may be what drops this.
        let thread = self.thread.take();
        let thread = thread.filter(|t| told && t.thread().id() != std::thread::current().id());
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }
}

// Close and Notify carry no opening ID. Finish sending before the panel can be reused.
static HANDOFF: Mutex<()> = Mutex::new(());

pub fn cancel_leave(stay: &AtomicBool) {
    let _guard = HANDOFF.lock().unwrap_or_else(PoisonError::into_inner);
    stay.store(true, Ordering::Relaxed);
}

/// Brings the window up, or starts it, and closes the panel once it is there. `stay` keeps the panel open.
pub fn leave(place: &Place, remote: Remote, stay: Arc<AtomicBool>) -> bool {
    if !tell(place) && start(place).is_err() {
        return false;
    }
    let place = place.clone();
    std::thread::spawn(move || {
        let end = Instant::now() + UP;
        let started = loop {
            if stay.load(Ordering::Relaxed) {
                return;
            }
            if tell(&place) {
                break true;
            }
            if Instant::now() > end {
                break false;
            }
            std::thread::sleep(Duration::from_millis(30));
        };
        if started {
            std::thread::sleep(TYPED);
        }
        let _guard = HANDOFF.lock().unwrap_or_else(PoisonError::into_inner);
        if stay.load(Ordering::Relaxed) {
            return;
        }
        if !started {
            remote.notify(
                tr!(
                    "大窗口没有打开，可以先用小面板",
                    "The window didn’t open. Use the panel for now"
                ),
                Level::Error,
            );
        } else if tell(&place) {
            remote.close();
        } else {
            remote.notify(
                tr!(
                    "大窗口又关上了，可以先用小面板",
                    "The window closed again. Use the panel for now"
                ),
                Level::Error,
            );
        }
    });
    true
}

fn start(place: &Place) -> std::io::Result<()> {
    let mut command = Command::new(std::env::current_exe()?);
    command.arg(WINDOW).arg(&place.folder);
    command.arg(host().unwrap_or_default());
    command.env(lang::VARIABLE, lang::tag());
    // Its working folder is held open for as long as it runs: not one that the store or a removal wants to move.
    command.current_dir(std::env::temp_dir());
    let child = outlive(&mut command, 0).spawn()?;
    // SAFETY: takes no pointer.
    let _ = unsafe { AllowSetForegroundWindow(child.id()) };
    Ok(())
}

/// FinalTools' program: the one that started this one.
fn host() -> Option<PathBuf> {
    // SAFETY: the list says how long each entry is, which lives through the calls, and each handle is closed when it is
    // dropped. At most `length` characters are written to `path`.
    unsafe {
        let all = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?);
        let mut one = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut there = Process32FirstW(all.0, &mut one).is_ok();
        while there && one.th32ProcessID != std::process::id() {
            there = Process32NextW(all.0, &mut one).is_ok();
        }
        let parent = there.then_some(one.th32ParentProcessID)?;
        let parent = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, parent).ok()?);
        let mut path = [0u16; 1024];
        let mut length = path.len() as u32;
        let to = PWSTR(path.as_mut_ptr());
        QueryFullProcessImageNameW(parent.0, PROCESS_NAME_WIN32, to, &mut length).ok()?;
        Some(OsString::from_wide(&path[..length as usize]).into())
    }
}

/// Brings FinalTools' input window up, as starting it a second time does. Whether it was started.
pub fn summon(host: &Path, place: &Place) -> bool {
    if !host.is_file() {
        return false;
    }
    let mut command = Command::new(host);
    // The plug-in's folder is in `plugin-data` in FinalTools' own. Told of the one it uses anyway it would take
    // itself for a run for work on it.
    let data = place.folder.parent().and_then(Path::parent);
    let usual = std::env::var_os("LOCALAPPDATA")
        .map(|local| Path::new(&local).join("FinalTools").join("launcher"));
    if let Some(data) = data.filter(|d| Some(*d) != usual.as_deref()) {
        command.arg("--data-dir").arg(data);
    }
    let Ok(child) = command.spawn() else {
        return false;
    };
    // SAFETY: takes no pointer.
    let _ = unsafe { AllowSetForegroundWindow(child.id()) };
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    /// Nothing is written there: it only gives a name.
    fn new() -> Place {
        use std::sync::atomic::AtomicU32;
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let folder = format!("Z:\\{}-{next}", std::process::id()).into();
        Place {
            plugin: "test",
            folder,
        }
    }

    #[test]
    fn there_is_one_window_and_it_hears_of_each_question() {
        let place = new();
        assert!(!tell(&place), "there is none");
        let (tx, rx) = channel();
        let own = listen(&place, move || tx.send(()).unwrap()).unwrap();
        assert!(tell(&place));
        let long = Duration::from_secs(5);
        rx.recv_timeout(long).unwrap();
        assert!(listen(&place, || ()).is_none(), "the first is told");
        rx.recv_timeout(long).unwrap();
        drop(own);
        assert!(rx.recv_timeout(long).is_err(), "its thread is over");
        assert!(!tell(&place));
    }

    #[test]
    fn a_window_that_is_closed_is_gone_at_once() {
        let place = new();
        for _ in 0..200 {
            drop(listen(&place, || ()).expect("the one before is gone"));
        }
    }

    #[test]
    fn of_two_that_start_at_the_same_time_one_is_the_window() {
        for _ in 0..50 {
            let place = new();
            let both = std::sync::Barrier::new(2);
            let start = || {
                both.wait();
                listen(&place, || ())
            };
            let (one, other) = std::thread::scope(|s| {
                let other = s.spawn(start);
                (start(), other.join().unwrap())
            });
            assert!(one.is_some() != other.is_some());
        }
    }

    #[test]
    fn the_program_that_started_this_one_is_found() {
        assert!(host().is_some_and(|h| h.is_file()));
        assert!(!summon(Path::new("Z:\\none.exe"), &new()));
    }
}
