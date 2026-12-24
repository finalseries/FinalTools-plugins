//! What Windows has for a kind of thing: its word and its icon; and what is in the recycle bin. It is given a name that is
//! no file's, never the thing itself: what that brings along would be read, or fetched from where it says, and a program
//! could pass for a document.

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES,
};
use windows::Win32::System::Com::{
    CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

use crate::facts::{Bin, DriveKind, Picture};

/// A kind of thing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// By its extension.
    File(Option<String>),
    Folder,
    Drive(DriveKind),
    Computer,
    /// Whether there is something in it.
    Bin(bool),
}

/// This thread is to ask here, as long as it runs.
pub fn begin() {
    // SAFETY: the thread is one of its own, and ends with the process.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
}

/// What Windows calls it, and its number among the icons.
fn about(kind: &Kind) -> (Option<String>, Option<i32>) {
    let mut info = SHFILEINFOW::default();
    let (name, attributes) = match kind {
        Kind::File(extension) => {
            let plain = |e: &&String| e.len() < 100 && !e.contains(['\\', '/', ':', '\0', '%']);
            let extension = extension.as_ref().filter(plain);
            let name = extension.map_or("x".into(), |e| format!("x.{e}"));
            (HSTRING::from(name), FILE_ATTRIBUTE_NORMAL)
        }
        Kind::Folder => (HSTRING::from("x"), FILE_ATTRIBUTE_DIRECTORY),
        Kind::Drive(_) | Kind::Computer | Kind::Bin(_) => return (None, stock(kind)),
    };
    // It is not to look whether there is such a file.
    let what = SHGFI_USEFILEATTRIBUTES | SHGFI_TYPENAME | SHGFI_SYSICONINDEX;
    let attributes: FILE_FLAGS_AND_ATTRIBUTES = attributes;
    // SAFETY: the name is NUL terminated, and the structure is as long as is said.
    let found = unsafe {
        let length = size_of::<SHFILEINFOW>() as u32;
        SHGetFileInfoW(&name, attributes, Some(&mut info), length, what)
    };
    if found == 0 {
        return (None, None);
    }
    let end = info.szTypeName.iter().position(|&c| c == 0);
    let word = String::from_utf16_lossy(&info.szTypeName[..end.unwrap_or(80)]);
    ((!word.is_empty()).then_some(word), Some(info.iIcon))
}

/// Of Windows' own things.
fn stock(kind: &Kind) -> Option<i32> {
    let id = match kind {
        Kind::Drive(DriveKind::Removable) => SIID_DRIVEREMOVE,
        Kind::Drive(DriveKind::Network) => SIID_DRIVENET,
        Kind::Drive(DriveKind::Disc) => SIID_DRIVECD,
        Kind::Drive(DriveKind::Memory) => SIID_DRIVERAM,
        Kind::Computer => SIID_DESKTOPPC,
        Kind::Bin(true) => SIID_RECYCLERFULL,
        Kind::Bin(false) => SIID_RECYCLER,
        _ => SIID_DRIVEFIXED,
    };
    let mut info = SHSTOCKICONINFO {
        cbSize: size_of::<SHSTOCKICONINFO>() as u32,
        ..SHSTOCKICONINFO::default()
    };
    // SAFETY: the structure says how long it is.
    unsafe { SHGetStockIconInfo(id, SHGSI_SYSICONINDEX, &mut info) }.ok()?;
    Some(info.iSysImageIndex)
}

/// The word for it, and its icon as large as there is one.
pub fn kind(kind: &Kind) -> (Option<String>, Option<Picture>) {
    let (word, icon) = about(kind);
    (word, icon.and_then(picture))
}

fn picture(icon: i32) -> Option<Picture> {
    let of = |size: u32| {
        // SAFETY: the icon is this function's, and is let go of once its dots are copied.
        unsafe {
            let all: IImageList = SHGetImageList(size as i32).ok()?;
            let icon = all.GetIcon(icon, ILD_TRANSPARENT.0).ok()?;
            let dots = dots(icon);
            let _ = DestroyIcon(icon);
            dots
        }
    };
    let large = of(SHIL_JUMBO).filter(|(side, dots)| !is_small(*side, dots));
    let (side, dots) = large.or_else(|| of(SHIL_EXTRALARGE))?;
    Picture::new(side, &dots)
}

/// Whether nothing is there but in the first corner: of an icon that has no large one, Windows puts the small one there.
fn is_small(side: u32, dots: &[u8]) -> bool {
    let side = side as usize;
    let most = side / 4;
    dots.as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .all(|(n, dot)| dot[3] == 0 || (n % side < most && n / side < most))
}

