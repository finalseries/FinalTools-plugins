//! What pays for the pictures: the ChatGPT sign-in and the keys. They are in a file in the plug-in's own folder, encrypted
//! for the person's Windows account.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use lang::Text;
use serde::{Deserialize, Serialize};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN,
};

use crate::api::{Auth, Lane};
use crate::chatgpt::Session;
use crate::codex::Codex;

#[path = "../../../shared/dpapi.rs"]
mod dpapi;

/// Far more than the keys and a sign-in take.
const MOST: u64 = 1 << 20;

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wallet {
    pub session: Option<Session>,
    pub key: String,
    pub gemini_key: String,
    /// The person wants `session` where there is Codex's as well.
    pub own: bool,
    /// Codex's, as it is there now.
    #[serde(skip)]
    pub codex: Option<Session>,
}

impl Wallet {
    /// The ChatGPT sign-in that pays: Codex's, unless the person chose the one they made here.
    pub fn account(&self) -> Option<&Session> {
        let own = self.session.as_ref();
        if self.by_codex() {
            self.codex.as_ref()
        } else {
            own
        }
    }

    pub fn by_codex(&self) -> bool {
        self.codex.is_some() && !(self.own && self.session.is_some())
    }

    /// What a picture paid with `lane` is sent with, or why there is nothing.
    pub fn auth(&self, lane: Lane) -> Result<Auth, Text> {
        match lane {
            Lane::Account => {
                let s = self.account().ok_or(Text::new(
                    "还没登录 ChatGPT",
                    "You’re not signed in to ChatGPT",
                ))?;
                Ok(Auth::Account {
                    access: s.access.clone(),
                    account: s.account.clone(),
                })
            }
            Lane::Key if key_for(lane, &self.key) => Ok(Auth::Key(self.key.clone())),
            Lane::Gemini if key_for(lane, &self.gemini_key) => {
                Ok(Auth::Gemini(self.gemini_key.clone()))
            }
            Lane::Key => Err(Text::new("还没填 OpenAI 密钥", "No OpenAI API key yet")),
            Lane::Gemini => Err(Text::new("还没填 Gemini 密钥", "No Gemini API key yet")),
        }
    }

    /// The key of the service `lane` pays. The subscription has none.
    pub fn key_mut(&mut self, lane: Lane) -> Option<&mut String> {
        match lane {
            Lane::Account => None,
            Lane::Key => Some(&mut self.key),
            Lane::Gemini => Some(&mut self.gemini_key),
        }
    }
}

/// A key goes into an HTTP header, so it is printable ASCII without spaces, or it is nothing.
fn key_ok(key: &str) -> bool {
    (8..=512).contains(&key.len()) && key.bytes().all(|b| (0x21..0x7f).contains(&b))
}

/// A key that is plainly the other service's, which it must not be sent to.
fn other_service(lane: Lane, key: &str) -> bool {
    match lane {
        Lane::Gemini => key.starts_with("sk-"),
        Lane::Account | Lane::Key => key.starts_with("AIza"),
    }
}

fn key_for(lane: Lane, key: &str) -> bool {
    key_ok(key) && !other_service(lane, key)
}

/// Why what was typed is no key for `lane`.
pub fn wrong_key(lane: Lane, key: &str) -> Option<Text> {
    if other_service(lane, key) {
        Some(match lane {
            Lane::Gemini => Text::new(
                "这像是 OpenAI 的密钥，这里要填 Gemini 的",
                "This looks like an OpenAI key. Enter your Gemini key here.",
            ),
            Lane::Account | Lane::Key => Text::new(
                "这像是 Google 的密钥，这里要填 OpenAI 的",
                "This looks like a Google key. Enter your OpenAI key here.",
            ),
        })
    } else if !key_ok(key) {
        Some(Text::new(
            "这不像密钥：只有英文字母、数字和符号，中间没有空格",
            "This doesn’t look like an API key. A key has only English letters, numbers, and symbols, with no spaces."
        ))
    } else {
        None
    }
}

