//! What is kept: in the plug-in's own folder and not in the record, since FinalTools gives that only with a panel, and files
//! come without one.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::proto::clean;
use crate::tls::Identity;
use crate::win;

/// Characters of this device's name.
pub const MAX_ALIAS: usize = 40;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub alias: String,
    /// Whether files are taken, and with that whether this device is there for others while the panel is closed.
    pub receive: bool,
    /// Where they go; none for the downloads.
    pub folder: Option<PathBuf>,
    /// Devices whose files are taken without a question.
    pub trusted: Vec<Trusted>,
    /// Only this computer can reach it, at this port, and it looks for nobody. For the tests that run the program, which would
    /// have Windows ask about the firewall; the window does not offer it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub only_here: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trusted {
    pub fingerprint: String,
    pub alias: String,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            alias: own_name(),
            receive: true,
            folder: None,
            trusted: Vec::new(),
            only_here: None,
        }
    }
}

fn own_name() -> String {
    let name = clean(
        &std::env::var("COMPUTERNAME").unwrap_or_default(),
        MAX_ALIAS,
    );
    if name.is_empty() {
        "Windows".into()
    } else {
        name
    }
}

impl Settings {
    pub fn trusts(&self, fingerprint: &str) -> bool {
        self.trusted.iter().any(|t| t.fingerprint == fingerprint)
    }

    /// A name the others can show; the computer's when there is nothing of it left.
    pub fn name(&mut self, alias: &str) {
        self.alias = clean(alias, MAX_ALIAS);
        if self.alias.is_empty() {
            self.alias = own_name();
        }
    }
}

#[derive(Clone, Debug)]
pub struct Store(PathBuf);

impl Store {
    pub fn new(folder: PathBuf) -> Store {
        Store(folder)
    }

    /// None before the first use.
    pub fn settings(&self) -> Option<Settings> {
        let kept = std::fs::read(self.0.join("settings.json")).ok()?;
        let mut settings: Settings = serde_json::from_slice(&kept).unwrap_or_else(|_| Settings {
            // What was wanted is not known any more, and to take files is the bolder guess.
            receive: false,
            ..Settings::default()
        });
        let alias = std::mem::take(&mut settings.alias);
        settings.name(&alias);
        Some(settings)
    }

    pub fn keep(&self, settings: &Settings) -> bool {
        // A folder's name that is not Unicode cannot be written.
        let text = serde_json::to_vec_pretty(settings);
        text.is_ok_and(|text| self.write("settings.json", &text))
    }

    /// The one that is kept, or a new one, which the other devices take for a device they do not know. The key is encrypted
    /// for the Windows account.
    pub fn identity(&self) -> Option<Identity> {
        self.load_identity().map(|(identity, _)| identity)
    }

    pub(crate) fn load_identity(&self) -> Option<(Identity, bool)> {
        let kept = std::fs::read(self.0.join("identity.bin")).ok();
        let kept = kept.and_then(|kept| Identity::read(&win::unseal(&kept)?));
        kept.map(|identity| (identity, true)).or_else(|| {
            let new = Identity::new()?;
            let saved =
                win::seal(&new.write()).is_some_and(|sealed| self.write("identity.bin", &sealed));
            Some((new, saved))
        })
    }

    /// All of it or nothing.
    fn write(&self, name: &str, bytes: &[u8]) -> bool {
        let (to, new) = (self.0.join(name), self.0.join(format!("{name}.new")));
        std::fs::write(&new, bytes).is_ok() && std::fs::rename(new, to).is_ok()
    }
}

/// Where received files go.
pub fn folder(settings: &Settings) -> PathBuf {
    let home = || std::env::var_os("USERPROFILE").map(PathBuf::from);
    let chosen = settings.folder.clone().filter(|f| f.is_absolute());
    chosen
        .or_else(win::downloads)
        .or_else(|| Some(home()?.join("Downloads")))
        .unwrap_or_else(|| Path::new(".").into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    #[test]
    fn settings_and_identity_are_read_as_they_were_kept() {
        let folder = Folder::new();
        let store = Store::new(folder.0.clone());
        assert_eq!(store.settings(), None);
        let mut settings = Settings::default();
        assert!(settings.receive && !settings.alias.is_empty());
        settings.name(" 书房\n ");
        settings.trusted.push(Trusted {
            fingerprint: "AB".into(),
            alias: "iPhone".into(),
        });
        assert!(settings.trusts("AB") && !settings.trusts("ab"));
        assert!(store.keep(&settings));
        assert_eq!(settings.alias, "书房");
        assert_eq!(store.settings().as_ref(), Some(&settings));
        // What cannot be written leaves what is there.
        let odd: std::ffi::OsString = std::os::windows::ffi::OsStringExt::from_wide(&[0xd800]);
        let bad = Settings {
            folder: Some(odd.into()),
            ..Settings::default()
        };
        assert!(!store.keep(&bad));
        assert_eq!(store.settings(), Some(settings));
        let made = store.identity().unwrap().fingerprint();
        assert_eq!(store.identity().unwrap().fingerprint(), made);
        std::fs::write(folder.0.join("identity.bin"), "x").unwrap();
        assert_ne!(store.identity().unwrap().fingerprint(), made);
    }

    #[test]
    fn settings_that_cannot_be_read_take_no_files() {
        let folder = Folder::new();
        std::fs::write(folder.0.join("settings.json"), "{").unwrap();
        let settings = Store::new(folder.0.clone()).settings().unwrap();
        assert!(!settings.receive);
        std::fs::write(folder.0.join("settings.json"), "{\"alias\":\"\"}").unwrap();
        let settings = Store::new(folder.0.clone()).settings().unwrap();
        assert!(settings.receive && !settings.alias.is_empty());
    }
}
