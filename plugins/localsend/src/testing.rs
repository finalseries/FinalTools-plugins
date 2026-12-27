//! For the tests: a folder that goes with them, and a person who answers as told.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::desktop::{Desktop, Picks};
use crate::hub::Hub;
use crate::scene::{Act, Answer, Card, Face, Scene};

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

/// Someone who sees the cards, and does with them as told.
#[derive(Default)]
pub struct Person {
    /// What they say to a question; none to leave it open.
    pub answer: Mutex<Option<Answer>>,
    /// The names, how many there are, and who asks.
    pub asked: Mutex<Vec<(String, usize, Vec<String>)>>,
    /// A question went away before there was an answer.
    pub left: AtomicBool,
    pub messages: Mutex<Vec<(String, String)>>,
    /// Texts stay on the screen.
    pub reads_later: AtomicBool,
    /// Where something came.
    pub came: Mutex<Vec<PathBuf>>,
    pub broken: Mutex<Vec<String>>,
    /// What is on the screen.
    pub scene: Mutex<Scene>,
    seen: Mutex<HashSet<(u64, u8)>>,
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Desktop for Arc<Person> {
    fn show(&self, scene: &Scene, _: &Picks, hub: &Arc<Hub>) {
        let was = std::mem::replace(&mut *lock(&self.scene), scene.clone());
        // Those in the panel are as good to them as those at the corner.
        let all = |scene: &Scene| {
            let board = scene.board.iter().flat_map(|b| b.cards.clone());
            board.chain(scene.cards.clone()).collect::<Vec<_>>()
        };
        let (was, now) = (all(&was), all(scene));
        let ask = |c: &&Card| matches!(c.face, Face::Ask { .. });
        for old in was.iter().filter(ask) {
            if now.iter().all(|c| c.id != old.id) {
                self.left.store(true, Ordering::Relaxed);
            }
        }
        for card in &now {
            let new = |of| lock(&self.seen).insert((card.id, of));
            let who = card.who.clone();
            match &card.face {
                Face::Ask { names, count, .. } => {
                    if new(0) {
                        lock(&self.asked).push((who, *count, names.clone()));
                        let answer = *lock(&self.answer);
                        if let Some(answer) = answer {
                            hub.act(Act::Answer(card.id, answer));
                        }
                    }
                }
                Face::Text(text) => {
                    if new(0) {
                        lock(&self.messages).push((who, text.clone()));
                        if !self.reads_later.load(Ordering::Relaxed) {
                            hub.act(Act::Dismiss(card.id));
                        }
                    }
                }
                Face::Over { at: Some(at), .. } if new(1) => lock(&self.came).push(at.clone()),
                Face::Broken { why, .. } if new(1) => lock(&self.broken).push(why.clone()),
                _ => {}
            }
        }
    }
}
