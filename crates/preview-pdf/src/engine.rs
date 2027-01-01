//! Windows' own PDF renderer (`Windows.Data.Pdf`), on a thread of its own. It reads through a stream that asks the thread
//! that has the file; so nothing is read but by that one, and nothing is written anywhere.

use std::cell::RefCell;
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};

use safe_read::source::Fault;
use safe_read::Kept;
use windows::core::{implement, Interface, Ref, Result, HRESULT, HSTRING};
use windows::Data::Pdf::{PdfDocument, PdfPage};
use windows::Storage::Streams::IRandomAccessStream;
use windows::Win32::Foundation::{E_ACCESSDENIED, E_FAIL, E_NOTIMPL, HMODULE, S_FALSE, S_OK};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGIDevice3};
use windows::Win32::System::Com::*;
use windows::Win32::System::WinRT::Pdf::{
    IPdfRendererNative, PdfCreateRenderer, PDF_RENDER_PARAMS,
};
use windows::Win32::System::WinRT::*;

use crate::crypt::Wide;
use crate::file::Bytes;
use crate::part::{Draw, WIDE};
use crate::single::{Piece, Single};
use safe_read::worker::MAX_PART;

/// How many dots are drawn at once. The whole of a page on a usual screen is less.
const BAND: u32 = 4 << 20;
/// The most Windows gets with one word.
const READ: usize = 1 << 20;

/// A page as a file.
pub struct Book {
    pub single: Single,
    pub kept: Option<Kept>,
    /// What it may be opened with, one after the other.
    pub words: Vec<Wide>,
}

enum Task {
    /// Opens it, and the only page it has.
    Open(Book),
    Draw(Draw),
}

enum Event {
    Read(u64, usize, Sender<Option<Vec<u8>>>),
    Dots(Vec<u8>),
    /// The task is done, or cannot be.
    Done(bool),
}

pub struct Engine {
    tasks: Sender<Task>,
    events: Receiver<Event>,
}

/// Windows cannot do it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct No;

impl Engine {
    pub fn start() -> std::result::Result<Engine, No> {
        let (tasks, asked) = channel();
        let (tell, events) = sync_channel(4);
        let thread = std::thread::Builder::new().name("pdf".into());
        let done = thread.spawn(move || work(&asked, &tell));
        done.map_err(|_| No)?;
        Ok(Engine { tasks, events })
    }

    pub fn open(
        &self,
        book: Book,
        from: &mut dyn Bytes,
    ) -> std::result::Result<std::result::Result<(), No>, Fault> {
        self.have(Task::Open(book), from, &mut |_| {})
    }

    /// Hands over the dots row by row, in pieces no longer than a part may be.
    pub fn draw(
        &self,
        draw: Draw,
        from: &mut dyn Bytes,
        out: &mut dyn FnMut(&[u8]),
    ) -> std::result::Result<std::result::Result<(), No>, Fault> {
        self.have(Task::Draw(draw), from, out)
    }

    fn have(
        &self,
        task: Task,
        from: &mut dyn Bytes,
        out: &mut dyn FnMut(&[u8]),
    ) -> std::result::Result<std::result::Result<(), No>, Fault> {
        if self.tasks.send(task).is_err() {
            return Ok(Err(No));
        }
        loop {
            match self.events.recv() {
                Ok(Event::Read(at, length, to)) => {
                    let mut bytes = vec![0; length];
                    let got = from.read_at(at, &mut bytes)?;
                    bytes.truncate(got);
                    let _ = to.send(Some(bytes));
                }
                Ok(Event::Dots(dots)) => out(&dots),
                Ok(Event::Done(true)) => return Ok(Ok(())),
                Ok(Event::Done(false)) | Err(_) => return Ok(Err(No)),
            }
        }
    }
}

/// What Windows sees of the file.
#[implement(IStream)]
struct Stream {
    book: Arc<Single>,
    kept: Option<Kept>,
    at: Mutex<u64>,
    ask: SyncSender<Event>,
}

impl Stream_Impl {
    /// One piece from there on. None if it cannot be read.
    fn piece(&self, at: u64, most: usize) -> Option<Vec<u8>> {
        let (start, length, at) = match self.book.find(at)? {
            (Piece::Own(bytes), at) => {
                let rest = &bytes[at as usize..];
                return Some(rest[..rest.len().min(most)].to_vec());
            }
            (Piece::There(start, length), at) => (start, length, at),
        };
        let most = (length - at).min(most.min(READ) as u64) as usize;
        if let Some(kept) = &self.kept {
            let mut bytes = vec![0; most];
            let got = kept.read(start + at, &mut bytes);
            if got > 0 {
                bytes.truncate(got);
                return Some(bytes);
            }
        }
        let (to, answer) = channel();
        self.ask.send(Event::Read(start + at, most, to)).ok()?;
        // What is not there any more is no end of it.
        answer.recv().ok()?.filter(|bytes| !bytes.is_empty())
    }
}

