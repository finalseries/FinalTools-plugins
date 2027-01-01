//! The upload that is under way, in the plug-in's own folder: it goes on after FinalTools or the computer was started again.
//! Encrypted for the person's Windows account, since it names their files and holds the link.

use std::path::{Path, PathBuf};

use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN,
};

use crate::job::Kept;

#[path = "../../../shared/dpapi.rs"]
mod dpapi;

/// Far more than 500 files take.
const MOST: u64 = 4 << 20;

fn at(folder: &Path) -> PathBuf {
    folder.join("going.bin")
}

pub fn load(folder: &Path) -> Option<Kept> {
    let path = at(folder);
    let size = std::fs::metadata(&path).ok()?.len();
    let bytes = (size <= MOST)
        .then(|| std::fs::read(&path).ok())
        .flatten()?;
    let plain = dpapi::crypt(&bytes, |from, to| {
        // SAFETY: `from` is valid through the call, and `to` is let go by `crypt`.
        unsafe { CryptUnprotectData(from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, to) }
    })?;
    let kept: Kept = serde_json::from_slice(&plain).ok()?;
    (!kept.items.is_empty() && kept.items.len() == kept.done.len()).then_some(kept)
}

/// Whole or not at all.
pub fn save(folder: &Path, kept: &Kept) -> Option<()> {
    let plain = serde_json::to_vec(kept).ok()?;
    let bytes = dpapi::crypt(&plain, |from, to| {
        // SAFETY: as above.
        unsafe { CryptProtectData(from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, to) }
    })?;
    let new = folder.join("going.new");
    std::fs::write(&new, bytes).ok()?;
    std::fs::rename(&new, at(folder)).ok()
}

pub fn forget(folder: &Path) {
    let _ = std::fs::remove_file(at(folder));
}
