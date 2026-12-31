//! A scan as the panel sees it, so that the tests can make one up.

use std::any::Any;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use disk_scan::Scan;

use crate::desktop::real_path;
pub use disk_scan::{Entry, Id, Kind, Progress, ROOT};

/// What is known of a folder that is being read, or was. Each method is as [`Scan`]'s.
pub trait Reading: Send + Sync {
    fn progress(&self) -> Progress;
    fn stop(&self);
    fn entry(&self, id: Id) -> Option<Entry>;
    fn children(&self, id: Id, most: usize) -> Vec<Entry>;
    fn parent(&self, id: Id) -> Option<Id>;
    fn path(&self, id: Id) -> Option<PathBuf>;
    fn remove(&self, id: Id);
    /// The scan has nothing open until what this gives is dropped. It may wait for that: for a thread.
    fn pause(&self) -> Box<dyn Any>;
}

pub trait Reader: Send + Sync {
    /// A drive that sleeps takes its time: for a thread.
    fn start(&self, root: &Path) -> io::Result<Arc<dyn Reading>>;
}

pub struct Disk;

impl Reader for Disk {
    fn start(&self, root: &Path) -> io::Result<Arc<dyn Reading>> {
        // Of a folder that is reached through a link nothing could be moved: only what is by its real path may. A drive stays the
        // drive it is called, also one that is made of a folder.
        let real = root.parent().is_some().then(|| real_path(root)).flatten();
        Ok(Arc::new(Scan::start(real.as_deref().unwrap_or(root))?))
    }
}

impl Reading for Scan {
    fn progress(&self) -> Progress {
        self.progress()
    }

    fn stop(&self) {
        self.stop();
    }

    fn entry(&self, id: Id) -> Option<Entry> {
        self.entry(id)
    }

    fn children(&self, id: Id, most: usize) -> Vec<Entry> {
        self.children(id, most)
    }

    fn parent(&self, id: Id) -> Option<Id> {
        self.parent(id)
    }

    fn path(&self, id: Id) -> Option<PathBuf> {
        self.path(id)
    }

    fn remove(&self, id: Id) {
        self.remove(id);
    }

    fn pause(&self) -> Box<dyn Any> {
        Box::new(self.pause())
    }
}
