//! From a key in the real File Explorer to the preview, with the release program. It takes the keyboard and the screen for
//! half a minute, so it runs only when asked for, on a computer nobody uses meanwhile and no other program shows files on
//! Space:
//!
//! ```sh
//! cargo test -p preview --test desktop -- --ignored --nocapture
//! ```
//!
//! What a key means is tested in `crates/explorer-trigger`, the same way.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ft_plugin_guest::core::ui::{Event, Kind, Tree};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const SOON: Duration = Duration::from_secs(5);
/// From the key to the first word of the preview.
const AT_ONCE: Duration = Duration::from_millis(200);

fn nap(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn says(tree: &Tree, id: &str) -> String {
    match tree.find(id).map(|n| &n.kind) {
        Some(Kind::Text { text, .. }) => text.clone(),
        _ => String::new(),
    }
}

fn tree(run: &mut Run, enough: impl Fn(&Tree) -> bool) {
    run.wait(SOON, |a| matches!(a, Action::Ui(tree) if enough(tree)));
}

/// The folder in a window of its own, gone with it.
struct Folder {
    path: PathBuf,
    window: HWND,
}

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        let named = |n| format!("preview-desk-{}-{n}", std::process::id());
        let mut folders = (0..).map(|n| std::env::temp_dir().join(named(n)));
        let path = folders.find(|f| std::fs::create_dir(f).is_ok()).unwrap();
        for (name, text) in files {
            std::fs::write(path.join(name), text).unwrap();
        }
        Folder {
            path,
            window: HWND::default(),
        }
    }

    /// With the first file selected.
    fn open(&mut self, first: &str) {
        let title = self.path.file_name().unwrap().to_str().unwrap();
        let select = format!("/select,{}", self.path.join(first).display());
        Command::new("explorer.exe").arg(select).status().unwrap();
        let by = Instant::now() + Duration::from_secs(10);
        while self.window.is_invalid() {
            assert!(Instant::now() < by, "a window opens");
            nap(50);
            self.window = window(title);
        }
        nap(1_200);
        self.front();
    }

    /// Brings it to the front, where the keys go.
    fn front(&self) {
        let nothing = INPUT {
            r#type: INPUT_MOUSE,
            ..INPUT::default()
        };
        // SAFETY: a mouse that neither moves nor clicks, and the window is this one's. Windows lets only the program the
        // last input was for do this.
        unsafe {
            SendInput(&[nothing], size_of::<INPUT>() as i32);
            let _ = SetForegroundWindow(self.window);
        }
        nap(500);
    }

    fn press(&self, key: VIRTUAL_KEY) {
        // SAFETY: only asks.
        let front = unsafe { GetForegroundWindow() };
        assert_eq!(front, self.window, "another window is in front");
        for flags in [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP] {
            let ki = KEYBDINPUT {
                wVk: key,
                dwFlags: flags | KEYEVENTF_EXTENDEDKEY,
                ..KEYBDINPUT::default()
            };
            let input = INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 { ki },
            };
            // SAFETY: the size is the structure's.
            unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
        }
    }
}

/// File Explorer's window with this folder in it, whose name nobody else's has.
fn window(folder: &str) -> HWND {
    let mut at = None;
    loop {
        // SAFETY: only asks, and no more is written than there is room for.
        let (found, title) = unsafe {
            let Ok(found) = FindWindowExW(None, at, w!("CabinetWClass"), None) else {
                return HWND::default();
            };
            let mut title = [0; 256];
            let length = GetWindowTextW(found, &mut title) as usize;
            (found, String::from_utf16_lossy(&title[..length]))
        };
        if title.contains(folder) {
            return found;
        }
        at = Some(found);
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if !self.window.is_invalid() {
            // SAFETY: the window is this one's.
            let _ = unsafe { PostMessageW(Some(self.window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            nap(800);
        }
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn settings(folder: &Path) -> String {
    std::fs::read_to_string(folder.join("settings.json")).unwrap()
}

#[test]
#[ignore = "takes the keyboard and the screen"]
fn a_space_in_file_explorer_shows_the_file_here() {
    let exe = build("preview");
    let mut folder = Folder::new(&[("a.txt", "hello"), ("b.mp4", "secret"), ("c.txt", "bye")]);
    let mut data = PathBuf::new();
    let mut run = Run::start(&exe, |at| data = at.into());
    run.tell(|h| h.open(Some(Record::Empty)));
    let value = ".MP4".to_string();
    let id = "extension".to_string();
    run.tell(|h| h.event(Event::Submitted { id, value }));
    tree(&mut run, |t| t.find("skip").is_some());
    assert!(settings(&data).contains(r#""mp4""#));

    folder.open("a.txt");
    // The first one starts the preview, the second time as well.
    for _ in 0..2 {
        let began = Instant::now();
        folder.press(VK_SPACE);
        tree(&mut run, |t| says(t, "name") == "a.txt");
        println!("the name after {:?}", began.elapsed());
        assert!(began.elapsed() <= AT_ONCE);
        tree(&mut run, |t| says(t, "content") == "已读取 5 字节");
        println!("the content after {:?}", began.elapsed());

        folder.press(VK_DOWN);
        tree(&mut run, |t| says(t, "note0").contains("略过预览"));
        folder.press(VK_DOWN);
        tree(&mut run, |t| says(t, "content") == "已读取 3 字节");
        folder.press(VK_SPACE);
        tree(&mut run, |t| t.find("name").is_none());
        folder.press(VK_HOME);
        nap(300);
    }

    // The panel closes and the preview does not.
    folder.press(VK_SPACE);
    tree(&mut run, |t| says(t, "content") == "已读取 5 字节");
    run.tell(|h| h.close());
    nap(300);
    let said = run.tell(|h| h.open(Some(Record::Empty)));
    let there = |a: &Action| matches!(a, Action::Ui(t) if says(t, "name") == "a.txt");
    assert!(said.iter().any(there), "it is there still");
    // Off, it is gone, and Space does nothing.
    let id = "on".to_string();
    run.tell(|h| h.event(Event::Switched { id, on: false }));
    tree(&mut run, |t| t.find("name").is_none());
    folder.front();
    folder.press(VK_SPACE);
    nap(500);
    run.tell(|h| h.close());
    let said = run.tell(|h| h.open(Some(Record::Empty)));
    assert!(!said.iter().any(there), "Space does nothing");
    run.quit();
}
