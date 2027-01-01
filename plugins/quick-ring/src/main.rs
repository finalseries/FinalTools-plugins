//! The plug-in's program. FinalTools starts it without arguments, and it starts itself again for what it opens.
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    let mut words = std::env::args_os().skip(1);
    match (words.next(), words.next()) {
        (Some(open), Some(what)) if open == quick_ring::OPEN => {
            lang::inherit();
            quick_ring::open(&what)
        }
        _ => ft_plugin_guest::run::<quick_ring::QuickRing>(),
    }
}

#[cfg(not(windows))]
fn main() {}
