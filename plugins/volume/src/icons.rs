//! The pictures of programs and devices, as Windows has them, made into PNG files for FinalTools.
//!
//! On a thread of its own for as long as the panel is open: the shell may take its time over a file, and no volume waits
//! for it. What was made before is kept ([`crate::kept`]) and not made again until its program changed. Only files of this
//! computer are asked for ([`crate::core_audio`]).

use std::sync::mpsc::Receiver;
use std::time::UNIX_EPOCH;

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{DeleteObject, HPALETTE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA, IWICBitmap,
    IWICImagingFactory, WICBitmapEncoderNoCache, WICBitmapUsePremultipliedAlpha,
    WICConvertBitmapSource,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SHCreateMemStream, SHDefExtractIconW,
    SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};
use windows_core::{Result, HSTRING};

use crate::kept::{Kept, Stamp};
use crate::mixer::Icon;

/// Pixels a side. FinalTools shows 24 units, which are 48 pixels on a screen at 200%. Of a program that has no larger one
/// Windows gives a small icon in the middle of nothing when more is asked for.
const SIDE: i32 = 48;

/// Makes each picture that is `asked` for and hands it to `take`, until that says no more or nobody asks any more. One that
/// is `kept` was shown already, and is handed over only when it has become another.
pub fn work(
    asked: &Receiver<(u32, Icon)>,
    mut kept: Kept,
    mut take: impl FnMut(u32, &[u8]) -> bool,
) {
    let mut maker = None;
    let mut waiting: Vec<(u32, Icon)> = Vec::new();
    loop {
        waiting.extend(asked.try_iter());
        if waiting.is_empty() {
            kept.write();
            let Ok(next) = asked.recv() else { return };
            waiting.push(next);
            continue;
        }
        // The shell takes a tenth of a second for its first picture: those that need it keep no other waiting.
        let quick = waiting.iter().position(|(_, icon)| !needs_shell(icon));
        let (id, icon) = waiting.remove(quick.unwrap_or(0));
        let stamp = stamp(&icon);
        if kept.is_current(&icon, stamp) {
            continue;
        }
        if maker.is_none() {
            maker = Maker::new();
        }
        let Some(Maker { factory, .. }) = &maker else {
            return;
        };
        // One of its own, or what Windows shows for a program without any.
        let own = png(factory, &icon);
        let is_own = own.is_ok();
        let Ok(png) = own.or_else(|_| png(factory, &Icon::none())) else {
            continue;
        };
        if kept.put(icon, stamp, is_own, &png) && !take(id, &png) {
            return kept.write();
        }
    }
}

/// An app of the store: its picture is in no program's file.
fn needs_shell(icon: &Icon) -> bool {
    matches!(icon, Icon::Shell(name) if name.starts_with("shell:"))
}

/// Of the file the picture is in. None for an app of the store, and when the file is not there.
fn stamp(icon: &Icon) -> Option<Stamp> {
    let file = match icon {
        Icon::Shell(_) if needs_shell(icon) => return None,
        Icon::Shell(file) => file.clone(),
        Icon::In(place) => expanded(apart(place).0),
    };
    let about = std::fs::metadata(file).ok()?;
    let changed = about.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((changed.as_nanos() as u64, about.len()))
}

struct Maker {
    // Let go before COM is.
    factory: IWICImagingFactory,
    _com: Com,
}

impl Maker {
    fn new() -> Option<Maker> {
        let _com = Com::enter();
        // SAFETY: COM is entered on this thread until after the factory is let go.
        let factory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) };
        let factory = factory.ok()?;
        Some(Maker { factory, _com })
    }
}

struct Com(bool);

