//! What the person set, in a file of the plug-in's own folder.

use std::io;
use std::path::{Path, PathBuf};

use convert_core::Spoken;
use lang::trf;
use serde::{Deserialize, Serialize};

const NAME: &str = "settings.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Whether there is a ring for files that are dragged.
    pub ring: bool,
    /// Whether File Explorer's right-click menu has something for files.
    pub menu: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            ring: true,
            menu: true,
        }
    }
}

pub struct Store {
    file: PathBuf,
    pub now: Settings,
}

impl Store {
    pub fn open(folder: &Path) -> Store {
        let file = folder.join(NAME);
        let read = std::fs::read(&file).ok();
        let now = read.and_then(|text| serde_json::from_slice(&text).ok());
        Store {
            file,
            now: now.unwrap_or_default(),
        }
    }

    /// Both what counts and what is in the file, or neither.
    pub fn change(&mut self, now: Settings) -> Result<(), Spoken> {
        let write = || -> io::Result<()> {
            let new = self.file.with_extension("json.new");
            std::fs::write(&new, serde_json::to_vec_pretty(&now)?)?;
            std::fs::rename(&new, &self.file)
        };
        write().map_err(|e| {
            Spoken::of(|| {
                trf!(
                    "设置没有保存：{}",
                    "Your settings weren’t saved. {}",
                    crate::work::say(&e)
                )
            })
        })?;
        self.now = now;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_set_is_there_the_next_time() {
        let folder = std::env::temp_dir().join(format!("convert-settings-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let mut store = Store::open(&folder);
        assert!(store.now.ring);
        let without = Settings {
            ring: false,
            ..Settings::default()
        };
        store.change(without).unwrap();
        assert_eq!(Store::open(&folder).now, without);
        // Of one from before there was a menu.
        std::fs::write(folder.join(NAME), "{\"ring\": false}").unwrap();
        assert_eq!(Store::open(&folder).now, without);
        std::fs::write(folder.join(NAME), "broken").unwrap();
        assert!(Store::open(&folder).now.ring);
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(store.change(Settings::default()).is_err());
        assert!(!store.now.ring);
    }
}
