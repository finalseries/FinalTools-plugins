//! The plug-in's program. FinalTools starts it without arguments, and it starts itself again for each piece of work.
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    match std::env::args().nth(1).as_deref() {
        Some(convert::WORK) => convert::work(),
        _ => ft_plugin_guest::run::<convert::Convert>(),
    }
}

#[cfg(not(windows))]
fn main() {}
