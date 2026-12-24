//! For the tests in here: a folder that was not there before, removed with what is in it.

use std::io::ErrorKind;
use std::path::PathBuf;

pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Folder {
        for n in 0.. {
            let name = format!("safe-read-unit-{}-{n}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            match std::fs::create_dir(&folder) {
                Ok(()) => return Folder(folder),
                // Of another process that had this one's number: not to be touched.
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => panic!("{}: {e}", folder.display()),
            }
        }
        unreachable!("a number is free")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
