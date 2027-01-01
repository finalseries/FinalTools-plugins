//! The whole of it, on threads of its own.

use std::io;
use std::sync::mpsc::{channel, Sender};
use std::thread::JoinHandle;

use crate::core::{Core, Tell};
use crate::item::Item;
use crate::machine::Options;
use crate::reader::Reader;
use crate::shell::Real;
use crate::win::{Ear, Waker};

/// Where an item to be shown comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct From {
    /// The window of File Explorer, or the desktop's.
    pub window: isize,
    /// When Space was pressed for it, as `GetTickCount` counts. None if nobody pressed it: the preview that is open follows
    /// the selection, and one that was closed meanwhile is not to open again.
    pub pressed: Option<u32>,
}

/// What to do with the preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// Show this in place of what is shown; so many are selected in all.
    Show(Item, u32, From),
    /// What is shown stays; so many are selected now.
    Total(u32),
    Close,
    /// Whether the keys are heard. Told when it is on, at first and when it changes.
    Works(bool),
}

/// Ends with everything it asked of Windows when it is dropped.
pub struct Trigger {
    tell: Sender<Tell>,
    waker: Waker,
    thread: Option<JoinHandle<()>>,
}

impl Trigger {
    /// `act` is called on a thread of this one's, which hears nothing meanwhile.
    pub fn start(options: Options, act: impl FnMut(Act) + Send + 'static) -> io::Result<Trigger> {
        let (tell, told) = channel();
        let (ready, is_ready) = channel();
        let to = tell.clone();
        let run = move || {
            let ear = match Ear::new() {
                Ok(ear) => ear,
                Err(e) => return drop(ready.send(Err(e))),
            };
            let waker = ear.waker();
            let _ = ready.send(Ok(waker));
            let reader = Reader::new(Real, move |said| {
                if to.send(Tell::Said(Box::new(said))).is_ok() {
                    waker.wake();
                }
            });
            Core::new(ear, reader, options, act).run(&told);
        };
        let thread = std::thread::Builder::new()
            .name("explorer-trigger".into())
            .spawn(run)?;
        let ended = |_| io::Error::from(io::ErrorKind::BrokenPipe);
        let waker = is_ready.recv().map_err(ended)??;
        Ok(Trigger {
            tell,
            waker,
            thread: Some(thread),
        })
    }

    fn tell(&self, tell: Tell) {
        let _ = self.tell.send(tell);
        self.waker.wake();
    }

    pub fn set(&self, options: Options) {
        self.tell(Tell::Set(options));
    }

    /// The preview was closed, or shows something else: it follows nothing any more.
    pub fn forget(&self) {
        self.tell(Tell::Forget);
    }

    /// Asks Windows for the keys once more.
    pub fn retry(&self) {
        self.tell(Tell::Retry);
    }
}

impl Drop for Trigger {
    fn drop(&mut self) {
        self.tell(Tell::End);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
