//! The folders providers such as OneDrive and Dropbox sync, as they told Windows.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
};

/// Of every account: one too many does no harm. Not every provider is here: what is in a synced folder is told by asking
/// about it, and this is for the folders around them.
pub(super) fn folders() -> Vec<PathBuf> {
    const WHERE: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SyncRootManager";
    let Some(all) = Key::open(HKEY_LOCAL_MACHINE, WHERE) else {
        return Vec::new();
    };
    let each = (0..).map_while(|i| all.key(i));
    let each = each.filter_map(|id| Key::open(all.0, &format!(r"{id}\UserSyncRoots")));
    each.flat_map(|key| {
        let folders: Vec<_> = (0..).map_while(|i| key.value(i)).collect();
        folders
    })
    .collect()
}

struct Key(HKEY);

impl Key {
    fn open(from: HKEY, path: &str) -> Option<Key> {
        let mut key = HKEY::default();
        // SAFETY: both live through the call, and `drop` closes the key.
        let told = unsafe { RegOpenKeyExW(from, &HSTRING::from(path), None, KEY_READ, &mut key) };
        (told == ERROR_SUCCESS).then_some(Key(key))
    }

    /// The name of a key in it.
    fn key(&self, i: u32) -> Option<String> {
        // No name is longer.
        let mut name = [0; 256];
        let mut length = name.len() as u32;
        let to = Some(PWSTR(name.as_mut_ptr()));
        // SAFETY: the name is as long as is said, and lives through the call.
        let told = unsafe { RegEnumKeyExW(self.0, i, to, &mut length, None, None, None, None) };
        (told == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&name[..length as usize]))
    }

    /// What one of its values says. The name is an account.
    fn value(&self, i: u32) -> Option<PathBuf> {
        let mut name = [0; 256];
        let mut length = name.len() as u32;
        let mut path = vec![0_u16; 0x8000];
        let mut bytes = size_of_val(path.as_slice()) as u32;
        // SAFETY: both are as long as is said, and live through the call.
        let told = unsafe {
            RegEnumValueW(
                self.0,
                i,
                Some(PWSTR(name.as_mut_ptr())),
                &mut length,
                None,
                None,
                Some(path.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        };
        let path = path.split(|c| *c == 0).next().unwrap_or_default();
        (told == ERROR_SUCCESS).then(|| OsString::from_wide(path).into())
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: opened by `open`.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read only, with a key every Windows has.
    #[test]
    fn keys_and_values_are_read_to_the_end() {
        let root = r"SOFTWARE\Microsoft\Windows NT";
        let key = Key::open(HKEY_LOCAL_MACHINE, root).unwrap();
        let keys: Vec<_> = (0..).map_while(|i| key.key(i)).collect();
        assert!(keys.iter().any(|name| name == "CurrentVersion"), "{keys:?}");
        let root = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList";
        let key = Key::open(HKEY_LOCAL_MACHINE, root).unwrap();
        let values: Vec<_> = (0..).map_while(|i| key.value(i)).collect();
        assert!(values.iter().any(|v| v.ends_with("Public")), "{values:?}");
        assert!(Key::open(HKEY_LOCAL_MACHINE, r"SOFTWARE\none\none").is_none());
        folders();
    }
}
