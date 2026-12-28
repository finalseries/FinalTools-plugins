//! What is asked of Windows beside playing.

use windows::Win32::Globalization::{MultiByteToWideChar, CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};

/// Text in the letters this computer had before there was one set of them for all.
pub fn narrow(bytes: &[u8]) -> String {
    let mut wide = vec![0; bytes.len() * 2];
    let how = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
    // SAFETY: no more is written than there is room for.
    let length = unsafe { MultiByteToWideChar(CP_ACP, how, bytes, Some(&mut wide)) };
    String::from_utf16_lossy(&wide[..usize::try_from(length).unwrap_or(0)])
}

/// Lets go of the memory that is not used. The player fills a great deal of it once, when it begins and each time it goes to
/// another place, and has it for good: of a large film three times what it needs. What is needed is back at once.
/// <https://learn.microsoft.com/en-us/windows/win32/api/memoryapi/nf-memoryapi-setprocessworkingsetsize>
pub fn tidy() {
    // SAFETY: only a wish of this process, which is no other's.
    let _ = unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
}
