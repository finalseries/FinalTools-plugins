//! What is remembered from one opening to the next: the server, the leave it gave, the output that was shown, and the
//! hotkeys.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::keys::Keys;
use crate::win;

/// Where the music comes from.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    YouTube,
    External,
    #[default]
    #[serde(other)]
    Roon,
}

/// How a local external source is played.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Ext {
    /// Selected external source folder id under `<plugin-data>/sources/`.
    pub id: Option<String>,
    pub volume: f64,
    pub muted: bool,
    pub shuffle: bool,
}

impl Default for Ext {
    fn default() -> Ext {
        Ext {
            id: None,
            volume: 50.0,
            muted: false,
            shuffle: false,
        }
    }
}

/// How YouTube is played.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Tube {
    /// By a browser that is not seen, instead of by yt-dlp.
    pub compat: bool,
    /// Of a hundred, as it is heard. By another name than up to 0.13, where it was how far the sound swings, and all of it
    /// until it was moved: [`Kept::of`] makes one of the other.
    #[serde(rename = "level")]
    pub volume: f64,
    pub muted: bool,
    pub shuffle: bool,
    /// Music like it when the queue is over.
    pub radio: bool,
    /// Songs as in their films, where they have one.
    pub film: bool,
}

impl Default for Tube {
    fn default() -> Tube {
        Tube {
            compat: false,
            volume: 50.0,
            muted: false,
            shuffle: false,
            radio: true,
            film: true,
        }
    }
}

/// This computer as one of Roon's speakers.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct Speaker {
    pub on: bool,
    /// What Roon knows it by: with another one it would have to be enabled there anew. None until it was on once.
    pub id: Option<[u8; 6]>,
}

/// How the window is.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct Look {
    /// Only what plays, without the list beside it.
    pub small: bool,
    /// In front of all other windows.
    pub front: bool,
    /// The words of what plays, which are asked for on the internet, until the person switches them off. By another name than
    /// up to 0.7, where they were off until switched on and every record said so, whether or not anybody had chosen it: they
    /// are on after the update for everybody, as was decided for this plug-in, and what is new in 0.8 says so.
    #[serde(rename = "words")]
    pub lyrics: bool,
    /// Whom they are asked of: FinalLyrics first, and when it has none AMLL's collection and lrclib.net.
    pub library: bool,
    pub amll: bool,
    pub lrclib: bool,
    /// What they mean, under them.
    pub meaning: bool,
    /// How Japanese letters are read, over them; the line in Latin letters, under it; and who sings opposite at the right.
    pub ruby: bool,
    pub roman: bool,
    pub duet: bool,
    /// The words move and shine as they are sung, and each singer has a colour.
    pub effects: bool,
    /// The strip over the input box as it was up to 0.7: one line of the words, and all the places in a list under it.
    pub classic: bool,
    /// The media keys are also for what a Roon Server plays elsewhere.
    pub afar: bool,
    /// On a TV that shows what plays ([`crate::cast`]), what the words mean is the large line and they are the small one.
    pub under_first: bool,
    /// And it only shows it: what plays is heard where it was.
    pub tv_silent: bool,
}

impl Default for Look {
    fn default() -> Look {
        Look {
            small: false,
            front: false,
            lyrics: true,
            library: true,
            amll: true,
            lrclib: true,
            meaning: true,
            ruby: true,
            // With what it means as well a line would be four.
            roman: false,
            duet: true,
            effects: true,
            classic: false,
            afar: false,
            under_first: false,
            tv_silent: false,
        }
    }
}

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
    /// An output of the zone that was shown last, chosen or not: the hotkeys are for it.
    pub shown: Option<String>,
    pub keys: Keys,
    pub look: Look,
    pub source: Source,
    pub tube: Tube,
    pub ext: Ext,
    /// The lists on YouTube that songs were put in last, the last one first. They are offered before the others.
    pub lists: Vec<String>,
    pub here: Speaker,
    /// Counts the times it was saved, which tells the newer of two.
    pub saved: u64,
}

impl Kept {
    /// Nothing for a record that does not read.
    pub fn read(record: &[u8]) -> Kept {
        Kept::of(record).unwrap_or_default()
    }

