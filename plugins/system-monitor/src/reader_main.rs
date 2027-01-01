//! The program with the rights the plug-in has not: it puts the service that reads what only an administrator may into place,
//! and the driver for the temperature of the processor, takes them away, and is that service. See `src/heat/mod.rs`. And it does
//! the one thing the person has just agreed to, and ends (`src/acts/mod.rs`).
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
    let with: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|of| of.to_string_lossy().into_owned())
        .collect();
    let what = with.first().map(String::as_str);
    if let (Some("install" | "install-reader"), Some(language)) = (what, with.get(1)) {
        // It says no more than which of two names, both of this program itself, is given to what is put there.
        lang::told(language);
    }
    let outcome = match what {
        Some("service") => match service::run() {
            true => Outcome::Done,
            false => Outcome::Unknown,
        },
        Some("install") => setup::install(true),
        Some("install-reader") => setup::install(false),
        Some("remove-driver") => setup::remove_driver(),
        Some("remove") => setup::remove(),
        // From the list of programs of Windows, which does not ask the person itself.
        Some("uninstall") => have_own(Verb::Remove),
        // One thing the person has agreed to just now.
        _ => std::process::exit(system_monitor::acts::does(&with).code() as i32),
    };
    std::process::exit(outcome.code() as i32);
}

#[cfg(not(windows))]
fn main() {}
