//! The plug-in's program, which FinalTools starts. It starts itself again with `--window` for what is to be seen beside the
//! panel: see `front.rs`.
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == localsend::front::WINDOW)
    {
        localsend::window::run();
    } else {
        ft_plugin_guest::run::<localsend::LocalSend>()
    }
}

#[cfg(not(windows))]
fn main() {}
