//! What is asked of Windows itself. This module contains the Windows calls that require `unsafe`.

#[path = "../../../shared/dpapi.rs"]
mod dpapi;
use dpapi::crypt;

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows::Win32::Globalization::{NormalizationC, NormalizeString};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_DONOTROUND, DWMWCP_ROUND, DWMWINDOWATTRIBUTE,
};
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetMonitorInfoW, GetObjectW, MonitorFromWindow, ReleaseDC,
    BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP, MONITORINFO,
    MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows::Win32::UI::Shell::{
    DefSubclassProc, FOLDERID_Downloads, FileOpenDialog, IFileOpenDialog, IShellItemImageFactory,
    RemoveWindowSubclass, SHCreateItemFromParsingName, SHGetKnownFolderPath, SetWindowSubclass,
    FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR,
    FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, KF_FLAG_DEFAULT, SIGDN_FILESYSPATH, SIIGBF_BIGGERSIZEOK,
    SIIGBF_ICONONLY, SIIGBF_THUMBNAILONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateIconFromResourceEx, GetForegroundWindow, GetWindow,
    GetWindowLongPtrW, PostMessageW, SendMessageW, SetWindowLongPtrW, SetWindowPos, ASFW_ANY,
    GWL_STYLE, GW_ENABLEDPOPUP, HWND_TOPMOST, ICON_BIG, ICON_SMALL, IDCANCEL, LR_DEFAULTCOLOR,
    SWP_FRAMECHANGED, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SWP_SHOWWINDOW, WINDOWPOS, WM_COMMAND, WM_NCDESTROY, WM_SETICON, WM_WINDOWPOSCHANGED,
    WS_CAPTION, WS_POPUP,
};

/// Encrypts for this Windows account.
pub fn seal(open: &[u8]) -> Option<Vec<u8>> {
    // SAFETY: the two pointers are to blobs that live as long as the call.
    crypt(open, |from, to| unsafe {
        let (none, flags) = (PCWSTR::null(), CRYPTPROTECT_UI_FORBIDDEN);
        CryptProtectData(from, none, None, None, None, flags, to)
    })
}

/// The reverse of [`seal`]; none when it is not from there.
pub fn unseal(sealed: &[u8]) -> Option<Vec<u8>> {
    // SAFETY: as above.
    crypt(sealed, |from, to| unsafe {
        CryptUnprotectData(from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, to)
    })
}

/// The person's folder for downloads.
pub fn downloads() -> Option<PathBuf> {
    // SAFETY: the text is freed once, after it was copied.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok()?;
        let copy = OsString::from_wide(path.as_wide());
        CoTaskMemFree(Some(path.0.cast()));
        Some(copy.into())
    }
}

/// Put each letter and its marks together as Windows' programs do. A Mac sends them apart.
pub fn compose(name: &mut String) {
    if name.is_ascii() {
        // Do not keep spare capacity while waiting for the answer or receiving the files.
        name.shrink_to_fit();
        return;
    }
    let wide: Vec<u16> = name.encode_utf16().collect();
    if i32::try_from(wide.len()).is_err() {
        return;
    }
    // Composed it is mostly shorter; a few characters are taken apart, into at most three times as much.
    let mut to = vec![0; 3 * wide.len()];
    // SAFETY: both slices live through the call, which is told their lengths.
    let length = unsafe { NormalizeString(NormalizationC, &wide, Some(&mut to)) };
    if length > 0 {
        *name = String::from_utf16_lossy(&to[..length as usize]);
    }
}

/// Lets the process with the windows, or the Explorer it opens, come to the front.
pub fn let_front() {
    // SAFETY: takes no pointer.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

/// The window the person is in, which is FinalTools' while they do something there.
pub fn foremost() -> isize {
    // SAFETY: takes nothing and has no conditions.
    unsafe { GetForegroundWindow() }.0 as isize
}

/// For a thread that asks for pictures, once.
pub fn enter() {
    // SAFETY: the thread has nothing of COM yet, and keeps it until it ends with the process.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
}

/// A picture of a file as the Explorer shows it.
pub struct Shot {
    /// Of what is in it, and not of its kind.
    pub own: bool,
    pub width: u32,
    pub height: u32,
    /// Blue, green, red and how much of it, from the top.
    pub pixels: Vec<u8>,
}

/// As large as `size` on the longer side, or a little more. On a thread after [`enter`]; it may take a while.
pub fn shot(path: &Path, size: i32) -> Option<Shot> {
    let path = HSTRING::from(path);
    // SAFETY: the path lives through the call, and each picture is this one's own and let go once.
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&path, None).ok()?;
        let of = |how| item.GetImage(SIZE { cx: size, cy: size }, how).ok();
        let own = of(SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK);
        let is_own = own.is_some();
        let picture = own.or_else(|| of(SIIGBF_ICONONLY))?;
        let read = read(picture);
        let _ = DeleteObject(picture.into());
        let (width, height, pixels) = read?;
        Some(Shot {
            own: is_own,
            width,
            height,
            pixels,
        })
    }
}

