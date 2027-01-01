//! Pictures in and out, by Windows' own codecs (<https://learn.microsoft.com/en-us/windows/win32/wic/-wic-lh>), each called by
//! its number as the preview does: others may be on a computer, and nobody here knows them. GIF and WebP are decoded without
//! Windows, which has the one only in parts and the other only with an extension.
//!
//! A picture goes from one to the other a few rows at a time. What says how it is to be seen goes along: its colours, which way
//! is up, and in a JPEG when and where it was taken.

use std::path::Path;
use std::sync::Arc;

use windows::core::{Interface, GUID, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{E_FAIL, GENERIC_READ, GENERIC_WRITE, S_OK};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VARIANT;

use crate::{bytes, Failed, Go, Result, To};

/// About what the largest cameras make.
const MAX_DOTS: u64 = 400_000_000;
/// A JPEG has no more on a side.
pub const MAX_JPEG: u32 = 65_500;
/// Nobody sees a difference, at a fraction of the size.
const QUALITY: f32 = 0.92;
/// So many bytes, or one row, are taken at a time.
const PIECE: usize = 4 << 20;

type Com<T> = windows::core::Result<T>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Jpeg,
    Png,
    Bmp,
    Gif,
    WebP,
    Tiff,
    Heif,
    Raw,
}

/// By the first bytes: a name may say anything. What is a TIFF by those may be a camera's own, which then has the name.
fn format(head: &[u8], extension: &str) -> Option<Format> {
    let brand = |b: &[&[u8; 4]]| {
        head.get(4..8) == Some(b"ftyp")
            && head
                .get(8..12)
                .is_some_and(|h| b.iter().any(|b| b.as_slice() == h))
    };
    let is_raw = [
        "arw", "cr2", "cr3", "crw", "dng", "nef", "nrw", "orf", "pef", "raf", "raw", "rw2", "srw",
        "3fr",
    ]
    .contains(&extension);
    Some(match head {
        [0xFF, 0xD8, 0xFF, ..] => Format::Jpeg,
        [0x89, b'P', b'N', b'G', ..] => Format::Png,
        [b'B', b'M', ..] => Format::Bmp,
        [b'G', b'I', b'F', b'8', ..] => Format::Gif,
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Format::WebP,
        _ if is_raw => Format::Raw,
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => Format::Tiff,
        _ if brand(&[
            b"heic", b"heix", b"heim", b"heis", b"hevc", b"hevx", b"mif1", b"msf1", b"avif",
            b"avis",
        ]) =>
        {
            Format::Heif
        }
        _ => return None,
    })
}

fn factory() -> Com<IWICImagingFactory> {
    // SAFETY: threads of this crate have no other apartment.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
    }
}

/// A file with one picture or more.
pub struct Pictures {
    format: Format,
    factory: IWICImagingFactory,
    /// None for those that are decoded here.
    decoder: Option<IWICBitmapDecoder>,
    count: u32,
    /// Windows reads from these until all above are gone.
    bytes: Arc<Box<[u8]>>,
}

pub fn read(path: &Path) -> Result<Pictures> {
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    from(bytes(path)?, &extension.to_ascii_lowercase())
}

pub fn of_bytes(bytes: Vec<u8>) -> Result<Pictures> {
    from(bytes, "")
}

/// Whether nothing is missing at its end: most decoders show such a one as if the rest were grey.
fn is_whole(format: Format, bytes: &[u8]) -> bool {
    match format {
        Format::Jpeg => Jpeg::of(bytes).is_some(),
        Format::Png => png_part(bytes, b"IEND").is_some(),
        Format::Tiff => tiff_ends(bytes),
        Format::WebP => {
            let length = bytes.get(4..8).and_then(|b| b.first_chunk());
            length.is_some_and(|n| u32::from_le_bytes(*n) as usize <= bytes.len() - 8)
        }
        _ => true,
    }
}

/// The same for who decodes them otherwise. Of what is no picture nothing is said.
pub fn ends_early(bytes: &[u8]) -> bool {
    format(bytes, "").is_some_and(|format| !is_whole(format, bytes))
}

fn from(bytes: Vec<u8>, extension: &str) -> Result<Pictures> {
    let format = format(&bytes, extension).ok_or(Failed::Unknown)?;
    if !is_whole(format, &bytes) {
        return Err(Failed::Damaged);
    }
    // Share the allocation without copying a full buffer or keeping any spare capacity.
    let bytes = Arc::new(bytes.into_boxed_slice());
    let factory = factory().map_err(|_| Failed::Unknown)?;
    let class = match format {
        Format::Jpeg => CLSID_WICJpegDecoder,
        Format::Png => CLSID_WICPngDecoder,
        Format::Bmp => CLSID_WICBmpDecoder,
        Format::Tiff => CLSID_WICTiffDecoder,
        Format::Heif => CLSID_WICHeifDecoder,
        Format::Raw => CLSID_WICRAWDecoder,
        Format::Gif | Format::WebP => {
            return Ok(Pictures {
                format,
                factory,
                decoder: None,
                count: 1,
                bytes,
            })
        }
    };
    // SAFETY: what is made is owned here, and the bytes are there as long as what reads them.
    let open = || unsafe {
        let decoder: IWICBitmapDecoder = CoCreateInstance(&class, None, CLSCTX_INPROC_SERVER)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(&bytes)?;
        decoder.Initialize(&stream, WICDecodeMetadataCacheOnDemand)?;
        let count = match format {
            // The others there have in one file are the same picture, smaller.
            Format::Tiff => decoder.GetFrameCount()?,
            _ => 1,
        };
        Ok((decoder, count))
    };
    let (decoder, count) = open().map_err(|_: windows::core::Error| why(format))?;
    Ok(Pictures {
        format,
        decoder: Some(decoder),
        count,
        factory,
        bytes,
    })
}

/// For these two Windows needs an extension, which not every computer has.
fn why(format: Format) -> Failed {
    match format {
        Format::Heif | Format::Raw => Failed::Unknown,
        _ => Failed::Damaged,
    }
}

impl Pictures {
    pub fn count(&self) -> usize {
        self.count as usize
    }

