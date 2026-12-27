//! What the tests share: a folder, a previewer with the tests' own worker, and what it showed.
#![allow(dead_code)]

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use safe_read::facts::{About, Counting, Fact, Tree};
use safe_read::{Card, Config, Previewer, Reason, Selected, State, View, Why};

pub const SOON: Duration = Duration::from_secs(5);

/// A folder of the test's own, removed with what is in it. In `SAFE_READ_TEST_DIR` if that is set: a folder on another
/// kind of disk, such as a FAT one.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new(name: &str) -> Folder {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let base =
            std::env::var_os("SAFE_READ_TEST_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
        std::fs::create_dir_all(&base).unwrap();
        loop {
            let number = NUMBER.fetch_add(1, Ordering::Relaxed);
            let folder = base.join(format!("safe-read-{name}-{}-{number}", std::process::id()));
            match std::fs::create_dir(&folder) {
                Ok(()) => return Folder(folder),
                // Left by another process that had this one's number: not this one's to remove.
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => panic!("{}: {e}", folder.display()),
            }
        }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    pub fn file(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.path(name);
        std::fs::write(&path, content).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let path = PathBuf::from(format!(r"\\?\{}", self.0.display()));
        for _ in 0..50 {
            if std::fs::remove_dir_all(&path).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// The same numbers every time.
pub fn random(state: &mut u64) -> usize {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state >> 11) as usize
}

/// A PNG of `size` bytes, to who only looks at the beginning. Every `fill` is another content.
pub fn png(size: usize, fill: u8) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.resize(size, fill);
    png
}

pub struct Preview {
    pub previewer: Previewer,
    views: Receiver<(Instant, View)>,
    choice: Cell<u64>,
}

/// With the worker of this crate. The tests of another one that use this have a worker of their own.
pub fn config() -> Config {
    let Some(worker) = option_env!("CARGO_BIN_EXE_safe-read-test-worker") else {
        panic!("it is only there for the tests of safe-read");
    };
    Config::new(worker)
}

impl Preview {
    pub fn new() -> Preview {
        Preview::with(config())
    }

    pub fn with(config: Config) -> Preview {
        let (tell, views) = channel();
        let show = move |view| {
            let _ = tell.send((Instant::now(), view));
        };
        let previewer = Previewer::start(config, show).unwrap();
        let choice = Cell::new(0);
        Preview {
            previewer,
            views,
            choice,
        }
    }

    pub fn select(&self, path: impl AsRef<Path>) {
        self.choose(Selected::File(path.as_ref().to_path_buf()));
    }

    pub fn choose(&self, chosen: Selected) {
        self.choice.set(self.previewer.select(chosen));
    }

    pub fn fetch(&self) {
        self.previewer.fetch(self.choice.get());
    }

    pub fn again(&self) {
        self.previewer.reload(self.choice.get());
    }

    /// The next view that is as `enough` says.
    pub fn until(&self, limit: Duration, enough: impl Fn(&View) -> bool) -> View {
        let by = Instant::now() + limit;
        let mut last = None;
        loop {
            match self.views.recv_timeout(by - Instant::now().min(by)) {
                // Still of the one before.
                Ok((_, view)) if view.choice < self.choice.get() => {}
                Ok((_, view)) if enough(&view) => return view,
                Ok((_, view)) => last = Some(brief(&view)),
                Err(_) => panic!("not in {limit:?}; the last was {last:?}"),
            }
        }
    }

    /// Whatever comes for so long.
    pub fn during(&self, time: Duration) -> Vec<(Instant, View)> {
        let by = Instant::now() + time;
        let mut views = Vec::new();
        while let Ok(view) = self.views.recv_timeout(by - Instant::now().min(by)) {
            views.push(view);
        }
        views
    }

    /// How a file ends up being shown.
    pub fn show(&self, path: impl AsRef<Path>) -> View {
        self.select(path);
        self.until(Duration::from_secs(15), settled)
    }

    pub fn reload(&self) -> View {
        self.again();
        self.until(SOON, settled)
    }
}

pub fn settled(view: &View) -> bool {
    match &view.state {
        State::Loading | State::Fetching => false,
        State::Content(content) => !content.coming,
        State::Card(card) => {
            let more = match &card.about {
                About::Folder(Tree::Counted(_, counting)) => *counting == Counting::Going,
                About::Computer(drives) => {
                    drives.is_empty() || drives.iter().any(|d| d.space == Fact::Coming)
                }
                About::Bin(bin) => *bin == Fact::Coming,
                _ => false,
            };
            !more && card.kind != Fact::Coming
        }
    }
}

pub fn content(view: &View) -> Vec<u8> {
    match &view.state {
        State::Content(content) => content.parts.concat(),
        _ => panic!("{:?}", brief(view)),
    }
}

pub fn card(view: &View) -> &Card {
    match &view.state {
        State::Card(card) => card,
        _ => panic!("{:?}", brief(view)),
    }
}

pub fn why(view: &View) -> Why {
    let why = card(view).why.clone();
    why.unwrap_or_else(|| panic!("{:?}", brief(view)))
}

pub fn failed(view: &View) -> Reason {
    match why(view) {
        Why::Failed(reason) => reason,
        why => panic!("{why:?}"),
    }
}

/// Without the content, which may be long.
pub fn brief(view: &View) -> (String, Vec<String>) {
    let state = match &view.state {
        State::Content(c) => format!("{} parts, coming: {}", c.parts.len(), c.coming),
        state => format!("{state:?}"),
    };
    (state, view.notes())
}

/// `mklink`, for which one need be nobody special.
pub fn junction(link: &Path, target: &Path) {
    let done = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .args([link, target])
        .output();
    assert!(done.unwrap().status.success());
}

/// Runs the test of this name in a process of its own, where this is true, without the right to list whatever there is, as
/// for a backup, which an administrator's shell may have turned on. Its workers have what it has, and those of the other
/// tests what they had.
pub fn as_everybody(test: &str) -> bool {
    const ALONE: &str = "SAFE_READ_TEST_ALONE";
    if std::env::var_os(ALONE).is_none() {
        let own = std::env::current_exe().unwrap();
        let mut alone = std::process::Command::new(own);
        let done = alone.args(["--exact", test, "--nocapture"]).env(ALONE, "1");
        let done = done.output().unwrap();
        let said = String::from_utf8_lossy(&done.stdout);
        let error = String::from_utf8_lossy(&done.stderr);
        eprint!("{error}");
        assert!(done.status.success(), "{said}");
        assert!(said.contains("1 passed"), "it was run: {said}");
        return false;
    }
    use windows::Win32::Foundation::*;
    use windows::Win32::Security::*;
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut token = HANDLE::default();
    // SAFETY: the structures outlive the calls, and the token is closed once.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &mut token).unwrap();
        let mut none = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            ..TOKEN_PRIVILEGES::default()
        };
        LookupPrivilegeValueW(None, SE_BACKUP_NAME, &mut none.Privileges[0].Luid).unwrap();
        // One that it does not have is no error.
        let done = AdjustTokenPrivileges(token, false, Some(&none), 0, None, None);
        let _ = CloseHandle(token);
        done.unwrap();
    }
    true
}

/// What needs something this computer does not have. It must not go unseen where everything is there.
pub fn cannot(what: &str) {
    assert!(std::env::var_os("CI").is_none(), "{what}");
    eprintln!("NOT TESTED HERE: {what}");
}