/// # Safety
/// `picture` is a bitmap that nothing else uses meanwhile.
unsafe fn read(picture: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    let mut about = BITMAP::default();
    let size = size_of::<BITMAP>() as i32;
    if GetObjectW(picture.into(), size, Some((&raw mut about).cast())) == 0 {
        return None;
    }
    let (width, height) = (about.bmWidth, about.bmHeight.abs());
    if !(1..=4096).contains(&width) || !(1..=4096).contains(&height) {
        return None;
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // From the top.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0u8; 4 * width as usize * height as usize];
    let screen = GetDC(None);
    let to = Some(pixels.as_mut_ptr().cast());
    let lines = GetDIBits(
        screen,
        picture,
        0,
        height as u32,
        to,
        &mut info,
        DIB_RGB_COLORS,
    );
    ReleaseDC(None, screen);
    if lines != height {
        return None;
    }
    // One without transparency says that all of it is.
    let clear = pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 0);
    for pixel in pixels.as_chunks_mut::<4>().0 {
        match pixel[3] {
            _ if clear => pixel[3] = 255,
            0 | 255 => {}
            // The colours are given as much of as is seen; the window wants them whole.
            some => {
                for color in &mut pixel[..3] {
                    *color = (u32::from(*color) * 255 / u32::from(some)).min(255) as u8;
                }
            }
        }
    }
    Some((width as u32, height as u32, pixels))
}

/// Tells whether the window is to be seen, each time that changes: FinalTools shows and hides the one in its panel. `told` is
/// called in the middle of Windows' own work on the window.
pub fn watch(window: isize, told: Box<dyn Fn(bool)>) {
    let window = HWND(window as _);
    let told = Box::into_raw(Box::new(told));
    // SAFETY: the window is this thread's and lives. `told` is given back when it goes, or here when it was not taken.
    unsafe {
        if !SetWindowSubclass(window, Some(watched), WATCH, told as usize).as_bool() {
            drop(Box::from_raw(told));
        }
    }
}

/// Another than `own_window::hosted` has.
const WATCH: usize = 2;

unsafe extern "system" fn watched(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    told: usize,
) -> LRESULT {
    let told = told as *mut Box<dyn Fn(bool)>;
    // SAFETY: `told` lives until the window's last message, and the messages have what Windows says they have.
    unsafe {
        match message {
            WM_WINDOWPOSCHANGED => {
                let how = (*(l.0 as *const WINDOWPOS)).flags;
                if how.contains(SWP_SHOWWINDOW) || how.contains(SWP_HIDEWINDOW) {
                    (*told)(how.contains(SWP_SHOWWINDOW));
                }
            }
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(window, Some(watched), WATCH);
                (*told)(false);
                drop(Box::from_raw(told));
            }
            _ => {}
        }
        DefSubclassProc(window, message, w, l)
    }
}

/// Between two words to the window for files that it is to go.
const AGAIN: Duration = Duration::from_millis(30);

/// A choice of files, which can be called off from another thread at any time.
#[derive(Default)]
pub struct Choice {
    off: AtomicBool,
    /// Held while its window is told to go, which is not to reach the one of the next choice.
    done: Mutex<bool>,
}

