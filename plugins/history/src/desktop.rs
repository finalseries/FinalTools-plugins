//! What the panel asks of Windows: the clipboard, the local time, a browser started, and a program's picture.

use std::ffi::OsString;
use std::mem::size_of;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ft_plugin_guest::outlive;
use windows::Win32::Foundation::{GlobalFree, FILETIME, HANDLE, HGLOBAL, SYSTEMTIME};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
    IWICImagingFactory, WICBitmapEncoderNoCache, WICConvertBitmapSource,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::Shell::{
    AssocQueryStringW, SHCreateMemStream, ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyIcon, DestroyWindow, PrivateExtractIconsW, HICON, HWND_MESSAGE,
    WINDOW_EX_STYLE, WINDOW_STYLE,
};
use windows_core::{w, Result, HSTRING, PWSTR};

use crate::panel::{Desktop, Local};

pub struct Windows;

impl Desktop for Windows {
    fn open(&self, url: &str) -> bool {
        command(default_browser(protocol(url)), url)
            .is_some_and(|mut c| outlive(&mut c, 0).spawn().is_ok())
    }

    fn copy(&self, text: &str) -> bool {
        copy(text).is_ok()
    }

    fn now(&self) -> i64 {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        now.map_or(0, |n| n.as_secs() as i64)
    }

    fn local(&self, time: i64) -> Local {
        local(time).unwrap_or_default()
    }
}

/// A person may have chosen another browser for each of the two. A file is a page of the usual one.
fn protocol(url: &str) -> &'static str {
    if url.starts_with("http:") {
        "http"
    } else {
        "https"
    }
}

/// The program Windows opens the pages of a protocol with, as the person chose it.
fn default_browser(protocol: &str) -> Option<PathBuf> {
    let mut path = [0; 1024];
    let mut length = path.len() as u32;
    // SAFETY: the texts and the place for the path, which is as long as said, live through the call.
    unsafe {
        AssocQueryStringW(
            ASSOCF_IS_PROTOCOL,
            ASSOCSTR_EXECUTABLE,
            &HSTRING::from(protocol),
            w!("open"),
            Some(PWSTR(path.as_mut_ptr())),
            &mut length,
        )
    }
    .ok()
    .ok()?;
    let end = path.iter().position(|c| *c == 0)?;
    let path = PathBuf::from(OsString::from_wide(&path[..end]));
    path.is_file().then_some(path)
}

/// Starts the default browser itself, or when Windows names no program for it, asks Windows to open the page. Never a file
/// that way: Windows would open it with whatever program it is for, or run it.
fn command(browser: Option<PathBuf>, url: &str) -> Option<Command> {
    if let Some(browser) = browser {
        let mut command = Command::new(browser);
        command.arg(url);
        return Some(command);
    }
    if url.starts_with("file:") {
        return None;
    }
    let windows = std::env::var_os("SystemRoot")?;
    let mut command = Command::new(Path::new(&windows).join(r"System32\rundll32.exe"));
    command.args(["url.dll,FileProtocolHandler", url]);
    Some(command)
}

fn local(time: i64) -> Result<Local> {
    // Windows counts tenths of a millionth of a second since 1601.
    let time = (time.saturating_add(11_644_473_600)).saturating_mul(10_000_000);
    let file = FILETIME {
        dwLowDateTime: time as u32,
        dwHighDateTime: (time >> 32) as u32,
    };
    let (mut utc, mut at) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: every place lives through the calls.
    unsafe {
        FileTimeToSystemTime(&file, &mut utc)?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut at)?;
    }
    Ok(Local {
        year: at.wYear,
        month: at.wMonth,
        day: at.wDay,
        hour: at.wHour,
        minute: at.wMinute,
    })
}

const CF_UNICODETEXT: u32 = 13;

fn copy(text: &str) -> Result<()> {
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: the memory is as long as what is written to it, and locked while it is written. The clipboard takes it over
    // when `SetClipboardData` succeeds; otherwise it is freed here. The window, without which the clipboard takes nothing
    // after it was emptied, and the clipboard are let go once, on this thread.
    unsafe {
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            None,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )?;
        let mut opened = OpenClipboard(Some(window));
        for _ in 0..10 {
            if opened.is_ok() {
                break;
            }
            // Another program has it, for a moment.
            std::thread::sleep(Duration::from_millis(20));
            opened = OpenClipboard(Some(window));
        }
        let put = |memory: HGLOBAL| {
            let to = GlobalLock(memory).cast::<u16>();
            if to.is_null() {
                return Err(windows_core::Error::from_thread());
            }
            to.copy_from_nonoverlapping(text.as_ptr(), text.len());
            let _ = GlobalUnlock(memory);
            EmptyClipboard()?;
            SetClipboardData(CF_UNICODETEXT, Some(HANDLE(memory.0))).map(|_| ())
        };
        let done = opened.and_then(|()| {
            let done =
                GlobalAlloc(GMEM_MOVEABLE, text.len() * size_of::<u16>()).and_then(|memory| {
                    put(memory).inspect_err(|_| {
                        let _ = GlobalFree(Some(memory));
                    })
                });
            let _ = CloseClipboard();
            done
        });
        let _ = DestroyWindow(window);
        done
    }
}

