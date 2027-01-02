//! What stays from one time to the next, in a file of the plug-in's own folder: what the person set, and what is on, for when
//! FinalTools starts the plug-in again in the same sign-in, as after an update.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::typed::LONGEST;

const NAME: &str = "settings.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// How long the PC was kept awake last, in minutes; 0 is without an end.
    pub last: u32,
    /// Whether the display stays on with it.
    pub screen: bool,
    /// Whether the taskbar changes between light and dark with the apps.
    pub taskbar: bool,
    pub on: Option<On>,
}

/// What is on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct On {
    /// The sign-in it was turned on in: what was on before the PC was started again is over.
    pub login: String,
    pub awake: Option<Awake>,
    /// The microphones were muted here, so one that is connected later is muted too.
    pub muted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Awake {
    /// How long it was to be, in minutes; 0 is without an end.
    pub minutes: u32,
    /// When it is over, in seconds since 1970. Nothing where it has no end.
    pub until: u64,
}

impl Default for Kept {
    fn default() -> Kept {
        Kept {
            last: 60,
            screen: true,
            taskbar: true,
            on: None,
        }
    }
}

impl Kept {
    /// Where there is no file, or nothing in it that makes sense, it is as if nothing was ever set. An error is one of the disk: what
    /// the file has is not known then, and it is not to be written over.
    pub fn read(folder: &Path) -> io::Result<Kept> {
        let bytes = match std::fs::read(folder.join(NAME)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            read => read?,
        };
        let mut kept: Kept = serde_json::from_slice(&bytes).unwrap_or_default();
        kept.last = kept.last.min(LONGEST);
        Ok(kept)
    }

    pub fn write(&self, folder: &Path) -> io::Result<()> {
        let new: PathBuf = folder.join("settings.new");
        std::fs::write(&new, serde_json::to_vec(self)?)?;
        std::fs::rename(new, folder.join(NAME))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_is_read_again() {
        let folder =
            std::env::temp_dir().join(format!("quick-switches-kept-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let read = || Kept::read(&folder).unwrap();
        assert_eq!(read(), Kept::default(), "there is none");
        let on = On {
            login: "1".into(),
            awake: Some(Awake {
                minutes: 30,
                until: 99,
            }),
            muted: true,
        };
        let kept = Kept {
            last: 30,
            screen: false,
            taskbar: false,
            on: Some(on),
        };
        kept.write(&folder).unwrap();
        assert_eq!(read(), kept);
        std::fs::write(folder.join(NAME), "{\"last\": 99999, \"new\": 1}").unwrap();
        assert_eq!(
            read(),
            Kept {
                last: LONGEST,
                ..Kept::default()
            }
        );
        std::fs::write(folder.join(NAME), "{").unwrap();
        assert_eq!(read(), Kept::default());
        std::fs::remove_file(folder.join(NAME)).unwrap();
        std::fs::create_dir(folder.join(NAME)).unwrap();
        assert!(Kept::read(&folder).is_err(), "there is something");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
