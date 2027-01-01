//! The plug-in's program, which FinalTools starts, and which starts itself again to ask a disk.
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() -> std::io::Result<()> {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == disk_smart::worker::WORKER)
    {
        lang::inherit();
        return disk_smart::worker::serve();
    }
    ft_plugin_guest::run::<disk_health::DiskHealth>()
}

#[cfg(not(windows))]
fn main() {}
