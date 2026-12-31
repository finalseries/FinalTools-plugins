//! The registry: what there is to be there, and to write it and take it away again.
//!
//! Each extension has one entry that names a list, and the lists are the program's own keys. Only those are volatile. The keys
//! they are under may be needed by others, who could not write anything that stays under a volatile one; when nobody has
//! anything there at the end, those of the extensions go too.

use std::io;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteTreeW, RegGetValueW, RegQueryInfoKeyW,
    RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD,
    REG_OPTION_NON_VOLATILE, REG_OPTION_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
};

use crate::{Group, Item, Owner, What, When, MOST};

const CLASSES: &str = r"Software\Classes";
const FILES: &str = "SystemFileAssociations";
/// Of every program's classes.
const IDS: &str = "CLSID";
/// Of the owner's key: which process wrote it last.
const WHOSE: &str = "Process";
/// A line above an entry (ECF_SEPARATORBEFORE).
const LINE: u32 = 0x20;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Value {
    Text(String),
    Number(u32),
}

/// A key below the classes with its values.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Key {
    path: String,
    values: Vec<(&'static str, Value)>,
}

impl Key {
    fn new(path: String) -> Key {
        Key {
            path,
            values: Vec::new(),
        }
    }

    fn with(mut self, name: &'static str, value: impl Into<String>) -> Key {
        self.values.push((name, Value::Text(value.into())));
        self
    }
}

fn id(class: u128) -> String {
    format!("{{{:?}}}", windows::core::GUID::from_u128(class))
}

/// A condition as Explorer reads it.
fn condition(when: &When) -> Option<String> {
    let not = |e: &&str| format!("NOT System.FileExtension:=\".{e}\"");
    let mut all: Vec<_> = when.not.iter().map(not).collect();
    all.extend(when.over.map(|bytes| format!("System.Size:>{bytes}")));
    (!all.is_empty()).then(|| all.join(" AND "))
}

/// The program's own keys, those above before those below.
fn own(owner: &Owner, groups: &[Group]) -> Vec<Key> {
    fn list(all: &mut Vec<Key>, root: &str, name: &str, class: &str, items: &[Item]) {
        let shell = format!(r"{root}\{name}\shell");
        all.push(Key::new(format!(r"{root}\{name}")));
        all.push(Key::new(shell.clone()));
        for (n, item) in items.iter().take(MOST).enumerate() {
            // They are shown in the order of these names. The program is told the name of what was chosen.
            let (key, more) = match &item.what {
                What::Do(number) => (format!("{n:02}-{number}"), None),
                What::More(items) => (format!("{n:02}"), Some((format!("{name}{n:02}"), items))),
            };
            let path = format!(r"{shell}\{key}");
            let mut one = Key::new(path.clone())
                .with("MUIVerb", item.label.clone())
                // Without this there is nothing for more than 15 files.
                .with("MultiSelectModel", "Player");
            if let Some(condition) = condition(&item.when) {
                one = one.with("AppliesTo", condition);
            }
            if item.line {
                one.values.push(("CommandFlags", Value::Number(LINE)));
            }
            if let Some((below, _)) = &more {
                one = one.with("ExtendedSubCommandsKey", format!(r"{root}\{below}"));
            }
            all.push(one);
            match more {
                Some((below, items)) => list(all, root, &below, class, items),
                None => {
                    all.push(Key::new(format!(r"{path}\command")).with("DelegateExecute", class))
                }
            }
        }
    }
    let class = id(owner.class);
    let mut all = vec![
        Key::new(owner.key.into()).with(WHOSE, std::process::id().to_string()),
        Key::new(format!(r"{IDS}\{class}")).with("", owner.title.clone()),
    ];
    for group in groups {
        list(&mut all, owner.key, group.name, &class, &group.items);
    }
    all
}

