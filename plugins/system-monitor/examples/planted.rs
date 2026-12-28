//! A library that writes `<its own path>.mark` when it is loaded, and does nothing else.
#![cfg(windows)]

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleFileNameW(module: *const u8, out: *mut u16, len: u32) -> u32;
}

#[no_mangle]
extern "system" fn DllMain(module: *const u8, reason: u32, _: *const u8) -> i32 {
    if reason == 1 {
        let mut path = [0; 1024];
        // SAFETY: the buffer is as long as said.
        let len = unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), 1024) };
        let path = String::from_utf16_lossy(&path[..len as usize]);
        let _ = std::fs::write(format!("{path}.mark"), "");
    }
    1
}
