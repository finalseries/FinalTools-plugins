//! Values of the registry that are read once. Nothing is written, and no name in a value is looked up.
#![allow(unsafe_code)]
use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;

pub const LM: HKEY = HKEY_LOCAL_MACHINE;
pub const CU: HKEY = HKEY_CURRENT_USER;

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: this wrapper owns the opened key, never a predefined root.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn open(root: HKEY, path: &str) -> Option<Key> {
    let mut key = HKEY::default();
    // SAFETY: a terminated path and one writable handle.
    (unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut key) }
        == ERROR_SUCCESS)
        .then(|| Key(key))
}

pub fn is_there(root: HKEY, path: &str) -> bool {
    open(root, path).is_some()
}

pub fn subkeys(root: HKEY, path: &str, limit: u32) -> Vec<String> {
    let Some(key) = open(root, path) else {
        return Vec::new();
    };
    let mut result = Vec::new();
    for i in 0..limit {
        let mut name = [0u16; 256];
        let mut len = name.len() as u32;
        // SAFETY: the writable buffer is len wide characters.
        if unsafe {
            RegEnumKeyExW(
                key.0,
                i,
                Some(PWSTR(name.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            )
        } != ERROR_SUCCESS
        {
            break;
        }
        result.push(String::from_utf16_lossy(&name[..len as usize]));
    }
    result
}

pub fn string(root: HKEY, path: &str, field: &str) -> Option<String> {
    strings(root, path, field)?.into_iter().next()
}

pub fn strings(root: HKEY, path: &str, field: &str) -> Option<Vec<String>> {
    let mut data = [0u16; 2048];
    let mut size = size_of_val(&data) as u32;
    // SAFETY: buffer length is in bytes. No expansion, path resolution or file access.
    let status = unsafe {
        RegGetValueW(
            root,
            &HSTRING::from(path),
            &HSTRING::from(field),
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_RT_REG_MULTI_SZ | RRF_NOEXPAND,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    Some(
        data.get(..size as usize / 2)?
            .split(|v| *v == 0)
            .take_while(|s| !s.is_empty())
            .map(|s| String::from_utf16_lossy(s).trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect(),
    )
}

pub fn number(root: HKEY, path: &str, field: &str) -> Option<u32> {
    let mut n = 0u32;
    let mut len = 4;
    // SAFETY: RegGetValueW is constrained to a single DWORD.
    (unsafe {
        RegGetValueW(
            root,
            &HSTRING::from(path),
            &HSTRING::from(field),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut n).cast()),
            Some(&mut len),
        )
    } == ERROR_SUCCESS
        && len == 4)
        .then_some(n)
}

/// Exactly so many of them.
pub fn bytes<const N: usize>(root: HKEY, path: &str, field: &str) -> Option<[u8; N]> {
    blob(root, path, field)?.try_into().ok()
}

/// As many as there are, up to 4 KB.
pub fn blob(root: HKEY, path: &str, field: &str) -> Option<Vec<u8>> {
    let mut data = vec![0u8; 4096];
    let mut len = data.len() as u32;
    let (path, field) = (HSTRING::from(path), HSTRING::from(field));
    let to = Some(data.as_mut_ptr().cast());
    // SAFETY: the buffer is as long as said.
    let read = unsafe {
        RegGetValueW(
            root,
            &path,
            &field,
            RRF_RT_REG_BINARY,
            None,
            to,
            Some(&mut len),
        )
    };
    data.truncate(len as usize);
    (read == ERROR_SUCCESS).then_some(data)
}
