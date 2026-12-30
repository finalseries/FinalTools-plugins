//! What the panel and the canvas both need: who pays, the keys, the sign-in and how new drawings are set. The panel's record
//! is FinalTools' and only the panel gets it, while the canvas is a process of its own. So the panel writes what is to be
//! known here as well, encrypted for the person's Windows account as the record is.
//!
//! A ChatGPT sign-in is renewed with a token that is good for one use. Whichever of the two renews it holds the lock
//! meanwhile, writes the new one here, and looks here first whether the other one has done it already.

use std::fs::{self, File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN,
};

use crate::api::{Auth, Lane};
use crate::chatgpt::Session;

#[path = "../../../shared/dpapi.rs"]
mod dpapi;

/// Far more than the keys and a sign-in take.
const MOST: u64 = 1 << 20;
const VERSION: u32 = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handed {
    pub v: u32,
    pub dark: bool,
    /// Who pays for a new drawing, and how it is set.
    pub lane: Lane,
    pub model: String,
    pub quality: String,
    pub shape: String,
    pub key: String,
    pub gemini_key: String,
    pub session: Option<Session>,
    /// What renewed the sign-in here and those it comes from, each good for one use. When the one in the panel's record is
    /// among them, the one here is as new or newer; else the record has another one.
    #[serde(default)]
    pub from: Vec<String>,
}

/// Sign-ins before this one that are known.
const BEFORE: usize = 16;

impl Handed {
    /// Another sign-in: a new one, or `renewed` from the one that was here.
    pub fn sign(&mut self, session: Option<Session>, renewed: bool) {
        if !renewed {
            self.from.clear();
        }
        self.from.extend(session.iter().map(|s| s.refresh.clone()));
        let over = self.from.len().saturating_sub(BEFORE);
        self.from.drain(..over);
        self.session = session;
    }

    /// Whether the sign-in here came from this one, or is it.
    pub fn follows(&self, session: &Session) -> bool {
        self.from.contains(&session.refresh)
    }

    /// What a picture paid with `lane` is sent with, or why there is nothing.
    pub fn auth(&self, lane: Lane) -> Result<Auth, &'static str> {
        match lane {
            Lane::Account => {
                let s = self.session.as_ref().ok_or("还没登录 ChatGPT")?;
                Ok(Auth::Account {
                    access: s.access.clone(),
                    account: s.account.clone(),
                })
            }
            Lane::Key if crate::key_for(lane, &self.key) => Ok(Auth::Key(self.key.clone())),
            Lane::Gemini if crate::key_for(lane, &self.gemini_key) => {
                Ok(Auth::Gemini(self.gemini_key.clone()))
            }
            Lane::Key => Err("还没填 OpenAI 密钥"),
            Lane::Gemini => Err("还没填 Gemini 密钥"),
        }
    }
}

/// Nobody else writes as long as this is there.
pub struct Lock(#[allow(dead_code)] File);

#[derive(Clone, Debug)]
pub struct Shared {
    folder: PathBuf,
}

impl Shared {
    /// None in a test of the panel, which has no folder.
    pub fn new(folder: &Path) -> Option<Shared> {
        let folder = folder.to_path_buf();
        (!folder.as_os_str().is_empty()).then_some(Shared { folder })
    }

    fn at(&self) -> PathBuf {
        self.folder.join("shared.bin")
    }

    /// When it was written last. None while there is nothing.
    pub fn changed(&self) -> Option<SystemTime> {
        fs::metadata(self.at()).and_then(|m| m.modified()).ok()
    }

    pub fn load(&self) -> Option<Handed> {
        let path = self.at();
        let small = fs::metadata(&path).ok()?.len() <= MOST;
        let bytes = small.then(|| fs::read(&path).ok()).flatten()?;
        let plain = dpapi::crypt(&bytes, |from, to| {
            // SAFETY: `from` is valid through the call, and `to` is let go by `crypt`.
            unsafe {
                CryptUnprotectData(from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, to)
            }
        })?;
        let handed: Handed = serde_json::from_slice(&plain).ok()?;
        (handed.v == VERSION).then_some(handed)
    }

    /// Waits so long for the other one.
    pub fn lock(&self, patience: Duration) -> Option<Lock> {
        let end = Instant::now() + patience;
        loop {
            let mut options = OpenOptions::new();
            options.create(true).truncate(false).write(true);
            match options.share_mode(0).open(self.folder.join("shared.lock")) {
                Ok(file) => return Some(Lock(file)),
                Err(_) if Instant::now() < end && self.folder.is_dir() => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(_) => return None,
            }
        }
    }

    /// Whole or not at all.
    pub fn write(&self, _: &Lock, handed: &Handed) -> Option<()> {
        let handed = Handed {
            v: VERSION,
            ..handed.clone()
        };
        let plain = serde_json::to_vec(&handed).ok()?;
        let bytes = dpapi::crypt(&plain, |from, to| {
            // SAFETY: as above.
            unsafe { CryptProtectData(from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, to) }
        })?;
        let new = self.folder.join("shared.new");
        fs::write(&new, bytes).ok()?;
        fs::rename(&new, self.at()).ok()
    }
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
    fn a_sign_in_knows_where_it_comes_from() {
        let mut handed = Handed::default();
        handed.sign(Some(session(1)), false);
        for n in 2..40 {
            handed.sign(Some(session(n)), true);
        }
        assert!(handed.follows(&session(39)) && handed.follows(&session(38)));
        assert_eq!(handed.from.len(), BEFORE);
        handed.sign(None, true);
        assert!(handed.follows(&session(39)), "that one is no good any more");
        handed.sign(Some(session(50)), false);
        assert!(!handed.follows(&session(39)));
    }

    #[test]
    fn what_is_handed_over_comes_back_and_is_not_readable() {
        let folder = Folder::new();
        let shared = Shared::new(&folder.0).unwrap();
        assert_eq!(shared.load(), None);
        let handed = Handed {
            v: VERSION,
            dark: true,
            lane: Lane::Gemini,
            gemini_key: "AIza-secret".into(),
            session: Some(session(1)),
            from: vec!["refresh-1".into()],
            ..Handed::default()
        };
        let lock = shared.lock(Duration::ZERO).unwrap();
        assert!(shared.lock(Duration::ZERO).is_none(), "one at a time");
        shared.write(&lock, &handed).unwrap();
        drop(lock);
        shared.lock(Duration::ZERO).expect("it was let go");
        assert_eq!(shared.load(), Some(handed.clone()));
        let bytes = fs::read(shared.at()).unwrap();
        let has = |part: &str| bytes.windows(part.len()).any(|w| w == part.as_bytes());
        assert!(!has("AIza-secret") && !has("refresh"));
        assert!(matches!(handed.auth(Lane::Gemini), Ok(Auth::Gemini(_))));
        assert!(handed.auth(Lane::Key).is_err());
        assert!(
            matches!(handed.auth(Lane::Account), Ok(Auth::Account { access, .. }) if access == "access-1")
        );
        fs::write(shared.at(), b"damaged").unwrap();
        assert_eq!(shared.load(), None);
        assert!(Shared::new(Path::new("")).is_none());
    }
}
