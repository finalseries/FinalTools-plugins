//! The process that reads, for the tests.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    #[cfg(windows)]
    safe_read::worker::run(&[&preview_archive::Archives])
}
