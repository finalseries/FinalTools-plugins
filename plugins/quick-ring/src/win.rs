//! What is asked of Windows: the pictures of programs, where they are, and to open one.

use std::ffi::OsStr;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use lang::{tr, trf};
use windows::core::BOOL;
use windows::core::{GUID, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_ACCESS_DISABLED_BY_POLICY, ERROR_BAD_EXE_FORMAT,
    ERROR_CANCELLED, ERROR_EXE_MACHINE_TYPE_MISMATCH, ERROR_FILE_NOT_FOUND, ERROR_LOCK_VIOLATION,
    ERROR_NO_ASSOCIATION, ERROR_PATH_NOT_FOUND, ERROR_SHARING_VIOLATION, ERROR_VIRUS_INFECTED,
    HWND, LPARAM, SIZE, WIN32_ERROR,
};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::Storage::EnhancedStorage::PKEY_FileDescription;
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, FOLDERID_Desktop, FOLDERID_PublicDesktop, IEnumShellItems,
    IShellItem, IShellItem2, IShellItemImageFactory, SHCreateItemFromParsingName,
    SHGetKnownFolderItem, SHGetKnownFolderPath, ShellExecuteExW, KF_FLAG_DEFAULT,
    KF_FLAG_DONT_VERIFY, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SIGDN,
    SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, EnumWindows, GetWindow, GetWindowLongPtrW, GetWindowTextLengthW,
    GetWindowThreadProcessId, IsWindowVisible, GWL_EXSTYLE, GW_OWNER, SW_SHOWNORMAL,
    WS_EX_TOOLWINDOW,
};

use crate::store::{named, Program};

/// The program is to open what comes after this, and to end.
pub const OPEN: &str = "--open";
/// How large pictures are asked for: twice as large as on the ring of a usual screen, and more.
const SIDE: u32 = 128;
/// An answer is waited for as long; a program may still come later.
const LAST: Duration = Duration::from_secs(20);

/// For what this thread asks of programs and folders, for as long as it is kept.
#[must_use]
pub struct Com {
    is_ours: bool,
    /// It ends on the thread it began on.
    _here: PhantomData<*const ()>,
}

pub fn begin() -> Com {
    // SAFETY: what begins here ends with what is returned.
    let begun = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    Com {
        is_ours: begun.is_ok(),
        _here: PhantomData,
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.is_ours {
            // SAFETY: once for what began, and all that was made since is gone.
            unsafe { CoUninitialize() };
        }
    }
}

/// A picture as Windows has it: each dot red, green, blue and what covers, the colours multiplied by that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dots {
    pub side: u32,
    pub all: Vec<u8>,
}

impl Dots {
    /// The same in a file, for FinalTools.
    pub fn png(&self) -> Vec<u8> {
        let apart = |[r, g, b, a]: &[u8; 4]| {
            let by = |c: u8| (u32::from(c) * 255 / u32::from(*a).max(1)).min(255) as u8;
            [by(*r), by(*g), by(*b), *a]
        };
        let dots: Vec<u8> = self.all.as_chunks::<4>().0.iter().flat_map(apart).collect();
        let mut file = Vec::new();
        let mut png = png::Encoder::new(&mut file, self.side, self.side);
        png.set_color(png::ColorType::Rgba);
        png.set_compression(png::Compression::Fast);
        let done = png
            .write_header()
            .and_then(|mut w| w.write_image_data(&dots));
        // It is written to memory, and has as many dots as it says.
        done.expect("nothing can fail");
        file
    }
}

/// What a file, a folder or a program looks like.
pub fn picture(path: &Path) -> Option<Dots> {
    // SAFETY: the name is there for the call, and what Windows makes is given back.
    unsafe {
        let item: IShellItemImageFactory =
            SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None).ok()?;
        let side = SIDE as i32;
        let ask = || {
            let made = item.GetImage(SIZE { cx: side, cy: side }, SIIGBF_ICONONLY);
            made.ok()
        };
        // Just after Windows began it may have none yet.
        let again = || {
            std::thread::sleep(Duration::from_millis(50));
            ask()
        };
        let made = ask().or_else(again).or_else(again)?;
        let dots = dots(made);
        let _ = DeleteObject(made.into());
        dots.map(whole)
    }
}