    /// Whether it has more than one, each in place of the one before.
    pub fn moves(&self) -> bool {
        let bytes: &[u8] = &self.bytes;
        match self.format {
            Format::Gif => {
                let mut options = gif::DecodeOptions::new();
                options.skip_frame_decoding(true);
                let Ok(mut decoder) = options.read_info(bytes) else {
                    return false;
                };
                (0..2).all(|_| decoder.next_frame_info().is_ok_and(|f| f.is_some()))
            }
            Format::WebP => image_webp::WebPDecoder::new(std::io::Cursor::new(bytes))
                .is_ok_and(|d| d.is_animated()),
            Format::Png => png_part(bytes, b"acTL").is_some(),
            _ => false,
        }
    }

    pub fn each(&self, go: &Go, mut with: impl FnMut(&Picture) -> Result<()>) -> Result<()> {
        for n in 0..self.count() {
            go.on()?;
            with(&self.open(n)?)?;
        }
        Ok(())
    }

    pub fn open(&self, n: usize) -> Result<Picture> {
        let raw = match (&self.decoder, self.format) {
            (Some(decoder), _) => {
                // SAFETY: only calls to Windows.
                unsafe { self.frame(decoder, n as u32) }.map_err(|_| why(self.format))?
            }
            (None, Format::Gif) => self.dots(gif(&self.bytes)?)?,
            (None, _) => self.dots(webp(&self.bytes)?)?,
        };
        self.picture(raw)
    }

    /// # Safety
    /// Only calls to Windows.
    unsafe fn frame(&self, decoder: &IWICBitmapDecoder, n: u32) -> Com<Raw> {
        // SAFETY: nothing is written but what is given here.
        unsafe {
            let frame = decoder.GetFrame(n)?;
            let notes = frame.GetMetadataQueryReader().ok();
            // Windows has turned these already.
            let turn = match (&notes, self.format) {
                (_, Format::Heif) => 1,
                // Of these notes it knows nothing.
                (_, Format::Png) => png_part(&self.bytes, b"eXIf").map_or(1, noted),
                (None, _) => 1,
                (Some(notes), _) => turn(notes),
            };
            Ok(Raw {
                profile: profile(&self.factory, &frame),
                source: frame.cast()?,
                turn,
                notes,
            })
        }
    }

    fn dots(&self, dots: Dots) -> Result<Raw> {
        let row = dots.width * 4;
        let is_clear = dots.rgba.as_chunks::<4>().0.iter().any(|d| d[3] < 255);
        let kind = if is_clear {
            GUID_WICPixelFormat32bppRGBA
        } else {
            GUID_WICPixelFormat32bppRGB
        };
        // SAFETY: there are as many bytes as the size says, and Windows copies them.
        let made = unsafe {
            self.factory
                .CreateBitmapFromMemory(dots.width, dots.height, &kind, row, &dots.rgba)
        };
        let source = made.and_then(|m| m.cast()).map_err(|_| Failed::TooLarge)?;
        Ok(Raw {
            source,
            turn: dots.turn,
            notes: None,
            profile: dots.profile,
        })
    }

    fn picture(&self, raw: Raw) -> Result<Picture> {
        // SAFETY: only calls to Windows.
        let kind = unsafe { stored(&self.factory, &raw.source) }.map_err(|_| Failed::Damaged)?;
        let size = size(&raw.source)?;
        if u64::from(size.0) * u64::from(size.1) > MAX_DOTS {
            return Err(Failed::TooLarge);
        }
        let space = raw.profile.as_deref().and_then(|p| p.get(16..20));
        let (space, inks) = (space.unwrap_or_default().to_vec(), kind == Stored::Inks);
        let mut source = raw.source;
        if inks {
            let profile = raw.profile.as_deref().filter(|_| space == b"CMYK");
            // SAFETY: only calls to Windows.
            source = unsafe { without_inks(&self.factory, &source, profile) }
                .map_err(|_| Failed::Damaged)?;
        }
        if raw.turn != 1 {
            // SAFETY: only calls to Windows.
            source = unsafe { turned(&self.factory, &source, raw.turn) }
                .map_err(|_| Failed::TooLarge)?;
        }
        // Grey dots under a profile for colours are colours that happen to be grey.
        let gray = kind == Stored::Gray && space != b"RGB ";
        let fits = !inks && space == if gray { *b"GRAY" } else { *b"RGB " };
        Ok(Picture {
            size: self::size(&source)?,
            source,
            clear: kind == Stored::Clear,
            gray,
            profile: raw.profile.filter(|_| fits),
            notes: raw.notes,
            is_lossy: matches!(
                self.format,
                Format::Jpeg | Format::Heif | Format::WebP | Format::Raw
            ),
            turn: raw.turn,
            is_jpeg: self.format == Format::Jpeg,
            factory: self.factory.clone(),
            bytes: self.bytes.clone(),
        })
    }
}

/// As it is stored.
struct Raw {
    source: IWICBitmapSource,
    /// By the number EXIF has for it.
    turn: u16,
    notes: Option<IWICMetadataQueryReader>,
    profile: Option<Vec<u8>>,
}

/// Decoded here.
struct Dots {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    turn: u16,
    profile: Option<Vec<u8>>,
}

fn room(width: u32, height: u32) -> Result<usize> {
    let dots = u64::from(width) * u64::from(height);
    if dots > MAX_DOTS {
        return Err(Failed::TooLarge);
    }
    Ok(dots as usize * 4)
}

/// The first of its pictures, in its place.
fn gif(bytes: &[u8]) -> Result<Dots> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    let mut decoder = options.read_info(bytes).map_err(|_| Failed::Damaged)?;
    let (width, height) = (u32::from(decoder.width()), u32::from(decoder.height()));
    let mut rgba = vec![0; room(width, height)?];
    let frame = decoder.read_next_frame().map_err(|_| Failed::Damaged)?;
    let frame = frame.ok_or(Failed::Damaged)?;
    let (left, wide) = (usize::from(frame.left), usize::from(frame.width));
    let some = wide.min((width as usize).saturating_sub(left));
    let rows = rgba.chunks_exact_mut((width as usize * 4).max(1));
    let from = frame.buffer.chunks_exact((wide * 4).max(1));
    for (to, from) in rows.skip(usize::from(frame.top)).zip(from) {
        if some > 0 {
            to[left * 4..(left + some) * 4].copy_from_slice(&from[..some * 4]);
        }
    }
    Ok(Dots {
        width,
        height,
        rgba,
        turn: 1,
        profile: None,
    })
}

