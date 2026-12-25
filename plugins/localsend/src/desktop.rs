//! What is seen beside the panel. In the program it is `front::Front`, a process with the windows; in the tests a person who
//! answers as told.

use std::sync::Arc;

use crate::hub::Hub;
use crate::scene::{Pick, Scene};

/// What was chosen, and a number that is another one when that changes.
#[derive(Clone, Debug, Default)]
pub struct Picks {
    pub count: u64,
    pub all: Arc<Vec<Pick>>,
}

pub trait Desktop: Send + Sync {
    /// Shows this from now on, or nothing when it is empty. What the person does comes to [`Hub::act`], on another thread
    /// or before this returns. No lock of the hub is held.
    fn show(&self, scene: &Scene, picks: &Picks, hub: &Arc<Hub>);
    /// The process ends.
    fn over(&self) {}
}
