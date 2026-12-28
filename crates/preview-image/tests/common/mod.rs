//! What the tests share: a folder, and what comes of a file when it is previewed by the processes that ship.
#![allow(dead_code)]

pub mod make;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use preview_image::held::Held;
use safe_read::kind::Format;
use safe_read::{Config, Content, Film, Previewer, Selected, State, View, Why};
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;

pub const WORKER: &str = env!("CARGO_BIN_EXE_preview-image-test-worker");

/// Removed with what is in it.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Folder {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let name = format!("preview-image-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir(&folder).unwrap();
        Folder(folder)
    }

    pub fn file(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, content).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        for _ in 0..50 {
            if std::fs::remove_dir_all(&self.0).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// What is seen of a file in the end.
pub struct Seen {
    pub view: View,
    pub held: Option<Held>,
}

impl Seen {
    pub fn content(&self) -> &Content {
        match &self.view.state {
            State::Content(content) => content,
            state => panic!("{}: {state:?}", self.view.name),
        }
    }

    pub fn held(&self) -> &Held {
        self.held
            .as_ref()
            .unwrap_or_else(|| panic!("{}: {:?}", self.view.name, self.view.state))
    }

    pub fn why(&self) -> Option<Why> {
        match &self.view.state {
            State::Card(card) => card.why.clone(),
            _ => None,
        }
    }

    pub fn format(&self) -> Format {
        self.held().sheet.format
    }

    /// The dot there, blue first, the right way up and as large as it is.
    pub fn dot(&self, x: u32, y: u32) -> [u8; 4] {
        let mut dot = [0; 4];
        let held = self.held();
        held.draw(held.size(), (x..x + 1, y..y + 1), false, &mut dot);
        dot
    }

    pub fn all(&self) -> Vec<[u8; 4]> {
        all(self.held())
    }

    #[track_caller]
    pub fn near(&self, x: u32, y: u32, to: [u8; 4]) {
        let is = self.dot(x, y);
        let same = is.iter().zip(to).all(|(a, b)| a.abs_diff(b) <= 4);
        assert!(
            same,
            "{} at {x}, {y}: {is:?} and not {to:?}",
            self.view.name
        );
    }
}

pub fn see(path: impl Into<PathBuf>) -> Seen {
    show(path).1
}

/// The same with what goes on for as long as it is there.
pub fn show(path: impl Into<PathBuf>) -> (Previewer, Seen) {
    let mut config = Config::new(WORKER);
    config.arguments = vec!["--read".into()];
    config.ahead = false;
    let (say, said) = channel();
    let previewer = Previewer::start(config, move |view| {
        let _ = say.send(view);
    })
    .unwrap();
    previewer.select(Selected::File(path.into()));
    loop {
        let view = said.recv_timeout(Duration::from_secs(30)).unwrap();
        let held = match &view.state {
            State::Loading | State::Fetching => continue,
            State::Content(content) if content.coming => continue,
            State::Content(content) => {
                let mut held = Held::new(&content.parts[0]).unwrap();
                assert!(content.parts[1..].iter().all(|part| held.add(part)));
                Some(held)
            }
            State::Card(_) => None,
        };
        return (previewer, Seen { view, held });
    }
}

/// A picture after the first one, made as soon as it is asked for.
pub struct Moved {
    /// As large as it is held, blue first. None if the one before it stays.
    pub dots: Option<Vec<[u8; 4]>>,
    pub held: Option<Held>,
    pub time: Duration,
    pub last: bool,
    pub lost: bool,
}

/// The next one of a film; None if there is none any more.
pub fn next(film: &Film) -> Option<Moved> {
    let by = Instant::now() + Duration::from_secs(30);
    film.want(2);
    let frame = loop {
        match film.next() {
            Some(frame) => break frame,
            None if film.is_over() => return None,
            None => assert!(Instant::now() < by, "{film:?}"),
        }
        std::thread::sleep(Duration::from_micros(200));
    };
    let held = frame.parts.first().map(|first| {
        let mut held = Held::new(first).unwrap();
        assert!(frame.parts[1..].iter().all(|part| held.add(part)));
        assert!(held.has_all());
        held
    });
    Some(Moved {
        dots: held.as_ref().map(all),
        held,
        time: frame.time,
        last: frame.last,
        lost: frame.lost,
    })
}

pub fn all(held: &Held) -> Vec<[u8; 4]> {
    let (w, h) = held.size();
    let mut dots = vec![0; w as usize * h as usize * 4];
    held.draw((w, h), (0..w, 0..h), false, &mut dots);
    dots.as_chunks::<4>().0.to_vec()
}

/// Makes a clipboard of the test's own, and has the process that copies use that and no other (`test-worker`). With `all` it
/// is this process's as well.
/// <https://learn.microsoft.com/en-us/windows/win32/winstation/window-stations>
pub fn aside(all: bool) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    const ALL: u32 = 0x1000_0000;
    ONCE.call_once(|| {
        // SAFETY: both are there as long as the process, and no more is written than there is room for.
        unsafe {
            let before = GetProcessWindowStation().unwrap();
            let station = CreateWindowStationW(None, 0, ALL, None).unwrap();
            SetProcessWindowStation(station).unwrap();
            let how = DESKTOP_CONTROL_FLAGS(0);
            CreateDesktopW(w!("Default"), None, None, how, ALL, None).unwrap();
            let mut name = [0_u16; 128];
            let to = Some(name.as_mut_ptr().cast());
            GetUserObjectInformationW(HANDLE(station.0), UOI_NAME, to, 256, None).unwrap();
            let end = name.iter().position(|c| *c == 0).unwrap();
            let name = String::from_utf16(&name[..end]).unwrap();
            assert_ne!(name, "WinSta0", "this is the clipboard that people use");
            std::env::set_var("PREVIEW_TEST_STATION", name);
            if !all {
                SetProcessWindowStation(before).unwrap();
            }
        }
    });
}

/// Those that this one started and that are there still.
pub fn processes() -> Vec<u32> {
    let mut all = Vec::new();
    // SAFETY: the structure says how long it is, and the snapshot is closed.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap();
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..PROCESSENTRY32W::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            if entry.th32ParentProcessID == std::process::id() {
                all.push(entry.th32ProcessID);
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    all
}

/// Of this process and those it started, what each has for itself of what is in memory.
pub fn memory() -> u64 {
    let all = processes().into_iter().chain([std::process::id()]);
    let of = |process| {
        // SAFETY: the structure says how long it is, and what is opened is closed.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
            let mut how = PROCESS_MEMORY_COUNTERS_EX2::default();
            let size = size_of_val(&how) as u32;
            let asked = GetProcessMemoryInfo(process, (&raw mut how).cast(), size);
            let _ = CloseHandle(process);
            asked.ok().map(|()| how.PrivateWorkingSetSize as u64)
        }
    };
    all.filter_map(of).sum()
}
