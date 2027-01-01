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
    controls: Arc<Mutex<Vec<[f32; 4]>>>,
    warning: Arc<Mutex<Option<&'static str>>>,
    vibration: Arc<Mutex<Option<(u32, bool)>>>,
}

impl Book {
    /// UI controls in physical client pixels, from the last frame.
    pub fn controls(&self, bounds: Vec<[f32; 4]>) {
        *self.controls.lock().unwrap_or_else(PoisonError::into_inner) = bounds;
    }

    pub fn over_control(&self, x: f32, y: f32) -> bool {
        self.controls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .any(|&[left, top, right, bottom]| x >= left && x < right && y >= top && y < bottom)
    }

    pub fn warn(&self, message: Option<&'static str>) {
        *self.warning.lock().unwrap_or_else(PoisonError::into_inner) = message;
        self.notify();
    }

    pub fn warning(&self) -> Option<&'static str> {
        *self.warning.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn vibrated(&self, slot: u32, ok: bool) {
        *self
            .vibration
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some((slot, ok));
        self.notify();
    }

    pub fn take_vibration(&self) -> Option<(u32, bool)> {
        self.vibration
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// `write` says whether there is something new to see.
    pub fn write(&self, write: impl FnOnce(&mut State) -> bool) {
        let news = write(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner));
        if news {
            self.notify();
        }
    }

    fn notify(&self) {
        if !self.told.swap(true, Ordering::AcqRel) {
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
