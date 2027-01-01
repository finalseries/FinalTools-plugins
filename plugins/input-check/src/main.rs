//! The plug-in's program, which FinalTools starts. For work on it: `--alone [--dark] [--look <view>]` opens it by itself.
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--alone") {
        lang::inherit();
        let dark = args.iter().any(|a| a == "--dark");
        let look = args.iter().skip_while(|a| *a != "--look").nth(1);
        input_check::app::run_alone(dark, look.cloned());
    } else {
        input_check::app::run();
    }
}

#[cfg(not(windows))]
fn main() {}
