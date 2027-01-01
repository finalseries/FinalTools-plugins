//! The plug-in's program, which FinalTools starts.
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    roon::app::run()
}

#[cfg(not(windows))]
fn main() {}
