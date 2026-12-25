//! What is kept, in the plug-in's own folder: which accounts are off or were added, and what was said last about each, so
//! that the rings are there with FinalTools. No key is in it. An account that was added has a folder beside it, where its
//! program keeps its sign-in, which the plug-in does not read.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ft_plugin_guest::core::protocol::GlowLook;
use serde::{Deserialize, Serialize};

use crate::service::{Account, Reading};

const NAME: &str = "kept.json";
const ACCOUNTS: &str = "accounts";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub off: BTreeSet<Account>,
    pub added: BTreeSet<Account>,
    pub said: BTreeMap<Account, Reading>,
    /// Uses of a card of which nobody knows yet what came of them.
    pub pending: BTreeMap<Account, Pending>,
    pub remind: Remind,
}

/// How a reset card that is over soon asks to be seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Remind {
    /// One of [`DAYS`] before it is over, or 0 for not at all.
    pub days: u8,
    pub look: GlowLook,
}

/// The days there are to choose from.
pub const DAYS: [u8; 6] = [0, 1, 2, 3, 5, 7];

impl Default for Remind {
    fn default() -> Remind {
        Remind {
            days: 3,
            look: GlowLook::Stripes,
        }
    }
}

/// One use of a reset card. It is asked for with the same key until there is an answer, so that it is used once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    pub key: String,
    pub card: Option<String>,
    /// Whose it is, as the person was shown.
    pub mail: Option<String>,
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

    /// Nothing where there is none, or none that can be read: it is asked for again.
    pub fn read(&self) -> Kept {
        let kept = std::fs::read(self.0.join(NAME)).ok();
        let kept: Option<Kept> = kept.and_then(|kept| serde_json::from_slice(&kept).ok());
        let Some(mut kept) = kept else {
            return Kept::default();
        };
        if !DAYS.contains(&kept.remind.days) {
            kept.remind.days = Remind::default().days;
        }
        // A sign-in that was not finished when the plug-in ended is nobody's.
        let folders = std::fs::read_dir(self.0.join(ACCOUNTS));
        for folder in folders.into_iter().flatten().flatten() {
            let name = folder.file_name().into_string().unwrap_or_default();
            if let Ok(account) = Account::try_from(name) {
                if !kept.added.contains(&account) {
                    self.forget(account);
                }
            }
        }
        kept
    }

    /// All of it or nothing.
    pub fn write(&self, kept: &Kept) -> bool {
        let (to, new) = (self.0.join(NAME), self.0.join(format!("{NAME}.new")));
        serde_json::to_vec_pretty(kept).is_ok_and(|text| std::fs::write(&new, text).is_ok())
            && std::fs::rename(new, to).is_ok()
    }

    /// Takes an added account's sign-in away.
    pub fn forget(&self, account: Account) {
        if account.added() {
            let _ = std::fs::remove_dir_all(self.of(account));
        }
    }
}
