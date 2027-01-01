//! What not every Windows has: those for servers and the N ones come without some libraries. A program that names one of
//! them does not start there at all, so they are only looked for when they are needed.
#![allow(unsafe_code)]
use windows::core::{PCSTR, PCWSTR};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};

/// The function of that name, from Windows' own folder alone. The library stays.
///
/// # Safety
/// `F` is the type of a function, and that of this one.
pub unsafe fn function<F: Copy>(library: PCWSTR, name: PCSTR) -> Option<F> {
    const { assert!(size_of::<F>() == size_of::<usize>()) };
    // SAFETY: both names end with a zero. What the function is, the caller vouches for.
    unsafe {
        let library = LoadLibraryExW(library, None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let of = GetProcAddress(library, name)?;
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
            assert!(function::<Of>(w!("no-such-library.dll"), s!("Any")).is_none());
        }
    }
}
