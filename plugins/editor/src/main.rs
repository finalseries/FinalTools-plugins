//! The plug-in's program, which FinalTools starts. For work on it: `--data <folder> [--dark] [files]` opens it alone.
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.split_first() {
        Some((flag, rest)) if flag == "--data" && !rest.is_empty() => {
            lang::inherit();
            let dark = rest.get(1).is_some_and(|a| a == "--dark");
            let files = rest[1 + usize::from(dark)..].iter().map(Into::into);
            editor::app::run_alone(rest[0].clone().into(), dark, files.collect());
        }
        _ => editor::app::run(),
    }
}

#[cfg(not(windows))]
fn main() {}
