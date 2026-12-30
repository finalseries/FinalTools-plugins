//! What is kept, in the plug-in's own folder: which accounts are off or were added, and what was said last about each, so
//! that the rings are there with FinalTools. No key is in it. An account that was added has a folder beside it, where its
//! program keeps its sign-in, which the plug-in does not read, or the plug-in the key the person typed or who is signed in to
//! Google's page, encrypted for their Windows account.

use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use ft_plugin_guest::core::protocol::GlowLook;
use serde::{Deserialize, Serialize};

use crate::service::{Account, Reading, Service};
use crate::win;

const NAME: &str = "kept.json";
const ACCOUNTS: &str = "accounts";
const KEY: &str = "key.bin";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub off: BTreeSet<Account>,
    pub added: BTreeSet<Account>,
    /// Accounts whose folder is to go: the sign-in was not finished yet, or the account was taken away.
    pub unwanted: BTreeSet<Account>,
    pub said: BTreeMap<Account, Reading>,
    /// Uses of a card of which nobody knows yet what came of them. Not by the name `pending`: before the first release that
    /// was something else, which is passed over, so that the rest of such a file can be read.
    #[serde(rename = "uses")]
    pub pending: Vec<Pending>,
    pub remind: Remind,
}

/// How a reset card that is over soon asks to be seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Remind {
    /// One of [`DAYS`] before it is over, or 0 for not at all.
    pub days: u8,
    /// What that was before it was turned off, and is when it is turned on again. Not 0.
    pub last: u8,
    pub look: GlowLook,
}

impl Remind {
    pub fn on(self) -> bool {
        self.days > 0
    }

    /// So many days before from now on, 0 for not at all.
    pub fn at(self, days: u8) -> Remind {
        let last = if days > 0 { days } else { self.last };
        Remind { days, last, ..self }
    }

    pub fn turned(self, on: bool) -> Remind {
        self.at(if on { self.last } else { 0 })
    }
}

/// The days there are to choose from.
pub const DAYS: [u8; 6] = [0, 1, 2, 3, 5, 7];

impl Default for Remind {
    fn default() -> Remind {
        Remind {
            days: 3,
            last: 3,
            look: GlowLook::Stripes,
        }
    }
}

/// One use of a reset card. It is asked for with the same key until there is an answer, so that it is used once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    pub key: String,
    pub service: Service,
    /// Whose it is, as the person was shown. A card of nobody knows whom is not used.
    pub mail: String,
    pub card: Option<String>,
    pub expires: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct Store(PathBuf);

impl Store {
    pub fn new(folder: PathBuf) -> Store {
        Store(folder)
    }

    pub fn folder(&self) -> &Path {
        &self.0
    }

    /// The folder of an account that was added.
    pub fn of(&self, account: Account) -> PathBuf {
        self.0.join(ACCOUNTS).join(account.to_string())
    }

    /// The key an account is asked with. None if there is none this Windows account can read.
    pub fn key(&self, account: Account) -> Option<String> {
        let kept = std::fs::read(self.of(account).join(KEY)).ok()?;
        String::from_utf8(win::unprotect(&kept)?).ok()
    }

    /// Whole or not at all. Whether it is kept.
    pub fn put_key(&self, account: Account, key: &str) -> bool {
        let folder = self.of(account);
        let new = folder.join("key.new");
        let put = |kept| {
            std::fs::create_dir_all(&folder).ok()?;
            std::fs::write(&new, kept).ok()?;
            std::fs::rename(&new, folder.join(KEY)).ok()
        };
        win::protect(key.as_bytes()).and_then(put).is_some()
    }

    /// None where there is something that cannot be read: it is not to be written over, nor is any folder to go.
    pub fn read(&self) -> Option<Kept> {
        let mut kept: Kept = match std::fs::read(self.0.join(NAME)) {
            Ok(kept) => serde_json::from_slice(&kept).ok()?,
            Err(e) if e.kind() == ErrorKind::NotFound => self.anew(),
            Err(_) => return None,
        };
        if !DAYS.contains(&kept.remind.days) {
            kept.remind.days = Remind::default().days;
        }
        // It is not in a file from before there was a switch.
        let Remind { days, last, .. } = kept.remind;
        kept.remind.last = match (days, last) {
            (1.., _) => days,
            (_, 0) => Remind::default().last,
            _ if !DAYS.contains(&last) => Remind::default().last,
            _ => last,
        };
        Some(kept)
    }

    /// Nothing but the accounts whose folders are there.
    fn anew(&self) -> Kept {
        let folders = std::fs::read_dir(self.0.join(ACCOUNTS));
        let names = folders.into_iter().flatten().flatten();
        let names = names.filter_map(|f| f.file_name().into_string().ok());
        let accounts = names.filter_map(|name| Account::try_from(name).ok());
        Kept {
            added: accounts.filter(|a| a.added()).collect(),
            ..Kept::default()
        }
    }

    /// Puts what cannot be read beside, for whoever may read it, and begins anew. None if that cannot be done.
    pub fn restart(&self, now: u64) -> Option<Kept> {
        let beside = self.0.join(format!("{NAME}.{now}.bad"));
        std::fs::rename(self.0.join(NAME), beside).ok()?;
        let kept = self.anew();
        self.write(&kept).then_some(kept)
    }

    /// All of it or nothing.
    pub fn write(&self, kept: &Kept) -> bool {
        let (to, new) = (self.0.join(NAME), self.0.join(format!("{NAME}.new")));
        serde_json::to_vec_pretty(kept).is_ok_and(|text| std::fs::write(&new, text).is_ok())
            && std::fs::rename(new, to).is_ok()
    }

    /// Takes an added account's sign-in away. Whether nothing of it is left.
    pub fn forget(&self, account: Account) -> bool {
        if !account.added() {
            return true;
        }
        match std::fs::remove_dir_all(self.of(account)) {
            Ok(()) => true,
            Err(e) => e.kind() == ErrorKind::NotFound,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    #[test]
    fn a_file_from_before_the_first_release_is_read() {
        let folder = Folder::new();
        let store = Store::new(folder.0.clone());
        for pending in ["{}", r#"{"codex":{"key":"k","card":"c","mail":null}}"#] {
            let kept =
                format!(r#"{{"off":["grok"],"added":["agy-2"],"said":{{}},"pending":{pending}}}"#);
            std::fs::write(folder.0.join(NAME), kept).unwrap();
            let kept = store.read().unwrap();
            assert_eq!((kept.off.len(), kept.added.len()), (1, 1));
            assert_eq!(kept.pending, []);
            assert!(store.write(&kept));
            assert_eq!(store.read(), Some(kept));
        }
    }
}
