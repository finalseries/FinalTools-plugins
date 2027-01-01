//! A plug-in with nothing to see, for `tests/host.rs`: it asks the disks from where the real one will, under FinalTools'
//! own host, and says how that went. Told `late`, its worker never answers and is given up; told `stuck`, it is not yet.

use std::process::Command;
use std::time::{Duration, Instant};

use disk_smart::ask::disks;
use disk_smart::worker::{read, serve, Asked, How, Outcome, WORKER};
use ft_plugin_guest::core::protocol::{Level, ToPlugin};
use ft_plugin_guest::{Host, Plugin, Remote};

/// The argument of a worker that never answers, before the file it writes its number to.
const NEVER: &str = "--never";

#[derive(Default)]
struct Hosted;

impl Plugin for Hosted {
    fn handle(&mut self, message: ToPlugin, _: &[u8], host: &mut Host) {
        let (remote, pid) = (host.remote(), host.data_dir().join("pid"));
        match message {
            ToPlugin::Open { .. } => drop(std::thread::spawn(move || all(&remote))),
            ToPlugin::Input { text, .. } if !text.is_empty() => {
                let (up, written) = (remote.clone(), pid.clone());
                std::thread::spawn(move || {
                    while !written.exists() {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    up.notify("up", Level::Info);
                });
                let limit = Duration::from_millis(if text == "late" { 300 } else { 60_000 });
                std::thread::spawn(move || {
                    let mut never = Command::new(std::env::current_exe().unwrap());
                    let began = Instant::now();
                    let end = match read(never.arg(NEVER).arg(pid), &Asked::Places, limit) {
                        Outcome::Late(mut late) => late.gone(),
                        _ => false,
                    };
                    let took = began.elapsed().as_millis();
                    remote.notify(&format!("gone {end} {took}"), Level::Info);
                });
            }
            _ => {}
        }
    }
}

fn all(remote: &Remote) {
    let all = disks().unwrap_or_default();
    let program = std::env::current_exe().unwrap();
    let (mut read_, mut known) = (0, 0);
    for found in &all {
        let (found, wake, how) = (found.clone(), false, How::Unasked);
        let asked = Asked::Disk { found, wake, how };
        match read(
            Command::new(&program).arg(WORKER),
            &asked,
            Duration::from_secs(10),
        ) {
            Outcome::Read(_) => read_ += 1,
            // One that sleeps, or a disk of a virtual machine that says nothing of that.
            Outcome::Lack(_) => known += 1,
            Outcome::Late(_) | Outcome::Failed(_) => {}
        }
    }
    remote.notify(&format!("disks {} {read_} {known}", all.len()), Level::Info);
}

fn main() {
    let mut args = std::env::args_os().skip(1);
    match args.next() {
        Some(a) if a == WORKER => serve().unwrap(),
        Some(a) if a == NEVER => {
            std::fs::write(args.next().unwrap(), std::process::id().to_string()).unwrap();
            // As one that has begun to ask.
            println!();
            std::thread::sleep(Duration::from_secs(120));
        }
        _ => ft_plugin_guest::run::<Hosted>(),
    }
}
