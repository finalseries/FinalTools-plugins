//! The plug-in's program, which FinalTools starts. For work on it: `--alone [--dark] [<picture>]` opens it without.
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|a| a != "--alone") {
        return media_editor::app::run();
    }
    lang::inherit();
    let rest: Vec<_> = args.collect();
    let dark = rest.iter().any(|a| a == "--dark");
    let file = rest.into_iter().find(|a| a != "--dark");
    media_editor::app::run_alone(dark, file.map(Into::into));
}

#[cfg(not(windows))]
fn main() {}
