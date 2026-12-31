//! The registry: what there is to be there, and to write it and take it away again.
//!
//! What says where the DLL is is volatile, and so is the entry that names it. The keys that is under may be needed by others,
//! who could not write anything that stays under a volatile one; when nobody has anything there at the end, those of
//! the menu go too.

use std::io;
use std::path::Path;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteTreeW, RegEnumKeyW, RegGetValueW,
    RegOpenKeyExW, RegQueryInfoKeyW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE,
    REG_OPTION_NON_VOLATILE, REG_OPTION_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
};

use crate::{Owner, Told, VALUE};

const CLASSES: &str = r"Software\Classes";
/// Of every file.
const HANDLERS: &str = r"*\shellex\ContextMenuHandlers";
/// Those that are of others too, each after what it is under. A new account has none of them, and Windows would make them as
/// volatile as what is put under them.
const ABOVE: [&str; 4] = ["CLSID", "*", r"*\shellex", HANDLERS];
/// Where the entries were before there was a DLL, one for each extension.
const FORMER: &str = "SystemFileAssociations";
/// Which process wrote it last.
const WHOSE: &str = "Process";

/// A key below the classes with its values.
struct Key {
    path: String,
    values: Vec<(&'static str, String)>,
}

/// The class, and where its DLL is.
fn class(owner: &Owner) -> String {
    format!(r"CLSID\{}", id(owner))
}

fn id(owner: &Owner) -> String {
    let id = windows::core::GUID::from_u128(owner.class);
    format!("{{{id:?}}}")
}

fn entry(owner: &Owner) -> String {
    format!(r"{HANDLERS}\{}", owner.key)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn done(error: WIN32_ERROR) -> io::Result<()> {
    match error.0 {
        0 => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

fn write(key: &Key, volatile: bool) -> io::Result<()> {
    let path = wide(&format!(r"{CLASSES}\{}", key.path));
    let how = match volatile {
        true => REG_OPTION_VOLATILE,
        false => REG_OPTION_NON_VOLATILE,
    };
    let mut open = HKEY::default();
    // SAFETY: all names end with a zero and outlive the calls, and as many bytes are read as there are.
    unsafe {
        let path = PCWSTR(path.as_ptr());
        let made = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            path,
            None,
            None,
            how,
            KEY_WRITE,
            None,
            &mut open,
            None,
        );
        done(made)?;
        let set = key.values.iter().try_for_each(|(name, value)| {
            let bytes: Vec<u8> = wide(value).into_iter().flat_map(u16::to_le_bytes).collect();
            let name = wide(name);
            done(RegSetValueExW(
                open,
                PCWSTR(name.as_ptr()),
                None,
                REG_SZ,
                Some(&bytes),
            ))
        });
        let _ = RegCloseKey(open);
        set
    }
}

/// With all below it. That it was not there is as good.
fn remove(path: &str) -> io::Result<()> {
    let path = wide(&format!(r"{CLASSES}\{path}"));
    // SAFETY: the name ends with a zero and outlives the call.
    match unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr())) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        error => done(error),
    }
}

/// If nobody has anything in it.
fn remove_empty(path: &str) {
    let path = wide(&format!(r"{CLASSES}\{path}"));
    let (mut keys, mut values) = (0, 0);
    let mut open = HKEY::default();
    // SAFETY: as above. A key with others in it is never deleted by the last call.
    unsafe {
        let path = PCWSTR(path.as_ptr());
        let found = RegOpenKeyExW(HKEY_CURRENT_USER, path, None, KEY_READ, &mut open);
        if found.is_err() {
            return;
        }
        let read = RegQueryInfoKeyW(
            open,
            None,
            None,
            None,
            Some(&mut keys),
            None,
            None,
            Some(&mut values),
            None,
            None,
            None,
            None,
        );
        let _ = RegCloseKey(open);
        if read.is_ok() && (keys, values) == (0, 0) {
            let _ = RegDeleteKeyW(HKEY_CURRENT_USER, path);
        }
    }
}

/// The names of the keys in it.
fn below(path: &str) -> Vec<String> {
    let path = wide(&format!(r"{CLASSES}\{path}"));
    let mut open = HKEY::default();
    let mut all = Vec::new();
    // SAFETY: the name ends with a zero and outlives the call, and no more is written than there is room for.
    unsafe {
        let path = PCWSTR(path.as_ptr());
        if RegOpenKeyExW(HKEY_CURRENT_USER, path, None, KEY_READ, &mut open).is_err() {
            return all;
        }
        let mut name = [0_u16; 256];
        while RegEnumKeyW(open, all.len() as u32, Some(&mut name)).is_ok() {
            let length = name.iter().position(|&c| c == 0).unwrap_or(name.len());
            all.push(String::from_utf16_lossy(&name[..length]));
        }
        let _ = RegCloseKey(open);
    }
    all
}