/// The file. Several threads have it: a picture that finds the sign-in run out renews it.
#[derive(Clone)]
pub struct Safe {
    path: PathBuf,
    writing: Arc<Mutex<()>>,
    renewing: Arc<Mutex<()>>,
    codex: Codex,
    told: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Safe {
    pub fn new(folder: &Path) -> Safe {
        Safe {
            path: folder.join("wallet.bin"),
            writing: Arc::default(),
            renewing: Arc::default(),
            codex: Codex::default(),
            told: None,
        }
    }

    /// With the sign-in of this Codex beside what is kept here.
    pub fn with(self, codex: Codex) -> Safe {
        Safe { codex, ..self }
    }

    /// `told` is called after each change that was kept, on the thread that made it.
    pub fn telling(self, told: impl Fn() + Send + Sync + 'static) -> Safe {
        let told = Some(Arc::new(told) as _);
        Safe { told, ..self }
    }

    pub fn codex(&self) -> &Codex {
        &self.codex
    }

    pub fn load(&self) -> Wallet {
        // Windows does not replace a file that is being read.
        let _one = held(&self.writing);
        Wallet {
            codex: self.codex.read(),
            ..self.read().unwrap_or_default()
        }
    }

    /// None when there is none, or it is another Windows account's or damaged.
    fn read(&self) -> Option<Wallet> {
        let small = fs::metadata(&self.path).ok()?.len() <= MOST;
        let bytes = small.then(|| fs::read(&self.path).ok()).flatten()?;
        let plain = dpapi::crypt(&bytes, |from, to| {
            // SAFETY: `from` is valid through the call, and `to` is let go by `crypt`.
            unsafe {
                CryptUnprotectData(from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, to)
            }
        })?;
        serde_json::from_slice(&plain).ok()
    }

    /// Changes what is there now, which another thread may have changed. Whole or not at all.
    pub fn change<T>(&self, how: impl FnOnce(&mut Wallet) -> T) -> io::Result<T> {
        let one = held(&self.writing);
        let before = self.read();
        let mut wallet = before.clone().unwrap_or_default();
        let out = how(&mut wallet);
        if before.as_ref() == Some(&wallet) {
            return Ok(out);
        }
        let plain = serde_json::to_vec(&wallet)?;
        let bytes = dpapi::crypt(&plain, |from, to| {
            // SAFETY: as above.
            unsafe { CryptProtectData(from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, to) }
        });
        let bytes = bytes.ok_or_else(|| io::Error::other("not encrypted"))?;
        let new = self.path.with_extension("new");
        fs::write(&new, bytes)?;
        fs::rename(&new, &self.path)?;
        // Who hears of it reads it again.
        drop(one);
        if let Some(told) = &self.told {
            told();
        }
        Ok(out)
    }

    /// A token renews a sign-in once, so one thread at a time does that.
    pub fn renew(&self) -> MutexGuard<'_, ()> {
        held(&self.renewing)
    }
}

/// Nothing is behind the lock that a panic could leave half done.
fn held(lock: &Mutex<()>) -> MutexGuard<'_, ()> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A folder that is gone with this.
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new() -> Folder {
            use std::sync::atomic::{AtomicU32, Ordering};
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let next = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("ft-imagegen-{}-{next}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Folder(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    pub fn session(n: u32) -> Session {
        Session {
            access: format!("access-{n}"),
            refresh: format!("refresh-{n}"),
            account: "acc".into(),
            plan: None,
        }
    }

    #[test]
    fn what_is_kept_comes_back_and_is_not_readable() {
        let folder = Folder::new();
        let safe = Safe::new(&folder.0);
        assert!(safe.load() == Wallet::default());
        safe.change(|w| w.session = Some(session(1))).unwrap();
        safe.change(|w| *w.key_mut(Lane::Gemini).unwrap() = "AIza-secret".into())
            .unwrap();
        let wallet = safe.load();
        assert_eq!(wallet.session, Some(session(1)));
        assert!(matches!(wallet.auth(Lane::Gemini), Ok(Auth::Gemini(k)) if k == "AIza-secret"));
        assert!(wallet.auth(Lane::Key).is_err());
        assert!(
            matches!(wallet.auth(Lane::Account), Ok(Auth::Account { access, .. }) if access == "access-1")
        );
        let bytes = fs::read(&safe.path).unwrap();
        let has = |part: &str| bytes.windows(part.len()).any(|w| w == part.as_bytes());
        assert!(!has("AIza-secret") && !has("refresh"));
        fs::write(&safe.path, b"damaged").unwrap();
        assert!(safe.load() == Wallet::default());
        drop(folder);
        assert!(safe.change(|w| w.session = None).is_err());
    }

    #[test]
    fn codex_pays_unless_the_person_chose_their_own() {
        let (folder, home) = (Folder::new(), Folder::new());
        let codex = Codex::of(Some(home.0.clone()), || ());
        let safe = Safe::new(&folder.0).with(codex);
        let pays = || safe.load().account().map(|s| s.access.clone());
        assert_eq!(pays(), None);
        safe.change(|w| w.session = Some(session(1))).unwrap();
        assert_eq!(pays().unwrap(), "access-1");
        crate::codex::tests::sign_in(&home.0, "codex-1", "acc");
        assert_eq!(pays().unwrap(), "codex-1");
        safe.change(|w| w.own = true).unwrap();
        assert_eq!(pays().unwrap(), "access-1");
        safe.change(|w| w.session = None).unwrap();
        assert_eq!(pays().unwrap(), "codex-1");
        // It is not copied into the plug-in's own file.
        assert!(Safe::new(&folder.0).load().account().is_none());
    }

    #[test]
    fn a_key_of_the_other_service_is_told_and_never_sent() {
        for (lane, key, right) in [
            (Lane::Key, "sk-12345678", true),
            (Lane::Key, "AIza12345678", false),
            (Lane::Gemini, "AIza12345678", true),
            (Lane::Gemini, "sk-12345678", false),
            (Lane::Key, "sk-1", false),
            (Lane::Key, "sk-1234 5678", false),
            (Lane::Gemini, "密钥密钥密钥", false),
        ] {
            assert_eq!(wrong_key(lane, key).is_none(), right, "{key}");
            let mut wallet = Wallet::default();
            *wallet.key_mut(lane).unwrap() = key.into();
            assert_eq!(wallet.auth(lane).is_ok(), right, "{key}");
        }
    }
}
