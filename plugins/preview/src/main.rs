//! The plug-in's program. FinalTools starts it without arguments, and it starts itself again for the other four roles
//! (`lib.rs`).
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let role = arguments.first().and_then(|a| a.to_str());
    if role.is_some() {
        lang::inherit();
    }
    match role {
        Some(preview::READ) => safe_read::worker::run(preview::DECODERS),
        Some(preview::SHOW) => preview::show(arguments.get(1).map(Into::into)),
        Some(preview::OPEN) => preview::open(&arguments[1..]),
        Some(preview::COPY) => preview::copy(),
        _ => ft_plugin_guest::run::<preview::Preview>(),
    }
}

#[cfg(not(windows))]
fn main() {}