/// What a version without the DLL left there when it was killed. Its entries would be shown beside the new one.
fn remove_former(owner: &Owner) {
    for extension in below(FORMER) {
        let file = format!(r"{FORMER}\{extension}");
        let shell = format!(r"{file}\shell");
        if below(&shell).iter().any(|name| name == owner.key) {
            let _ = remove(&format!(r"{shell}\{}", owner.key));
            remove_empty(&shell);
            remove_empty(&file);
        }
    }
    let _ = remove(owner.key);
}

/// Everything, instead of what may be there from before. The entry comes last.
pub fn put(owner: &Owner, told: &Told, dll: &Path) -> io::Result<()> {
    remove_former(owner);
    remove(&class(owner))?;
    let text = serde_json::to_string(told)?;
    let dll = dll.to_str().ok_or(io::ErrorKind::InvalidFilename)?;
    let own = [
        Key {
            path: class(owner),
            values: vec![
                ("", told.title.clone()),
                (WHOSE, std::process::id().to_string()),
                (VALUE, text),
            ],
        },
        Key {
            path: format!(r"{}\InprocServer32", class(owner)),
            values: vec![("", dll.into()), ("ThreadingModel", "Apartment".into())],
        },
    ];
    for path in ABOVE {
        let values = Vec::new();
        let path = path.into();
        write(&Key { path, values }, false)?;
    }
    own.iter().try_for_each(|key| write(key, true))?;
    remove(&entry(owner))?;
    let one = Key {
        path: entry(owner),
        values: vec![("", id(owner))],
    };
    write(&one, true)
}

/// Whether the entry is this process's. Another one of the same program may have written its own since.
fn is_ours(owner: &Owner) -> bool {
    let (path, name) = (wide(&format!(r"{CLASSES}\{}", class(owner))), wide(WHOSE));
    let mut text = [0_u16; 16];
    let mut bytes = size_of_val(&text) as u32;
    // SAFETY: both names end with a zero, and no more is written than there is room for.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(path.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    let length = (bytes as usize / 2).saturating_sub(1).min(text.len());
    read.is_ok() && String::from_utf16_lossy(&text[..length]) == std::process::id().to_string()
}

pub fn take_away(owner: &Owner) {
    if !is_ours(owner) {
        return;
    }
    let _ = remove(&entry(owner));
    let _ = remove(&class(owner));
    // The first stays: any program may be about to write there.
    ABOVE[1..].iter().rev().for_each(|path| remove_empty(path));
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Registry::RegOverridePredefKey;

    /// To this process the user's part of the registry is an empty key of the test's own. No other test here reads it.
    #[test]
    fn on_a_new_account_others_can_still_write_what_stays() {
        let mine = format!(r"Software\FinalTools.MenuTest-{}", std::process::id());
        let mine = wide(&mine);
        let mut account = HKEY::default();
        // SAFETY: the name ends with a zero and outlives the calls. The key is open for as long as it stands in for the other.
        unsafe {
            let made = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(mine.as_ptr()),
                None,
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_READ | KEY_WRITE,
                None,
                &mut account,
                None,
            );
            done(made).unwrap();
            done(RegOverridePredefKey(HKEY_CURRENT_USER, Some(account))).unwrap();
        }
        let owner = Owner {
            key: "Some.Files",
            class: 1,
            dll: "one.dll".into(),
            folder: "folder".into(),
        };
        let told = Told {
            title: "Files".into(),
            icon: None,
            groups: Vec::new(),
        };
        let others = [r"CLSID\other".to_owned(), format!(r"{HANDLERS}\other")];
        let put = put(&owner, &told, Path::new("one.dll"));
        let is_whole = below("CLSID") == [id(&owner)] && below(HANDLERS) == [owner.key];
        let written = others.each_ref().map(|path| {
            let (path, values) = (path.clone(), Vec::new());
            write(&Key { path, values }, false)
        });
        take_away(&owner);
        // What is of others is left there, and nothing else.
        let left = [below("CLSID"), below(HANDLERS)];
        // SAFETY: as above. Nothing of the test's is left behind, whatever came of it.
        unsafe {
            let _ = RegOverridePredefKey(HKEY_CURRENT_USER, None);
            let _ = RegCloseKey(account);
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(mine.as_ptr()));
        }
        put.unwrap();
        assert!(is_whole);
        for (key, written) in others.iter().zip(written) {
            written.unwrap_or_else(|e| panic!("{key}: {e}"));
        }
        assert_eq!(left, [["other"], ["other"]]);
    }
}
