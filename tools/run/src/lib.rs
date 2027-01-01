//! For a plug-in's `tests/host.rs`: its program, built as it is shipped, run by the host FinalTools runs it with
//! (`vendor/ft-plugin-host`), under the default limits. The test stands in for FinalTools: it takes the [`Action`]s
//! and answers them.
#![cfg(windows)]
#![forbid(unsafe_code)]

pub mod shots;

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

pub use ft_plugin_host as host;
use ft_plugin_host::{Action, End, Host, Launch, Limits, Record, Step};

/// The repository's root.
pub fn workspace() -> PathBuf {
    std::path::absolute(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap()
}

/// The release program of `package`, built as in tools/pack.sh. For a local first pass only,
/// FT_QUICK_HOST=1 runs the binary Cargo already built for this integration test.
pub fn build(package: &str) -> PathBuf {
    if std::env::var_os("CI").is_none() && std::env::var("FT_QUICK_HOST").as_deref() == Ok("1") {
        let key = format!("CARGO_BIN_EXE_{package}-plugin");
        let exe = std::env::var_os(&key)
            .unwrap_or_else(|| panic!("run the host test with Cargo for {key}"));
        eprintln!("FT_QUICK_HOST=1: using {key}, skipping the release build");
        return exe.into();
    }

    let said = cargo(package, "--bins");
    program_of(package, &said).expect("cargo names the program")
}

/// Where cargo says that the plug-in's own program is. It may have others, and they are named in the order they were done.
fn program_of(package: &str, said: &str) -> Option<PathBuf> {
    let name = format!("{package}-plugin.exe");
    said.lines()
        .filter_map(|l| l.split_once(r#""executable":""#)?.1.split_once('"'))
        .map(|(exe, _)| PathBuf::from(exe.replace(r"\\", r"\")))
        .find(|exe| exe.file_name().is_some_and(|n| n == name.as_str()))
}

/// The release DLL of `package`, built where [`build`] puts the programs: beside them, as in a package.
pub fn build_dll(package: &str) -> PathBuf {
    let said = cargo(package, "--lib");
    let mut names = said.split('"').filter(|n| n.ends_with(".dll"));
    let dll = names.next_back().expect("cargo names the DLL");
    dll.replace(r"\\", r"\").into()
}

/// What cargo says of a release build of the `kind` of targets, among it where they are, which a target chosen in its settings
/// changes.
fn cargo(package: &str, kind: &str) -> String {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command
        .args(["build", "--locked", "--release", kind, "-p", package])
        .args(["--target-dir", "target/plugins"])
        .args(["--message-format", "json-render-diagnostics"])
        .current_dir(workspace())
        .stderr(Stdio::inherit());
    // Cargo tells the test about its own crate (CARGO_MANIFEST_DIR, CARGO_PKG_*, OUT_DIR, ...), and the cargo run
    // here would inherit that. A build script that reads one of them is run again, and all above it built again,
    // when the same build is made from a shell, which has none of them: ring's does that, and localsend's and
    // homeassistant's packages were built twice in CI. Only CARGO itself, which is the program, stays.
    for (name, _) in std::env::vars_os() {
        let name = name.to_string_lossy();
        if name == "OUT_DIR" || (name.starts_with("CARGO_") && !is_cargos_setting(&name)) {
            command.env_remove(&*name);
        }
    }
    let built = command.output().expect("cargo runs");
    assert!(built.status.success(), "{package} builds");
    String::from_utf8(built.stdout).unwrap()
}

/// Whether `CARGO_...` is a setting of cargo's own that the one running the test was given (CARGO_HOME,
/// CARGO_TARGET_DIR, CARGO_INCREMENTAL, CARGO_NET_*, CARGO_PROFILE_*, ...), as against what it set for the crate.
fn is_cargos_setting(name: &str) -> bool {
    !(name.starts_with("CARGO_PKG_")
        || name.starts_with("CARGO_MANIFEST_")
        || name.starts_with("CARGO_BIN_")
        || name == "CARGO_CRATE_NAME"
        || name == "CARGO_PRIMARY_PACKAGE"
        || name == "CARGO_TARGET_TMPDIR"
        || name == "CARGO_MAKEFLAGS"
        || name.starts_with("CARGO_CFG_"))
}

/// A plug-in's process.
pub struct Run {
    host: Host,
    woken: Receiver<()>,
    // After the host, which works in it.
    folder: Folder,
}

struct Folder(PathBuf);

impl Folder {
    /// One that was not there: it is removed with all that is in it. No number comes twice in a process: Windows lets no
    /// folder be made in the place of one that another test is removing just then.
    fn new() -> Folder {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let path =
            |n| std::env::temp_dir().join(format!("ft-plugin-run-{}-{n}", std::process::id()));
        std::iter::repeat_with(|| NEXT.fetch_add(1, Ordering::Relaxed))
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
        Run::start_under(exe, true, None, before)
    }

    /// As [`Run::start`], under a FinalTools in which the person may let a plug-in that asks for it stay after its panel
    /// is closed, and has it that way or not.
    pub fn start_with_stays(exe: &Path, stays: bool, before: impl FnOnce(&Path)) -> Run {
        Run::start_under(exe, true, Some(stays), before)
    }

    /// As [`Run::start`], under a FinalTools from before a plug-in's settings had a page in it.
    pub fn start_before_settings(exe: &Path, before: impl FnOnce(&Path)) -> Run {
        Run::start_under(exe, false, None, before)
    }

    fn start_under(
        exe: &Path,
        settings: bool,
        stays: Option<bool>,
        before: impl FnOnce(&Path),
    ) -> Run {
        let folder = Folder::new();
        before(&folder.0);
        let launch = Launch {
            exe: exe.into(),
            data_dir: folder.0.clone(),
            dark: false,
            language: "zh-CN",
            settings,
            stays,
        };
        let (tx, woken) = channel();
        let wake = move || tx.send(()).unwrap_or(());
        let host = Host::start(&launch, Limits::default(), wake).expect("the program starts");
        Run {
            host,
            woken,
            folder,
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

    /// The same with one that may end because of it, and may not. Whether it is still there.
    pub fn offer(&mut self, message: impl FnOnce(&mut Host), limit: Duration) -> bool {
        message(&mut self.host);
        let until = Instant::now() + limit;
        loop {
            match self.next_by(until) {
                Some(Step::Action(_)) if Instant::now() < until => {}
                Some(Step::NotGone(_) | Step::Ended(_)) => return false,
                Some(Step::Action(_) | Step::Done) | None => return true,
            }
        }
    }

    /// The same with one that then ends by itself, as when there is another already: how it did, and with which code.
    /// Panics after `limit`.
    pub fn tell_last(
        &mut self,
        message: impl FnOnce(&mut Host),
        limit: Duration,
    ) -> (End, Option<u32>) {
        let ender = self.host.ender();
        message(&mut self.host);
        let until = Instant::now() + limit;
        loop {
            match self.next_by(until) {
                Some(Step::Ended(end)) => return (end, ender.exit_code()),
                Some(_) if Instant::now() < until => {}
                _ => panic!("it did not end in {limit:?}"),
            }
        }
    }

    /// Waits for what the plug-in does unasked, from threads of its own, until `enough` says so of one of its actions,
    /// which is returned. Panics after `limit`.
    pub fn wait(&mut self, limit: Duration, mut enough: impl FnMut(&Action) -> bool) -> Action {
        let until = Instant::now() + limit;
        loop {
            match self.next_by(until) {
                Some(Step::Action(action)) if enough(&action) => return action,
                Some(Step::Action(_) | Step::Done) if Instant::now() < until => {}
                Some(Step::NotGone(end) | Step::Ended(end)) => {
                    panic!("the plug-in ended: {end:?}")
                }
                _ => panic!("it did not come in {limit:?}"),
            }
        }
    }

    /// The process's number, by which its windows are known.
    pub fn pid(&self) -> u32 {
        self.host.pid()
    }

    /// The bytes of memory that are the process's alone.
    pub fn memory(&self) -> u64 {
        self.host.ender().memory().expect("it runs")
    }

    /// Tells it to end, which it is to do by itself and in time.
    pub fn quit(self) {
        self.quit_and(|_| ());
    }

    /// As [`Run::quit`], with a look at the plug-in's own folder when it is gone.
    pub fn quit_and(mut self, look: impl FnOnce(&Path)) {
        let ender = self.host.ender();
        self.host.quit();
        loop {
            match self.next() {
                Step::Ended(end) => break assert_eq!(end, End::Quit),
                Step::NotGone(end) => panic!("it is still there: {end:?}"),
                Step::Action(_) | Step::Done => {}
            }
        }
        // The host ends one that is late with exit code 1. The clock would not tell: the whole computer may stand still for
        // longer than the plug-in has.
        assert_eq!(ender.exit_code(), Some(0), "it had to be ended");
        look(&self.folder.0);
    }

    fn next(&mut self) -> Step {
        // Past the host's own limits there is always a step.
        loop {
            if let Some(step) = self.next_by(Instant::now() + Duration::from_secs(1)) {
                return step;
            }
        }
    }

    /// The next step, or none by `until`.
    fn next_by(&mut self, until: Instant) -> Option<Step> {
        loop {
            if let Some(step) = self.host.next() {
                return Some(step);
            }
            if Instant::now() >= until {
                return None;
            }
            let look = self.host.due().map_or(until, |due| due.min(until));
            let _ = self
                .woken
                .recv_timeout(look.saturating_duration_since(Instant::now()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_is_the_plug_ins_whichever_was_done_last() {
        let line = |name| {
            format!(
                r#"{{"filenames":["C:\\\\t\\\\{name}"],"executable":"C:\\\\t\\\\{name}","fresh":true}}"#
            )
        };
        let (own, other) = (line("some-plugin.exe"), line("some-reader.exe"));
        let program = Some(PathBuf::from(r"C:\t\some-plugin.exe"));
        for said in [format!("{own}\n{other}"), format!("{other}\n{own}")] {
            assert_eq!(program_of("some", &said), program);
        }
        assert_eq!(program_of("some", &other), None);
    }
}
