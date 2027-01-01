//! The plug-in's program, which FinalTools starts. It starts itself again with `--window` for the cards: see `front.rs`.
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    let first = std::env::args_os().nth(1);
    if first.is_some_and(|a| a == todo::front::WINDOW) {
        todo::window::run();
    } else {
        ft_plugin_guest::run::<todo::Todo>();
    }
}

#[cfg(not(windows))]
fn main() {}