/// # Safety
/// `picture` is there.
unsafe fn dots(picture: HBITMAP) -> Option<Dots> {
    let mut about = BITMAP::default();
    // SAFETY: as much is written as there is room for.
    unsafe {
        let size = size_of::<BITMAP>() as i32;
        if GetObjectW(picture.into(), size, Some((&raw mut about).cast())) == 0 {
            return None;
        }
        let side = u32::try_from(about.bmWidth).ok()?;
        if about.bmHeight != about.bmWidth || !(1..=1024).contains(&side) {
            return None;
        }
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: side as i32,
                biHeight: -(side as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..BITMAPINFOHEADER::default()
            },
            ..BITMAPINFO::default()
        };
        let mut all = vec![0_u8; (side * side * 4) as usize];
        let dc = CreateCompatibleDC(None);
        let to = Some(all.as_mut_ptr().cast());
        let lines = GetDIBits(dc, picture, 0, side, to, &mut info, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        if lines as u32 != side {
            return None;
        }
        let dots = all.as_chunks_mut::<4>().0;
        // One from before there was anything transparent.
        let is_plain = dots.iter().all(|d| d[3] == 0);
        for dot in dots {
            dot.swap(0, 2);
            if is_plain {
                dot[3] = 255;
            }
        }
        Some(Dots { side, all })
    }
}

/// Without the empty edge around a picture that is a small one in the middle of nothing.
fn whole(dots: Dots) -> Dots {
    let side = dots.side as usize;
    let seen = |x: usize, y: usize| dots.all[(y * side + x) * 4 + 3] > 8;
    let is_empty = |n: usize| {
        let far = side - 1 - n;
        (0..side).all(|m| !seen(m, n) && !seen(m, far) && !seen(n, m) && !seen(far, m))
    };
    let edge = (0..side / 2).take_while(|n| is_empty(*n)).count();
    // Most have a little, so that they look as large as each other.
    if edge * 5 < side || edge == side / 2 {
        return dots;
    }
    let left = side - 2 * edge;
    let rows = dots.all.chunks_exact(side * 4).skip(edge).take(left);
    Dots {
        side: left as u32,
        all: rows
            .flat_map(|r| &r[edge * 4..][..left * 4])
            .copied()
            .collect(),
    }
}

/// The person's, and that of everybody.
pub fn desktops() -> Vec<PathBuf> {
    let one = |id: &GUID| {
        // SAFETY: what Windows writes is read to its end and given back.
        unsafe { text(SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None).ok()?) }
    };
    let all = [&FOLDERID_Desktop, &FOLDERID_PublicDesktop];
    all.into_iter().filter_map(one).map(PathBuf::from).collect()
}

/// # Safety
/// It is nobody else's, and COM's to take back.
unsafe fn text(words: PWSTR) -> Option<String> {
    // SAFETY: as above.
    unsafe {
        let text = words.to_string().ok();
        CoTaskMemFree(Some(words.0.cast()));
        text
    }
}

/// The name and the address of every program Windows lists.
pub fn programs() -> Vec<(String, String)> {
    let all = || -> windows::core::Result<Vec<(String, String)>> {
        // SAFETY: what is given is there for the calls.
        unsafe {
            let folder: IShellItem =
                SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
            let list: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
            let mut all = Vec::new();
            loop {
                let mut one = [None];
                let mut count = 0;
                list.Next(&mut one, Some(&mut count))?;
                let [Some(item)] = one else {
                    return Ok(all);
                };
                let says = |how: SIGDN| text(item.GetDisplayName(how).ok()?);
                all.extend(says(SIGDN_NORMALDISPLAY).zip(says(SIGDN_PARENTRELATIVEPARSING)));
            }
        }
    };
    let _com = begin();
    all().unwrap_or_default()
}