impl Choice {
    fn done(&self) -> MutexGuard<'_, bool> {
        self.done.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Asks for files, or for folders, in the system's own window, over the one that asks: GPUI has it only over an active one,
/// which the one in the panel never is, and it would be behind the panel. On a thread of its own; none when nothing was
/// chosen.
pub fn choose(owner: isize, folders: bool, many: bool, choice: &Choice) -> Option<Vec<PathBuf>> {
    enter();
    let chosen = chosen(owner, folders, many, choice);
    // SAFETY: the reverse of `enter`; nothing that was made there is left.
    unsafe { CoUninitialize() };
    *choice.done() = true;
    chosen.filter(|_| !choice.off.load(Ordering::Acquire))
}

fn chosen(owner: isize, folders: bool, many: bool, choice: &Choice) -> Option<Vec<PathBuf>> {
    let mut how = FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR;
    if folders {
        how |= FOS_PICKFOLDERS;
    } else {
        how |= FOS_FILEMUSTEXIST;
    }
    if many {
        how |= FOS_ALLOWMULTISELECT;
    }
    // SAFETY: the thread has COM, all that is made here goes here, and each text is freed once, after it was copied.
    unsafe {
        let ask: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        ask.SetOptions(ask.GetOptions().ok()? | how).ok()?;
        if choice.off.load(Ordering::Acquire) {
            return None;
        }
        ask.Show(Some(HWND(owner as _))).ok()?;
        let chosen = ask.GetResults().ok()?;
        let path = |at| {
            let path = chosen.GetItemAt(at)?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let copy = OsString::from_wide(path.as_wide());
            CoTaskMemFree(Some(path.0.cast()));
            windows::core::Result::Ok(PathBuf::from(copy))
        };
        (0..chosen.GetCount().ok()?)
            .map(path)
            .collect::<Result<_, _>>()
            .ok()
    }
}

/// Takes the window of [`choose`] away again. It may be only on its way, and hears nothing until it is there: it is told
/// until it is gone, on another thread.
pub fn choose_no_more(owner: isize, choice: Arc<Choice>) {
    choice.off.store(true, Ordering::Release);
    std::thread::spawn(move || loop {
        let done = choice.done();
        if *done {
            return;
        }
        cancel(owner);
        drop(done);
        std::thread::sleep(AGAIN);
    });
}

fn cancel(owner: isize) {
    let owner = HWND(owner as _);
    // SAFETY: no pointers; a window that is gone meanwhile hears nothing.
    unsafe {
        if let Ok(over) = GetWindow(owner, GW_ENABLEDPOPUP) {
            if over != owner {
                let cancel = WPARAM(IDCANCEL.0 as usize);
                let _ = PostMessageW(Some(over), WM_COMMAND, cancel, LPARAM(0));
            }
        }
    }
}

/// The frame Windows draws: its colours, its corners and the picture in the taskbar.
pub fn dress(window: isize, dark: bool, round: bool) {
    let window = HWND(window as _);
    let set = |what: DWMWINDOWATTRIBUTE, value: i32| {
        let size = size_of::<i32>() as u32;
        // SAFETY: the window is this thread's, and the number outlives the call.
        let _ = unsafe { DwmSetWindowAttribute(window, what, (&raw const value).cast(), size) };
    };
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, i32::from(dark));
    let corner = if round {
        DWMWCP_ROUND
    } else {
        DWMWCP_DONOTROUND
    };
    set(DWMWA_WINDOW_CORNER_PREFERENCE, corner.0);
    if !round {
        // GPUI makes it without a style, which gives it a caption's frame: a line above the cards and a shadow around them.
        // SAFETY: the window is this thread's.
        unsafe {
            let style = GetWindowLongPtrW(window, GWL_STYLE) as u32;
            let style = style & !WS_CAPTION.0 | WS_POPUP.0;
            SetWindowLongPtrW(window, GWL_STYLE, style as isize);
            let same = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
            let _ = SetWindowPos(window, None, 0, 0, 0, 0, same | SWP_FRAMECHANGED);
        }
        return;
    }
    // Made once, for every window there will be; it ends with the process.
    static ICON: std::sync::OnceLock<Option<isize>> = std::sync::OnceLock::new();
    let icon = ICON.get_or_init(|| {
        let png = include_bytes!("../icon.png");
        // SAFETY: the picture outlives the call that reads it.
        let icon =
            unsafe { CreateIconFromResourceEx(png, true, 0x0003_0000, 0, 0, LR_DEFAULTCOLOR) };
        icon.ok().map(|icon| icon.0 as isize)
    });
    if let Some(icon) = *icon {
        for which in [ICON_BIG, ICON_SMALL] {
            let which = Some(WPARAM(which as usize));
            // SAFETY: the window is this thread's, and the icon stays.
            unsafe { SendMessageW(window, WM_SETICON, which, Some(LPARAM(icon))) };
        }
    }
}

