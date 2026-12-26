//! Check Windows independently when the plug-in cannot list devices. An empty list is a success.

use crate::com::Com;
use windows::Win32::Media::Audio::{
    eRender, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL, COINIT_MULTITHREADED};

pub fn available() -> bool {
    let _com = Com::enter(COINIT_MULTITHREADED);
    // SAFETY: COM remains initialized on this thread until the enumerator and collection are gone.
    unsafe {
        CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .and_then(|all| all.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE))
            .and_then(|devices| devices.GetCount())
            .is_ok()
    }
}
