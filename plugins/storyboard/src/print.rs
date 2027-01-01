//! Pages on paper: the system's own window asks for the printer, and each page is one picture there.

use std::ffi::c_void;
use std::path::Path;

use lang::{tr, trf};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{GetLastError, GlobalFree, ERROR_CANCELLED, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{
    DeleteDC, GetDeviceCaps, SetStretchBltMode, StretchDIBits, BITMAPINFO, DEVMODEW,
    DIB_RGB_COLORS, DMORIENT_LANDSCAPE, DMORIENT_PORTRAIT, DM_ORIENTATION, HALFTONE, HDC, HORZRES,
    LOGPIXELSX, LOGPIXELSY, SRCCOPY, VERTRES,
};
use windows::Win32::Storage::Xps::{AbortDoc, EndDoc, EndPage, StartDocW, StartPage, DOCINFOW};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::UI::Controls::Dialogs::{
    CommDlgExtendedError, PrintDlgW, PD_HIDEPRINTTOFILE, PD_NOSELECTION, PD_PAGENUMS, PD_RETURNDC,
    PD_RETURNDEFAULT, PD_USEDEVMODECOPIESANDCOLLATE, PRINTDLGW,
};

use crate::export::Made;

/// How large the header of a [`Made::dib`] is.
const HEADER: usize = 40;

/// What is printed.
pub struct Job<'a> {
    pub name: &'a str,
    pub pages: usize,
    /// They are wider than they are high.
    pub wide: bool,
    pub page: &'a dyn Fn(usize) -> Made,
}

/// Asks for the printer, and prints. Says how many pages, or none when the person does not want to any more. It comes back
/// only then, so it has a thread of its own. `owner` is the window that waits meanwhile.
pub fn ask(owner: isize, job: &Job) -> Result<Option<usize>, String> {
    let mut asked = PRINTDLGW {
        lStructSize: size_of::<PRINTDLGW>() as u32,
        Flags: PD_RETURNDEFAULT,
        ..Default::default()
    };
    // SAFETY: the structure says how large it is, and all that it points to is given back below. The usual printer's
    // settings are asked for first, so that the paper lies as the pages do. Without any printer there are none.
    let done = unsafe {
        if PrintDlgW(&mut asked).as_bool() {
            lay(asked.hDevMode, job.wide);
        }
        asked.hwndOwner = HWND(owner as *mut c_void);
        // There is a PDF for who wants a file.
        asked.Flags =
            PD_RETURNDC | PD_NOSELECTION | PD_HIDEPRINTTOFILE | PD_USEDEVMODECOPIESANDCOLLATE;
        (asked.nMinPage, asked.nMaxPage) = (1, job.pages.min(u16::MAX.into()) as u16);
        (asked.nFromPage, asked.nToPage) = (1, asked.nMaxPage);
        if PrintDlgW(&mut asked).as_bool() {
            let some = asked.Flags.contains(PD_PAGENUMS);
            let (first, last) = match some {
                true => (asked.nFromPage.max(1).into(), asked.nToPage.into()),
                false => (1, job.pages),
            };
            print(asked.hDC, job, first - 1..last.min(job.pages), None)
        } else {
            match CommDlgExtendedError().0 {
                0 => Ok(None),
                e => Err(trf!(
                    "打印窗口打不开（{e:#x}）。看看电脑有没有装打印机",
                    "Couldn’t open the Print window ({e:#x}). Check that a printer is installed."
                )),
            }
        }
    };
    // SAFETY: they are ours once the window has gone, and nobody uses them after this.
    unsafe {
        if !asked.hDC.is_invalid() {
            let _ = DeleteDC(asked.hDC);
        }
        for memory in [asked.hDevMode, asked.hDevNames] {
            if !memory.is_invalid() {
                let _ = GlobalFree(Some(memory));
            }
        }
    }
    done
}

/// Turns the paper.
fn lay(settings: HGLOBAL, wide: bool) {
    if settings.is_invalid() {
        return;
    }
    // SAFETY: the memory has the settings of a printer, and is ours as long as it is locked.
    unsafe {
        let to = GlobalLock(settings).cast::<DEVMODEW>();
        if let Some(settings) = to.as_mut() {
            settings.dmFields |= DM_ORIENTATION;
            let lies = if wide {
                DMORIENT_LANDSCAPE
            } else {
                DMORIENT_PORTRAIT
            };
            settings.Anonymous1.Anonymous1.dmOrientation = lies as i16;
        }
        let _ = GlobalUnlock(settings);
    }
}

