//! What is remembered from one opening to the next: the server, the leave it gave, the output that was shown, and the
//! hotkeys.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::keys::Keys;
use crate::win;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Kept {
    /// The server used last.
    pub server: Option<String>,
    /// Where it was then. Its port may be another one today.
    pub at: Option<SocketAddr>,
    /// By the server's id, what each gave when the person enabled this extension there.
    pub tokens: BTreeMap<String, String>,
    /// An output of the zone that was chosen. Zones get new ids when they are grouped, outputs do not.
    pub output: Option<String>,
    pub keys: Keys,
    /// Counts the times it was saved, which tells the newer of two.
    pub saved: u64,
}

impl Kept {
    /// Nothing for a record that does not read.
    pub fn read(record: &[u8]) -> Kept {
        serde_json::from_slice(record).unwrap_or_default()
    }

    pub fn write(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }
}

/// The same in a file of the plug-in's folder: FinalTools hands the record over with a panel, and a hotkey works without
/// one. Encrypted for the Windows account, as the record is. It is there only while there are hotkeys.
#[derive(Clone)]
pub struct Store(PathBuf);

impl Store {
    pub fn new(folder: PathBuf) -> Store {
        Store(folder.join("hotkeys.bin"))
    }

    pub fn read(&self) -> Option<Kept> {
        let open = win::unseal(&std::fs::read(&self.0).ok()?)?;
        serde_json::from_slice(&open).ok()
    }

    pub fn write(&self, kept: &Kept) {
        let new = self.0.with_extension("new");
        let written = kept.keys != Keys::default()
            && win::seal(&kept.write()).is_some_and(|sealed| {
                std::fs::write(&new, sealed).is_ok() && std::fs::rename(&new, &self.0).is_ok()
            });
        if !written {
            // Rather none than one that is not so any more.
            let _ = std::fs::remove_file(&self.0);
            let _ = std::fs::remove_file(&new);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_read_as_it_was_written() {
        let kept = Kept {
            server: Some("s".into()),
            at: Some("10.0.0.7:9331".parse().unwrap()),
            tokens: [("s".into(), "t".into())].into(),
            output: Some("o".into()),
            keys: Keys {
                play: "Ctrl+Alt+P".into(),
                ..Keys::default()
            },
            saved: 3,
        };
        assert_eq!(Kept::read(&kept.write()), kept);
        assert_eq!(Kept::read(b""), Kept::default());
        assert_eq!(
            Kept::read(b"{\"server\":\"s\",\"later\":1}")
                .server
                .unwrap(),
            "s"
        );
    }

    #[test]
    fn the_file_is_there_while_there_are_hotkeys() {
        let folder = crate::tests::Folder::new();
        let store = Store::new(folder.0.clone());
        assert_eq!(store.read(), None);
        let mut kept = Kept {
            server: Some("the server".into()),
            ..Kept::default()
        };
        kept.keys.next = "Ctrl+Alt+N".into();
        store.write(&kept);
        assert_eq!(store.read(), Some(kept.clone()));
        let files = || std::fs::read_dir(&folder.0).unwrap().count();
        assert_eq!(files(), 1);
        let bytes = std::fs::read(&store.0).unwrap();
        assert!(!bytes.windows(3).any(|w| w == b"the"));
        kept.keys = Keys::default();
        store.write(&kept);
        assert_eq!(files(), 0);
    }
}
