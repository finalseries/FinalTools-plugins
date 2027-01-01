//! What Windows decodes: <https://learn.microsoft.com/en-us/windows/win32/wic/-wic-about-windows-imaging-codec>. Only by its
//! own decoders, each called by its number: which others there are on a computer nobody here knows, and Windows would ask any
//! of them. A picture is asked for from the first row on, a few at a time.

use std::ffi::c_void;
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use safe_read::kind::Format;
use safe_read::source::Fault;
use safe_read::worker::{Input, Out, Problem};
use windows::core::{implement, Interface, Ref, Result, GUID, HRESULT};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;

use crate::color::{Described, Dots, Paint, Profile, Space};
use crate::marks::{self, Marks};
use crate::part::{bytes_of, Sheet};
use crate::plan::{self, Costs, Fit};
use crate::send::Send;
use crate::turn::Turn;

/// So many bytes, or one row, are asked for at a time.
const PIECE: usize = 4 << 20;
const ROWS: u32 = 256;

fn decoder(format: Format) -> Option<GUID> {
    Some(match format {
        Format::Jpeg => CLSID_WICJpegDecoder,
        Format::Png => CLSID_WICPngDecoder,
        Format::Bmp => CLSID_WICBmpDecoder,
        Format::Tiff => CLSID_WICTiffDecoder,
        Format::Ico => CLSID_WICIcoDecoder,
        Format::Heic | Format::Avif => CLSID_WICHeifDecoder,
        _ => return None,
    })
}

fn factory() -> Result<IWICImagingFactory> {
    // SAFETY: this process has no other apartment, and ends with the file.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
    }
}

/// Whether Windows can decode this. What it lacks may be the codec for what is inside, which only shows with a picture: so it
/// is given one that is known to be good.
pub fn decodes(format: Format) -> bool {
    let sample: &'static [u8] = match format {
        Format::Heic => include_bytes!("../samples/small.heic"),
        Format::Avif => include_bytes!("../samples/small.avif"),
        _ => return true,
    };
    let decoded = || -> Result<()> {
        let factory = factory()?;
        // SAFETY: the sample is there as long as the process, and no more is written than there is room for.
        unsafe {
            let stream = factory.CreateStream()?;
            stream.InitializeFromMemory(sample)?;
            let frame = open(format, &stream.cast()?)?.GetFrame(0)?;
            let to = converted(&factory, &frame.cast()?, &GUID_WICPixelFormat24bppBGR)?;
            let one = WICRect {
                X: 0,
                Y: 0,
                Width: 1,
                Height: 1,
            };
            to.CopyPixels(&one, 3, &mut [0; 3])
        }
    };
    decoded().is_ok()
}

fn open(format: Format, from: &IStream) -> Result<IWICBitmapDecoder> {
    let decoder = decoder(format).ok_or(E_NOTIMPL)?;
    // SAFETY: what is made is owned here.
    unsafe {
        let decoder: IWICBitmapDecoder = CoCreateInstance(&decoder, None, CLSCTX_INPROC_SERVER)?;
        decoder.Initialize(from, WICDecodeMetadataCacheOnDemand)?;
        Ok(decoder)
    }
}

fn converted(
    factory: &IWICImagingFactory,
    from: &IWICBitmapSource,
    to: &GUID,
) -> Result<IWICBitmapSource> {
    // SAFETY: what is made is owned here.
    unsafe {
        if from.GetPixelFormat()? == *to {
            return Ok(from.clone());
        }
        let made = factory.CreateFormatConverter()?;
        let (dither, palette) = (WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom);
        made.Initialize(from, to, dither, None, 0.0, palette)?;
        made.cast()
    }
}

/// What the dots of a picture are, as it is stored.
struct Stored {
    space: Space,
    deep: bool,
    clear: bool,
}