/// An icon's dots, as [`Picture`] has them.
///
/// # Safety
/// `icon` is one.
unsafe fn dots(icon: HICON) -> Option<(u32, Vec<u8>)> {
    // SAFETY: as the caller says; both bitmaps are this function's, and let go of. No more is written than there is room for.
    unsafe {
        let mut info = ICONINFO::default();
        GetIconInfo(icon, &mut info).ok()?;
        let dc = CreateCompatibleDC(None);
        let copied = (|| {
            let mut about = BITMAP::default();
            let length = size_of::<BITMAP>() as i32;
            let to = Some((&raw mut about).cast());
            // One of two colours has no dots here.
            (GetObjectW(info.hbmColor.into(), length, to) != 0).then_some(())?;
            let side = u32::try_from(about.bmWidth)
                .ok()
                .filter(|s| (1..=512).contains(s))?;
            let read = |bitmap: HBITMAP| {
                let head = BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: side as i32,
                    // From the top.
                    biHeight: -(side as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    ..BITMAPINFOHEADER::default()
                };
                let mut how = BITMAPINFO {
                    bmiHeader: head,
                    ..BITMAPINFO::default()
                };
                let mut dots = vec![0_u8; side as usize * side as usize * 4];
                let to = Some(dots.as_mut_ptr().cast());
                let lines = GetDIBits(dc, bitmap, 0, side, to, &mut how, DIB_RGB_COLORS);
                (lines == side as i32).then_some(dots)
            };
            let mut dots = read(info.hbmColor)?;
            let has_cover = dots.as_chunks::<4>().0.iter().any(|dot| dot[3] != 0);
            let mask = if has_cover { None } else { read(info.hbmMask) };
            for (n, dot) in dots.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                if let Some(mask) = &mask {
                    dot[3] = if mask[n * 4] == 0 { 255 } else { 0 };
                }
                let cover = u32::from(dot[3]);
                for part in &mut dot[..3] {
                    *part = (u32::from(*part) * cover / 255) as u8;
                }
            }
            Some((side, dots))
        })();
        let _ = DeleteDC(dc);
        for bitmap in [info.hbmColor, info.hbmMask] {
            if !bitmap.is_invalid() {
                let _ = DeleteObject(bitmap.into());
            }
        }
        copied
    }
}

/// What is in the recycle bin, of all disks.
pub fn bin() -> Option<Bin> {
    let mut info = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as u32,
        ..SHQUERYRBINFO::default()
    };
    // SAFETY: the structure says how long it is.
    unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) }
        // Older ones want to hear it so.
        .or_else(|_| unsafe { SHQueryRecycleBinW(w!(""), &mut info) })
        .ok()?;
    Some(Bin {
        items: u64::try_from(info.i64NumItems).ok()?,
        bytes: u64::try_from(info.i64Size).ok()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_its_word_and_an_icon_nobody_brought_along() {
        begin();
        let of = |e: &str| kind(&Kind::File(Some(e.into())));
        let (program, picture) = of("exe");
        println!("{program:?} {picture:?}");
        assert!(program.is_some());
        assert_ne!(picture, of("txt").1, "a program does not look like a text");
        // Made anew it may be a shade lighter here and there.
        let (one, other) = (picture.unwrap(), of("EXE").1.unwrap());
        let mut dots = one.dots.iter().zip(&*other.dots);
        assert!(dots.all(|(a, b)| a.abs_diff(*b) <= 4));
        for kind_of in [
            Kind::File(None),
            Kind::File(Some(r"..\..\a%b".into())),
            Kind::File(Some("no-such-thing".into())),
            Kind::Folder,
        ] {
            let (word, picture) = kind(&kind_of);
            println!("{kind_of:?} {word:?} {picture:?}");
            assert!(word.is_some() && picture.is_some());
        }
        let all = [
            Kind::Drive(DriveKind::Fixed),
            Kind::Drive(DriveKind::Removable),
            Kind::Drive(DriveKind::Network),
            Kind::Drive(DriveKind::Disc),
            Kind::Drive(DriveKind::Memory),
            Kind::Computer,
            Kind::Bin(true),
            Kind::Bin(false),
        ];
        for kind_of in all {
            let picture = kind(&kind_of).1.unwrap();
            assert!(picture.side >= 48, "{kind_of:?}");
            assert!(picture.dots.as_chunks::<4>().0.iter().any(|d| d[3] == 255));
        }
    }

    #[test]
    fn a_small_icon_in_a_corner_is_not_a_large_one() {
        let mut dots = vec![0; 16 * 16 * 4];
        assert!(is_small(16, &dots));
        dots[(3 * 16 + 3) * 4 + 3] = 9;
        assert!(is_small(16, &dots));
        dots[4 * 4 + 3] = 9;
        assert!(!is_small(16, &dots));
    }
}