/// The programs that have a window, in the order of their names.
pub fn running() -> Vec<Program> {
    unsafe extern "system" fn one(window: HWND, all: LPARAM) -> BOOL {
        // SAFETY: it is what is given below, for as long as that call goes on; else only asks.
        unsafe {
            let mut is_hidden = 0_u32;
            let size = size_of_val(&is_hidden) as u32;
            let to = (&raw mut is_hidden).cast();
            let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, to, size);
            let how = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
            let is_seen = IsWindowVisible(window).as_bool()
                && is_hidden == 0
                && how & WS_EX_TOOLWINDOW.0 == 0
                && GetWindow(window, GW_OWNER).is_err()
                && GetWindowTextLengthW(window) > 0;
            let mut process = 0;
            GetWindowThreadProcessId(window, Some(&mut process));
            let all = &mut *(all.0 as *mut Vec<u32>);
            if is_seen && !all.contains(&process) {
                all.push(process);
            }
        }
        true.into()
    }
    let mut processes: Vec<u32> = Vec::new();
    // SAFETY: the list is there for the call.
    let _ = unsafe { EnumWindows(Some(one), LPARAM(&raw mut processes as isize)) };
    let mut all: Vec<Program> = Vec::new();
    for path in processes.into_iter().filter_map(path_of) {
        let Some(file) = path.file_name().map(|f| f.to_string_lossy().to_lowercase()) else {
            continue;
        };
        // All programs of the Store have the same, and the person is in FinalTools right now.
        let is_none = file == "applicationframehost.exe" || file.starts_with("finaltools");
        if is_none || all.iter().any(|p| p.file == file) {
            continue;
        }
        let name = named(&description(&path).unwrap_or_default());
        let name = match name.is_empty() {
            true => named(&path.file_stem().unwrap_or_default().to_string_lossy()),
            false => name,
        };
        all.push(Program { file, name });
    }
    all.sort_by_cached_key(|p| p.name.to_lowercase());
    all
}

fn path_of(process: u32) -> Option<PathBuf> {
    let mut path = [0; 1024];
    let mut length = path.len() as u32;
    // SAFETY: no more is written than there is room for, and what is opened is closed.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let to = PWSTR(path.as_mut_ptr());
        let said = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, to, &mut length);
        let _ = CloseHandle(process);
        said.ok()?;
    }
    Some(String::from_utf16_lossy(&path[..length as usize]).into())
}

/// What a program says it is.
fn description(path: &Path) -> Option<String> {
    // SAFETY: the name is there for the call, and what Windows writes is given back.
    unsafe {
        let item: IShellItem2 =
            SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None).ok()?;
        text(item.GetString(&PKEY_FileDescription).ok()?)
    }
}

