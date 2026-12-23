//! The plug-in's program, which FinalTools starts.
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    ft_plugin_guest::run::<roon::Roon>()
}

#[cfg(not(windows))]
fn main() {}
