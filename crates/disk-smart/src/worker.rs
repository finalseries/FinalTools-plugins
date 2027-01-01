//! A driver may keep whoever asks it waiting for good, and a thread in such a call cannot be ended. So a disk is asked by
//! a process of its own, which is the same program started with [`WORKER`], and is given up after a while.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::JobObjects::*;

use crate::ask::{self, Answer, Disk, Found, Identity, Lack, Query};

/// The argument that makes a program [`serve`].
pub const WORKER: &str = "--disk-smart-worker";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// An answer is some kilobytes.
const LONGEST: u64 = 1 << 20;
/// How long the process has until it is about to ask. That says nothing of the disk: on a computer that is busy it takes
/// seconds, and the disk then answers in some milliseconds all the same.
const TO_START: Duration = Duration::from_secs(20);
/// How long Windows has to get rid of one that was ended.
const TO_GO: Duration = Duration::from_millis(500);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Asked {
    /// Where the disks are: [`Said::Places`].
    Places,
    Disk {
        /// One of [`ask::disks`], and the same one still.
        found: Found,
        /// Whether it may be woken.
        wake: bool,
        how: How,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum How {
    /// What can be asked without anybody having said so.
    Unasked,
    /// The person said so.
    ByHand,
    /// Every question there is, and not only those for its bus: to find out what a disk takes.
    All,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Said {
    Places(Places),
    Disk(Report),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Places {
    /// The number of each disk, by its path.
    pub numbers: Vec<(String, u32)>,
    /// Each letter, and the numbers of the disks it is on.
    pub letters: Vec<(char, Vec<u32>)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub identity: Identity,
    /// In bytes.
    pub size: Option<u64>,
    pub answers: Vec<Answer>,
}

#[derive(Debug)]
pub enum Outcome {
    Read(Said),
    /// The disk could not be asked at all.
    Lack(Lack),
    /// It took too long and was ended.
    Late(Late),
    /// The process came to nothing.
    Failed(io::Error),
}

/// A process that was ended. Until it is gone it still has the disk, and counts as one at work.
#[derive(Debug)]
pub struct Late(Child);

impl Late {
    pub fn gone(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(Some(_)))
    }
}

/// What the worker does: it is asked on its input, answers on its output, and returns.
pub fn serve() -> io::Result<()> {
    let mut line = String::new();
    io::stdin().lock().take(LONGEST).read_line(&mut line)?;
    let asked: Asked = serde_json::from_str(&line)?;
    let mut out = io::stdout().lock();
    // From here on it is the disk that takes its time.
    out.write_all(b"\n")?;
    out.flush()?;
    serde_json::to_writer(&mut out, &answer(&asked))?;
    out.flush()
}

fn answer(asked: &Asked) -> Result<Said, Lack> {
    match asked {
        Asked::Places => {
            let number = |d: Found| Some((Disk::open(&d.path, false).ok()?.number()?, d.path));
            let numbers = ask::disks()?.into_iter().filter_map(number);
            let numbers = numbers.map(|(n, path)| (path, n)).collect();
            let letters = ask::letters();
            Ok(Said::Places(Places { numbers, letters }))
        }
        Asked::Disk { found, wake, how } => report(found, *wake, *how).map(Said::Disk),
    }
}

fn report(found: &Found, wake: bool, how: How) -> Result<Report, Lack> {
    // Whatever it is told, it opens nothing but a disk that is there.
    let there = || Ok(ask::disks()?.contains(found));
    if !there()? {
        return Err(Lack::Gone);
    }
    let disk = Disk::open(&found.path, wake)?;
    let identity = disk.identity()?;
    // Unasked, a disk that may have stopped by itself is asked no more than who it is, which Windows knows without it.
    let quiet = how == How::Unasked && identity.bus != ask::Bus::Nvme;
    let size = if quiet { None } else { disk.size() };
    let all = match how {
        How::All => &Query::ALL,
        _ => Query::of(identity.bus, how == How::ByHand),
    };
    let mut answers: Vec<Answer> = Vec::new();
    for query in all {
        // The log of the disk alone is for a controller that gives none of its own.
        let has = answers
            .iter()
            .any(|a| a.query == Query::NvmeController && a.data.is_ok());
        if *query != Query::NvmeDisk || how == How::All || !has {
            answers.push(disk.answer(*query));
        }
    }
    // Another may have come in its place meanwhile.
    if !there()? {
        return Err(Lack::Gone);
    }
    Ok(Report {
        identity,
        size,
        answers,
    })
}

/// Starts `program`, which is to [`serve`], and waits for its answer, no longer than `limit` from when it asks the disk.
pub fn read(program: &mut Command, asked: &Asked, limit: Duration) -> Outcome {
    let started = program
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    let mut child = match started {
        Ok(child) => child,
        Err(why) => return Outcome::Failed(why),
    };
    let told = tell(&mut child, asked);
    let (job, heard) = match told {
        Ok(told) => told,
        Err(why) => {
            let _ = child.kill();
            return Outcome::Failed(why);
        }
    };
    let began = heard.recv_timeout(TO_START);
    let said = match began {
        Ok(Ok(_)) => heard.recv_timeout(limit),
        not => not,
    };
    match said {
        Ok(Ok(said)) => match serde_json::from_slice::<Result<Said, Lack>>(&said) {
            Ok(Ok(said)) => Outcome::Read(said),
            Ok(Err(lack)) => Outcome::Lack(lack),
            Err(why) => Outcome::Failed(why.into()),
        },
        Ok(Err(why)) => Outcome::Failed(why),
        Err(RecvTimeoutError::Disconnected) => Outcome::Failed(io::ErrorKind::BrokenPipe.into()),
        Err(RecvTimeoutError::Timeout) => {
            // This ends it, and whatever it had started.
            drop(job);
            let mut late = Late(child);
            let until = Instant::now() + TO_GO;
            while !late.gone() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
            Outcome::Late(late)
        }
    }
}

type Heard = std::sync::mpsc::Receiver<io::Result<Vec<u8>>>;

/// What is heard is that it begins, and then all it says. It does nothing before it is told what to, and it is in the job by then.
fn tell(child: &mut Child, asked: &Asked) -> io::Result<(OwnedHandle, Heard)> {
    let job = job(child)?;
    let none = || io::Error::from(io::ErrorKind::BrokenPipe);
    let (mut input, output) = (
        child.stdin.take().ok_or_else(none)?,
        child.stdout.take().ok_or_else(none)?,
    );
    let (say, heard) = channel();
    std::thread::Builder::new()
        .name("disk-smart-reader".into())
        .spawn(move || {
            let (mut output, mut said) = (BufReader::new(output.take(LONGEST)), Vec::new());
            match output.read_until(b'\n', &mut said) {
                Ok(1) => drop(say.send(Ok(Vec::new()))),
                Ok(_) => return,
                Err(why) => return drop(say.send(Err(why))),
            }
            said.clear();
            let all = output.read_to_end(&mut said);
            let _ = say.send(all.map(|_| said));
        })?;
    let mut line = serde_json::to_vec(asked)?;
    line.push(b'\n');
    input.write_all(&line)?;
    Ok((job, heard))
}

/// A job that ends the process when it is closed, and so with this process as well.
fn job(child: &Child) -> io::Result<OwnedHandle> {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: the job is owned at once. The limits live through the call, which is told their size. The process is open.
    unsafe {
        let job = CreateJobObjectW(None, None)?;
        let owned = OwnedHandle::from_raw_handle(job.0);
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )?;
        AssignProcessToJobObject(job, HANDLE(child.as_raw_handle()))?;
        Ok(owned)
    }
}