/// # Safety
/// Only calls to Windows.
unsafe fn stored(factory: &IWICImagingFactory, frame: &IWICBitmapFrameDecode) -> Result<Stored> {
    // SAFETY: nothing is written but what is given here.
    unsafe {
        let format = frame.GetPixelFormat()?;
        let info: IWICPixelFormatInfo2 = factory.CreateComponentInfo(&format)?.cast()?;
        let is_list = [
            GUID_WICPixelFormat1bppIndexed,
            GUID_WICPixelFormat2bppIndexed,
            GUID_WICPixelFormat4bppIndexed,
            GUID_WICPixelFormat8bppIndexed,
        ]
        .contains(&format);
        let clear = if is_list {
            let list = factory.CreatePalette()?;
            frame.CopyPalette(&list)?;
            list.HasAlpha()?.as_bool()
        } else {
            info.SupportsTransparency()?.as_bool()
        };
        let is_inks = [
            GUID_WICPixelFormat32bppCMYK,
            GUID_WICPixelFormat64bppCMYK,
            GUID_WICPixelFormat40bppCMYKAlpha,
            GUID_WICPixelFormat80bppCMYKAlpha,
        ]
        .contains(&format);
        let is_gray = [
            GUID_WICPixelFormatBlackWhite,
            GUID_WICPixelFormat2bppGray,
            GUID_WICPixelFormat4bppGray,
            GUID_WICPixelFormat8bppGray,
            GUID_WICPixelFormat16bppGray,
        ]
        .contains(&format);
        let colours = info.GetChannelCount()?.max(1);
        Ok(Stored {
            space: match (is_inks, is_gray) {
                (true, _) => Space::Cmyk,
                (_, true) => Space::Gray,
                _ => Space::Rgb,
            },
            deep: info.GetBitsPerPixel()? / colours > 8,
            clear: clear && !is_inks,
        })
    }
}

/// How the dots are asked for, so that `described` can be made what is seen.
fn asked(stored: &Stored, described: &Described, profile: Option<&Profile>) -> (GUID, Dots) {
    let of = profile.and_then(Profile::space);
    let clear = stored.clear;
    if stored.space == Space::Cmyk {
        return (GUID_WICPixelFormat32bppCMYK, Dots::Cmyk);
    }
    if stored.space == Space::Gray && of == Some(Space::Gray) && !clear {
        return if stored.deep {
            (GUID_WICPixelFormat16bppGray, Dots::Gray16)
        } else {
            (GUID_WICPixelFormat8bppGray, Dots::Gray)
        };
    }
    match (stored.deep || described.is_bright(), clear) {
        (true, true) => (GUID_WICPixelFormat64bppRGBA, Dots::Rgba16),
        (true, false) => (GUID_WICPixelFormat48bppRGB, Dots::Rgb16),
        (_, true) if of == Some(Space::Rgb) => (GUID_WICPixelFormat32bppRGBA, Dots::Rgba),
        (_, false) if of == Some(Space::Rgb) => (GUID_WICPixelFormat24bppRGB, Dots::Rgb),
        (_, true) => (GUID_WICPixelFormat32bppBGRA, Dots::Bgra),
        (_, false) => (GUID_WICPixelFormat24bppBGR, Dots::Bgr),
    }
}

/// Shows the picture of a file that is of this format.
pub fn show(
    input: &mut Input,
    format: Format,
    marks: Marks,
    out: &mut Out,
    fit: &Fit,
) -> std::result::Result<(), Problem> {
    if format == Format::Ico {
        return icon(input, out, fit);
    }
    let bytes = input.size();
    let shared = Arc::new(Shared::new(From::lent(input), bytes, format));
    // From here on `input` is not used: whatever Windows still has of the stream after this finds nothing there.
    let _lent = Lent(&shared);
    let shown = decode(&shared, format, &marks, (format, None), out, fit);
    said(&shared, shown)
}

/// The largest of an icon's pictures, and of those the one with the most colours. Windows is given that alone: one that it
/// does not know among the others, and it would show none.
fn icon(input: &mut Input, out: &mut Out, fit: &Fit) -> std::result::Result<(), Problem> {
    let mut all = marks::icons(input)?;
    let count = all.len() as u32;
    all.sort_by_key(|one| std::cmp::Reverse((one.dots, one.bits)));
    let mut result = Err(Problem::Damaged);
    // One that is damaged is no choice.
    for one in all.iter().take(8) {
        let (format, bytes) = one.alone(input)?;
        let length = bytes.len() as u64;
        let shared = Arc::new(Shared::new(From::Bytes(bytes), length, format));
        shared.starved.store(one.is_cut(input), Ordering::Relaxed);
        let place = Some((count, one.which));
        let shown = decode(
            &shared,
            format,
            &Marks::none(),
            (Format::Ico, place),
            out,
            fit,
        );
        let is_nothing = shown.is_err();
        result = said(&shared, shown);
        if !is_nothing {
            break;
        }
    }
    result
}