/// Prints some of the pages, each as large as there is room for. `file` is where a printer that makes files puts them.
fn print(
    to: HDC,
    job: &Job,
    pages: std::ops::Range<usize>,
    file: Option<&Path>,
) -> Result<Option<usize>, String> {
    let name = HSTRING::from(job.name);
    let file = file.map(HSTRING::from);
    let about = DOCINFOW {
        cbSize: size_of::<DOCINFOW>() as i32,
        lpszDocName: PCWSTR(name.as_ptr()),
        lpszOutput: file.as_ref().map_or(PCWSTR::null(), |f| PCWSTR(f.as_ptr())),
        ..Default::default()
    };
    let failed = || {
        tr!(
            "打印机没有收下这份分镜，请看看它是不是开着、有没有纸",
            "The printer didn’t accept the board. Check that it’s on and has paper."
        )
        .to_string()
    };
    // SAFETY: the printer is there until the caller gives it back, and the names as long as this function runs.
    unsafe {
        if StartDocW(to, &about) <= 0 {
            // A printer that makes files asks for a name first.
            let cancelled = GetLastError() == ERROR_CANCELLED;
            return if cancelled { Ok(None) } else { Err(failed()) };
        }
        let count = pages.len();
        for n in pages {
            if StartPage(to) <= 0 || !draw(to, &(job.page)(n)) || EndPage(to) <= 0 {
                AbortDoc(to);
                return Err(failed());
            }
        }
        if EndDoc(to) <= 0 {
            return Err(failed());
        }
        Ok(Some(count))
    }
}

/// How many dots of the printer a page has, where there is room for so many. An inch may have others across than down.
fn fit((w, h): (u32, u32), room: (i32, i32), inch: (i32, i32)) -> (i32, i32) {
    let (across, down) = (inch.0.max(1) as f32, inch.1.max(1) as f32);
    let (w, h) = (w as f32 * across, h as f32 * down);
    let k = (room.0 as f32 / w).min(room.1 as f32 / h);
    ((w * k).round() as i32, (h * k).round() as i32)
}

/// Puts a page in the middle of the paper.
fn draw(to: HDC, page: &Made) -> bool {
    let (w, h) = page.size();
    let dib = page.dib();
    // The header may be read where a number of four bytes may be.
    let mut about = BITMAPINFO::default();
    // SAFETY: the bytes begin with a header, which is as large as the one here. The rest are the pixels it tells of.
    unsafe {
        let header = (&raw mut about.bmiHeader).cast::<u8>();
        std::ptr::copy_nonoverlapping(dib.as_ptr(), header, HEADER);
        let [wide, high, across, down] =
            [HORZRES, VERTRES, LOGPIXELSX, LOGPIXELSY].map(|what| GetDeviceCaps(Some(to), what));
        let (rw, rh) = fit((w, h), (wide, high), (across, down));
        SetStretchBltMode(to, HALFTONE);
        StretchDIBits(
            to,
            (wide - rw) / 2,
            (high - rh) / 2,
            rw,
            rh,
            0,
            0,
            w as i32,
            h as i32,
            Some(dib[HEADER..].as_ptr().cast()),
            &about,
            DIB_RGB_COLORS,
            SRCCOPY,
        ) > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::{self, tests::sample, Show};
    use windows::core::w;
    use windows::Win32::Graphics::Gdi::CreateDCW;

    #[test]
    fn a_page_keeps_its_shape_on_any_printer() {
        let page = (1000, 1400);
        assert_eq!(fit(page, (5000, 7000), (600, 600)), (5000, 7000));
        assert_eq!(fit(page, (4000, 7000), (600, 600)), (4000, 5600));
        // Twice as many dots down as across: as wide and as high on the paper as before.
        assert_eq!(fit(page, (4000, 14000), (600, 1200)), (4000, 11200));
    }

    /// With the printer that comes with Windows and writes a PDF, to look at:
    /// `FT_SHEETS=<folder> cargo test -p storyboard --lib a_page_is_printed -- --ignored`.
    #[test]
    #[ignore]
    fn a_page_is_printed() {
        let folder = std::path::PathBuf::from(std::env::var_os("FT_SHEETS").unwrap());
        let file = folder.join("printed.pdf");
        let _ = std::fs::remove_file(&file);
        let board = sample();
        let job = Job {
            name: "分镜",
            pages: 1,
            wide: false,
            page: &|n| export::page(&board, n, Show::default(), true),
        };
        // SAFETY: the names end in a zero, and the printer is given back.
        unsafe {
            let to = CreateDCW(
                w!("WINSPOOL"),
                w!("Microsoft Print to PDF"),
                PCWSTR::null(),
                None,
            );
            assert!(!to.is_invalid(), "no such printer");
            assert_eq!(print(to, &job, 0..1, Some(&file)), Ok(Some(1)));
            let _ = DeleteDC(to);
        }
        // The printer writes it by itself.
        let there = || std::fs::metadata(&file).map_or(0, |m| m.len());
        for _ in 0..100 {
            if there() > 5000 {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        panic!("{} bytes", there());
    }
}