/// The first of its pictures, if it moves.
fn webp(bytes: &[u8]) -> Result<Dots> {
    let read = || -> std::result::Result<Dots, image_webp::DecodingError> {
        let mut decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes))?;
        let (width, height) = decoder.dimensions();
        let size = room(width, height).map_err(|_| image_webp::DecodingError::ImageTooLarge)?;
        let profile = decoder.icc_profile()?;
        let notes = decoder.exif_metadata()?;
        let is_clear = decoder.has_alpha();
        let mut dots = vec![0; if is_clear { size } else { size / 4 * 3 }];
        if decoder.is_animated() {
            decoder.read_frame(&mut dots)?;
        } else {
            decoder.read_image(&mut dots)?;
        }
        let rgba = if is_clear {
            dots
        } else {
            let dots = dots.as_chunks::<3>().0.iter();
            dots.flat_map(|&[r, g, b]| [r, g, b, 255]).collect()
        };
        Ok(Dots {
            width,
            height,
            rgba,
            turn: notes.as_deref().map_or(1, noted),
            profile,
        })
    };
    read().map_err(|e| match e {
        image_webp::DecodingError::ImageTooLarge => Failed::TooLarge,
        _ => Failed::Damaged,
    })
}

/// Which way is up, in EXIF: the entry 0x0112 of its first list.
pub fn noted(notes: &[u8]) -> u16 {
    let notes = Notes::of(notes.strip_prefix(b"Exif\0\0").unwrap_or(notes));
    let find = || {
        let list = notes.long(4)?;
        (0..usize::from(notes.short(list)?))
            .map(|n| list + 2 + 12 * n)
            .find(|at| notes.short(*at) == Some(0x0112))
            .and_then(|at| notes.short(at + 8))
    };
    find().filter(|n| (1..=8).contains(n)).unwrap_or(1)
}

/// Numbers as a TIFF has them, and with it EXIF.
struct Notes<'a> {
    bytes: &'a [u8],
    is_big: bool,
}

impl Notes<'_> {
    fn of(bytes: &[u8]) -> Notes<'_> {
        Notes {
            bytes,
            is_big: bytes.starts_with(b"MM"),
        }
    }

    fn short(&self, at: usize) -> Option<u16> {
        let two = self.bytes.get(at..)?.first_chunk()?;
        Some(match self.is_big {
            true => u16::from_be_bytes(*two),
            false => u16::from_le_bytes(*two),
        })
    }

    fn long(&self, at: usize) -> Option<usize> {
        let four = self.bytes.get(at..)?.first_chunk()?;
        Some(match self.is_big {
            true => u32::from_be_bytes(*four),
            false => u32::from_le_bytes(*four),
        } as usize)
    }
}

fn turn(notes: &IWICMetadataQueryReader) -> u16 {
    let mut value = PROPVARIANT::default();
    let name = HSTRING::from("System.Photo.Orientation");
    // SAFETY: the name outlives the call, and the value is there to be written to.
    let found = unsafe { notes.GetMetadataByName(&name, &mut value) };
    let number = found.ok().and_then(|()| u16::try_from(&value).ok());
    number.filter(|n| (1..=8).contains(n)).unwrap_or(1)
}

fn size(of: &IWICBitmapSource) -> Result<(u32, u32)> {
    let mut size = (0, 0);
    // SAFETY: writes the two numbers.
    let got = unsafe { of.GetSize(&mut size.0, &mut size.1) };
    if got.is_err() || size.0 == 0 || size.1 == 0 {
        return Err(Failed::Damaged);
    }
    Ok(size)
}

