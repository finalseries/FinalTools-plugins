//! What not every Windows has: those for servers and the N ones come without some libraries. A program that names one of
//! them does not start there at all, so they are only looked for when they are needed.
#![allow(unsafe_code)]
use std::collections::BTreeMap;
use std::sync::Mutex;

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};

/// Each that was asked for, once: it is loaded one time, and stays.
static LOADED: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());

/// None when this Windows does not have it.
fn library(name: PCWSTR) -> Option<HMODULE> {
    // SAFETY: the name ends with a zero, as the caller of `function` vouches for.
    unsafe {
        let mut loaded = LOADED.lock().unwrap_or_else(|e| e.into_inner());
        let key = name.to_string().ok()?;
        if let Some(of) = loaded.get(&key) {
            return Some(HMODULE(*of as *mut _));
        }
        let of = LoadLibraryExW(name, None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        loaded.insert(key, of.0 as usize);
        Some(of)
    }
}

/// The function of that name, from Windows' own folder alone. The library stays.
///
/// # Safety
/// `F` is the type of a function, and that of this one. Both names end with a zero.
pub unsafe fn function<F: Copy>(of: PCWSTR, name: PCSTR) -> Option<F> {
    const { assert!(size_of::<F>() == size_of::<usize>()) };
    // SAFETY: both names end with a zero. What the function is, the caller vouches for.
    unsafe {
        let of = GetProcAddress(library(of)?, name)?;
        Some(std::mem::transmute_copy(&of))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::{s, w};

    #[test]
    fn what_is_not_there_is_none() {
        type Of = unsafe extern "system" fn() -> u32;
        // SAFETY: one is there and is that, and the others are not called.
        unsafe {
            let id = function::<Of>(w!("kernel32.dll"), s!("GetCurrentProcessId"));
            assert_eq!(id.map(|id| id()), Some(std::process::id()));
            assert!(function::<Of>(w!("kernel32.dll"), s!("NoSuchThing")).is_none());
            // It is not loaded again each time.
            assert!(library(w!("kernel32.dll")) == library(w!("kernel32.dll")));
            assert!(LOADED.lock().unwrap().contains_key("kernel32.dll"));
            assert!(function::<Of>(w!("no-such-library.dll"), s!("Any")).is_none());
        }
    }
}