    /// None for a record that does not read.
    fn of(record: &[u8]) -> Option<Kept> {
        let mut kept: Kept = serde_json::from_slice(record).ok()?;
        let old = serde_json::from_slice::<Old>(record)
            .unwrap_or_default()
            .tube;
        if let (None, Some(swing)) = (old.level, old.volume) {
            // All of it is what everybody had who never moved it, which nobody can tell from who wanted it. It is too loud.
            if swing < 100.0 {
                kept.tube.volume = ((swing / 100.0).max(0.0).cbrt() * 100.0).round();
            }
        }
        Some(kept)
    }

    /// Something works without the window: a hotkey, or what is shown over the input box, of a server that let this in or of
    /// what goes on playing here.
    pub fn works_alone(&self) -> bool {
        self.keys != Keys::default()
            || self.may_connect()
            || matches!(self.source, Source::YouTube | Source::External)
    }

    /// Whether there is a server to connect to, the one used last, which gave its leave.
    pub fn may_connect(&self) -> bool {
        let server = self.server.as_ref();
        self.source == Source::Roon && server.is_some_and(|s| self.tokens.contains_key(s))
    }

    pub fn write(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }
}

/// How loud YouTube was, in a record of up to 0.13.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Old {
    tube: OldTube,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct OldTube {
    volume: Option<f64>,
    level: Option<f64>,
}

/// The same in a file of the plug-in's folder: FinalTools hands the record over when it is chosen, and a hotkey and the strip
/// work without that. Encrypted for the Windows account, as the record is. It is there only while one of them can.
#[derive(Clone)]
pub struct Store {
    file: PathBuf,
    /// What was to be written last, by this one or a copy of it: the file may be older when somebody held it.
    last: Arc<Mutex<Option<Kept>>>,
}

impl Store {
    pub fn new(folder: PathBuf) -> Store {
        Store {
            file: folder.join("hotkeys.bin"),
            last: Arc::default(),
        }
    }

    /// Where the plug-in keeps its files.
    pub fn folder(&self) -> &Path {
        self.file.parent().unwrap_or(Path::new(""))
    }

    fn last(&self) -> std::sync::MutexGuard<'_, Option<Kept>> {
        self.last.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn read(&self) -> Option<Kept> {
        if let Some(last) = &*self.last() {
            return Some(last.clone()).filter(Kept::works_alone);
        }
        let open = win::unseal(&std::fs::read(&self.file).ok()?)?;
        Kept::of(&open)
    }

    /// The same, also when nothing works without the window.
    pub fn latest(&self) -> Option<Kept> {
        let last = self.last().clone();
        last.or_else(|| self.read())
    }