fn said(
    file: &Shared,
    shown: Result<ControlFlow<Problem, bool>>,
) -> std::result::Result<(), Problem> {
    let fault = *lock(&file.fault);
    match shown {
        Ok(ControlFlow::Continue(true)) => Ok(()),
        Ok(ControlFlow::Break(problem)) => Err(problem),
        // Something is missing, or nothing came at all.
        Ok(ControlFlow::Continue(false)) | Err(_) => {
            Err(fault.map_or(Problem::Damaged, Problem::Reading))
        }
    }
}

/// Whether all of it was shown. An error if nothing was. `place` is how many there are and which it is, if Windows does not
/// see that.
fn decode(
    file: &Arc<Shared>,
    format: Format,
    marks: &Marks,
    (says, place): (Format, Option<(u32, u32)>),
    out: &mut Out,
    fit: &Fit,
) -> Result<ControlFlow<Problem, bool>> {
    if marks.is_cut {
        file.starved.store(true, Ordering::Relaxed);
    }
    let stream: IStream = Stream {
        file: file.clone(),
        at: Mutex::default(),
    }
    .into();
    let factory = factory()?;
    let decoder = open(format, &stream)?;
    // SAFETY: only calls to Windows, with what is made here.
    unsafe {
        let place = match place {
            Some(place) => place,
            None => (decoder.GetFrameCount()?.max(1), 1),
        };
        let frame = decoder.GetFrame(0)?;
        picture(&factory, &frame, (says, place), marks, file, out, fit)
    }
}

/// Whether all of it was shown.
///
/// # Safety
/// Only calls to Windows.
unsafe fn picture(
    factory: &IWICImagingFactory,
    frame: &IWICBitmapFrameDecode,
    (format, (count, which)): (Format, (u32, u32)),
    marks: &Marks,
    file: &Shared,
    out: &mut Out,
    fit: &Fit,
) -> Result<ControlFlow<Problem, bool>> {
    // SAFETY: the rows that are asked for are of the picture, and there is room for them.
    unsafe {
        let mut size = (0, 0);
        frame.GetSize(&mut size.0, &mut size.1)?;
        if size.0 == 0 || size.1 == 0 {
            return Err(E_FAIL.into());
        }
        let stored = stored(factory, frame)?;
        let described = &marks.described;
        let profile = described.profile();
        let (asked, dots) = asked(&stored, described, profile.as_ref());
        let part = bytes_of(dots.is_clear());
        let mut source: IWICBitmapSource = frame.cast()?;
        let turn = if format == Format::Heic || format == Format::Avif {
            Turn::NONE
        } else {
            marks.turn
        };
        let mut held = plan::held(size, file.size, marks.costs, part, fit, turn);
        let mut from = size;
        // Asked to make it smaller, Windows does not decode all of such a one.
        if format == Format::Heic && held != Ok(fit.of(size, turn)) {
            held = plan::halved(size, file.size, SMALLER, part, fit.spare);
            if let Ok(half) = held {
                let made = factory.CreateBitmapScaler()?;
                made.Initialize(&source, half.0, half.1, WICBitmapInterpolationModeFant)?;
                source = made.cast()?;
                (from, held) = (half, Ok(fit.of(half, turn)));
            }
        }
        let held = match held {
            Ok(held) => held,
            Err(limit) => return Ok(ControlFlow::Break(Problem::Over(limit))),
        };
        let source = converted(factory, &source, &asked)?;
        let sheet = Sheet {
            size,
            held,
            turn,
            format,
            count,
            which,
            moves: marks.moves,
        };
        let (width, height) = from;
        let row = width as usize * dots.bytes();
        let most = ((PIECE / row) as u32).clamp(1, ROWS);
        let mut piece = vec![0_u8; row * most as usize];
        let mut send = Send::new(out, sheet, Paint::new(dots, described), from);
        let mut ends = Ends::default();
        let mut y = 0;
        let mut most_now = most;
        let mut is_all = true;
        while y < height {
            let rows = most_now.min(height - y);
            let rect = WICRect {
                X: 0,
                Y: y as i32,
                Width: width as i32,
                Height: rows as i32,
            };
            let piece = &mut piece[..row * rows as usize];
            if let Err(error) = source.CopyPixels(&rect, row as u32, piece) {
                // Some of these rows may be there still.
                if rows > 1 && lock(&file.fault).is_none() {
                    most_now = rows / 2;
                    continue;
                }
                if y == 0 {
                    return Err(error);
                }
                is_all = false;
                break;
            }
            let starved = file.starved.load(Ordering::Relaxed);
            for one in piece.chunks_exact(row) {
                ends.row(one, dots.bytes(), starved, &mut |row| send.row(row));
            }
            is_all &= !starved;
            y += rows;
        }
        Ok(ControlFlow::Continue(send.end() && is_all))
    }
}

