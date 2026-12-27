//! What is kept from one time to the next, in the plug-in's own folder. A record of FinalTools' would not do: what lets somebody
//! into the house is sealed.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::address::Address;
use crate::win;

const ACCOUNT: &str = "account.bin";
const CHOSEN: &str = "chosen.json";

/// The Home Assistant, and what it knows the person by.
#[derive(Clone, Deserialize, PartialEq, Eq, Serialize)]
pub struct Account {
    pub address: Address,
    pub key: Key,
}

#[derive(Clone, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Key {
    /// From a sign-in: good for a new token at any time, together with the name it was given to.
    Refresh { token: String, client: String },
    /// One the person made in their profile, and pasted.
    Made(String),
}

// Neither is to be in a log or a crash report.
impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Account({})", self.address)
    }
}

/// What the person chose.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct Chosen {
    /// The entities at the top, in their order.
    pub favorites: Vec<String>,
}

/// The plug-in's folder.
#[derive(Clone, Debug)]
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(path: &Path) -> Folder {
        Folder(path.into())
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Whole or not at all, also when the computer goes off meanwhile.
    fn write(&self, name: &str, bytes: &[u8]) -> bool {
        let new = self.0.join(format!("{name}.{}.new", std::process::id()));
        let done = fs::write(&new, bytes).and_then(|()| fs::rename(&new, self.0.join(name)));
        if done.is_err() {
            let _ = fs::remove_file(new);
        }
        done.is_ok()
    }

    pub fn account(&self) -> Option<Account> {
        let sealed = fs::read(self.0.join(ACCOUNT)).ok()?;
        serde_json::from_slice(&win::unseal(&sealed)?).ok()
    }

    pub fn keep_account(&self, account: &Account) -> bool {
        let open = serde_json::to_vec(account).unwrap_or_default();
        win::seal(&open).is_some_and(|sealed| self.write(ACCOUNT, &sealed))
    }

    /// Whether it is gone.
    pub fn forget_account(&self) -> bool {
        let file = self.0.join(ACCOUNT);
        fs::remove_file(&file).is_ok() || !file.exists()
    }

    pub fn chosen(&self) -> Chosen {
        let kept = fs::read(self.0.join(CHOSEN));
        kept.ok()
            .and_then(|k| serde_json::from_slice(&k).ok())
            .unwrap_or_default()
    }

    pub fn keep_chosen(&self, chosen: &Chosen) -> bool {
        let chosen = serde_json::to_vec(chosen).unwrap_or_default();
        self.write(CHOSEN, &chosen)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A folder that goes when it is dropped.
    pub struct Temporary(pub Folder);

    #[allow(clippy::new_without_default)]
    impl Temporary {
        pub fn new() -> Temporary {
            let name = format!(
                "ft-homeassistant-{:032x}",
                u128::from_be_bytes(crate::random())
            );
            let path = std::env::temp_dir().join(name);
            fs::create_dir_all(&path).unwrap();
            Temporary(Folder(path))
        }
    }

    impl Drop for Temporary {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0 .0);
        }
    }

    #[test]
    fn the_account_is_kept_where_only_the_person_can_read_it() {
        let folder = Temporary::new();
        assert_eq!(folder.0.account(), None);
        let account = Account {
            address: Address::read("192.168.1.5").unwrap(),
            key: Key::Refresh {
                token: "the-secret".into(),
                client: "http://127.0.0.1:1/".into(),
            },
        };
        assert!(folder.0.keep_account(&account));
        assert_eq!(folder.0.account().as_ref(), Some(&account));
        let bytes = fs::read(folder.0.path().join(ACCOUNT)).unwrap();
        let plain = |w: &[u8]| w == b"the-secret" || w == b"192.168.1.";
        assert!(!bytes.windows(10).any(plain));
        assert!(!format!("{account:?}").contains("secret"));
        assert!(folder.0.forget_account() && folder.0.forget_account());
        assert_eq!(folder.0.account(), None);
        assert_eq!(fs::read_dir(folder.0.path()).unwrap().count(), 0);
    }

    #[test]
    fn what_was_chosen_is_there_again() {
        let folder = Temporary::new();
        assert_eq!(folder.0.chosen(), Chosen::default());
        let chosen = Chosen {
            favorites: vec!["light.a".into()],
        };
        assert!(folder.0.keep_chosen(&chosen));
        assert_eq!(folder.0.chosen(), chosen);
        // As versions before 0.2.0 wrote it, when there was a window of its own.
        let old = br#"{"favorites":["light.a"],"window":true}"#;
        fs::write(folder.0.path().join(CHOSEN), old).unwrap();
        assert_eq!(folder.0.chosen(), chosen);
    }
}
