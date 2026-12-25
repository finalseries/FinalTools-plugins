//! Where the threads that listen and the window meet.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use crate::mail::Mail;
use crate::state::State;

#[derive(Clone, Default)]
pub struct Book {
    state: Arc<Mutex<State>>,
    /// The window was told that there is something new, and did not look yet.
    told: Arc<AtomicBool>,
    news: Mail<()>,
}

impl Book {
    /// `write` says whether there is something new to see.
    pub fn write(&self, write: impl FnOnce(&mut State) -> bool) {
        let news = write(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner));
        if news && !self.told.swap(true, Ordering::AcqRel) {
            self.news.send(());
        }
    }

    /// A copy: to draw takes longer than a key may wait.
    pub fn read(&self) -> State {
        self.told.store(false, Ordering::Release);
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.clone()
    }

    /// Since when Esc is held, as of now: what the window knows may be some milliseconds old.
    pub fn esc(&self) -> Option<Instant> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .esc
    }

    pub async fn news(&self) {
        self.news.next().await;
    }
}
