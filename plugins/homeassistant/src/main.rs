//! The plug-in's program, which FinalTools starts when the person opens it and ends when they close it.
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    homeassistant::run();
}

#[cfg(not(windows))]
fn main() {}
