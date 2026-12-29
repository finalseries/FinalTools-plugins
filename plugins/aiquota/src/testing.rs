//! For the tests: a folder that goes with them, and a world that answers as told.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::ask::{Ask, Outcome, Said};
use crate::google::{Page, Show};
use crate::kept::Pending;
use crate::service::{Account, Failure, Service};

pub struct Folder(pub PathBuf);

impl Folder {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Folder {
        static NUMBER: AtomicU64 = AtomicU64::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let name = format!("aiquota-test-{}-{number}", std::process::id());
        let folder = Folder(std::env::temp_dir().join(name));
        let _ = std::fs::remove_dir_all(&folder.0);
        std::fs::create_dir(&folder.0).unwrap();
        folder
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The programs that are there and what each says, and the time, which is told in UTC.
#[derive(Default)]
pub struct World {
    pub says: Mutex<BTreeMap<Account, Result<Said, Failure>>>,
    /// Who was asked, and whether for the address too.
    pub asked: Mutex<Vec<(Account, bool)>>,
    pub now: AtomicU64,
    /// What comes of each use of a card, and what was sent for it.
    pub outcomes: Mutex<Vec<Outcome>>,
    pub used: Mutex<Vec<Pending>>,
    /// A sign-in goes on until this has what comes of it, or it is given up.
    pub signs: Mutex<Option<Result<(), Failure>>>,
    /// The window of the page it shows meanwhile, if any.
    pub page: Mutex<Option<Page>>,
    pub browsed: Mutex<Vec<String>>,
    /// The keys that were typed.
    pub keys: Mutex<Vec<(Account, String)>>,
}

impl Ask for std::sync::Arc<World> {
    fn find(&self, service: Service) -> Option<PathBuf> {
        let there = lock(&self.says).keys().any(|a| a.service == service);
        there.then(|| service.command().into())
    }

    fn ask(&self, account: Account, _: &Path, mail: bool) -> Result<Said, Failure> {
        lock(&self.asked).push((account, mail));
        lock(&self.says)[&account].clone()
    }

    fn redeem(&self, _: Account, _: &Path, card: &Pending) -> Outcome {
        lock(&self.used).push(card.clone());
        lock(&self.outcomes).remove(0)
    }

    fn sign_in(&self, _: Account, _: &Path, stop: &AtomicBool, show: Show) -> Result<(), Failure> {
        let page = *lock(&self.page);
        if page.is_some() {
            (show.page)(page);
        }
        let signs = loop {
            if stop.load(Ordering::Relaxed) {
                break Err(Failure::Silent);
            }
            if let Some(signs) = lock(&self.signs).take() {
                break signs;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        if page.is_some() {
            (show.page)(None);
        }
        signs
    }

    fn enter(&self, account: Account, key: &str) -> Result<(), Failure> {
        lock(&self.keys).push((account, key.into()));
        Ok(())
    }

    fn browse(&self, url: &str) {
        lock(&self.browsed).push(url.into());
    }

    fn now(&self) -> u64 {
        self.now.load(Ordering::Relaxed)
    }

    fn local(&self, unix: u64) -> Option<[u16; 5]> {
        let at = time::OffsetDateTime::from_unix_timestamp(unix as i64).ok()?;
        let day = u16::from(at.day());
        let (hour, minute) = (at.hour().into(), at.minute().into());
        Some([
            at.year() as u16,
            u8::from(at.month()).into(),
            day,
            hour,
            minute,
        ])
    }
}