fn profile(factory: &IWICImagingFactory, frame: &IWICBitmapFrameDecode) -> Option<Vec<u8>> {
    // SAFETY: no more is written than there is room for.
    unsafe {
        let mut count = 0;
        frame.GetColorContexts(&mut [], &mut count).ok()?;
        let made: Com<Vec<_>> = (0..count)
            .map(|_| factory.CreateColorContext().map(Some))
            .collect();
        let mut all = made.ok()?;
        frame.GetColorContexts(&mut all, &mut count).ok()?;
        let is_profile =
            |c: &IWICColorContext| c.GetType().is_ok_and(|t| t == WICColorContextProfile);
        let one = all.into_iter().flatten().find(is_profile)?;
        let mut length = 0;
        let _ = one.GetProfileBytes(&mut [], &mut length);
        let mut bytes = vec![0; length as usize];
        one.GetProfileBytes(&mut bytes, &mut length).ok()?;
        Some(bytes)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stored {
    Gray,
    Colours,
    Clear,
    Inks,
}

/// # Safety
/// Only calls to Windows.
unsafe fn stored(factory: &IWICImagingFactory, from: &IWICBitmapSource) -> Com<Stored> {
    // SAFETY: nothing is written but what is given here.
    unsafe {
        let format = from.GetPixelFormat()?;
        let lists = [
            GUID_WICPixelFormat1bppIndexed,
            GUID_WICPixelFormat2bppIndexed,
            GUID_WICPixelFormat4bppIndexed,
            GUID_WICPixelFormat8bppIndexed,
        ];
        let inks = [
            GUID_WICPixelFormat32bppCMYK,
            GUID_WICPixelFormat64bppCMYK,
            GUID_WICPixelFormat40bppCMYKAlpha,
            GUID_WICPixelFormat80bppCMYKAlpha,
        ];
        let grays = [
            GUID_WICPixelFormatBlackWhite,
            GUID_WICPixelFormat2bppGray,
            GUID_WICPixelFormat4bppGray,
            GUID_WICPixelFormat8bppGray,
            GUID_WICPixelFormat16bppGray,
        ];
        if inks.contains(&format) {
            return Ok(Stored::Inks);
        }
        if grays.contains(&format) {
            return Ok(Stored::Gray);
        }
        let clear = if lists.contains(&format) {
            let list = factory.CreatePalette()?;
            from.CopyPalette(&list)?;
            list.HasAlpha()?.as_bool()
        } else {
            let info: IWICPixelFormatInfo2 = factory.CreateComponentInfo(&format)?.cast()?;
            info.SupportsTransparency()?.as_bool()
        };
        Ok(if clear {
            Stored::Clear
        } else {
            Stored::Colours
        })
    }
}

/// # Safety
/// Only calls to Windows.
unsafe fn without_inks(
    factory: &IWICImagingFactory,
    from: &IWICBitmapSource,
    profile: Option<&[u8]>,
) -> Com<IWICBitmapSource> {
    // SAFETY: what is made is owned here.
    unsafe {
        if let Some(profile) = profile {
            let (is, to) = (factory.CreateColorContext()?, factory.CreateColorContext()?);
            is.InitializeFromMemory(profile)?;
            const SRGB: u32 = 1;
            to.InitializeFromExifColorSpace(SRGB)?;
            let made = factory.CreateColorTransformer()?;
            if made
                .Initialize(from, &is, &to, &GUID_WICPixelFormat24bppBGR)
                .is_ok()
            {
                return made.cast();
            }
        }
        WICConvertBitmapSource(&GUID_WICPixelFormat24bppBGR, from)
    }
}

/// # Safety
/// Only calls to Windows.
unsafe fn turned(
    factory: &IWICImagingFactory,
    from: &IWICBitmapSource,
    turn: u16,
) -> Com<IWICBitmapSource> {
    let both = |turn: WICBitmapTransformOptions| {
        WICBitmapTransformOptions(turn.0 | WICBitmapTransformFlipHorizontal.0)
    };
    let how = match turn {
        2 => WICBitmapTransformFlipHorizontal,
        3 => WICBitmapTransformRotate180,
        4 => WICBitmapTransformFlipVertical,
        5 => both(WICBitmapTransformRotate270),
        6 => WICBitmapTransformRotate90,
        7 => both(WICBitmapTransformRotate90),
        8 => WICBitmapTransformRotate270,
        _ => return Ok(from.clone()),
    };
    // SAFETY: what is made is owned here.
    unsafe {
        // Its rows are columns now: from the file, each of them would take the whole picture.
        let held = factory.CreateBitmapFromSource(from, WICBitmapCacheOnLoad)?;
        let made = factory.CreateBitmapFlipRotator()?;
        made.Initialize(&held, how)?;
        made.cast()
    }
}

/// # Safety
/// Only calls to Windows.
unsafe fn on_screen(
    factory: &IWICImagingFactory,
    from: &IWICBitmapSource,
    profile: &[u8],
    clear: bool,
) -> Com<IWICBitmapSource> {
    let kind = match clear {
        true => GUID_WICPixelFormat32bppBGRA,
        false => GUID_WICPixelFormat24bppBGR,
    };
    // SAFETY: what is made is owned here.
    unsafe {
        let (is, to) = (factory.CreateColorContext()?, factory.CreateColorContext()?);
        is.InitializeFromMemory(profile)?;
        const SRGB: u32 = 1;
        to.InitializeFromExifColorSpace(SRGB)?;
        let made = factory.CreateColorTransformer()?;
        let from = WICConvertBitmapSource(&kind, from)?;
        made.Initialize(&from, &is, &to, &kind)?;
        made.cast()
    }
}

/// # Safety
/// Only calls to Windows.
unsafe fn resized(
    factory: &IWICImagingFactory,
    from: &IWICBitmapSource,
    (width, height): (u32, u32),
) -> Com<IWICBitmapSource> {
    // SAFETY: what is made is owned here.
    unsafe {
        let made = factory.CreateBitmapScaler()?;
        made.Initialize(
            from,
            width,
            height,
            WICBitmapInterpolationModeHighQualityCubic,
        )?;
        made.cast()
    }
}

/// Each dot of `to` from the four of `from` around the place it comes from. The sides are those of `from`, then of `to`.
fn tilt(
    from: &[u8],
    to: &mut [u8],
    [width, height, wide, high]: [usize; 4],
    (sin, cos): (f32, f32),
) {
    let from = from.as_chunks::<4>().0;
    let dot = |x: isize, y: isize| {
        let is_in = (0..width as isize).contains(&x) && (0..height as isize).contains(&y);
        match is_in {
            true => from[y as usize * width + x as usize],
            false => [0; 4],
        }
    };
    let half = |side: usize| side as f32 / 2.0;
    for (y, row) in to.chunks_exact_mut(wide * 4).take(high).enumerate() {
        let y = y as f32 + 0.5 - half(high);
        for (x, to) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = x as f32 + 0.5 - half(wide);
            let from_x = x * cos + y * sin + half(width) - 0.5;
            let from_y = y * cos - x * sin + half(height) - 0.5;
            let (left, top) = (from_x.floor(), from_y.floor());
            let (right, down) = (from_x - left, from_y - top);
            let (left, top) = (left as isize, top as isize);
            let four = [
                (dot(left, top), (1.0 - right) * (1.0 - down)),
                (dot(left + 1, top), right * (1.0 - down)),
                (dot(left, top + 1), (1.0 - right) * down),
                (dot(left + 1, top + 1), right * down),
            ];
            for (n, to) in to.iter_mut().enumerate() {
                let sum: f32 = four.iter().map(|(d, part)| f32::from(d[n]) * part).sum();
                *to = (sum + 0.5) as u8;
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Coded {
    Png,
    Jpeg,
    Heif,
}

/// How the dots are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Write {
    Gray,
    Colours,
    Clear,
    /// What can be seen through shows white.
    OnWhite,
    /// The same, with a byte for nothing after each. A HEIC is written of no others.
    Wide,
    /// Only how much can be seen through.
    OnlyClear,
    /// Without that.
    NotClear,
}

impl Write {
    fn read(self) -> (GUID, usize) {
        match self {
            Write::Gray => (GUID_WICPixelFormat8bppGray, 1),
            Write::Colours => (GUID_WICPixelFormat24bppBGR, 3),
            _ => (GUID_WICPixelFormat32bppBGRA, 4),
        }
    }

    fn written(self) -> (GUID, usize) {
        match self {
            Write::Gray | Write::OnlyClear => (GUID_WICPixelFormat8bppGray, 1),
            Write::Clear => (GUID_WICPixelFormat32bppBGRA, 4),
            Write::Wide => (GUID_WICPixelFormat32bppBGR, 4),
            _ => (GUID_WICPixelFormat24bppBGR, 3),
        }
    }

    /// The same rows, no longer than they were.
    fn make(self, dots: &mut [u8]) {
        let count = dots.len() / 4;
        let white = |c: u8, a: u8| {
            let (c, a) = (u32::from(c), u32::from(a));
            ((c * a + 255 * (255 - a) + 127) / 255) as u8
        };
        for n in 0..count {
            let [b, g, r, a] = [0, 1, 2, 3].map(|i| dots[n * 4 + i]);
            match self {
                Write::OnlyClear => dots[n] = a,
                Write::NotClear => dots[n * 3..n * 3 + 3].copy_from_slice(&[b, g, r]),
                Write::OnWhite => {
                    let on = [b, g, r].map(|c| white(c, a));
                    dots[n * 3..n * 3 + 3].copy_from_slice(&on);
                }
                Write::Wide => {
                    let on = [b, g, r].map(|c| white(c, a));
                    dots[n * 4..n * 4 + 3].copy_from_slice(&on);
                }
                Write::Gray | Write::Colours | Write::Clear => return,
            }
        }
    }
}

pub struct Picture {
    source: IWICBitmapSource,
    /// The right way up.
    pub size: (u32, u32),
    pub clear: bool,
    pub gray: bool,
    /// Of the colours as they are written.
    pub profile: Option<Vec<u8>>,
    notes: Option<IWICMetadataQueryReader>,
    /// It lost something when it was made, and loses no more that is seen as a good JPEG.
    pub is_lossy: bool,
    turn: u16,
    is_jpeg: bool,
    factory: IWICImagingFactory,
    /// Windows reads from these until all above are gone.
    bytes: Arc<Box<[u8]>>,
}

impl Picture {
    /// If it is a JPEG that can be put into a PDF as it is: what has to be known of it, itself, and which way is up in it.
    pub fn as_it_is(&self) -> Option<(Jpeg, Vec<u8>, u16)> {
        let jpeg = self.is_jpeg.then(|| Jpeg::of(&self.bytes))??;
        // Those for print are turned into colours for a screen, as everywhere here.
        let is_plain = jpeg.bits == 8 && matches!(jpeg.parts, 1 | 3);
        is_plain.then(|| (jpeg, bare(&self.bytes), self.turn))
    }

    /// In so many hundredths of its width and height.
    pub fn scaled(self, percent: u16) -> Result<Picture> {
        let part = |side: u32| {
            let side = (u64::from(side) * u64::from(percent) + 50) / 100;
            side.clamp(1, u32::MAX.into()) as u32
        };
        let size = (part(self.size.0), part(self.size.1));
        self.sized(size)
    }

    pub fn sized(mut self, size: (u32, u32)) -> Result<Picture> {
        room(size.0, size.1)?;
        // SAFETY: only calls to Windows.
        let made = unsafe {
            self.held_dots()
                .and_then(|dots| resized(&self.factory, &dots, size))
        };
        self.source = made.map_err(|_| Failed::TooLarge)?;
        self.size = self::size(&self.source)?;
        Ok(self)
    }

    /// So many degrees to the right. What is not a quarter leaves corners that can be seen through.
    pub fn turned(mut self, degrees: u16) -> Result<Picture> {
        let turn = match degrees % 360 {
            0 => return Ok(self),
            90 => 6,
            180 => 3,
            270 => 8,
            _ => return self.tilted(degrees),
        };
        // SAFETY: only calls to Windows.
        let made = unsafe { turned(&self.factory, &self.source, turn) };
        self.source = made.map_err(|_| Failed::TooLarge)?;
        self.size = self::size(&self.source)?;
        Ok(self)
    }

    fn tilted(mut self, degrees: u16) -> Result<Picture> {
        let (width, height) = self.size;
        let (sin, cos) = f64::from(degrees).to_radians().sin_cos();
        let (w, h) = (f64::from(width), f64::from(height));
        // A little less, or what is just not whole would be a row of nothing.
        let side = |a: f64, b: f64| (a.abs() + b.abs() - 1e-6).ceil().max(1.0) as u32;
        let (wide, high) = (side(w * cos, h * sin), side(w * sin, h * cos));
        let room = room(wide, high)?;
        let mut from = vec![0; self::room(width, height)?];
        // SAFETY: there is room for all rows, and Windows copies the bytes it is given.
        let made = unsafe {
            let dots = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &self.source);
            let dots = dots.map_err(|_| Failed::Damaged)?;
            dots.CopyPixels(std::ptr::null(), width * 4, &mut from)
                .map_err(|_| Failed::Damaged)?;
            let mut to = vec![0; room];
            let size = [width, height, wide, high].map(|n| n as usize);
            tilt(&from, &mut to, size, (sin as f32, cos as f32));
            let kind = &GUID_WICPixelFormat32bppPBGRA;
            self.factory
                .CreateBitmapFromMemory(wide, high, kind, wide * 4, &to)
        };
        self.source = made.and_then(|m| m.cast()).map_err(|_| Failed::TooLarge)?;
        self.size = (wide, high);
        // Its dots have colours now, for which one of greys is not.
        if self.gray {
            (self.gray, self.profile) = (false, None);
        }
        self.clear = true;
        Ok(self)
    }

    fn rgba_source(&self) -> Result<IWICBitmapSource> {
        let kind = GUID_WICPixelFormat32bppRGBA;
        // SAFETY: only calls to Windows.
        unsafe {
            // Greys are the same in all of them, or as near as it matters.
            let profile = self.profile.as_deref().filter(|_| !self.gray);
            let on_screen = profile.map(|p| on_screen(&self.factory, &self.source, p, self.clear));
            // One that Windows does not take is not worth to lose the picture for.
            let source = on_screen.and_then(|made| made.ok());
            WICConvertBitmapSource(&kind, source.as_ref().unwrap_or(&self.source))
                .map_err(|_| Failed::Damaged)
        }
    }

    /// The same colours as `rgba`, one row at a time from the top.
    pub fn rgba_rows(&self, mut with: impl FnMut(&[[u8; 4]])) -> Result<()> {
        let (width, height) = self.size;
        room(width, height)?;
        let source = self.rgba_source()?;
        let row = width as usize * 4;
        let rows = ((PIECE / row) as u32).clamp(1, height);
        let mut piece = vec![0; row * rows as usize];
        let mut y = 0;
        while y < height {
            let rows = rows.min(height - y);
            let rect = WICRect {
                X: 0,
                Y: y as i32,
                Width: width as i32,
                Height: rows as i32,
            };
            let piece = &mut piece[..row * rows as usize];
            // SAFETY: the slice holds exactly the requested rows of RGBA.
            unsafe { source.CopyPixels(&rect, row as u32, piece) }.map_err(|_| Failed::Damaged)?;
            for line in piece.chunks_exact(row) {
                with(line.as_chunks::<4>().0);
            }
            y += rows;
        }
        Ok(())
    }

    /// All dots in the colours of a screen, with how much is seen of each.
    pub fn rgba(&self) -> Result<Vec<u8>> {
        let (width, height) = self.size;
        let mut dots = vec![0; room(width, height)?];
        let source = self.rgba_source()?;
        // SAFETY: there is room for all rows.
        unsafe { source.CopyPixels(std::ptr::null(), width * 4, &mut dots) }
            .map_err(|_| Failed::Damaged)?;
        Ok(dots)
    }

    /// Decode once for one icon. Each size is scaled from the original dots.
    pub fn squares(&self) -> Result<impl Fn(u32) -> Result<Picture> + '_> {
        // SAFETY: only calls to Windows.
        let dots = unsafe { self.held_dots() }.map_err(|_| Failed::TooLarge)?;
        Ok(move |side| self.square(&dots, side))
    }

    /// In the middle of a square of this side, with nothing beside it.
    fn square(&self, dots: &IWICBitmapSource, side: u32) -> Result<Picture> {
        let long = self.size.0.max(self.size.1);
        let part =
            |n: u32| (u64::from(n) * u64::from(side) + u64::from(long) / 2) / u64::from(long);
        let (wide, high) = (
            part(self.size.0).max(1) as u32,
            part(self.size.1).max(1) as u32,
        );
        // SAFETY: only calls to Windows.
        let small = unsafe { resized(&self.factory, dots, (wide, high)) };
        let small = self.with(
            small.map_err(|_| Failed::TooLarge)?,
            (wide, high),
            self.clear,
        );
        let from = small.rgba()?;
        let mut all = vec![0; room(side, side)?];
        let (left, top) = ((side - wide) as usize / 2, (side - high) as usize / 2);
        let rows = all.chunks_exact_mut(side as usize * 4).skip(top);
        for (to, from) in rows.zip(from.chunks_exact(wide as usize * 4)) {
            to[left * 4..left * 4 + from.len()].copy_from_slice(from);
        }
        self.on_screen(&all, (side, side), true)
    }

    /// The same in the colours of a screen, for what is not to say in which they are.
    pub fn plain(self) -> Result<Picture> {
        if self.profile.is_none() {
            return Ok(self);
        }
        let mut plain = self.on_screen(&self.rgba()?, self.size, self.clear)?;
        plain.gray = self.gray;
        Ok(plain)
    }

    /// Of dots that were never in a file.
    pub fn of_dots(dots: &[u8], size: (u32, u32), clear: bool) -> Result<Picture> {
        if size.0 == 0 || size.1 == 0 || dots.len() != room(size.0, size.1)? {
            return Err(Failed::Damaged);
        }
        let factory = factory().map_err(|_| Failed::Unknown)?;
        // SAFETY: Windows is told how many bytes there are, and copies them.
        let made = unsafe {
            let kind = &GUID_WICPixelFormat32bppRGBA;
            factory.CreateBitmapFromMemory(size.0, size.1, kind, size.0 * 4, dots)
        };
        Ok(Picture {
            source: made.and_then(|m| m.cast()).map_err(|_| Failed::TooLarge)?,
            size,
            clear,
            gray: false,
            profile: None,
            notes: None,
            is_lossy: false,
            turn: 1,
            is_jpeg: false,
            factory,
            bytes: Arc::default(),
        })
    }

    /// Of dots as `rgba` gives them.
    pub fn on_screen(&self, dots: &[u8], size: (u32, u32), clear: bool) -> Result<Picture> {
        // SAFETY: Windows is told how many bytes there are, and copies them.
        let made = unsafe {
            let kind = &GUID_WICPixelFormat32bppRGBA;
            self.factory
                .CreateBitmapFromMemory(size.0, size.1, kind, size.0 * 4, dots)
        };
        let made = made.and_then(|m| m.cast()).map_err(|_| Failed::TooLarge)?;
        let mut made = self.with(made, size, clear);
        (made.profile, made.gray) = (None, false);
        Ok(made)
    }

    /// Other dots, and all else as it is.
    fn with(&self, source: IWICBitmapSource, size: (u32, u32), clear: bool) -> Picture {
        Picture {
            source,
            size,
            clear,
            gray: self.gray,
            profile: self.profile.clone(),
            notes: self.notes.clone(),
            is_lossy: self.is_lossy,
            turn: 1,
            is_jpeg: false,
            factory: self.factory.clone(),
            bytes: self.bytes.clone(),
        }
    }

    /// In memory, as they can be reckoned with: a colour counts for as much as is seen of it.
    ///
    /// # Safety
    /// Only calls to Windows.
    unsafe fn held_dots(&self) -> Com<IWICBitmapSource> {
        let kind = match (self.clear, self.gray) {
            (true, _) => GUID_WICPixelFormat32bppPBGRA,
            (_, true) => GUID_WICPixelFormat8bppGray,
            _ => GUID_WICPixelFormat24bppBGR,
        };
        // SAFETY: what is made is owned here.
        unsafe {
            let dots = WICConvertBitmapSource(&kind, &self.source)?;
            let held = self
                .factory
                .CreateBitmapFromSource(&dots, WICBitmapCacheOnLoad)?;
            held.cast()
        }
    }

    /// As a PNG, a JPEG or a HEIC.
    pub fn save(&self, to: To, path: &Path, go: &Go) -> Result<()> {
        let coded = match to {
            To::Jpg => Coded::Jpeg,
            To::Heic => Coded::Heif,
            _ => Coded::Png,
        };
        // SAFETY: the name outlives the call.
        let stream = unsafe {
            let made = self.factory.CreateStream().map_err(file)?;
            made.InitializeFromFilename(&HSTRING::from(path), GENERIC_READ.0 | GENERIC_WRITE.0)
                .map_err(file)?;
            made
        };
        let how = match (to, self.gray, self.clear) {
            (To::Heic, ..) => Write::Wide,
            (_, true, _) => Write::Gray,
            (To::Jpg, _, true) => Write::OnWhite,
            (_, _, true) => Write::Clear,
            _ => Write::Colours,
        };
        // SAFETY: only calls to Windows.
        unsafe {
            self.write(
                &stream.cast().map_err(file)?,
                coded,
                how,
                self.notes.as_ref(),
                go,
            )
        }
    }

    /// As a PNG or a JPEG in memory, for a PDF: its colours, or how much can be seen through. Not where and with what it was
    /// taken.
    pub fn held(&self, jpeg: bool, only_clear: bool) -> Result<Vec<u8>> {
        let how = match (only_clear, self.gray, self.clear) {
            (true, ..) => Write::OnlyClear,
            (_, true, _) => Write::Gray,
            (_, _, true) => Write::NotClear,
            _ => Write::Colours,
        };
        self.in_memory(jpeg, how)
    }

    /// The same with all that can be seen through in it.
    pub fn whole(&self, jpeg: bool) -> Result<Vec<u8>> {
        let how = match (self.gray, self.clear) {
            (true, _) => Write::Gray,
            (_, true) if jpeg => Write::OnWhite,
            (_, true) => Write::Clear,
            _ => Write::Colours,
        };
        self.in_memory(jpeg, how)
    }

    fn in_memory(&self, jpeg: bool, how: Write) -> Result<Vec<u8>> {
        let coded = if jpeg { Coded::Jpeg } else { Coded::Png };
        let never = std::sync::atomic::AtomicBool::new(false);
        // SAFETY: the memory is the stream's own, and no more is read than there is room for.
        unsafe {
            let stream = CreateStreamOnHGlobal(Default::default(), true).map_err(file)?;
            self.write(&stream, coded, how, None, &Go(&never))?;
            let mut length = 0;
            stream
                .Seek(0, STREAM_SEEK_END, Some(&mut length))
                .map_err(file)?;
            stream.Seek(0, STREAM_SEEK_SET, None).map_err(file)?;
            let mut bytes = vec![0_u8; length as usize];
            let mut got = 0;
            stream
                .Read(bytes.as_mut_ptr().cast(), length as u32, Some(&mut got))
                .ok()
                .map_err(file)?;
            bytes.truncate(got as usize);
            Ok(bytes)
        }
    }

    /// # Safety
    /// Only calls to Windows.
    unsafe fn write(
        &self,
        to: &IStream,
        coded: Coded,
        how: Write,
        notes: Option<&IWICMetadataQueryReader>,
        go: &Go,
    ) -> Result<()> {
        let (width, height) = self.size;
        let jpeg = coded == Coded::Jpeg;
        if jpeg && width.max(height) > MAX_JPEG {
            return Err(Failed::TooLarge);
        }
        let (read, each) = how.read();
        let (mut written, each_written) = how.written();
        // SAFETY: the rows are of the picture, and there is room for them.
        unsafe {
            let source =
                WICConvertBitmapSource(&read, &self.source).map_err(|_| Failed::Damaged)?;
            let kind = match coded {
                Coded::Jpeg => GUID_ContainerFormatJpeg,
                Coded::Png => GUID_ContainerFormatPng,
                Coded::Heif => GUID_ContainerFormatHeif,
            };
            let encoder = self.factory.CreateEncoder(&kind, &GUID::zeroed());
            let encoder = encoder.map_err(|e| match coded {
                // For this one Windows needs an extension.
                Coded::Heif => Failed::NoHeif,
                _ => file(e),
            })?;
            encoder
                .Initialize(to, WICBitmapEncoderNoCache)
                .map_err(file)?;
            let (mut frame, mut options) = (None, None);
            encoder
                .CreateNewFrame(&mut frame, &mut options)
                .map_err(file)?;
            let frame: IWICBitmapFrameEncode = frame.ok_or_else(|| file(E_FAIL.into()))?;
            if let (true, Some(options)) = (jpeg, &options) {
                set(options, "ImageQuality", VARIANT::from(QUALITY)).map_err(file)?;
                let whole = WICJpegYCrCbSubsampling444.0 as u8;
                set(options, "JpegYCrCbSubsampling", VARIANT::from(whole)).map_err(file)?;
            }
            frame.Initialize(options.as_ref()).map_err(file)?;
            frame.SetSize(width, height).map_err(file)?;
            let asked = written;
            frame.SetPixelFormat(&mut written).map_err(file)?;
            if written != asked {
                return Err(file(E_FAIL.into()));
            }
            let (mut x, mut y) = (0.0, 0.0);
            if self.source.GetResolution(&mut x, &mut y).is_ok() && x > 1.0 && y > 1.0 {
                let _ = frame.SetResolution(x, y);
            }
            if let (Some(profile), true) = (&self.profile, how != Write::OnlyClear) {
                let context = self.factory.CreateColorContext().map_err(file)?;
                // One that Windows does not take is not worth to lose the picture for.
                if context.InitializeFromMemory(profile).is_ok() {
                    let _ = frame.SetColorContexts(&[Some(context)]);
                }
            }
            if let (true, Some(notes)) = (jpeg, notes) {
                if let Ok(to) = frame.GetMetadataQueryWriter() {
                    note(notes, &to);
                }
            }
            let row = width as usize * each;
            let rows = ((PIECE / row) as u32).clamp(1, height);
            let mut piece = vec![0_u8; row * rows as usize];
            let mut y = 0;
            while y < height {
                go.on()?;
                let rows = rows.min(height - y);
                let rect = WICRect {
                    X: 0,
                    Y: y as i32,
                    Width: width as i32,
                    Height: rows as i32,
                };
                let piece = &mut piece[..row * rows as usize];
                source
                    .CopyPixels(&rect, row as u32, piece)
                    .map_err(|_| Failed::Damaged)?;
                // All rows are one after the other, before and after it.
                how.make(piece);
                let row = width as usize * each_written;
                frame
                    .WritePixels(rows, row as u32, &piece[..row * rows as usize])
                    .map_err(file)?;
                y += rows;
            }
            frame.Commit().map_err(file)?;
            encoder.Commit().map_err(file)?;
        }
        Ok(())
    }
}

fn file(error: windows::core::Error) -> Failed {
    Failed::File(error.into())
}

/// # Safety
/// Only calls to Windows.
unsafe fn set(options: &IPropertyBag2, name: &str, value: VARIANT) -> Com<()> {
    let mut name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let which = PROPBAG2 {
        pstrName: PWSTR(name.as_mut_ptr()),
        ..PROPBAG2::default()
    };
    // SAFETY: the name ends with a zero and outlives the call.
    unsafe { options.Write(1, &which, &value) }
}

/// Who took it with what, when, where and how: nothing that is about the file it was in.
fn note(from: &IWICMetadataQueryReader, to: &IWICMetadataQueryWriter) {
    // The text about it, camera, program, day, who, whose.
    const ABOUT: [u16; 8] = [270, 271, 272, 305, 306, 315, 316, 33432];
    // What a camera keeps for itself, by places in the old file; the size; a list that is not taken along.
    const NOT: [u16; 4] = [37500, 40962, 40963, 40965];
    let copy = |from: &IWICMetadataQueryReader, path: &str, wanted: &dyn Fn(u16) -> bool| {
        for name in names(from) {
            let number = name
                .strip_prefix("/{ushort=")
                .and_then(|n| n.strip_suffix('}'));
            if !number.and_then(|n| n.parse().ok()).is_some_and(wanted) {
                continue;
            }
            let mut value = PROPVARIANT::default();
            let as_new = HSTRING::from(format!("/app1/ifd{path}{name}"));
            // SAFETY: the names outlive the calls, and the value is there to be written to.
            unsafe {
                if from
                    .GetMetadataByName(&HSTRING::from(name), &mut value)
                    .is_ok()
                {
                    let _ = to.SetMetadataByName(&as_new, &value);
                }
            }
        }
    };
    // It is there in a JPEG, and here in all others.
    let Some(list) = inside(from, "/app1/ifd").or_else(|| inside(from, "/ifd")) else {
        return;
    };
    copy(&list, "", &|n| ABOUT.contains(&n));
    if let Some(exif) = inside(&list, "/exif") {
        copy(&exif, "/exif", &|n| !NOT.contains(&n));
    }
    if let Some(gps) = inside(&list, "/gps") {
        copy(&gps, "/gps", &|_| true);
    }
}

fn inside(from: &IWICMetadataQueryReader, name: &str) -> Option<IWICMetadataQueryReader> {
    let mut value = PROPVARIANT::default();
    // SAFETY: the name outlives the call, and the value is there to be written to.
    unsafe { from.GetMetadataByName(&HSTRING::from(name), &mut value) }.ok()?;
    windows::core::IUnknown::try_from(&value).ok()?.cast().ok()
}

fn names(of: &IWICMetadataQueryReader) -> Vec<String> {
    let mut all = Vec::new();
    // SAFETY: each name is Windows' until it is freed, once it was read.
    unsafe {
        let Ok(names) = of.GetEnumerator() else {
            return all;
        };
        loop {
            let mut one = [PWSTR::null()];
            let mut count = 0;
            if names.Next(&mut one, Some(&mut count)) != S_OK || count == 0 {
                return all;
            }
            if let Ok(name) = PCWSTR(one[0].0).to_string() {
                all.push(name);
            }
            CoTaskMemFree(Some(one[0].0.cast()));
        }
    }
}

/// What the head of a JPEG says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Jpeg {
    pub width: u32,
    pub height: u32,
    pub bits: u8,
    pub parts: u8,
}

impl Jpeg {
    /// None when it makes no sense or has no end.
    pub fn of(bytes: &[u8]) -> Option<Jpeg> {
        let mut found = None;
        let ends = jpeg_parts(bytes, |marker, part| {
            // The rest of these numbers are kinds nobody uses.
            if let (0xC0..=0xC2, &[_, _, _, _, bits, h, h2, w, w2, parts, ..]) = (marker, part) {
                found = Some(Jpeg {
                    width: u16::from_be_bytes([w, w2]).into(),
                    height: u16::from_be_bytes([h, h2]).into(),
                    bits,
                    parts,
                });
            }
        });
        found.filter(|_| ends)
    }
}

/// The picture itself, without where and with what it was taken, smaller ones of it, or what a phone adds behind it.
fn bare(jpeg: &[u8]) -> Vec<u8> {
    let mut bare = vec![0xFF, 0xD8];
    jpeg_parts(jpeg, |marker, part| {
        // How its colours are meant is in these two.
        if !matches!(marker, 0xE1..=0xED | 0xEF | 0xFE) {
            bare.extend(part);
        }
    });
    bare
}

/// Each part with its marker, the dots with that before them. Whether it has an end.
pub fn jpeg_parts(bytes: &[u8], mut each: impl FnMut(u8, &[u8])) -> bool {
    let mut at = 2;
    while let Some(&[one, marker]) = bytes.get(at..at + 2) {
        // Fill bytes, and what others skip as well.
        if one != 0xFF || matches!(marker, 0x00 | 0x01 | 0xFF | 0xD0..=0xD8) {
            at += 1;
            continue;
        }
        if marker == 0xD9 {
            each(marker, &bytes[at..at + 2]);
            return true;
        }
        let Some(&[high, low]) = bytes.get(at + 2..at + 4) else {
            return false;
        };
        let mut end = at + 2 + usize::from(u16::from_be_bytes([high, low]));
        if marker == 0xDA {
            let dots = bytes.get(end..).unwrap_or_default();
            let next = dots
                .windows(2)
                .position(|two| two[0] == 0xFF && !matches!(two[1], 0x00 | 0xFF | 0xD0..=0xD7));
            end += next.unwrap_or(dots.len());
        }
        let Some(part) = bytes.get(at..end) else {
            return false;
        };
        each(marker, part);
        at = end;
    }
    false
}

pub fn png_part<'a>(bytes: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    let mut at = 8;
    loop {
        let head = bytes.get(at..at + 8)?;
        let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        if head[4..] == *name {
            return bytes.get(at + 8..at + 8 + length);
        }
        at = at + length + 12;
    }
}

/// Whether all its pages are there: Windows says nothing of one that is not.
fn tiff_ends(bytes: &[u8]) -> bool {
    let notes = Notes::of(bytes);
    let mut list = notes.long(4);
    // Some lead back to one before, and are looked at anyway.
    for _ in 0..u16::MAX {
        let Some(at) = list else {
            return false;
        };
        if at == 0 {
            return true;
        }
        let count = notes.short(at);
        list = count.and_then(|n| notes.long(at + 2 + 12 * usize::from(n)));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_keeps_the_original_buffer_alive_for_windows() {
        let bytes = include_bytes!("../../../testdata/progressive.jpg").to_vec();
        let original = bytes.as_ptr();
        let pictures = of_bytes(bytes).unwrap();
        let picture = pictures.open(0).unwrap();
        drop(pictures);

        assert_eq!(picture.bytes.as_ptr(), original);
        let png = picture.held(false, false).unwrap();
        let decoded = image::load_from_memory(&png).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (480, 360));
    }
}
