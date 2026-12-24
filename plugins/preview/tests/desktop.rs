//! From a key in the real File Explorer to the preview, with the release program. It takes the keyboard and the screen for
//! some minutes, so it runs only when asked for, on a computer nobody uses meanwhile and no other program shows files on
//! Space:
//!
//! ```sh
//! cargo test -p preview --test desktop -- --ignored --test-threads 1 --nocapture
//! ```
//!
//! What a key means is tested in `crates/explorer-trigger`, and what a window does in `crates/preview-window`, the same way.
#![cfg(windows)]

mod common;

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use common::{nap, press, says, shows, until, windows};
use ft_plugin_guest::core::ui::{Event, Tree};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// From the key to the first word of the preview.
const AT_ONCE: Duration = Duration::from_millis(200);

fn tree(run: &mut Run, enough: impl Fn(&Tree) -> bool) {
    run.wait(
        common::SOON,
        |a| matches!(a, Action::Ui(tree) if enough(tree)),
    );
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
        let path = folders
            .find(|f| match std::fs::create_dir(f) {
                Ok(()) => true,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
                Err(e) => panic!("{}: {e}", f.display()),
            })
            .unwrap();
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
        assert_eq!(front(), self.window, "another window is in front");
        send(key);
    }
}

fn front() -> HWND {
    // SAFETY: only asks.
    unsafe { GetForegroundWindow() }
}

fn send(what: VIRTUAL_KEY) {
    key(what, false);
    key(what, true);
}

