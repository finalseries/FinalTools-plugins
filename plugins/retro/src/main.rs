//! The plug-in's program, which FinalTools starts.
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    retro::run();
}

#[cfg(not(windows))]
fn main() {}
