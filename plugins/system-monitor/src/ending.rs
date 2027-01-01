//! The end of the program, whoever brings it about: the person at the window, FinalTools, or Windows as the person signs
//! out. FinalTools gives two seconds, and Windows not much more.

use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::diagnostics::{self, note, End, Event};
use crate::disk::Folder;
use crate::frame::Frame;
use crate::running::{self, Process};
use crate::settings::keeper::Keeper;
use crate::settings::store::Failure;
use crate::stop::Brake;

/// Of the two seconds. The process has to be gone within them, too.
const LIMIT: Duration = Duration::from_millis(1400);

pub struct Ending {
    pub folder: Folder,
    pub keeper: Keeper,
    pub own: Process,
    pub host: Option<Process>,
    /// Of what ends other processes.
    pub brake: Arc<Brake>,
    /// How the window is now.
    frame: Mutex<Option<Frame>>,
    /// Held while the end is on its way: whoever comes second waits for it, for the process ends when it returns.
    ended: Mutex<bool>,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Ending {
    pub fn new(folder: Folder, keeper: Keeper, own: Process, host: Option<Process>) -> Ending {
        Ending {
            folder,
            keeper,
            own,
            host,
            brake: Arc::default(),
            frame: Mutex::new(None),
            ended: Mutex::new(false),
        }
    }

    /// Leaves the mark by which the next start knows how this one ended.
    pub fn mark(&self) {
        if let Err(e) = running::mark(&self.folder, self.own, self.host) {
            note(Event::MarkNotWritten(Failure::from(e).code()));
        }
    }

    pub fn is_at(&self, frame: Frame) {
        *lock(&self.frame) = Some(frame);
    }

    /// Keeps what is not kept yet, and says in the files that this is an end as it should be. Nobody is asked anything.
    /// It returns in time whatever the disk does.
    pub fn finish(self: &Arc<Self>, by: End) {
        // Before all else, and without waiting for anything.
        self.brake.hold();
        let mut ended = lock(&self.ended);
        if std::mem::replace(&mut *ended, true) {
            return;
        }
        let (this, (tx, rx)) = (self.clone(), channel());
        std::thread::spawn(move || {
            this.write(by);
            let _ = tx.send(());
        });
        let _ = rx.recv_timeout(LIMIT);
    }

    fn write(&self, by: End) {
        // First: on a busy computer there may be no time for the rest, and it is an end as it should be all the same.
        let _ = running::unmark(&self.folder, self.own);
        let _ = self.keeper.finish(Duration::from_millis(800));
        if let Some(Err(e)) = lock(&self.frame).as_ref().map(|f| f.write(&self.folder)) {
            note(Event::FrameNotSaved(Failure::from(e).code()));
        }
        note(Event::Ended(by));
        diagnostics::finish(Duration::from_millis(300));
    }

    /// It was not the end after all: another program had Windows call it off.
    pub fn stay(&self) {
        let mut ended = lock(&self.ended);
        if std::mem::replace(&mut *ended, false) {
            self.mark();
        }
        self.brake.let_go();
    }
}
