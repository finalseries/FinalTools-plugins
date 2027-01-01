//! What the panel's components cannot do: choose files in a dialog, and put the link on the clipboard.

use std::path::PathBuf;

pub trait Desktop: Send + Sync {
    /// The files the person chooses; none when they think better of it.
    fn choose(&self) -> Vec<PathBuf>;
    /// Whether the text is on the clipboard now.
    fn copy(&self, text: &str) -> bool;
}

pub struct Windows;

impl Desktop for Windows {
    fn choose(&self) -> Vec<PathBuf> {
        windows_desktop::choose()
    }

    fn copy(&self, text: &str) -> bool {
        clipboard_text::copy(text).is_ok()
    }
}

#[allow(unsafe_code)]
#[path = "../../../shared/clipboard_text.rs"]
mod clipboard_text;

#[allow(unsafe_code)]
mod windows_desktop {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;

    use lang::tr;
    use windows::core::{w, Result, HSTRING};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST,
        FOS_FORCEFILESYSTEM, SIGDN_FILESYSPATH,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetForegroundWindow, GetWindowRect, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_POPUP,
    };

    /// On a thread that is its own from now on: the shell's objects want an apartment.
    pub fn choose() -> Vec<PathBuf> {
        let thread = std::thread::spawn(|| {
            // SAFETY: paired with `CoUninitialize` on the same thread, after everything made in between is gone.
            let entered = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            let chosen = dialog().unwrap_or_default();
            if entered.is_ok() {
                unsafe { CoUninitialize() };
            }
            chosen
        });
        thread.join().unwrap_or_default()
    }

    /// An unseen window for the dialog to belong to. It is topmost, as the panel is, so that the dialog is not behind the
    /// panel; and it is this process's own, so that no window of FinalTools is left disabled when the plug-in ends.
    struct Owner(HWND);

    impl Owner {
        fn new() -> Result<Owner> {
            // SAFETY: plain calls; the class is the system's.
            unsafe {
                let mut at = Default::default();
                // The dialog opens on the panel's screen.
                let _ = GetWindowRect(GetForegroundWindow(), &mut at);
                let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
                let title = HSTRING::from(tr!("发链接", "Send Link"));
                let (wide, high) = (at.right - at.left, at.bottom - at.top);
                CreateWindowExW(
                    style,
                    w!("STATIC"),
                    &title,
                    WS_POPUP,
                    at.left,
                    at.top,
                    wide,
                    high,
                    None,
                    None,
                    None,
                    None,
                )
                .map(Owner)
            }
        }
    }

    impl Drop for Owner {
        fn drop(&mut self) {
            // SAFETY: made on this thread by `new`.
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }

    fn dialog() -> Result<Vec<PathBuf>> {
        let owner = Owner::new()?;
        // SAFETY: COM is there on this thread, and every string given lives through its call.
        unsafe {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let title = HSTRING::from(tr!("选择要发的文件", "Choose Files to Send"));
            dialog.SetTitle(&title)?;
            let options = FOS_ALLOWMULTISELECT | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST;
            dialog.SetOptions(dialog.GetOptions()? | options)?;
            dialog.Show(Some(owner.0))?;
            let chosen = dialog.GetResults()?;
            let mut out = Vec::new();
            for i in 0..chosen.GetCount()? {
                let name = chosen.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                out.push(OsString::from_wide(name.as_wide()).into());
                CoTaskMemFree(Some(name.0.cast()));
            }
            Ok(out)
        }
    }
}
