//! A test in a process of its own, with a folder of its own for what it has go wrong (src/trial.rs).
#![allow(dead_code)]

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use crate::sample::NO_WINDOW;

/// Runs `case` in a process of its own. `with` tells several of one test from each other.
pub fn alone(name: &str, with: &str, case: impl FnOnce(&Wishes)) {
    if std::env::var("CASE").as_deref() == Ok(&format!("{name} {with}")) {
        let place = std::env::var_os("SYSTEM_MONITOR_TRIAL").unwrap();
        return case(&Wishes(place.into()));
    }
    let folder = format!("sm-alone-{}-{name}-{with}", std::process::id());
    let place = std::env::temp_dir().join(folder);
    std::fs::create_dir_all(&place).unwrap();
    let out = Command::new(std::env::current_exe().unwrap())
        .args([name, "--exact", "--include-ignored", "--nocapture"])
        .env("CASE", format!("{name} {with}"))
        .env("WITH", with)
        .env("SYSTEM_MONITOR_TRIAL", &place)
        .creation_flags(NO_WINDOW)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    print!("{said}");
    let failed = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{name} {with}: {failed}");
    let _ = std::fs::remove_dir_all(&place);
}

/// Its folder for what is to go wrong (src/trial.rs), and for what it says.
pub struct Wishes(pub PathBuf);

impl Wishes {
    pub fn wish(&self, name: &str) {
        self.wish_with(name, "");
    }

    pub fn wish_with(&self, name: &str, text: &str) {
        std::fs::write(self.0.join(name), text).unwrap();
    }

    pub fn unwish(&self, name: &str) {
        std::fs::remove_file(self.0.join(name)).unwrap();
    }

    pub fn said(&self, name: &str) -> Vec<String> {
        let text = std::fs::read_to_string(self.0.join(name)).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }
}