/// The program's part with [`OPEN`]: opens it as a double click would. The code it ends with is why it could not.
pub fn open(what: &OsStr) -> ! {
    let _com = begin();
    let file = HSTRING::from(what);
    // A program finds its own files where it is.
    let folder = Path::new(what).parent().filter(|f| f.is_dir());
    let folder = folder.map(|f| HSTRING::from(f.as_os_str()));
    let mut about = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd: HWND::default(),
        lpFile: PCWSTR(file.as_ptr()),
        lpDirectory: folder
            .as_ref()
            .map_or(PCWSTR::null(), |f| PCWSTR(f.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..SHELLEXECUTEINFOW::default()
    };
    // SAFETY: all it names is there for the call.
    let done = unsafe { ShellExecuteExW(&mut about) };
    let code = done.err().map_or(0, |e| e.code().0 & 0xFFFF);
    std::process::exit(code)
}

/// Has another process of this program open it, which FinalTools does not end, nor what it opens.
pub fn start(path: &Path) -> Result<(), String> {
    let failed = |e: std::io::Error| match e.raw_os_error() {
        Some(code) => because(code),
        None => tr!("出了意外的错误", "Something unexpected went wrong").into(),
    };
    let mut command = Command::new(std::env::current_exe().map_err(failed)?);
    command.arg(OPEN).arg(path);
    // It is not to stand in the way of the plug-in's folder.
    if let Some(root) = std::env::var_os("SystemRoot") {
        command.current_dir(root);
    }
    let mut child = ft_plugin_guest::outlive(&mut command, 0)
        .spawn()
        .map_err(failed)?;
    // SAFETY: only a number. This process was used last, by the hotkey, and what it opens is to come to the front.
    let _ = unsafe { AllowSetForegroundWindow(child.id()) };
    let until = Instant::now() + LAST;
    loop {
        match child.try_wait() {
            Ok(Some(ended)) => {
                return match ended.code().unwrap_or(0) {
                    0 => Ok(()),
                    // The person said no, to Windows.
                    code if code == ERROR_CANCELLED.0 as i32 => Ok(()),
                    code => Err(because(code)),
                };
            }
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            _ => return Ok(()),
        }
    }
}

/// Windows would say it in its own language, which may be another one than FinalTools is in.
fn because(code: i32) -> String {
    let code = code.cast_unsigned();
    match WIN32_ERROR(code) {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => {
            tr!("找不到它，可能已经删除或移动", "It was moved or deleted").into()
        }
        ERROR_ACCESS_DENIED => tr!("没有权限", "You don’t have permission").into(),
        ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION => {
            tr!("它正被别的程序占用", "Another app is using it").into()
        }
        ERROR_NO_ASSOCIATION => tr!("没有能打开它的程序", "No app can open it").into(),
        ERROR_BAD_EXE_FORMAT | ERROR_EXE_MACHINE_TYPE_MISMATCH => {
            tr!("它不能在这台电脑上运行", "It can’t run on this PC").into()
        }
        ERROR_VIRUS_INFECTED => {
            tr!("Windows 安全中心拦住了它", "Windows Security blocked it").into()
        }
        ERROR_ACCESS_DISABLED_BY_POLICY => tr!(
            "这台电脑的管理员不允许",
            "Your administrator doesn’t allow it"
        )
        .into(),
        _ => trf!("Windows 错误 {code}", "Windows error {code}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_picture_loses_its_empty_edge() {
        let square = |side: usize, edge: usize| {
            let dot = |n: usize| {
                let (x, y) = (n % side, n / side);
                let inside = (edge..side - edge).contains(&x) && (edge..side - edge).contains(&y);
                if inside {
                    [9, 8, 7, 255]
                } else {
                    [0; 4]
                }
            };
            Dots {
                side: side as u32,
                all: (0..side * side).flat_map(dot).collect(),
            }
        };
        assert_eq!(whole(square(128, 40)), square(48, 0));
        assert_eq!(whole(square(128, 9)), square(128, 9));
        let nothing = square(10, 5);
        assert_eq!(whole(nothing.clone()), nothing);
        let png = square(16, 0).png();
        assert!(png.starts_with(b"\x89PNG"));
    }

    #[test]
    fn a_program_has_a_picture() {
        let _com = begin();
        let root = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        let picture_of = |path: &Path| picture(path).unwrap();
        let calls = picture_of(&root.join("explorer.exe"));
        assert!(calls.all.as_chunks::<4>().0.iter().any(|d| d[3] == 255));
        picture_of(&root);
        assert_eq!(picture(&root.join("none here.exe")), None);
        assert!(description(&root.join("explorer.exe")).is_some_and(|d| !d.is_empty()));
        for program in running() {
            assert!(!program.name.is_empty() && program.file == program.file.to_lowercase());
        }
    }

    #[test]
    fn why_something_did_not_open_is_said_in_the_language_of_finaltools() {
        let both = |code| [lang::Lang::Zh, lang::Lang::En].map(|l| lang::with(l, || because(code)));
        assert_eq!(both(5), ["没有权限", "You don’t have permission"]);
        assert_eq!(both(1816), ["Windows 错误 1816", "Windows error 1816"]);
    }
}
