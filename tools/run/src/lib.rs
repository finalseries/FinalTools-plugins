//! For a plug-in's `tests/host.rs`: its program, built as it is shipped, run by the host FinalTools runs it with
//! (`vendor/ft-plugin-host`), under the default limits. The test stands in for FinalTools: it takes the [`Action`]s
//! and answers them.
#![cfg(windows)]
#![forbid(unsafe_code)]

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

pub use ft_plugin_host as host;
use ft_plugin_host::{Action, End, Host, Launch, Limits, Record, Step, QUIT_GRACE};

/// The repository's root.
pub fn workspace() -> PathBuf {
    std::path::absolute(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap()
}

/// The release program of `package`, built into a target folder of its own.
pub fn build(package: &str) -> PathBuf {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let built = Command::new(cargo)
        .args(["build", "--locked", "--release", "--bins", "-p", package])
        .args(["--target-dir", "target/plugins"])
        .args(["--message-format", "json-render-diagnostics"])
        .current_dir(workspace())
        .stderr(Stdio::inherit())
        .output()
        .expect("cargo runs");
    assert!(built.status.success(), "{package} builds");
    // Where cargo says it is, which a target chosen in its settings changes.
    let said = String::from_utf8(built.stdout).unwrap();
    said.lines()
        .filter_map(|l| l.split_once(r#""executable":""#)?.1.split_once('"'))
        .map(|(exe, _)| exe.replace(r"\\", r"\").into())
        .next_back()
        .expect("cargo names the program")
}

/// A plug-in's process.
pub struct Run {
    host: Host,
    woken: Receiver<()>,
    // After the host, which works in it.
    _folder: Folder,
}

struct Folder(PathBuf);

impl Folder {
    /// One that was not there: it is removed with all that is in it.
    fn new() -> Folder {
        let path =
            |n| std::env::temp_dir().join(format!("ft-plugin-run-{}-{n}", std::process::id()));
        (0..)
            .map(path)
            .find_map(|path| match std::fs::create_dir(&path) {
                Ok(()) => Some(Folder(path)),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => None,
                Err(e) => panic!("{}: {e}", path.display()),
            })
            .expect("a number that is free")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // The process that worked in it was ended a moment ago.
        for _ in 0..100 {
            if std::fs::remove_dir_all(&self.0).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Run {
    /// Starts `exe` and opens its panel; what it did then.
    pub fn open(exe: &Path, record: Record) -> (Run, Vec<Action>) {
        let mut run = Run::start(exe, |_| ());
        let actions = run.tell(|h| h.open(Some(record)));
        (run, actions)
    }

    /// Starts `exe` as FinalTools starts one that runs in the background, without a panel. `before` finds the plug-in's
    /// folder as an earlier process would have left it.
    pub fn start(exe: &Path, before: impl FnOnce(&Path)) -> Run {
        let folder = Folder::new();
        before(&folder.0);
        let launch = Launch {
            exe: exe.into(),
            data_dir: folder.0.clone(),
            dark: false,
        };
        let (tx, woken) = channel();
        let wake = move || tx.send(()).unwrap_or(());
        let host = Host::start(&launch, Limits::default(), wake).expect("the program starts");
        Run {
            host,
            woken,
            _folder: folder,
        }
    }

    /// Hands the plug-in one message, by the host's method for it; what it did until it was done with that.
    pub fn tell(&mut self, message: impl FnOnce(&mut Host)) -> Vec<Action> {
        message(&mut self.host);
        let mut actions = Vec::new();
        loop {
            match self.next() {
                Step::Action(action) => actions.push(action),
                Step::Done => return actions,
                Step::NotGone(end) | Step::Ended(end) => panic!("the plug-in ended: {end:?}"),
            }
        }
    }

    /// The bytes of memory that are the process's alone.
    pub fn memory(&self) -> u64 {
        self.host.ender().memory().expect("it runs")
    }

    /// Tells it to end, which it is to do by itself and in time.
    pub fn quit(mut self) {
        let ender = self.host.ender();
        let began = Instant::now();
        self.host.quit();
        loop {
            match self.next() {
                Step::Ended(end) => break assert_eq!(end, End::Quit),
                Step::NotGone(end) => panic!("it is still there: {end:?}"),
                Step::Action(_) | Step::Done => {}
            }
        }
        assert!(began.elapsed() < QUIT_GRACE, "it had to be ended");
        assert_eq!(ender.exit_code(), Some(0));
    }

    fn next(&mut self) -> Step {
        loop {
            if let Some(step) = self.host.next() {
                return step;
            }
            // Past the host's own limits there is always a step.
            let look = Instant::now() + Duration::from_secs(1);
            let look = self.host.due().map_or(look, |due| due.min(look));
            let _ = self
                .woken
                .recv_timeout(look.saturating_duration_since(Instant::now()));
        }
    }
}
