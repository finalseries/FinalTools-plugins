//! How the window listens to the service: on a thread of its own, as long as somebody wants to know, and to nobody else
//! that has taken the name of its pipe. Nothing is ever said to it.

use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::heat::client::is_paused;
use crate::heat::sys::{server_of, Service};
use crate::source::Lack;

const BEGINS: Duration = Duration::from_secs(10);
/// How long it is waited before it is tried again.
const AGAIN: Duration = Duration::from_secs(5);
const STEP: Duration = Duration::from_millis(100);
/// `SECURITY_ANONYMOUS`: whoever is at the other end learns nothing of the person.
const NOBODY: u32 = 0;

/// Ends when it is let go of.
pub struct Ear(Arc<AtomicBool>);

impl Ear {
    /// `hear` has the pipe until it says no more, or why there is none; then it is tried again. It is to stop as soon as the
    /// second is true.
    pub fn begin(
        open: impl Fn() -> Result<File, Lack> + Send + 'static,
        mut hear: impl FnMut(Result<File, Lack>, &AtomicBool) + Send + 'static,
    ) -> Ear {
        let ends = Arc::new(AtomicBool::new(false));
        let own = ends.clone();
        std::thread::spawn(move || {
            while !own.load(Ordering::Acquire) {
                hear(open(), &own);
                for _ in 0..AGAIN.as_millis() / STEP.as_millis() {
                    if own.load(Ordering::Acquire) {
                        return;
                    }
                    std::thread::sleep(STEP);
                }
            }
        });
        Ear(ends)
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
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

/// Only if it is of that process.
pub fn open(pipe: &str, process: u32) -> Option<File> {
    let mut options = File::options();
    let pipe = options.read(true).security_qos_flags(NOBODY).open(pipe);
    pipe.ok().filter(|pipe| server_of(pipe) == Some(process))
}