/// Pixels a side: FinalTools shows 24 units, which are 48 pixels on a screen at 200%.
const SIDE: i32 = 48;

/// Makes the picture of each program and hands it to `take`, until that says no more.
pub fn pictures<T>(programs: Vec<(T, PathBuf)>, mut take: impl FnMut(T, &[u8]) -> bool) {
    struct Com(bool);
    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: the other half of what made this. Every object of the thread is gone by now.
                unsafe { CoUninitialize() };
            }
        }
    }
    if programs.is_empty() {
        return;
    }
    // SAFETY: undone once, by the drop, when it succeeded.
    let _com = Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok());
    // SAFETY: COM is entered on this thread until after the factory is let go.
    let factory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) };
    let Ok(factory) = factory else { return };
    for (id, exe) in programs {
        if picture(&factory, &exe).is_ok_and(|png| !take(id, &png)) {
            return;
        }
    }
}

/// The icon in a program's own file, as a PNG file. The shell is not asked for it, as File Explorer would: its part for that
/// (`Windows.FileExplorer.Common.dll`) now and then ends the whole process when threads that used it come and go quickly, as
/// they do when the panel is closed and opened again.
fn picture(factory: &IWICImagingFactory, exe: &Path) -> Result<Vec<u8>> {
    let mut path = [0; 260];
    let name = exe.as_os_str().encode_wide();
    // The last one stays the zero at the end.
    if name.clone().count() >= path.len() {
        return Err(windows_core::Error::empty());
    }
    for (to, from) in path.iter_mut().zip(name) {
        *to = from;
    }
    // SAFETY: calls on live objects of this thread. The icon is destroyed here, once, after it was copied; the buffer is as
    // long as said and lives through the call.
    unsafe {
        let mut icon = [HICON::default()];
        PrivateExtractIconsW(&path, 0, SIDE, SIDE, Some(&mut icon), None, 0);
        if icon[0].is_invalid() {
            return Err(windows_core::Error::empty());
        }
        let copied = factory.CreateBitmapFromHICON(icon[0]);
        let _ = DestroyIcon(icon[0]);
        let bitmap = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &copied?)?;
        let stream = SHCreateMemStream(None).ok_or_else(windows_core::Error::from_thread)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(windows_core::Error::empty)?;
        frame.Initialize(None)?;
        frame.WriteSource(&bitmap, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;
        let mut stat = STATSTG::default();
        stream.Stat(&mut stat, STATFLAG_NONAME)?;
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut png = vec![0u8; stat.cbSize as usize];
        let mut read = 0;
        let length = png.len() as u32;
        stream
            .Read(png.as_mut_ptr().cast(), length, Some(&mut read))
            .ok()?;
        png.truncate(read as usize);
        Ok(png)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(command: &Command) -> Vec<String> {
        let args = command.get_args().map(|a| a.to_string_lossy().into_owned());
        let program = command.get_program().to_string_lossy().into_owned();
        [program].into_iter().chain(args).collect()
    }

    #[test]
    fn a_page_is_opened_in_the_default_browser_or_with_what_windows_has() {
        let browser = Some(r"C:\a b\browser.exe".into());
        let said = line(&command(browser, "https://a/?b&c").unwrap());
        assert_eq!(said, [r"C:\a b\browser.exe", "https://a/?b&c"]);
        let said = line(&command(None, "https://a/").unwrap());
        assert!(said[0].ends_with(r"\System32\rundll32.exe"), "{said:?}");
        assert_eq!(said[1..], ["url.dll,FileProtocolHandler", "https://a/"]);
        assert!(command(None, "file:///C:/a.exe").is_none());
        // Whichever this computer has.
        for of in ["http", "https"] {
            println!("the default browser for {of}: {:?}", default_browser(of));
        }
        assert!(default_browser("no-such-protocol").is_none());
        let of = ["http://a/", "https://a/", "file:///C:/a.html"].map(protocol);
        assert_eq!(of, ["http", "https", "https"]);
    }

    #[test]
    fn local_time_is_windows_own() {
        // Every time zone is a whole number of quarters of an hour away, and less than a day.
        let at = local(1_700_000_000).unwrap();
        assert_eq!((at.year, at.month), (2023, 11));
        assert_eq!(at.minute % 15, 13);
        assert!((14..=15).contains(&at.day));
        assert!(local(i64::MAX).is_err());
    }

    #[test]
    fn a_program_has_a_picture() {
        let exe = Path::new(&std::env::var_os("SystemRoot").unwrap()).join("explorer.exe");
        let mut made = Vec::new();
        pictures(vec![(1, "C:\\none.exe".into()), (2, exe)], |id, png| {
            made.push((id, png.starts_with(b"\x89PNG")));
            true
        });
        assert_eq!(made, [(2, true)]);
    }
}
