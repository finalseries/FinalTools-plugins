//! What the panel's components cannot do: choose files in a dialog, take the files copied in Explorer, copy the results,
//! show one in its folder, and put an original in the recycle bin.

use std::path::{Path, PathBuf};

pub trait Desktop: Send + Sync {
    /// The files the person chooses; none when they think better of it.
    fn choose(&self) -> Vec<PathBuf>;
    /// A number that is another one whenever something else is on the clipboard.
    fn clipboard(&self) -> u32;
    /// The files on the clipboard. `None`: its number is not `at` any more, or another program has it.
    fn copied(&self, at: u32) -> Option<Vec<PathBuf>>;
    /// Puts files on the clipboard, as Explorer's 复制 does, unless its number is not `at` any more. The number they have
    /// there, or `None`.
    fn copy(&self, files: &[&Path], at: u32) -> Option<u32>;
    /// Opens the file's folder with the file selected.
    fn reveal(&self, file: &Path);
    /// Puts the file in the recycle bin, and says where it is now. `None`: it is not known to be there. Mostly it is where
    /// it was then.
    fn recycle(&self, file: &Path) -> Option<PathBuf>;
}

#[cfg(windows)]
pub use windows_desktop::{move_new, on_fat, Windows, READ_AND_MOVE};

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows_desktop {
    use std::ffi::OsString;
    use std::fs::File;
    use std::io;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::os::windows::io::AsRawHandle;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::{channel, Sender};
    use std::time::Duration;

    use windows::core::{implement, w, Ref, Result, HRESULT, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{GlobalFree, E_ABORT, HANDLE, HGLOBAL, HWND, POINT};
    use windows::Win32::Storage::FileSystem::{
        GetVolumeInformationByHandleW, MoveFileExW, FILE_SHARE_DELETE, FILE_SHARE_READ,
        MOVE_FILE_FLAGS,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
        OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::CF_HDROP;
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        DragQueryFileW, FileOpenDialog, FileOperation, IFileOpenDialog, IFileOperation,
        IFileOperationProgressSink, IFileOperationProgressSink_Impl, ILCreateFromPathW, ILFree,
        IShellItem, SHCreateItemFromParsingName, SHOpenFolderAndSelectItems, DROPFILES,
        FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FOF_ALLOWUNDO, FOF_NO_UI, FOS_ALLOWMULTISELECT,
        FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, HDROP, SIGDN_FILESYSPATH,
        TSF_DELETE_RECYCLE_IF_POSSIBLE,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetForegroundWindow, GetWindowRect, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_POPUP,
    };

    use crate::desktop::Desktop;

    /// What others may do to a file that is open: read it, and give it another name.
    pub const READ_AND_MOVE: u32 = FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0;

    pub struct Windows;

    impl Desktop for Windows {
        fn choose(&self) -> Vec<PathBuf> {
            on_a_thread(|| choose().unwrap_or_default()).unwrap_or_default()
        }

        fn clipboard(&self) -> u32 {
            // SAFETY: it takes nothing and has no conditions.
            unsafe { GetClipboardSequenceNumber() }
        }

        fn copied(&self, at: u32) -> Option<Vec<PathBuf>> {
            let _open = Clipboard::open(None, at)?;
            // SAFETY: the clipboard is open, and what it gives stays valid until it is closed.
            Some(unsafe {
                GetClipboardData(u32::from(CF_HDROP.0))
                    .map_or_else(|_| Vec::new(), |h| paths(HDROP(h.0)))
            })
        }

        fn copy(&self, files: &[&Path], at: u32) -> Option<u32> {
            copy(files, at)
        }

        fn reveal(&self, file: &Path) {
            let file = HSTRING::from(file);
            on_a_thread(move || {
                // SAFETY: the list is this thread's own, freed once after its use.
                unsafe {
                    let item = ILCreateFromPathW(&file);
                    if !item.is_null() {
                        let _ = SHOpenFolderAndSelectItems(item, None, 0);
                        ILFree(Some(item));
                    }
                }
            });
        }

        fn recycle(&self, file: &Path) -> Option<PathBuf> {
            on_a_thread(|| recycle(file).ok().flatten()).flatten()
        }
    }

    /// Moves a file within its folder or drive in one step, and only to where nothing is: `std`'s own `rename` writes over
    /// what is there.
    pub fn move_new(from: &Path, to: &Path) -> io::Result<()> {
        let (from, to) = (long(from)?, long(to)?);
        // SAFETY: both strings live through the call.
        unsafe { MoveFileExW(&from, &to, MOVE_FILE_FLAGS(0)) }
            // The code in a HRESULT made from one.
            .map_err(|e| io::Error::from_raw_os_error(e.code().0 & 0xFFFF))
    }

    /// The file is on a drive of the FAT family. Not when Windows does not say.
    pub fn on_fat(file: &File) -> bool {
        let mut name = [0; 32];
        let handle = HANDLE(file.as_raw_handle());
        // SAFETY: the file is open through the call, and the name is as long as its slice says.
        let told = unsafe {
            GetVolumeInformationByHandleW(handle, None, None, None, None, Some(&mut name))
        };
        told.is_ok() && is_fat(&String::from_utf16_lossy(&name))
    }

    /// Of a file system's name with the zeros after it: `FAT`, `FAT32`, `exFAT`.
    fn is_fat(name: &str) -> bool {
        let name = name.trim_end_matches('\0').to_ascii_uppercase();
        name.starts_with("FAT") || name == "EXFAT"
    }

    /// The path in the form that may be longer than 260 characters, as `std` gives it to Windows.
    fn long(path: &Path) -> io::Result<HSTRING> {
        let path = std::path::absolute(path)?;
        let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        let starts = |with: &str| wide.starts_with(&with.encode_utf16().collect::<Vec<_>>());
        let (prefix, from) = match () {
            () if starts(r"\\?\") || starts(r"\\.\") => ("", 0),
            () if starts(r"\\") => (r"\\?\UNC\", 2),
            () => (r"\\?\", 0),
        };
        let whole: Vec<u16> = prefix
            .encode_utf16()
            .chain(wide[from..].iter().copied())
            .collect();
        Ok(HSTRING::from_wide(&whole))
    }

    fn recycle(file: &Path) -> Result<Option<PathBuf>> {
        let (told, bin) = channel();
        // SAFETY: COM is there on this thread, and every string given lives through its call.
        unsafe {
            let operation: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            let flags = FOF_ALLOWUNDO | FOF_NO_UI | FOFX_EARLYFAILURE | FOFX_RECYCLEONDELETE;
            operation.SetOperationFlags(flags)?;
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(file), None)?;
            let watch: IFileOperationProgressSink = Watch(told).into();
            operation.DeleteItem(&item, &watch)?;
            operation.PerformOperations()?;
        }
        Ok(bin.try_iter().last())
    }

    /// Watches one file go to the recycle bin: stops Windows where it would delete the file instead, as it does on a
    /// network drive, and notes where the file went.
    #[implement(IFileOperationProgressSink)]
    struct Watch(Sender<PathBuf>);

    impl IFileOperationProgressSink_Impl for Watch_Impl {
        fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> Result<()> {
            if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
                return Err(E_ABORT.into());
            }
            Ok(())
        }

        fn PostDeleteItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            done: HRESULT,
            now: Ref<IShellItem>,
        ) -> Result<()> {
            if let (true, Some(now)) = (done.is_ok(), now.as_ref()) {
                // SAFETY: the name is freed once, after it was read.
                unsafe {
                    let name = now.GetDisplayName(SIGDN_FILESYSPATH)?;
                    let _ = self.0.send(OsString::from_wide(name.as_wide()).into());
                    CoTaskMemFree(Some(name.0.cast()));
                }
            }
            Ok(())
        }

        fn StartOperations(&self) -> Result<()> {
            Ok(())
        }

        fn FinishOperations(&self, _: HRESULT) -> Result<()> {
            Ok(())
        }

        fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
            Ok(())
        }

        fn PostRenameItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: Ref<IShellItem>,
        ) -> Result<()> {
            Ok(())
        }

        fn PreMoveItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: Ref<IShellItem>,
            _: &PCWSTR,
        ) -> Result<()> {
            Ok(())
        }

        fn PostMoveItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: Ref<IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: Ref<IShellItem>,
        ) -> Result<()> {
            Ok(())
        }

        fn PreCopyItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: Ref<IShellItem>,
            _: &PCWSTR,
        ) -> Result<()> {
            Ok(())
        }

        fn PostCopyItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: Ref<IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: Ref<IShellItem>,
        ) -> Result<()> {
            Ok(())
        }

        fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
            Ok(())
        }

        fn PostNewItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: &PCWSTR,
            _: &PCWSTR,
            _: u32,
            _: HRESULT,
            _: Ref<IShellItem>,
        ) -> Result<()> {
            Ok(())
        }

        fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
            Ok(())
        }

        fn ResetTimer(&self) -> Result<()> {
            Ok(())
        }

        fn PauseTimer(&self) -> Result<()> {
            Ok(())
        }

        fn ResumeTimer(&self) -> Result<()> {
            Ok(())
        }
    }

    /// Runs `work` on a thread with an apartment of its own, as the shell's objects want it.
    fn on_a_thread<T: Send>(work: impl FnOnce() -> T + Send) -> Option<T> {
        std::thread::scope(|scope| {
            let thread = scope.spawn(|| {
                // SAFETY: paired with `CoUninitialize` on the same thread, after everything made in between is gone.
                let entered = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                let out = work();
                if entered.is_ok() {
                    unsafe { CoUninitialize() };
                }
                out
            });
            thread.join().ok()
        })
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
                CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                    w!("STATIC"),
                    w!("TinyImg"),
                    WS_POPUP,
                    at.left,
                    at.top,
                    at.right - at.left,
                    at.bottom - at.top,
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

    fn choose() -> Result<Vec<PathBuf>> {
        let owner = Owner::new()?;
        let types = [COMDLG_FILTERSPEC {
            pszName: w!("图片"),
            pszSpec: w!("*.png;*.jpg;*.jpeg;*.webp"),
        }];
        // SAFETY: COM is there on this thread, and every string given lives through its call.
        unsafe {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetFileTypes(&types)?;
            dialog.SetTitle(w!("选择要压缩的图片"))?;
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

    /// The clipboard, open as long as this lives.
    struct Clipboard;

    impl Clipboard {
        /// With what it had at the number `at`, or not at all. Another program may have it open for a moment.
        fn open(owner: Option<HWND>, at: u32) -> Option<Clipboard> {
            for _ in 0..10 {
                // SAFETY: closed by `drop`.
                if unsafe { OpenClipboard(owner) }.is_ok() {
                    let open = Clipboard;
                    // Nobody else changes it from here on.
                    return (Windows.clipboard() == at).then_some(open);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            None
        }
    }

    impl Drop for Clipboard {
        fn drop(&mut self) {
            // SAFETY: opened by `open` on this thread.
            let _ = unsafe { CloseClipboard() };
        }
    }

    /// The paths in a list of dropped or copied files.
    ///
    /// # Safety
    /// `list` is one, and stays valid through the call.
    unsafe fn paths(list: HDROP) -> Vec<PathBuf> {
        let path = |i| {
            let length = DragQueryFileW(list, i, None) as usize;
            let mut wide = vec![0; length + 1];
            let length = DragQueryFileW(list, i, Some(&mut wide)) as usize;
            OsString::from_wide(&wide[..length]).into()
        };
        (0..DragQueryFileW(list, u32::MAX, None))
            .map(path)
            .collect()
    }

    /// Memory the clipboard takes over; freed here when it did not.
    struct Block(HGLOBAL);

    impl Block {
        /// The files as `CF_HDROP` has them: a header, then each path with a zero after it, and one zero more.
        fn of(files: &[&Path]) -> Option<Block> {
            let names = files
                .iter()
                .flat_map(|f| f.as_os_str().encode_wide().chain([0]));
            let names: Vec<u16> = names.chain([0]).collect();
            let head = size_of::<DROPFILES>();
            let header = DROPFILES {
                pFiles: head as u32,
                pt: POINT::default(),
                fNC: false.into(),
                fWide: true.into(),
            };
            // SAFETY: the block is as long as what is written to it, and is locked while it is written.
            unsafe {
                let block = Block(GlobalAlloc(GMEM_MOVEABLE, head + 2 * names.len()).ok()?);
                let at = GlobalLock(block.0).cast::<u8>();
                if at.is_null() {
                    return None;
                }
                at.cast::<DROPFILES>().write_unaligned(header);
                let to = at.add(head);
                to.copy_from_nonoverlapping(names.as_ptr().cast(), 2 * names.len());
                let _ = GlobalUnlock(block.0);
                Some(block)
            }
        }
    }

    impl Drop for Block {
        fn drop(&mut self) {
            // SAFETY: it is still this one's: what the clipboard took is forgotten, not dropped.
            let _ = unsafe { GlobalFree(Some(self.0)) };
        }
    }

    fn copy(files: &[&Path], at: u32) -> Option<u32> {
        let block = Block::of(files)?;
        // Without a window to own it the clipboard takes nothing after it was emptied.
        let owner = Owner::new().ok()?;
        let open = Clipboard::open(Some(owner.0), at)?;
        // SAFETY: the clipboard is open and this thread's; it takes the block over when the call succeeds.
        unsafe {
            EmptyClipboard().ok()?;
            SetClipboardData(u32::from(CF_HDROP.0), Some(HANDLE(block.0 .0))).ok()?;
        }
        std::mem::forget(block);
        // While nobody else can write there: closing it leaves the number as it is.
        let now = Windows.clipboard();
        drop(open);
        Some(now)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::tests::Folder;

        /// The one test that leaves the test's own folder: the file it made is taken out of the bin again.
        #[test]
        fn a_file_goes_to_the_recycle_bin_and_can_be_read_there() {
            let dir = Folder::new();
            let file = dir.file("tinyimg 回收 test.png", b"original");
            let bin = Windows.recycle(&file).expect("a recycle bin");
            assert!(!file.exists() && bin != file);
            assert_eq!(std::fs::read(&bin).unwrap(), b"original");
            std::fs::remove_file(&bin).unwrap();
            // Its record there, `$I…` for `$R…`.
            let name = bin.file_name().unwrap().to_string_lossy();
            let record = bin.with_file_name(name.replacen("$R", "$I", 1));
            if name.starts_with("$R") {
                let _ = std::fs::remove_file(record);
            }
            assert_eq!(
                Windows.recycle(&dir.file("a", b"").with_file_name("none")),
                None
            );
        }

        #[test]
        fn a_drive_of_the_fat_family_is_told_by_its_name() {
            for name in ["FAT\0", "FAT32\0\0", "exFAT"] {
                assert!(is_fat(name), "{name}");
            }
            for name in ["NTFS\0", "ReFS", "", "\0"] {
                assert!(!is_fat(name), "{name}");
            }
        }

        #[test]
        fn a_move_writes_over_nothing_and_takes_long_paths() {
            let dir = Folder::new();
            let (a, b) = (dir.file("a", b"a"), dir.file("b", b"b"));
            let taken = move_new(&a, &b).unwrap_err();
            assert_eq!(taken.kind(), io::ErrorKind::AlreadyExists);
            assert_eq!(std::fs::read(&b).unwrap(), b"b");
            let gone = move_new(&a.with_file_name("none"), &b).unwrap_err();
            assert_eq!(gone.kind(), io::ErrorKind::NotFound);
            let deep = a.with_file_name("d".repeat(200)).join("e".repeat(200));
            std::fs::create_dir_all(&deep).unwrap();
            move_new(&a, &deep.join("a")).unwrap();
            assert_eq!(std::fs::read(deep.join("a")).unwrap(), b"a");
        }

        /// The clipboard itself is the person's: what would go there is read back without it.
        #[test]
        fn a_list_of_files_reads_back_as_it_was_written() {
            let files = [
                Path::new(r"C:\图片\a b.min.png"),
                Path::new(r"\\server\share\c.jpg"),
            ];
            let block = Block::of(&files).unwrap();
            // SAFETY: the block is a list of files, alive until the end of the test.
            assert_eq!(unsafe { paths(HDROP(block.0 .0)) }, files);
        }
    }
}
