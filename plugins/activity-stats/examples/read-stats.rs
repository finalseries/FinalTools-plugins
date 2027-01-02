//! Says all that is in the statistics, as text: `cargo run -p activity-stats --example read-stats -- <folder or copy>`, where
//! the folder is `stats` or `kept-<number>` in that of the data, and the copy a file of `copies`. Changes nothing.
//! `docs/activity-stats-data.md` has what each line means.

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    let Some(path) = std::env::args_os().nth(1).map(std::path::PathBuf::from) else {
        eprintln!("read-stats <folder or copy>");
        return std::process::ExitCode::FAILURE;
    };
    match read::all(&path) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
mod read {
    use std::path::Path;

    use activity_stats::disk::Folder;
    use activity_stats::stats::copy::Copies;
    use activity_stats::stats::day::{Day, Of};
    use activity_stats::stats::set::{look_in, What};
    use activity_stats::stats::{code, sum::Sum};

    pub fn all(path: &Path) -> Result<(), String> {
        if path.is_dir() {
            return folder(&Folder::new(path));
        }
        // A copy is the files of a content in one: they are looked at in a folder of their own.
        let name = path.file_name().and_then(|n| n.to_str());
        let number = name.and_then(|n| n.strip_prefix("copy-")?.strip_suffix(".dat")?.parse().ok());
        let (Some(number), Some(above)) = (number, path.parent()) else {
            return Err("neither a folder nor a copy".into());
        };
        let copies = Copies(Folder::new(above));
        let (head, _, _) = copies.look(number).map_err(|e| format!("{e:?}"))?;
        println!("{head:?}");
        let to = std::env::temp_dir().join(format!("read-stats-{}", std::process::id()));
        std::fs::create_dir(&to).map_err(|e| e.to_string())?;
        let made = Folder::new(&to);
        let done = made.held().map_err(|e| e.to_string()).and_then(|held| {
            let held = held.ok_or("it is gone")?;
            copies.unpack(number, &held).map_err(|e| format!("{e:?}"))?;
            drop(held);
            folder(&made)
        });
        let _ = std::fs::remove_dir_all(&to);
        done
    }

    fn folder(folder: &Folder) -> Result<(), String> {
        let found = look_in(folder).map_err(|e| format!("{e:?}"))?;
        let (whole, _) = found.ok_or("there is no index")?;
        println!(
            "version {} generation {}",
            whole.index.version, whole.index.generation
        );
        println!("{:?}", whole.index.meta);
        for (id, program) in &whole.names.programs {
            println!("program {id} {program:?}");
        }
        for (id, net) in &whole.names.nets {
            println!("interface {id} {net:?}");
        }
        for part in &whole.index.parts {
            let name = part.name();
            println!("file {name} {} bytes, check {:016x}", part.long, part.check);
            let bytes = std::fs::read(folder.path().join(name)).map_err(|e| e.to_string())?;
            let bad = |e| format!("{e:?}");
            match part.what {
                What::Names => {}
                What::Recent | What::Days(_) => {
                    for (day, of) in code::read_days(&bytes).map_err(bad)? {
                        for (hour, counts) in &of.hours {
                            println!("{day} hour {hour} {:?}", counts.0);
                        }
                        for (id, counts) in &of.programs {
                            println!("{day} program {id} {:?}", counts.0);
                        }
                        for (id, net) in &of.nets {
                            println!(
                                "{day} interface {id} {:?} {:?}",
                                net.hours,
                                net.missed.ranges()
                            );
                        }
                        for what in Of::ALL
                            .into_iter()
                            .filter(|w| !of.of(*w).ranges().is_empty())
                        {
                            println!("{day} minutes {what:?} {:?}", of.of(what).ranges());
                        }
                        for (number, boot) in &of.boots {
                            println!("{day} boot {number} {boot:?}");
                        }
                    }
                }
                What::RecentKeys | What::Keys(_) => {
                    for (day, keys) in code::read_keys(&bytes).map_err(bad)? {
                        println!("{day} keys {keys:?}");
                    }
                }
            }
        }
        let Sum { first, last, .. } = whole.sum;
        let of = |day: Option<Day>| day.map_or("-".into(), |d| d.to_string());
        println!("from {} to {}", of(first), of(last));
        println!("{:?}", whole.sum);
        Ok(())
    }
}