/// Ends this process, its windows with it. Not in the usual way: there the libraries that draw say goodbye to each other, and
/// now and then wait for each other for ever, with the windows still on the screen. There is nothing to be kept.
pub fn end() -> ! {
    // SAFETY: it takes no pointers, and nothing comes after it.
    let _ = unsafe { TerminateProcess(GetCurrentProcess(), 0) };
    std::process::abort()
}

/// Puts a window at the lower right corner of the first screen, over all others, and leaves the keyboard where it is. The
/// size is in the screen's own points; it is no higher than there is room.
pub fn corner(window: isize, width: i32, height: i32) {
    let window = HWND(window as _);
    // SAFETY: the window is this thread's, and `about` says how long it is.
    unsafe {
        let mut about = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let screen = MonitorFromWindow(window, MONITOR_DEFAULTTOPRIMARY);
        if !GetMonitorInfoW(screen, &mut about).as_bool() {
            return;
        }
        let RECT {
            top, right, bottom, ..
        } = about.rcWork;
        let height = height.min(bottom - top);
        let (x, y) = (right - width, bottom - height);
        let _ = SetWindowPos(
            window,
            Some(HWND_TOPMOST),
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_sealed_opens_again() {
        let sealed = seal(b"token").unwrap();
        assert!(!sealed.windows(5).any(|w| w == b"token"));
        assert_eq!(unseal(&sealed).unwrap(), b"token");
        assert_eq!(unseal(b"something else"), None);
    }

    #[test]
    fn a_macs_name_is_composed() {
        let composed = |text: &str| {
            let mut name = text.to_owned();
            compose(&mut name);
            name
        };
        assert_eq!(composed("dir/a.txt"), "dir/a.txt");
        assert_eq!(composed("e\u{301}.txt"), "é.txt");
        assert_eq!(composed("\u{1112}\u{1161}\u{11ab}"), "한");
        assert_eq!(composed("照片 1.jpg"), "照片 1.jpg");
        assert_eq!(composed(""), "");
    }

    #[test]
    fn a_choice_that_was_called_off_is_not_asked_for() {
        let choice = Arc::new(Choice::default());
        choose_no_more(0, choice.clone());
        assert_eq!(choose(0, false, true, &choice), None);
        assert!(*choice.done());
    }

    /// The window for files is closed however early or late that is asked for.
    #[test]
    #[ignore = "opens the system's window for files"]
    fn a_choice_is_called_off_at_any_time() {
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DispatchMessageW, PeekMessageW, MSG, PM_REMOVE, WINDOW_EX_STYLE,
            WS_VISIBLE,
        };
        // SAFETY: a plain window of this thread's, whose messages are taken here.
        let owner = unsafe {
            let (kind, look) = (windows::core::w!("STATIC"), WS_POPUP | WS_VISIBLE);
            let style = WINDOW_EX_STYLE::default();
            CreateWindowExW(
                style, kind, None, look, 0, 0, 200, 200, None, None, None, None,
            )
        };
        let owner = owner.unwrap().0 as isize;
        for wait in [0, 1, 5, 20, 60, 150, 400, 1500] {
            let choice = Arc::new(Choice::default());
            let own = choice.clone();
            let asks = std::thread::spawn(move || choose(owner, false, true, &own));
            let began = std::time::Instant::now();
            let mut told = false;
            while !asks.is_finished() {
                assert!(began.elapsed() < Duration::from_secs(20), "after {wait}");
                if !told && began.elapsed() >= Duration::from_millis(wait) {
                    told = true;
                    choose_no_more(owner, choice.clone());
                }
                let mut message = MSG::default();
                // SAFETY: `message` outlives both calls.
                unsafe {
                    while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&message);
                    }
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(told, "it was not there for {wait}");
            assert_eq!(asks.join().unwrap(), None);
        }
    }

    #[test]
    fn there_is_a_folder_for_downloads() {
        assert!(downloads().unwrap().is_absolute());
    }

    #[test]
    fn a_file_has_a_picture_and_none_has_none() {
        enter();
        let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("icon.png");
        let shot = shot(&icon, 64).unwrap();
        let many = 4 * (shot.width * shot.height) as usize;
        assert_eq!(shot.pixels.len(), many);
        assert!(shot.pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 0));
        assert!(super::shot(&icon.join("none"), 64).is_none());
    }
}
