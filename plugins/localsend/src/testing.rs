//! For the tests: a folder that goes with them, and a person who answers as told.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::desktop::{Answer, Desktop, Question};

/// An empty one that goes when it is dropped.
pub struct Folder(pub PathBuf);

impl Folder {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Folder {
        let name = format!("localsend-test-{}", crate::tls::secret());
        let folder = Folder(std::env::temp_dir().join(name));
        std::fs::create_dir(&folder.0).unwrap();
        folder
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Waits for what threads do.
pub fn until(what: &str, mut is: impl FnMut() -> bool) {
    let by = Instant::now() + Duration::from_secs(20);
    while !is() {
        assert!(Instant::now() < by, "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[derive(Default)]
pub struct Person {
    /// What they say to a question; none to leave it open.
    pub answer: Mutex<Option<Answer>>,
    pub asked: Mutex<Vec<Question>>,
    pub left: AtomicBool,
    pub messages: Mutex<Vec<(String, String)>>,
    pub arrived: Mutex<Vec<(String, String)>>,
    pub copied: Mutex<Vec<String>>,
    pub revealed: Mutex<Vec<PathBuf>>,
    pub files: Mutex<Vec<PathBuf>>,
    pub folder: Mutex<Option<PathBuf>>,
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Desktop for std::sync::Arc<Person> {
    fn files(&self) -> Vec<PathBuf> {
        lock(&self.files).clone()
    }

    fn folder(&self, _: &str) -> Option<PathBuf> {
        lock(&self.folder).clone()
    }

    fn ask(&self, question: &Question, gone: &mut dyn FnMut() -> bool) -> Answer {
        lock(&self.asked).push(question.clone());
        loop {
            if gone() {
                self.left.store(true, Ordering::Relaxed);
                return Answer::No;
            }
            if let Some(answer) = *lock(&self.answer) {
                return answer;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn message(&self, who: &str, text: &str) -> bool {
        lock(&self.messages).push((who.into(), text.into()));
        true
    }

    fn arrived(&self, who: &str, what: &str, _: &mut dyn FnMut() -> bool) -> bool {
        lock(&self.arrived).push((who.into(), what.into()));
        true
    }

    fn copy(&self, text: &str) -> bool {
        lock(&self.copied).push(text.into());
        true
    }

    fn reveal(&self, path: &Path) {
        lock(&self.revealed).push(path.into());
    }
}