/// Windows does not say when a file ends early: all rows come, and those it had nothing for are of one colour. So once it
/// asked for more than there is, rows of one colour are shown only if others come after them.
#[derive(Default)]
struct Ends {
    row: Vec<u8>,
    count: u32,
}

impl Ends {
    fn row(&mut self, row: &[u8], dot: usize, starved: bool, send: &mut dyn FnMut(&[u8])) {
        let is_plain = row[dot..] == row[..row.len() - dot];
        let waits = starved && is_plain;
        if !waits || self.row != row {
            for _ in 0..std::mem::take(&mut self.count) {
                send(&self.row);
            }
        }
        if waits {
            self.row.clear();
            self.row.extend(row);
            self.count += 1;
        } else {
            send(row);
        }
    }
}

/// Of a HEIC that is made smaller while it is decoded, by 2 or 4 or 8: as measured. By 3 it takes four times as much.
const SMALLER: Costs = Costs {
    base: 74 << 20,
    each: 1.7,
};

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The file, for whichever thread of Windows' asks for some of it.
struct Shared {
    /// None from when it is needed for something else again on.
    input: Mutex<Option<From>>,
    size: u64,
    asks_for_more: bool,
    fault: Mutex<Option<Fault>>,
    /// Asked for what would be after the end.
    starved: AtomicBool,
    /// What was read last, and where: Windows asks for a few bytes at a time.
    last: Mutex<(u64, Vec<u8>)>,
}

/// Where the bytes are.
enum From {
    File(*mut Input<'static>),
    Bytes(Vec<u8>),
}

// SAFETY: it is used only with the lock held, and what it points to is of no thread's own.
unsafe impl std::marker::Send for From {}

impl From {
    /// Until [`Lent`] goes, `input` is only to be used through this.
    fn lent(input: &mut Input) -> From {
        From::File((input as *mut Input).cast())
    }
}

/// What was lent to Windows is taken back when this goes.
struct Lent<'a>(&'a Shared);

impl Drop for Lent<'_> {
    fn drop(&mut self) {
        *lock(&self.0.input) = None;
    }
}

impl Shared {
    fn new(from: From, size: u64, format: Format) -> Shared {
        Shared {
            asks_for_more: format == Format::Jpeg,
            size,
            input: Mutex::new(Some(from)),
            fault: Mutex::default(),
            starved: AtomicBool::new(false),
            last: Mutex::default(),
        }
    }

    fn read(&self, at: u64, into: &mut [u8]) -> Result<usize> {
        const LEAST: usize = 1 << 16;
        let mut input = lock(&self.input);
        let input = match input.as_mut() {
            // SAFETY: it points to one that is there until it is taken back, for which the lock is needed.
            Some(From::File(input)) => unsafe { &mut **input },
            Some(From::Bytes(bytes)) => {
                let rest = usize::try_from(at).ok().and_then(|at| bytes.get(at..));
                let rest = rest.unwrap_or_default();
                let some = rest.len().min(into.len());
                into[..some].copy_from_slice(&rest[..some]);
                return Ok(some);
            }
            None => return Err(E_ABORT.into()),
        };
        let mut read = |at, into: &mut [u8]| {
            input.read_at(at, into).map_err(|fault| {
                *lock(&self.fault) = Some(fault);
                E_FAIL.into()
            })
        };
        if into.len() >= LEAST {
            return read(at, into);
        }
        let mut last = lock(&self.last);
        let (from, bytes) = &mut *last;
        let has = |from: u64, bytes: &[u8]| {
            let skip = usize::try_from(at.checked_sub(from)?).ok()?;
            let rest = bytes.get(skip..)?;
            (rest.len() >= into.len() || from + bytes.len() as u64 >= self.size).then_some(skip)
        };
        let skip = match has(*from, bytes) {
            Some(skip) => skip,
            None => {
                bytes.resize(LEAST, 0);
                *from = at;
                let got = read(at, bytes);
                bytes.truncate(got.as_ref().copied().unwrap_or(0));
                got?;
                0
            }
        };
        let rest = &bytes[skip..];
        let some = rest.len().min(into.len());
        into[..some].copy_from_slice(&rest[..some]);
        Ok(some)
    }
}

