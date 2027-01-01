//! How the window listens to the service: on a thread of its own, as long as somebody wants to know, and to nobody else
//! that has taken the name of its pipe. Nothing is ever said to it.

use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;
use std::sync::Arc;
use std::time::Duration;

use windows::Win32::Storage::FileSystem::FILE_FLAG_OVERLAPPED;

use crate::heat::client::is_paused;
use crate::heat::sys::{server_of, Service};
use crate::source::Lack;
pub use pipe::{Ends, Pipe};

#[allow(unsafe_code)]
mod pipe;

const BEGINS: Duration = Duration::from_secs(10);
/// How long it is waited before it is tried again.
const AGAIN: Duration = Duration::from_secs(5);
const STEP: Duration = Duration::from_millis(100);
/// `SECURITY_ANONYMOUS`: whoever is at the other end learns nothing of the person.
const NOBODY: u32 = 0;

/// Ends when it is let go of, also while it waits for what the other end does not say. None when Windows has nothing left for
/// it: then nothing is heard.
pub struct Ear(Option<Arc<Ends>>);

impl Ear {
    /// `hear` has the pipe until it says no more, or why there is none; then it is tried again. It is to stop as soon as the
    /// second is true.
    pub fn begin(
        open: impl Fn() -> Result<File, Lack> + Send + 'static,
        mut hear: impl FnMut(Result<Pipe, Lack>, &Ends) + Send + 'static,
    ) -> Ear {
        let Ok(ends) = Ends::new() else {
            return Ear(None);
        };
        let own = ends.clone();
        std::thread::spawn(move || {
            while !own.is() {
                let pipe = open().and_then(|file| {
                    let pipe = Pipe::new(file, own.clone());
                    pipe.map_err(|_| Lack::NoAnswer)
                });
                hear(pipe, &own);
                for _ in 0..AGAIN.as_millis() / STEP.as_millis() {
                    if own.is() {
                        return;
                    }
                    std::thread::sleep(STEP);
                }
            }
        });
        Ear(Some(ends))
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        if let Some(ends) = &self.0 {
            ends.end();
        }
    }
}

/// Has the service begin if it does not run.
pub fn open_service(pipe: &str) -> Result<File, Lack> {
    let service = Service::find().map_err(|_| Lack::NoAnswer)?;
    let service = service.ok_or(Lack::NotInstalled)?;
    if is_paused() {
        return Err(Lack::NoAnswer);
    }
    let process = service.runs(BEGINS).ok_or(Lack::NoAnswer)?;
    open(pipe, process).ok_or(Lack::NoAnswer)
}

/// Only if it is of that process. To be read with [`Pipe`].
pub fn open(pipe: &str, process: u32) -> Option<File> {
    let mut options = File::options();
    options.read(true).security_qos_flags(NOBODY);
    let pipe = options.custom_flags(FILE_FLAG_OVERLAPPED.0).open(pipe);
    pipe.ok().filter(|pipe| server_of(pipe) == Some(process))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heat::service::End;
    use std::io::Read;
    use std::sync::mpsc::channel;

    /// The other end is there and says nothing, or half of something, and is not let go of either.
    #[test]
    fn whoever_waits_for_what_never_comes_stops_when_nobody_listens() {
        let own = std::process::id();
        for (n, said) in [&b""[..], b"half"].into_iter().enumerate() {
            let name = format!(r"\\.\pipe\FinalTools.Ear.Test.{own}.{n}");
            let ends = End::all(&name, "D:P(A;;GA;;;WD)").unwrap();
            let (to, began) = channel();
            let (left, goes) = channel();
            let (over, waits) = channel::<()>();
            let other = std::thread::spawn(move || {
                assert!(ends[0].waits() && (said.is_empty() || ends[0].says(said)));
                to.send(()).unwrap();
                // As long as the test takes: until the other side of it is let go of.
                let _ = waits.recv();
            });
            let open = move || open(&name, own).ok_or(Lack::NoAnswer);
            let ear = Ear::begin(open, move |pipe, _| {
                if let Ok(mut pipe) = pipe {
                    left.send(pipe.read_exact(&mut [0; 8]).is_err()).unwrap();
                }
            });
            began.recv_timeout(Duration::from_secs(20)).unwrap();
            assert!(goes.recv_timeout(Duration::from_millis(300)).is_err());
            drop(ear);
            assert_eq!(goes.recv_timeout(Duration::from_secs(5)), Ok(true));
            drop(over);
            other.join().unwrap();
        }
    }
}
