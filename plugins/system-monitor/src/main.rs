//! The plug-in's program, which FinalTools starts.
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    use windows::Win32::System::LibraryLoader::{
        SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };
    // Before anything else, and before the libraries `build.rs` has wait for it. The folder of this program can be
    // written to by any other of the person's, so nothing is taken from it (SM-EDGE-108).
    // SAFETY: a call by value.
    if unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) }.is_ok() {
        system_monitor::app::run();
    }
}

#[cfg(not(windows))]
fn main() {}
