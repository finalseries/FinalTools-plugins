//! What is asked of Windows beside playing.

use windows::Win32::Foundation::ERROR_NOT_FOUND;
use windows::Win32::Globalization::{MultiByteToWideChar, CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
use windows::Win32::Media::Audio::{eMultimedia, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
};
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

/// Whether nothing is there to be heard on. Only what is known not to be there is not: <https://learn.microsoft.com/en-us/windows/win32/api/mmdeviceapi/nf-mmdeviceapi-immdeviceenumerator-getdefaultaudioendpoint>
pub fn is_mute() -> bool {
    // SAFETY: only calls to Windows. Without COM on this thread it is not known.
    let there = unsafe {
        CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .and_then(|all| all.GetDefaultAudioEndpoint(eRender, eMultimedia))
    };
    there.is_err_and(|error| error.code() == ERROR_NOT_FOUND.to_hresult())
}

/// Keeps the screen on though nobody does anything, as long as it is told to. Windows forgets of it with the thread that said
/// it, however that ends: <https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-setthreadexecutionstate>
#[derive(Default)]
pub struct Light(bool);

impl Light {
    /// On the same thread each time.
    pub fn keep(&mut self, on: bool) {
        if std::mem::replace(&mut self.0, on) == on {
            return;
        }
        let both = ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED;
        let how = if on { both } else { Default::default() };
        // SAFETY: only a wish of this thread.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | how) };
    }
}

impl Drop for Light {
    fn drop(&mut self) {
        self.keep(false);
    }
}