impl ISequentialStream_Impl for Stream_Impl {
    fn Read(&self, to: *mut core::ffi::c_void, length: u32, read: *mut u32) -> HRESULT {
        let mut at = self.at.lock().unwrap_or_else(PoisonError::into_inner);
        let (length, mut got) = (length as usize, 0);
        while got < length && *at < self.book.size {
            let Some(bytes) = self.piece(*at, length - got) else {
                return E_FAIL;
            };
            // SAFETY: there is room for `length` bytes, and no piece is longer than what is left of that.
            unsafe {
                let to = to.cast::<u8>().add(got);
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
            }
            got += bytes.len();
            *at += bytes.len() as u64;
        }
        if !read.is_null() {
            // SAFETY: it is there to be written to.
            unsafe { *read = got as u32 };
        }
        if got < length {
            S_FALSE
        } else {
            S_OK
        }
    }

    fn Write(&self, _: *const core::ffi::c_void, _: u32, _: *mut u32) -> HRESULT {
        E_ACCESSDENIED
    }
}

impl IStream_Impl for Stream_Impl {
    fn Seek(&self, by: i64, from: STREAM_SEEK, to: *mut u64) -> Result<()> {
        let mut at = self.at.lock().unwrap_or_else(PoisonError::into_inner);
        let start = match from {
            STREAM_SEEK_SET => 0,
            STREAM_SEEK_CUR => *at,
            _ => self.book.size,
        };
        *at = start.checked_add_signed(by).ok_or(E_FAIL)?;
        if !to.is_null() {
            // SAFETY: it is there to be written to.
            unsafe { *to = *at };
        }
        Ok(())
    }

    fn SetSize(&self, _: u64) -> Result<()> {
        Err(E_ACCESSDENIED.into())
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
        Err(E_NOTIMPL.into())
    }

    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Stat(&self, to: *mut STATSTG, _: &STATFLAG) -> Result<()> {
        // SAFETY: it is there to be written to, and has no name that somebody would have to free.
        unsafe {
            *to = STATSTG {
                r#type: STGTY_STREAM.0 as u32,
                cbSize: self.book.size,
                ..STATSTG::default()
            }
        };
        Ok(())
    }

    fn Clone(&self) -> Result<IStream> {
        let at = *self.at.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(Stream {
            book: self.book.clone(),
            kept: self.kept.clone(),
            at: Mutex::new(at),
            ask: self.ask.clone(),
        }
        .into())
    }
}

fn work(asked: &Receiver<Task>, tell: &SyncSender<Event>) {
    // SAFETY: this thread is Windows' from here on, and ends with the process.
    let easel = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.and_then(|()| Easel::new());
    let mut open = None;
    while let Ok(task) = asked.recv() {
        let done = match (&easel, task) {
            (Err(_), _) => false,
            (Ok(easel), Task::Open(book)) => {
                // What the last one took is given back before the next one takes more.
                drop(open.take());
                easel.clear();
                open = load(book, tell).ok();
                open.is_some()
            }
            (Ok(easel), Task::Draw(draw)) => {
                let page = open.as_ref().map(|(_, page)| page);
                page.is_some_and(|page| easel.draw(page, &draw, tell).is_ok())
            }
        };
        if tell.send(Event::Done(done)).is_err() {
            return;
        }
    }
}

fn load(book: Book, tell: &SyncSender<Event>) -> Result<(PdfDocument, PdfPage)> {
    let seen = Arc::new(book.single);
    let open = |word: Option<&Wide>| -> Result<PdfDocument> {
        let stream: IStream = Stream {
            book: seen.clone(),
            kept: book.kept.clone(),
            at: Mutex::new(0),
            ask: tell.clone(),
        }
        .into();
        // SAFETY: the stream is there for as long as Windows has it.
        let stream: IRandomAccessStream =
            unsafe { CreateRandomAccessStreamOverStream(&stream, BSOS_DEFAULT)? };
        let Some(word) = word else {
            return PdfDocument::LoadFromStreamAsync(&stream)?.join();
        };
        let word = HSTRING::from_wide(&word.0);
        let done = PdfDocument::LoadFromStreamWithPasswordAsync(&stream, &word);
        let done = done.and_then(|done| done.join());
        wipe(&word);
        done
    };
    let document = match book.words.split_first() {
        None => open(None)?,
        Some((first, rest)) => {
            let first = open(Some(first));
            rest.iter()
                .fold(first, |done, word| done.or_else(|_| open(Some(word))))?
        }
    };
    let page = document.GetPage(0)?;
    Ok((document, page))
}

/// Whoever else has it still has it so as well.
fn wipe(word: &HSTRING) {
    if !word.is_empty() {
        // SAFETY: it was made just here, so it is no text of the program's own, and that long.
        let all = unsafe { std::slice::from_raw_parts_mut(word.as_ptr().cast_mut(), word.len()) };
        safe_read::wipe_wide(all);
    }
}

