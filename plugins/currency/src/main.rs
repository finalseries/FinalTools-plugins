//! The plug-in's program, which FinalTools starts.
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    currency::run();
}

#[cfg(not(windows))]
fn main() {}
