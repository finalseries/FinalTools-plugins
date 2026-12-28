//! What the tests share: a folder, a previewer with the process that ships, and what it says.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use safe_read::play::{Command, Going};
use safe_read::{Config, Play, Previewer, Selected, State, View, Why};

pub const SOON: Duration = Duration::from_secs(12);

/// Removed with what is in it.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Folder {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let name = format!("preview-media-{}-{number}", std::process::id());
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

pub struct Preview {
    pub previewer: Previewer,
    views: Receiver<View>,
    choice: std::cell::Cell<u64>,
}

pub fn play_of(view: &View) -> Option<&Play> {
    match &view.state {
        State::Content(content) => content.play.as_ref(),
        _ => None,
    }
}

pub fn why(view: &View) -> Option<Why> {
    match &view.state {
        State::Card(card) => card.why.clone(),
        _ => None,
    }
}

impl Preview {
    pub fn new() -> Preview {
        Preview::with(&[])
    }

    pub fn with(arguments: &[&str]) -> Preview {
        let mut config = Config::new(env!("CARGO_BIN_EXE_preview-media-test-worker"));
        config.ahead = false;
        config.arguments = arguments.iter().map(|a| (*a).to_owned()).collect();
        let (tell, views) = channel();
        let previewer = Previewer::start(config, move |view| {
            let _ = tell.send(view);
        });
        Preview {
            previewer: previewer.unwrap(),
            views,
            choice: 0.into(),
        }
    }

    pub fn until(&self, limit: Duration, enough: impl Fn(&View) -> bool) -> View {
        let by = Instant::now() + limit;
        let mut last = None;
        loop {
            match self.views.recv_timeout(by - Instant::now().min(by)) {
                Ok(view) if view.choice < self.choice.get() => {}
                Ok(view) if enough(&view) => return view,
                Ok(view) => last = Some(view.notes()),
                Err(_) => panic!("not in {limit:?}; the last was {last:?}"),
            }
        }
    }

    /// Either it plays or there is a card.
    pub fn show(&self, path: impl AsRef<Path>) -> View {
        let file = Selected::File(path.as_ref().into());
        self.choice.set(self.previewer.select(file));
        self.until(SOON, |v| play_of(v).is_some() || why(v).is_some())
    }

    #[track_caller]
    pub fn play(&self, path: impl AsRef<Path>) -> Play {
        let view = self.show(path);
        let play = play_of(&view);
        play.unwrap_or_else(|| panic!("{}: {:?}", view.name, view.notes()))
            .clone()
    }
}

#[track_caller]
pub fn wait(what: &str, done: impl Fn() -> bool) {
    let by = Instant::now() + SOON;
    while !done() {
        assert!(Instant::now() < by, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Without a sound: whoever runs the tests may be listening to something.
pub fn start(play: &Play) {
    play.tell(Command::Volume(0));
    play.tell(Command::Play);
}

/// Goes there, and says where it is then.
#[track_caller]
pub fn seek(play: &Play, to: f64) -> f64 {
    play.tell(Command::Seek((to * 1e6) as u64));
    wait("it goes there", || format!("{play:?}").contains(" 0 asked"));
    play.now().at as f64 / 1e6
}

pub fn is(play: &Play, going: Going) -> bool {
    play.now().going == going
}

/// The processes that this one started and that are there still.
pub fn children() -> Vec<u32> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::*;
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

/// What is in memory of that one and of nobody else, in bytes.
pub fn memory(id: u32) -> u64 {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::*;
    use windows::Win32::System::Threading::*;
    let mut is = PROCESS_MEMORY_COUNTERS_EX2::default();
    // SAFETY: the structure says how long it is, and what is opened is closed.
    unsafe {
        let how = PROCESS_QUERY_LIMITED_INFORMATION;
        let Ok(process) = OpenProcess(how, false, id) else {
            return 0;
        };
        let to = std::ptr::from_mut(&mut is).cast::<PROCESS_MEMORY_COUNTERS>();
        let _ = GetProcessMemoryInfo(process, to, size_of_val(&is) as u32);
        let _ = CloseHandle(process);
    }
    is.PrivateWorkingSetSize as u64
}

/// One of the files in `samples`, all made for this.
pub fn sample(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("samples")
        .join(name)
}

/// Whether Windows has a player here: some editions come without it, and so do servers. What needs one is not tested then,
/// and that is said past whoever keeps what tests say to themselves.
pub fn has_player() -> bool {
    use std::io::Write;
    let view = Preview::new().show(sample("film.mp4"));
    let is_here = why(&view) != Some(Why::Unplayable(safe_read::Unplayable::NoPlayer));
    if !is_here {
        let said = "NOT TESTED HERE: this Windows has no player\n";
        let _ = std::io::stderr().write_all(said.as_bytes());
    }
    is_here
}

struct Com;

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: there is one of these for each time it was got, on the same thread.
        unsafe { windows::Win32::System::Com::CoUninitialize() };
    }
}

/// Whether there is anything to be heard on here. Without it a film is only seen, and a song is not played.
pub fn has_sound() -> bool {
    use std::io::Write;
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::*;
    // SAFETY: only calls to Windows. COM is let go as often as it was got, and after what is made with it.
    let is_here = unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
        let _com = Com;
        let all: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
        let device = all.GetDefaultAudioEndpoint(eRender, eMultimedia);
        device.is_ok()
    };
    if !is_here {
        let said = "NOT TESTED HERE: nothing is there to be heard on\n";
        let _ = std::io::stderr().write_all(said.as_bytes());
    }
    is_here
}

/// 16 bits, one after another.
pub fn wav(seconds: u32) -> Vec<u8> {
    const HERTZ: u32 = 8_000;
    let length = seconds * HERTZ * 2;
    let mut all = b"RIFF".to_vec();
    all.extend((36 + length).to_le_bytes());
    all.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    all.extend(HERTZ.to_le_bytes());
    all.extend((HERTZ * 2).to_le_bytes());
    all.extend(b"\x02\0\x10\0data");
    all.extend(length.to_le_bytes());
    let wave = |n: u32| (f64::from(n) * 0.3).sin() * 3_000.0;
    all.extend((0..seconds * HERTZ).flat_map(|n| (wave(n) as i16).to_le_bytes()));
    all
}