/// The entry for an extension, and the keys it is under, those above first.
fn entry(owner: &Owner, group: &Group, extension: &str) -> ([String; 2], Key) {
    let file = format!(r"{FILES}\.{extension}");
    let shell = format!(r"{file}\shell");
    let mut one = Key::new(format!(r"{shell}\{}", owner.key))
        .with("MUIVerb", owner.title.clone())
        .with("MultiSelectModel", "Player")
        .with(
            "ExtendedSubCommandsKey",
            format!(r"{}\{}", owner.key, group.name),
        );
    if let Some(icon) = &owner.icon {
        one = one.with("Icon", icon.clone());
    }
    ([file, shell], one)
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
            let (kind, bytes): (_, Vec<u8>) = match value {
                Value::Text(text) => (
                    REG_SZ,
                    wide(text).into_iter().flat_map(u16::to_le_bytes).collect(),
                ),
                Value::Number(number) => (REG_DWORD, number.to_le_bytes().into()),
            };
            let name = wide(name);
            done(RegSetValueExW(
                open,
                PCWSTR(name.as_ptr()),
                None,
                kind,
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
        let found = windows::Win32::System::Registry::RegOpenKeyExW(
            HKEY_CURRENT_USER,
            path,
            None,
            KEY_READ,
            &mut open,
        );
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

/// Everything, instead of what may be there from before.
pub fn put(owner: &Owner, groups: &[Group]) -> io::Result<()> {
    remove(owner.key)?;
    // A new account has none, and Windows would make it as volatile as what is put under it. It stays: anyone may be about to
    // write there.
    write(&Key::new(IDS.into()), false)?;
    for key in own(owner, groups) {
        write(&key, true)?;
    }
    for group in groups {
        for extension in &group.extensions {
            let (above, one) = entry(owner, group, extension);
            for path in above {
                write(&Key::new(path), false)?;
            }
            remove(&one.path)?;
            write(&one, true)?;
        }
    }
    Ok(())
}

/// Whether the entries are this process's. Another one of the same program may have written its own since.
fn is_ours(owner: &Owner) -> bool {
    let (path, name) = (wide(&format!(r"{CLASSES}\{}", owner.key)), wide(WHOSE));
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

pub fn take_away(owner: &Owner, groups: &[Group]) {
    if !is_ours(owner) {
        return;
    }
    for group in groups {
        for extension in &group.extensions {
            let ([file, shell], one) = entry(owner, group, extension);
            let _ = remove(&one.path);
            remove_empty(&shell);
            remove_empty(&file);
        }
    }
    let _ = remove(&format!(r"{IDS}\{}", id(owner.class)));
    let _ = remove(owner.key);
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Registry::RegOverridePredefKey;

    /// To this process the user's part of the registry is an empty key of the test's own. No other test here reads it.
    #[test]
    fn on_a_new_account_others_can_still_write_what_stays() {
        let mine = wide(&format!(
            r"Software\FinalTools.MenuTest-{}",
            std::process::id()
        ));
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
            title: "Files".into(),
            icon: None,
        };
        let groups = [Group {
            name: "Picture",
            extensions: vec!["jpg"],
            items: vec![Item::new("PNG", 7)],
        }];
        let others = [r"CLSID\other", r"SystemFileAssociations\.jpg\shell\other"];
        let put = put(&owner, &groups);
        let written = others.map(|k| write(&Key::new(k.into()), false));
        take_away(&owner, &groups);
        // What is of others is left there.
        let left = others.map(is_there);
        // SAFETY: as above. Nothing of the test's is left behind, whatever came of it.
        unsafe {
            let _ = RegOverridePredefKey(HKEY_CURRENT_USER, None);
            let _ = RegCloseKey(account);
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(mine.as_ptr()));
        }
        put.unwrap();
        for (key, written) in others.iter().zip(written) {
            written.unwrap_or_else(|e| panic!("{key}: {e}"));
        }
        assert_eq!(left, [true, true]);
    }

    fn is_there(path: &str) -> bool {
        let path = wide(&format!(r"{CLASSES}\{path}"));
        let mut open = HKEY::default();
        // SAFETY: the name ends with a zero and outlives the call.
        unsafe {
            let found = windows::Win32::System::Registry::RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(path.as_ptr()),
                None,
                KEY_READ,
                &mut open,
            );
            let _ = RegCloseKey(open);
            found.is_ok()
        }
    }

    #[test]
    fn what_is_written_is_what_was_said() {
        let owner = Owner {
            key: "Some.Files",
            class: 1,
            title: "Files".into(),
            icon: None,
        };
        let group = Group {
            name: "Picture",
            extensions: vec!["jpg"],
            items: vec![
                Item::more("Into", vec![Item::new("PNG", 7).not(&["png", "apng"])]),
                Item::new("Smaller", 300).over(1024).line(),
            ],
        };
        let all = own(&owner, std::slice::from_ref(&group));
        let paths: Vec<&str> = all.iter().map(|k| k.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "Some.Files",
                r"CLSID\{00000000-0000-0000-0000-000000000001}",
                r"Some.Files\Picture",
                r"Some.Files\Picture\shell",
                r"Some.Files\Picture\shell\00",
                r"Some.Files\Picture00",
                r"Some.Files\Picture00\shell",
                r"Some.Files\Picture00\shell\00-7",
                r"Some.Files\Picture00\shell\00-7\command",
                r"Some.Files\Picture\shell\01-300",
                r"Some.Files\Picture\shell\01-300\command",
            ]
        );
        let text = |t: &str| Value::Text(t.into());
        let not = "NOT System.FileExtension:=\".png\" AND NOT System.FileExtension:=\".apng\"";
        assert!(all[7].values.contains(&("AppliesTo", text(not))));
        let smaller = &all[9].values;
        assert!(smaller.contains(&("AppliesTo", text("System.Size:>1024"))));
        assert!(smaller.contains(&("CommandFlags", Value::Number(LINE))));
        let (_, one) = entry(&owner, &group, "jpg");
        assert_eq!(one.path, r"SystemFileAssociations\.jpg\shell\Some.Files");
        let list = ("ExtendedSubCommandsKey", text(r"Some.Files\Picture"));
        assert!(one.values.contains(&list));
    }
}