    /// Whether the file is now as it is to be.
    pub fn write(&self, kept: &Kept) -> bool {
        // Held until the end, so that the file and this are the same write.
        let mut last = self.last();
        *last = Some(kept.clone());
        let new = self.file.with_extension("new");
        let wanted = kept.works_alone();
        if !wanted {
            // Of the second one there is something only when a write was cut off.
            let gone = [&self.file, &new].map(|file| match std::fs::remove_file(file) {
                Ok(()) => true,
                Err(e) => e.kind() == ErrorKind::NotFound,
            });
            return gone == [true, true];
        }
        let written = win::seal(&kept.write()).is_some_and(|sealed| {
            std::fs::write(&new, sealed).is_ok() && std::fs::rename(&new, &self.file).is_ok()
        });
        if !written {
            // The one from before stays: it still leads to the server.
            let _ = std::fs::remove_file(&new);
        }
        written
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
            shown: Some("p".into()),
            keys: Keys {
                play: "Ctrl+Alt+P".into(),
                ..Keys::default()
            },
            look: Look {
                small: true,
                front: false,
                lyrics: true,
                library: false,
                amll: false,
                lrclib: true,
                meaning: false,
                ruby: false,
                roman: true,
                duet: false,
                effects: false,
                classic: true,
                afar: true,
                under_first: true,
                tv_silent: true,
            },
            source: Source::YouTube,
            tube: Tube {
                compat: true,
                volume: 30.0,
                ..Tube::default()
            },
            ext: Ext::default(),
            lists: vec!["PL1".into()],
            here: Speaker {
                on: true,
                id: Some([2, 1, 0, 9, 8, 7]),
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
        // A source from a later version is none that is known here.
        let later = Kept::read(b"{\"source\":\"spotify\",\"tube\":{\"level\":5}}");
        assert_eq!((later.source, later.tube.volume), (Source::Roon, 5.0));
        assert!(later.tube.radio);
    }

    #[test]
    fn it_is_as_loud_after_the_update_as_it_was_but_not_all_there_is() {
        let was = |tube: &str| Kept::read(format!("{{\"tube\":{tube}}}").as_bytes()).tube;
        assert_eq!(was(r#"{"volume":9.0,"radio":false}"#).volume, 45.0);
        assert!(!was(r#"{"volume":9.0,"radio":false}"#).radio);
        assert_eq!(was(r#"{"volume":0.0}"#).volume, 0.0);
        assert_eq!(was(r#"{"volume":100.0,"muted":true}"#).volume, 50.0);
        assert!(was(r#"{"volume":100.0,"muted":true}"#).muted);
        assert_eq!(was("{}").volume, 50.0);
        // From then on it is what it is, all of it too.
        let mut kept = Kept::default();
        kept.tube.volume = 100.0;
        assert_eq!(Kept::read(&kept.write()).tube.volume, 100.0);
    }

    #[test]
    fn the_words_are_shown_until_they_are_switched_off() {
        assert!(Kept::default().look.lyrics);
        let old = Kept::read(b"{\"look\":{\"small\":true,\"front\":false,\"lyrics\":false}}");
        assert!(old.look.small && old.look.lyrics, "nobody chose that");
        assert!(old.look.library, "it is new for them");
        assert!(!old.look.classic && old.look.amll && old.look.lrclib && old.look.meaning);
        let mut kept = old;
        kept.look.lyrics = false;
        assert!(!Kept::read(&kept.write()).look.lyrics);
    }

    #[test]
    fn with_youtube_no_server_is_connected_to() {
        let mut kept = Kept {
            server: Some("s".into()),
            tokens: [("s".into(), "t".into())].into(),
            ..Kept::default()
        };
        assert!(kept.may_connect() && kept.works_alone());
        kept.source = Source::YouTube;
        assert!(!kept.may_connect() && kept.works_alone());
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
        assert!(store.write(&kept));
        let read = || Store::new(folder.0.clone()).read();
        assert_eq!(
            (store.read(), read()),
            (Some(kept.clone()), Some(kept.clone()))
        );
        let files = || std::fs::read_dir(&folder.0).unwrap().count();
        assert_eq!(files(), 1);
        let bytes = std::fs::read(&store.file).unwrap();
        assert!(serde_json::from_slice::<Kept>(&bytes).is_err());
        // One of up to 0.13, which the strip and the hotkeys begin with, is as loud as it was.
        let old = Store::new(folder.0.join("old"));
        std::fs::create_dir(folder.0.join("old")).unwrap();
        let record = br#"{"source":"youtube","tube":{"volume":9.0}}"#;
        std::fs::write(&old.file, win::seal(record).unwrap()).unwrap();
        assert_eq!(old.read().unwrap().tube.volume, 45.0);
        std::fs::remove_dir_all(folder.0.join("old")).unwrap();
        // A file that somebody holds stays, which is told.
        let none = Kept::default();
        let held = {
            use std::os::windows::fs::OpenOptionsExt;
            let mut open = std::fs::OpenOptions::new();
            open.read(true).share_mode(1).open(&store.file).unwrap()
        };
        assert!(!store.write(&none));
        let mut newer = kept.clone();
        newer.saved += 1;
        assert!(!store.write(&newer));
        assert_eq!(files(), 1);
        // Until the process ends the newer one counts all the same.
        assert_eq!((store.clone().read(), read()), (Some(newer), Some(kept)));
        drop(held);
        std::fs::write(store.file.with_extension("new"), "cut off").unwrap();
        assert!(store.write(&none));
        assert_eq!((files(), store.read()), (0, None));
        assert!(store.write(&none));
    }
}
