//! The program with the rights the plug-in has not: it puts the driver and the service for the temperature of the processor
//! into place, takes them away, and is that service. See `src/heat/mod.rs`.
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    use system_monitor::heat::ask::{have_own, Outcome, Verb};
    use system_monitor::heat::{service, setup};
    use windows::Win32::System::LibraryLoader::{
        SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };
    // Before anything else, as in the plug-in's own program.
    // SAFETY: a call by value.
    if unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) }.is_err() {
        std::process::exit(1);
    }
    let what = std::env::args().nth(1);
    let outcome = match what.as_deref() {
        Some("service") => match service::run() {
            true => Outcome::Done,
            false => Outcome::Unknown,
        },
        Some("install") => setup::install(),
        Some("remove") => setup::remove(),
        // From the list of programs of Windows, which does not ask the person itself.
        Some("uninstall") => have_own(Verb::Remove),
        _ => Outcome::Unknown,
    };
    std::process::exit(outcome.code() as i32);
}

#[cfg(not(windows))]
fn main() {}
