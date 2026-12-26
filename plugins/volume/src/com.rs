use std::marker::PhantomData;

use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT};

/// Created before the thread's COM objects and dropped on the same thread.
pub(super) struct Com(bool, PhantomData<*const ()>);

impl Com {
    pub(super) fn enter(apartment: COINIT) -> Com {
        // SAFETY: on this thread, undone once by the drop when it succeeded.
        Com(
            unsafe { CoInitializeEx(None, apartment) }.is_ok(),
            PhantomData,
        )
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: the other half of `enter`. Every object of the thread is gone: this was made before them.
            unsafe { CoUninitialize() };
        }
    }
}
