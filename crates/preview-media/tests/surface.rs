//! What is seen, in the process with the window: a surface of the process that plays, taken over.
#![cfg(windows)]

mod common;

use std::os::windows::io::AsRawHandle;
use std::time::{Duration, Instant};

use common::*;
use safe_read::play::Command;
use safe_read::Play;
use windows::core::{w, IUnknown};
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
use windows::Win32::UI::WindowsAndMessaging::*;

/// A window nobody sees, and what is on it.
struct Window {
    window: HWND,
    device: IDCompositionDevice,
    visual: IDCompositionVisual,
    _target: IDCompositionTarget,
}

impl Window {
    fn new() -> Window {
        // SAFETY: only calls to Windows, with what is made here.
        unsafe {
            let how = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let window = CreateWindowExW(
                how,
                w!("STATIC"),
                None,
                WS_POPUP | WS_VISIBLE,
                -5_000,
                -5_000,
                640,
                360,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let device: IDCompositionDevice = DCompositionCreateDevice(None).unwrap();
            let target = device.CreateTargetForHwnd(window, true).unwrap();
            let visual = device.CreateVisual().unwrap();
            target.SetRoot(&visual).unwrap();
            Window {
                window,
                device,
                visual,
                _target: target,
            }
        }
    }

    fn put(&self, play: Option<&Play>) {
        // SAFETY: as above. The handle is open as long as what plays is there.
        unsafe {
            let surface = play.map(|play| {
                let picture = play.picture().expect("a picture");
                let picture = HANDLE(picture.as_raw_handle());
                self.device.CreateSurfaceFromHandle(picture).unwrap()
            });
            let surface: Option<IUnknown> = surface;
            self.visual.SetContent(surface.as_ref()).unwrap();
            self.device.Commit().unwrap();
            self.device.WaitForCommitCompletion().unwrap();
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: it was made by this thread.
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

fn handles() -> u32 {
    let mut count = 0;
    // SAFETY: `count` outlives the call.
    unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) }.unwrap();
    count
}

/// All in one: how many processes and handles there are is of the whole process.
#[test]
fn it_is_let_go_with_the_file() {
    if !has_player() {
        return;
    }
    let window = Window::new();
    let preview = Preview::new();
    let mut counts = Vec::new();
    for _ in 0..24 {
        let play = preview.play(sample("film.mp4"));
        window.put(Some(&play));
        start(&play);
        wait("it goes on", || play.now().at > 100_000);
        window.put(None);
        drop(play);
        counts.push(handles());
    }
    // Some of it is made once and kept.
    let (first, last) = (counts[8], counts[23]);
    assert!(last <= first + 4, "{counts:?}");

    // It ends at once, and what was seen last is there still.
    let play = preview.play(sample("film.mp4"));
    start(&play);
    wait("it goes on", || play.now().at > 100_000);
    let since = Instant::now();
    preview.previewer.close();
    wait("the process is gone", || children().is_empty());
    let took = since.elapsed();
    assert!(took < Duration::from_millis(200), "{took:?}");
    window.put(Some(&play));
    assert!(play.is_over());
}

/// `PREVIEW_MEDIA_FILE=<4K, 60 pictures a second> cargo test -p preview-media --test surface -- --ignored --nocapture`
#[test]
#[ignore = "it takes a large file that is not here"]
fn both_processes_together_stay_below_300_mb() {
    let path = std::env::var_os("PREVIEW_MEDIA_FILE").expect("PREVIEW_MEDIA_FILE=<file>");
    let own = std::process::id();
    let before = memory(own);
    let window = Window::new();
    let preview = Preview::new();
    let play = preview.play(&path);
    window.put(Some(&play));
    start(&play);
    let worker = children()[0];
    let length = play.media().length.unwrap();
    let (mut most, mut all) = ((0, 0), Vec::new());
    for n in 0..1_500_u64 {
        if n >= 200 && n % 40 == 0 {
            play.tell(Command::Seek(length * (n * 7 % 90) / 100));
        }
        std::thread::sleep(Duration::from_millis(10));
        let now = (memory(own) - before.min(memory(own)), memory(worker));
        if now.0 + now.1 > most.0 + most.1 {
            most = now;
        }
        if n % 50 == 0 {
            all.push((now.0 + now.1) >> 20);
        }
        assert!(!play.is_over(), "{play:?}");
    }
    println!(
        "most: {} KB here, {} KB there; {all:?}",
        most.0 >> 10,
        most.1 >> 10
    );
    assert!(most.0 + most.1 <= 300 << 20);
}
