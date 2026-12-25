//! The plug-in's program, which FinalTools starts. The panel starts it again as the window:
//! `--window <the plug-in's folder> <FinalTools' program>`, which also works by itself, for work on it.
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [flag, folder, host @ ..] if flag == own_window::beside::WINDOW => {
            let host = host.first().map(Into::into).unwrap_or_default();
            homeassistant::window::run(folder.into(), host);
        }
        _ => ft_plugin_guest::run::<homeassistant::HomeAssistant>(),
    }
}

#[cfg(not(windows))]
fn main() {}