impl Com {
    fn enter() -> Com {
        // SAFETY: on this thread, undone once by the drop when it succeeded. The shell wants an apartment of its own.
        Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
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

fn png(factory: &IWICImagingFactory, icon: &Icon) -> Result<Vec<u8>> {
    let bitmap = match icon {
        Icon::Shell(app) if needs_shell(icon) => shown(factory, app)?,
        // The first in its file is what File Explorer shows, and is there many times sooner without it.
        Icon::Shell(file) => inside(factory, file, 0).or_else(|_| shown(factory, file))?,
        Icon::In(place) => {
            let (file, number) = apart(place);
            inside(factory, &expanded(file), number)?
        }
    };
    // SAFETY: calls on live objects of this thread; the buffer is as long as said and lives through the call.
    unsafe {
        let bitmap = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &bitmap)?;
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

/// What File Explorer shows for a file or an app.
fn shown(factory: &IWICImagingFactory, name: &str) -> Result<IWICBitmap> {
    // SAFETY: calls on live objects of this thread; the bitmap is deleted here, once, after it was copied.
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(name), None)?;
        let bitmap = item.GetImage(SIZE { cx: SIDE, cy: SIDE }, SIIGBF_ICONONLY)?;
        let copied = factory.CreateBitmapFromHBITMAP(
            bitmap,
            HPALETTE::default(),
            WICBitmapUsePremultipliedAlpha,
        );
        let _ = DeleteObject(bitmap.into());
        copied
    }
}

/// The file and the number of an icon, as Windows writes them: `%windir%\system32\mmres.dll,-3010`.
fn apart(place: &str) -> (&str, i32) {
    let (file, number) = place.rsplit_once(',').unwrap_or((place, "0"));
    (file, number.trim().parse().unwrap_or(0))
}

/// One of the icons in a file.
fn inside(factory: &IWICImagingFactory, file: &str, number: i32) -> Result<IWICBitmap> {
    let mut icon = HICON::default();
    // SAFETY: the text and the place for the icon live through the calls; the icon is destroyed here, once, after it was
    // copied.
    unsafe {
        SHDefExtractIconW(
            &HSTRING::from(file),
            number,
            0,
            Some(&mut icon),
            None,
            SIDE as u32,
        )
        .ok()?;
        // That there is none is a success too.
        if icon.is_invalid() {
            return Err(windows_core::Error::empty());
        }
        let copied = factory.CreateBitmapFromHICON(icon);
        let _ = DestroyIcon(icon);
        copied
    }
}

/// With `%SystemRoot%` and the like put in.
pub fn expanded(path: &str) -> String {
    let from = HSTRING::from(path);
    // SAFETY: Windows writes no more than there is room for, and says how much it needs.
    let length = unsafe { ExpandEnvironmentStringsW(&from, None) };
    let mut to = vec![0u16; length as usize];
    // SAFETY: as above.
    let length = unsafe { ExpandEnvironmentStringsW(&from, Some(&mut to)) };
    let end = (length as usize).saturating_sub(1).min(to.len());
    String::from_utf16_lossy(&to[..end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kept::tests::Folder;
    use std::sync::mpsc::channel;

    #[test]
    fn a_program_an_app_and_a_device_have_a_picture() {
        let (ask, asked) = channel();
        let notepad = expanded(r"%SystemRoot%\System32\cmd.exe");
        assert!(notepad.contains(r":\"), "{notepad}");
        let icons = [
            Icon::Shell(notepad),
            Icon::system(),
            Icon::device(None),
            Icon::none(),
            // Not there: what Windows shows for a program without any.
            Icon::Shell(r"C:\no such program.exe".into()),
            Icon::In(r"C:\no such file.dll,-1".into()),
        ];
        let count = icons.len() as u32;
        for (id, icon) in icons.into_iter().enumerate() {
            ask.send((id as u32, icon)).unwrap();
        }
        drop(ask);
        let mut made = Vec::new();
        work(&asked, Kept::default(), |id, png| {
            assert!(png.starts_with(b"\x89PNG"));
            // The width and height in its header.
            assert_eq!(png[16..24], [0, 0, 0, 48, 0, 0, 0, 48]);
            made.push((id, png.to_vec()));
            true
        });
        assert!(made.iter().map(|(id, _)| *id).eq(0..count));
        assert_eq!(made[3].1, made[4].1);
        assert_eq!(made[3].1, made[5].1);
        for other in [0, 1, 2] {
            assert_ne!(made[other].1, made[3].1, "{other}");
        }
    }

    #[test]
    fn it_ends_when_the_panel_is_closed() {
        let (ask, asked) = channel();
        ask.send((1, Icon::none())).unwrap();
        ask.send((2, Icon::none())).unwrap();
        let mut taken = 0;
        work(&asked, Kept::default(), |_, _| {
            taken += 1;
            false
        });
        assert_eq!(taken, 1);
    }

    #[test]
    fn what_is_kept_is_not_made_again_until_its_file_changes() {
        let folder = Folder::new("again");
        let program = folder.0.join("program.exe");
        let cmd = expanded(r"%SystemRoot%\System32\cmd.exe");
        std::fs::copy(&cmd, &program).unwrap();
        let icon = Icon::Shell(program.to_string_lossy().into_owned());
        let made = || {
            let (ask, asked) = channel();
            // One that needs the shell comes last, whenever it was asked for.
            let app = Icon::Shell(r"shell:AppsFolder\no such app".into());
            ask.send((1, app)).unwrap();
            ask.send((2, icon.clone())).unwrap();
            drop(ask);
            let mut made = Vec::new();
            work(&asked, Kept::read(&folder.0), |id, _| {
                made.push(id);
                true
            });
            made
        };
        assert_eq!(made(), [2, 1]);
        assert_eq!(made(), [0; 0]);
        let shown = Kept::read(&folder.0).pictures()[&icon].clone();
        // An update, with another picture.
        let other = expanded(r"%SystemRoot%\explorer.exe");
        std::fs::copy(other, &program).unwrap();
        assert_eq!(made(), [2]);
        assert_ne!(Kept::read(&folder.0).pictures()[&icon], shown);
    }
}
