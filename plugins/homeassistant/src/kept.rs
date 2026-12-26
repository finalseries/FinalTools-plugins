//! What is kept from one time to the next, in the plug-in's own folder: the panel and the window both need it, and only the
//! panel would be given a record by FinalTools.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::address::Address;
use crate::win;

const ACCOUNT: &str = "account.bin";
const CHOSEN: &str = "chosen.json";
const ASK: &str = "ask.txt";
const TAKEN: &str = "ask.taken.txt";
/// Longer than anything that is typed.
const MAX_ASK: usize = 1000;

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
    /// The plug-in opens its own window, not the panel.
    pub window: bool,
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

    /// Whole or not at all: the other process may read it at any time.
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

    /// For the window: what was typed in FinalTools, and whether its theme is the dark one. It takes it once.
    pub fn put_ask(&self, text: &str, dark: bool) -> bool {
        let text: String = text.chars().take(MAX_ASK).collect();
        let theme = if dark { "dark" } else { "light" };
        self.write(ASK, format!("{theme}\n{text}").as_bytes())
    }

    pub(crate) fn ask_theme(&self) -> Option<bool> {
        let ask = fs::read_to_string(self.0.join(ASK)).ok()?;
        Some(ask.split_once('\n')?.0 == "dark")
    }

    pub fn take_ask(&self) -> Option<(String, bool)> {
        // The panel may put another one there at any time, which is not to go with this one. One that could not be read the
        // last time is still there, until there is a newer one.
        let taken = self.0.join(TAKEN);
        let _ = fs::rename(self.0.join(ASK), &taken);
        let ask = fs::read_to_string(&taken).ok()?;
        fs::remove_file(taken).ok()?;
        let (theme, text) = ask.split_once('\n')?;
        Some((text.into(), theme == "dark"))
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
    fn what_was_chosen_and_asked_goes_from_one_to_the_other() {
        let folder = Temporary::new();
        assert_eq!(folder.0.chosen(), Chosen::default());
        let chosen = Chosen {
            favorites: vec!["light.a".into()],
            window: true,
        };
        assert!(folder.0.keep_chosen(&chosen));
        assert_eq!(folder.0.chosen(), chosen);
        assert_eq!(folder.0.take_ask(), None);
        folder.0.put_ask("客厅\n灯", true);
        assert_eq!(folder.0.ask_theme(), Some(true));
        assert_eq!(folder.0.take_ask(), Some(("客厅\n灯".into(), true)));
        folder.0.put_ask("旧问题", true);
        folder.0.put_ask("新问题", false);
        assert_eq!(folder.0.take_ask(), Some(("新问题".into(), false)));
        assert_eq!(folder.0.take_ask(), None);
    }
}
