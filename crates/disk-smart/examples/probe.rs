//! What the disks of this computer say to somebody without administrator rights. Nothing is written to any of them.
//!
//! - `probe`: who each is, and what it answers to what is asked of its kind. One that sleeps is left alone.
//!   `--all` asks each everything there is, `--wake` also those that sleep.
//! - `probe --times 20`: how long that takes, the process that asks included.
//! - `probe --units <file>`: reads a file of 256 MB or more past the cache, and whether the disks count as much.
//! - `probe --save <folder>`: the answers as they came, for a test. There is no serial number in them, but how much the
//!   disk was used: they are not for the repository.

use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;
use std::process::Command;
use std::time::{Duration, Instant};

use disk_smart::ask::{disks, Answer, Found, Query};
use disk_smart::verdict::verdict;
use disk_smart::worker::{read, serve, Asked, How, Outcome, Report, Said, WORKER};
use disk_smart::{ata, nvme};

const LIMIT: Duration = Duration::from_secs(3);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    let after = |name: &str| Some(args.get(args.iter().position(|a| a == name)? + 1)?.as_str());
    if has(WORKER) {
        return Ok(serve()?);
    }
    let program = std::env::current_exe()?;
    let all = disks().map_err(|why| format!("no list of disks: {why:?}"))?;
    println!("{} disks", all.len());
    let asked = |asked: Asked| read(Command::new(&program).arg(WORKER), &asked, LIMIT);
    let ask = |found: &Found| {
        let (found, wake) = (found.clone(), has("--wake"));
        // It is run by hand.
        let how = if has("--all") { How::All } else { How::ByHand };
        asked(Asked::Disk { found, wake, how })
    };
    if let Some(times) = after("--times") {
        let times: usize = times.parse()?;
        for (n, path) in all.iter().enumerate() {
            let mut took: Vec<_> = (0..times.max(1))
                .map(|_| {
                    let began = Instant::now();
                    let read = matches!(ask(path), Outcome::Read(_));
                    (began.elapsed(), read)
                })
                .collect();
            let read = took.iter().filter(|t| t.1).count();
            took.sort();
            let at = |part: usize| took[(took.len() * part / 100).min(took.len() - 1)].0;
            println!(
                "{n}: {read} of {} read, half in {:.1?}, 95% in {:.1?}",
                took.len(),
                at(50),
                at(95)
            );
        }
        return Ok(());
    }
    if let Some(file) = after("--units") {
        let counted = || -> Vec<_> {
            let of = |path| match ask(path) {
                Outcome::Read(Said::Disk(report)) => health(&report).map(|h| h.units_read),
                _ => None,
            };
            all.iter().map(of).collect()
        };
        let before = counted();
        let bytes = read_past_cache(file)?;
        println!("read {bytes} bytes");
        for (n, (before, now)) in before.iter().zip(counted()).enumerate() {
            let more = before
                .zip(now)
                .and_then(|(b, n)| nvme::bytes(n.checked_sub(b)?));
            println!("{n}: counts {more:?} bytes more");
        }
        return Ok(());
    }
    if let Outcome::Read(Said::Places(places)) = asked(Asked::Places) {
        let numbers = places.numbers.iter().map(|(_, n)| n);
        println!(
            "numbers {:?}, letters {:?}",
            numbers.collect::<Vec<_>>(),
            places.letters
        );
    }
    for (n, path) in all.iter().enumerate() {
        let report = match ask(path) {
            Outcome::Read(Said::Disk(report)) => report,
            other => {
                println!("\n{n}: {other:?}");
                continue;
            }
        };
        let of = verdict(&report);
        println!("\n{n}: {:?}, {:?} bytes", report.identity, report.size);
        println!("  {:?} {:?} {:?}", of.grade, of.findings, of.unknown);
        report.answers.iter().for_each(tell);
        if let Some(folder) = after("--save") {
            let file = std::path::Path::new(folder).join(format!("disk-{n}.json"));
            std::fs::write(file, serde_json::to_vec_pretty(&report)?)?;
        }
    }
    Ok(())
}

fn health(report: &Report) -> Option<nvme::Health> {
    let of = |a: &&Answer| a.query == Query::NvmeController;
    nvme::health(report.answers.iter().find(of)?.data.as_ref().ok()?)
}

fn tell(answer: &Answer) {
    let Answer { query, took, data } = answer;
    let data = match data {
        Ok(data) => data,
        Err(why) => return println!("  {query:?}: {why:?}, {took} us"),
    };
    println!("  {query:?}: {} bytes, {took} us", data.len());
    match query {
        Query::NvmeController | Query::NvmeDisk => println!("    {:?}", nvme::health(data)),
        Query::Predict => {
            println!("    fails: {:?}", ata::fails(data));
            match ata::attributes(data) {
                Some(all) => all.iter().for_each(|a| println!("    {a:?}")),
                None => println!("    no page of attributes"),
            }
        }
        _ => println!("    {:02x?}", &data[..data.len().min(64)]),
    }
}

/// At most 1 GB of it.
fn read_past_cache(file: &str) -> std::io::Result<u64> {
    const PART: usize = 1 << 20;
    const SECTOR: usize = 4096;
    // `FILE_FLAG_NO_BUFFERING`: whole sectors, to where a sector may begin.
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(0x2000_0000)
        .open(file)?;
    let mut buffer = vec![0; PART + SECTOR];
    let at = buffer.as_ptr().align_offset(SECTOR);
    let mut all = 0;
    while all < 1 << 30 {
        match file.read(&mut buffer[at..at + PART])? {
            0 => break,
            n => all += n as u64,
        }
    }
    Ok(all)
}