/// What Windows draws on: no graphics card, which this process may not have.
struct Easel {
    device: IDXGIDevice,
    canvas: ID2D1Device,
    context: ID2D1DeviceContext,
    renderer: IPdfRendererNative,
    /// What was drawn on last, and what it is read from: the next one of that size needs no more memory.
    sheets: RefCell<Option<((u32, u32), Sheets)>>,
}

type Sheets = (ID2D1Bitmap1, ID2D1Bitmap1);

const WHITE: D2D1_COLOR_F = D2D1_COLOR_F {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 1.0,
};

impl Easel {
    fn new() -> Result<Easel> {
        // SAFETY: all that is handed over is there, and all that comes back is owned.
        unsafe {
            let mut device = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )?;
            let device: IDXGIDevice = device.ok_or(E_FAIL)?.cast()?;
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_MULTI_THREADED, None)?;
            let canvas = factory.CreateDevice(&device)?;
            let context = canvas.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let renderer = PdfCreateRenderer(&device)?;
            Ok(Easel {
                device,
                canvas,
                context,
                renderer,
                sheets: RefCell::default(),
            })
        }
    }

    /// Gives back what was kept for pages that are not there any more.
    fn clear(&self) {
        *self.sheets.borrow_mut() = None;
        // SAFETY: nothing is being drawn.
        unsafe {
            self.canvas.ClearResources(0);
            if let Ok(device) = self.device.cast::<IDXGIDevice3>() {
                device.Trim();
            }
        }
    }

    fn sheet(&self, (width, height): (u32, u32), how: D2D1_BITMAP_OPTIONS) -> Result<ID2D1Bitmap1> {
        let properties = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: how,
            ..Default::default()
        };
        // SAFETY: nothing is copied into it, and the properties are there.
        unsafe {
            self.context
                .CreateBitmap(D2D_SIZE_U { width, height }, None, 0, &properties)
        }
    }

    fn sheets(&self, size: (u32, u32)) -> Result<Sheets> {
        if let Some((_, sheets)) = self.sheets.borrow().as_ref().filter(|(s, _)| *s == size) {
            return Ok(sheets.clone());
        }
        // Without that Windows still has the last ones while there are new ones.
        self.clear();
        let read = D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
        let sheets = (
            self.sheet(size, D2D1_BITMAP_OPTIONS_TARGET)?,
            self.sheet(size, read)?,
        );
        *self.sheets.borrow_mut() = Some((size, sheets.clone()));
        Ok(sheets)
    }

    /// Band after band, so that a large one takes no more memory than one of them.
    fn draw(&self, page: &PdfPage, draw: &Draw, tell: &SyncSender<Event>) -> Result<()> {
        let is = page.Size()?;
        let (wide, high) = draw.area;
        // Nor is one longer than a sheet can be.
        let most = (BAND / wide).min(WIDE).clamp(1, high);
        let mut row = 0;
        while row < high {
            let rows = most.min(high - row);
            let (sheet, copy) = self.sheets((wide, rows))?;
            // Where that is on the page, in the units Windows has for it.
            let x =
                |dots: u32| (f64::from(dots) / f64::from(draw.size.0) * f64::from(is.Width)) as f32;
            let y = |dots: u32| {
                (f64::from(dots) / f64::from(draw.size.1) * f64::from(is.Height)) as f32
            };
            let top = draw.at.1 + row;
            let how = PDF_RENDER_PARAMS {
                SourceRect: D2D_RECT_F {
                    left: x(draw.at.0),
                    top: y(top),
                    right: x(draw.at.0 + wide),
                    bottom: y(top + rows),
                },
                DestinationWidth: wide,
                DestinationHeight: rows,
                BackgroundColor: D2D_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                },
                // A page has the colours that are in the file.
                IgnoreHighContrast: 1,
            };
            // SAFETY: what is drawn on is there until `EndDraw`, and what is mapped is as long as it says until `Unmap`.
            unsafe {
                let c = &self.context;
                c.SetTarget(&sheet);
                c.BeginDraw();
                c.Clear(Some(&WHITE));
                let page = page.cast::<windows::core::IUnknown>()?;
                let drawn = self
                    .renderer
                    .RenderPageToDeviceContext(&page, c, Some(&how));
                let ended = c.EndDraw(None, None);
                c.SetTarget(None);
                drawn?;
                ended?;
                copy.CopyFromBitmap(None, &sheet, None)?;
                let map = copy.Map(D2D1_MAP_OPTIONS_READ)?;
                let length = wide as usize * 4;
                let lines = MAX_PART / length;
                for first in (0..rows as usize).step_by(lines) {
                    let count = lines.min(rows as usize - first);
                    let mut dots = Vec::with_capacity(count * length);
                    for line in first..first + count {
                        let from = map.bits.add(line * map.pitch as usize);
                        dots.extend(std::slice::from_raw_parts(from, length));
                    }
                    // Nobody is there to hear it if this one is not wanted any more.
                    let _ = tell.send(Event::Dots(dots));
                }
                copy.Unmap()?;
            }
            row += rows;
        }
        Ok(())
    }
}