fn key(what: VIRTUAL_KEY, up: bool) {
    let flags = if up {
        KEYEVENTF_KEYUP
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    let ki = KEYBDINPUT {
        wVk: what,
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

/// Whether the window is on another desktop than the one in front.
fn is_elsewhere(window: HWND) -> bool {
    let mut cloaked = 0_u32;
    // SAFETY: writes the one number.
    unsafe { DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4).unwrap() };
    cloaked != 0
}

/// A desktop of its own that is in front for as long as this lives.
struct Desktop;

impl Desktop {
    fn new() -> Desktop {
        Desktop::keys(VK_D);
        Desktop
    }

    fn keys(last: VIRTUAL_KEY) {
        for up in [false, true] {
            for part in [VK_LWIN, VK_LCONTROL, last] {
                key(part, up);
            }
        }
        nap(1_500);
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        // What is on it goes to the one that was in front before.
        Desktop::keys(VK_F4);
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
        if !self.path.as_os_str().is_empty() {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

/// Into the preview, which has the focus.
fn press_in(preview: HWND, key: VIRTUAL_KEY) {
    until("it has the focus", AT_ONCE * 5, || front() == preview);
    nap(100);
    send(key);
}

/// Clicks in the middle of it, and leaves the pointer where it was.
fn click(window: HWND) {
    let (mut at, mut before) = (RECT::default(), POINT::default());
    // SAFETY: only asks and moves the pointer; the sizes are the structures'.
    unsafe {
        GetWindowRect(window, &mut at).unwrap();
        GetCursorPos(&mut before).unwrap();
        let (x, y) = ((at.left + at.right) / 2, (at.top + at.bottom) / 2);
        SetCursorPos(x, y).unwrap();
        nap(30);
        assert_eq!(
            GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT),
            window
        );
        for flags in [MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP] {
            let mut input = INPUT {
                r#type: INPUT_MOUSE,
                ..INPUT::default()
            };
            input.Anonymous.mi.dwFlags = flags;
            SendInput(&[input], size_of::<INPUT>() as i32);
            nap(20);
        }
        let _ = SetCursorPos(before.x, before.y);
    }
}

/// The plug-in as FinalTools has it, with no file of `skip` shown.
struct Plugin {
    run: Run,
    data: PathBuf,
}

impl Plugin {
    fn new(skip: &str) -> Plugin {
        let exe = build("preview");
        let mut data = PathBuf::new();
        let mut run = Run::start(&exe, |at| data = at.into());
        run.tell(|h| h.open(Some(Record::Empty)));
        let (id, value) = ("extension".to_string(), skip.to_string());
        run.tell(|h| h.event(Event::Submitted { id, value }));
        tree(&mut run, |t| t.find("skip").is_some());
        Plugin { run, data }
    }

    fn settings(&self) -> String {
        std::fs::read_to_string(self.data.join("settings.json")).unwrap()
    }

    fn switch(&mut self, id: &str, on: bool) {
        let id = id.to_string();
        self.run.tell(|h| h.event(Event::Switched { id, on }));
    }
}

/// All the windows there are of any preview. There are none but those of the test.
fn all() -> Vec<HWND> {
    let mut all = Vec::new();
    // SAFETY: only asks.
    while let Ok(found) =
        unsafe { FindWindowExW(None, all.last().copied(), w!("FinalTools.Preview"), None) }
    {
        all.push(found);
    }
    // SAFETY: only asks.
    all.retain(|w| unsafe { IsWindowVisible(*w) }.as_bool());
    all
}

/// The one there is, with all of this in it.
#[track_caller]
fn one(words: &[&str]) -> HWND {
    until("a preview", common::SOON, || !all().is_empty());
    let mut process = 0;
    // SAFETY: writes the one number.
    unsafe { GetWindowThreadProcessId(all()[0], Some(&mut process)) };
    let window = shows(process, words);
    assert_eq!(windows(process), [window]);
    window
}

#[test]
#[ignore = "takes the keyboard and the screen"]
fn a_space_in_file_explorer_shows_the_file() {
    let mut plugin = Plugin::new(".MP4");
    assert!(plugin.settings().contains(r#""mp4""#));
    let mut folder = Folder::new(&[("a.txt", "hello"), ("b.mp4", "secret"), ("c.txt", "bye")]);
    folder.open("a.txt");
    // The first one starts the process with the windows, the second time as well.
    for _ in 0..2 {
        let began = Instant::now();
        folder.press(VK_SPACE);
        until("a window", common::SOON, || !all().is_empty());
        println!("a window after {:?}", began.elapsed());
        assert!(began.elapsed() <= AT_ONCE);
        let window = one(&["a.txt", "大小：5 字节"]);
        println!("the content after {:?}", began.elapsed());
        assert_eq!(front(), folder.window);
        folder.press(VK_DOWN);
        assert_eq!(one(&["b.mp4", "略过预览"]), window);
        folder.press(VK_DOWN);
        one(&["c.txt", "大小：3 字节"]);
        folder.press(VK_SPACE);
        until("it closes", AT_ONCE * 2, || all().is_empty());
        folder.press(VK_HOME);
        nap(300);
    }

    // The panel closes and the preview does not.
    folder.press(VK_SPACE);
    let window = one(&["a.txt", "大小：5 字节"]);
    plugin.run.tell(|h| h.close());
    nap(300);
    assert_eq!(all(), [window]);
    // Off, it is gone, and Space does nothing.
    plugin.run.tell(|h| h.open(Some(Record::Empty)));
    plugin.switch("on", false);
    until("it closes", AT_ONCE * 2, || all().is_empty());
    folder.front();
    folder.press(VK_SPACE);
    nap(700);
    assert!(all().is_empty(), "Space does nothing");
    plugin.run.quit();
}

#[test]
#[ignore = "takes the keyboard and the screen"]
fn who_closes_the_preview_goes_on_in_file_explorer() {
    let plugin = Plugin::new("mp4");
    let mut folder = Folder::new(&[("a.txt", "hello"), ("b.txt", "four"), ("c.txt", "bye")]);
    folder.open("a.txt");
    for key in [VK_ESCAPE, VK_SPACE] {
        folder.press(VK_SPACE);
        let window = one(&["a.txt", "大小：5 字节"]);
        click(window);
        // What is a key for the list is none for the preview.
        press_in(window, VK_DOWN);
        nap(200);
        assert!(says(window).contains("a.txt"));
        press_in(window, key);
        until("it closes", AT_ONCE, || all().is_empty());
        until("the list", AT_ONCE * 2, || front() == folder.window);
        nap(200);
        assert!(all().is_empty(), "the same Space does not open it again");
        // The list has the focus, with the file that was selected.
        folder.press(VK_DOWN);
        nap(200);
        folder.press(VK_SPACE);
        one(&["b.txt", "大小：4 字节"]);
        folder.press(VK_SPACE);
        until("it closes", AT_ONCE * 2, || all().is_empty());
        folder.press(VK_HOME);
        nap(300);
    }

    // One that is pinned while Space is held down stays when it comes up.
    assert_eq!(front(), folder.window);
    key(VK_SPACE, false);
    until("a preview", common::SOON, || !all().is_empty());
    let held = one(&["a.txt", "大小：5 字节"]);
    press(held, "固定");
    one(&["a.txt", "已固定"]);
    nap(700);
    key(VK_SPACE, true);
    nap(500);
    assert_eq!(all(), [held]);
    press(held, "关闭");
    until("it closes", AT_ONCE * 2, || all().is_empty());

    // A pinned one stays while the selection and the keys are about another.
    folder.press(VK_SPACE);
    let pinned = one(&["a.txt", "大小：5 字节"]);
    press(pinned, "固定");
    one(&["a.txt", "已固定"]);
    nap(200);
    folder.press(VK_DOWN);
    nap(500);
    assert_eq!(all(), [pinned]);
    for key in [VK_SPACE, VK_ESCAPE] {
        folder.press(VK_SPACE);
        until("another one", common::SOON, || all().len() == 2);
        nap(300);
        folder.press(key);
        until("it closes", AT_ONCE * 2, || all() == [pinned]);
        nap(200);
    }
    assert!(says(pinned).contains("a.txt"));
    press(pinned, "关闭");
    until("it closes", AT_ONCE * 2, || all().is_empty());
    plugin.run.quit();
}

#[test]
#[ignore = "takes the keyboard and the screen"]
fn who_wants_it_so_leaves_the_preview_behind() {
    let mut plugin = Plugin::new("mp4");
    plugin.switch("leave", true);
    tree(&mut plugin.run, |_| true);
    assert!(plugin.settings().contains(r#""leave": true"#));
    let mut folder = Folder::new(&[("a.txt", "hello"), ("b.txt", "four")]);
    let mut other = Folder::new(&[("z.txt", "z")]);
    other.open("z.txt");
    folder.open("a.txt");
    folder.press(VK_SPACE);
    let window = one(&["a.txt", "大小：5 字节"]);
    click(window);
    until("the preview", AT_ONCE * 2, || front() == window);
    nap(300);
    folder.front();
    assert_eq!(all(), [window]);
    folder.press(VK_DOWN);
    one(&["b.txt", "大小：4 字节"]);
    other.front();
    assert!(all().is_empty());
    assert_eq!(front(), other.window);
    plugin.run.quit();
}

#[test]
#[ignore = "takes the keyboard and the screen, and makes another desktop for some seconds"]
fn on_another_desktop_there_is_only_what_is_opened_there() {
    let plugin = Plugin::new("mp4");
    let mut folder = Folder::new(&[("a.txt", "hello")]);
    let mut other = Folder::new(&[("z.txt", "z")]);
    folder.open("a.txt");
    folder.press(VK_SPACE);
    let first = one(&["a.txt", "大小：5 字节"]);
    let desktop = Desktop::new();
    assert!(is_elsewhere(folder.window));
    assert!(
        all().into_iter().all(is_elsewhere),
        "it does not come along"
    );
    other.open("z.txt");
    assert!(!is_elsewhere(other.window));
    other.press(VK_SPACE);
    let here = one(&["z.txt", "大小：1 字节"]);
    println!("the same window: {}", here == first);
    assert!(!is_elsewhere(here));
    assert_eq!(front(), other.window);
    other.press(VK_SPACE);
    until("it closes", AT_ONCE * 2, || all().is_empty());
    drop(desktop);
    assert!(all().is_empty());
    plugin.run.quit();
}

/// All of File Explorer's windows.
fn explorers() -> Vec<HWND> {
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: only asks.
    while let Ok(found) =
        unsafe { FindWindowExW(None, all.last().copied(), w!("CabinetWClass"), None) }
    {
        all.push(found);
    }
    all
}

/// With what has this name of Windows' own selected in a window of its own.
fn selected(name: &str) -> Folder {
    let before = explorers();
    let select = format!("/select,{name}");
    Command::new("explorer.exe").arg(select).status().unwrap();
    let new = || explorers().into_iter().find(|w| !before.contains(w));
    until("a window opens", common::SOON, || new().is_some());
    nap(1_200);
    let folder = Folder {
        // There is none to be removed.
        path: PathBuf::new(),
        window: new().unwrap(),
    };
    folder.front();
    folder
}

#[test]
#[ignore = "takes the keyboard and the screen"]
fn what_is_no_file_has_a_card_too() {
    let plugin = Plugin::new("mp4");
    let mut folder = Folder::new(&[("z.txt", "hello")]);
    // A name that looks like that of a file.
    let inner = folder.path.join("a.mp4");
    std::fs::create_dir_all(inner.join("in")).unwrap();
    std::fs::write(inner.join("in").join("f"), "12345").unwrap();
    folder.open("a.mp4");
    let began = Instant::now();
    folder.press(VK_SPACE);
    until("a window", common::SOON, || !all().is_empty());
    println!("a window after {:?}", began.elapsed());
    let window = one(&["名称：a.mp4", "文件：1", "文件夹：1", "总大小：5 字节"]);
    println!("counted after {:?}", began.elapsed());
    folder.press(VK_DOWN);
    assert_eq!(one(&["名称：z.txt", "大小：5 字节"]), window);
    folder.press(VK_SPACE);
    until("it closes", AT_ONCE * 2, || all().is_empty());
    drop(folder);

    let drive = std::env::var("SystemDrive").unwrap();
    let letter = format!("代号：{drive}");
    for (name, words) in [
        (
            format!(r"{drive}\"),
            &[&*letter, "总容量：", "已使用"] as &[&str],
        ),
        (
            "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}".into(),
            &[&format!("{drive}："), "可用"],
        ),
        (
            "::{645FF040-5081-101B-9F08-00AA002F954E}".into(),
            &["回收站"],
        ),
    ] {
        let own = selected(&name);
        own.press(VK_SPACE);
        let window = one(words);
        println!("{}", says(window));
        assert!(!says(window).contains("无法取得"));
        own.press(VK_SPACE);
        until("it closes", AT_ONCE * 2, || all().is_empty());
    }
    plugin.run.quit();
}
