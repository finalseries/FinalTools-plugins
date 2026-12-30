//! The plug-in's program, which FinalTools starts. Its panel starts it as the canvas, a window of its own.
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.split_first() {
        Some((flag, [folder, rest @ ..])) if flag == own_window::beside::WINDOW => {
            let host = rest.first().cloned().unwrap_or_default();
            imagegen::canvas::app::run(folder.into(), host.into());
        }
        _ => ft_plugin_guest::run::<imagegen::ImageGen>(),
    }
}

#[cfg(not(windows))]
fn main() {}
