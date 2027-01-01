//! The plug-in's program, which FinalTools starts. It starts itself again with `--window` for what is to be seen outside of
//! FinalTools' panel: see `front.rs`.
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == localsend::front::WINDOW)
    {
        lang::inherit();
        localsend::window::run();
    } else {
        localsend::app::run()
    }
}

#[cfg(not(windows))]
fn main() {}