#[implement(IStream)]
struct Stream {
    file: Arc<Shared>,
    at: Mutex<u64>,
}

#[allow(non_snake_case)]
impl ISequentialStream_Impl for Stream_Impl {
    fn Read(&self, into: *mut c_void, length: u32, read: *mut u32) -> HRESULT {
        if into.is_null() {
            return STG_E_INVALIDPOINTER;
        }
        // SAFETY: whoever calls has room for so many there. Nothing may have been written to it yet, so that is done first.
        let into = unsafe {
            into.cast::<u8>().write_bytes(0, length as usize);
            std::slice::from_raw_parts_mut(into.cast::<u8>(), length as usize)
        };
        let mut at = lock(&self.at);
        let got = match self.file.read(*at, into) {
            Ok(got) => got,
            Err(error) => return error.code(),
        };
        // The decoder of JPEG asks for as much as it has room for, and is content with less; the others for what there
        // is to be.
        if got == 0 && length > 0 || got < length as usize && !self.file.asks_for_more {
            self.file.starved.store(true, Ordering::Relaxed);
        }
        *at += got as u64;
        if !read.is_null() {
            // SAFETY: it is there to be written to.
            unsafe { *read = got as u32 };
        }
        if got < length as usize {
            S_FALSE
        } else {
            S_OK
        }
    }

    fn Write(&self, _: *const c_void, _: u32, _: *mut u32) -> HRESULT {
        STG_E_ACCESSDENIED
    }
}

#[allow(non_snake_case)]
impl IStream_Impl for Stream_Impl {
    fn Seek(&self, by: i64, from: STREAM_SEEK, now: *mut u64) -> Result<()> {
        let mut at = lock(&self.at);
        let from = match from {
            STREAM_SEEK_SET => 0,
            STREAM_SEEK_CUR => *at,
            STREAM_SEEK_END => self.file.size,
            _ => return Err(STG_E_INVALIDFUNCTION.into()),
        };
        *at = from.checked_add_signed(by).ok_or(STG_E_INVALIDFUNCTION)?;
        if !now.is_null() {
            // SAFETY: it is there to be written to.
            unsafe { *now = *at };
        }
        Ok(())
    }

    fn SetSize(&self, _: u64) -> Result<()> {
        Err(STG_E_ACCESSDENIED.into())
    }

    fn CopyTo(&self, _: Ref<IStream>, _: u64, _: *mut u64, _: *mut u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Commit(&self, _: &STGC) -> Result<()> {
        Ok(())
    }

    fn Revert(&self) -> Result<()> {
        Ok(())
    }

    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }

    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }

    fn Stat(&self, to: *mut STATSTG, _: &STATFLAG) -> Result<()> {
        if to.is_null() {
            return Err(STG_E_INVALIDPOINTER.into());
        }
        let is = STATSTG {
            r#type: STGTY_STREAM.0 as u32,
            cbSize: self.file.size,
            ..STATSTG::default()
        };
        // SAFETY: it is there to be written to, and has nothing in it.
        unsafe { to.write(is) };
        Ok(())
    }

    fn Clone(&self) -> Result<IStream> {
        let at = *lock(&self.at);
        Ok(Stream {
            file: self.file.clone(),
            at: Mutex::new(at),
        }
        .into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_that_windows_made_up_are_not_shown() {
        let of = |rows: &[(&[u8], bool)]| {
            let (mut ends, mut sent) = (Ends::default(), Vec::new());
            for (row, starved) in rows {
                ends.row(row, 1, *starved, &mut |row| sent.push(row.to_vec()));
            }
            sent.concat()
        };
        assert_eq!(of(&[(b"aa", false), (b"--", false)]), b"aa--");
        assert_eq!(of(&[(b"ab", true), (b"--", true), (b"--", true)]), b"ab");
        // One that is of one colour itself, right before them.
        assert_eq!(of(&[(b"aa", true), (b"--", true), (b"--", true)]), b"aa");
        assert_eq!(of(&[(b"--", true), (b"ab", true), (b"--", true)]), b"--ab");
    }
}
