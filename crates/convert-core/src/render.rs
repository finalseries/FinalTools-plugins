//! The pages of a PDF as pictures, by Windows' own renderer.

use std::cell::OnceCell;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::core::{Interface, HRESULT, PCWSTR};
use windows::Data::Pdf::{PdfDocument, PdfPage, PdfPageRenderOptions};
use windows::Storage::Streams::{DataReader, IRandomAccessStream, InMemoryRandomAccessStream};
use windows::Win32::System::WinRT::{
    CreateRandomAccessStreamOnFile, RoInitialize, RO_INIT_MULTITHREADED,
};

use crate::{Failed, Result};

/// Dots for an inch: enough to print.
const DOTS: f64 = 200.0;
/// Windows gives sizes in these for an inch.
const UNITS: f64 = 96.0;
/// A page that would be larger is made with fewer dots for an inch.
const MAX_SIDE: f64 = 10_000.0;

pub struct Pages {
    doc: PdfDocument,
    /// How many dots Windows makes for each it is asked for: it takes them for units of the screen, whatever that has.
    more: OnceCell<f64>,
}

impl Pages {
    pub fn open(path: &Path) -> Result<Pages> {
        // The rest of what is wrong with a file shows in a clearer way here.
        drop(std::fs::File::open(path)?);
        // It takes no path that is not whole.
        let path = std::path::absolute(path)?;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        const READ: u32 = 0;
        const WRONG_PASSWORD: HRESULT = HRESULT(0x8007_052B_u32 as i32);
        // SAFETY: the path ends with a zero and outlives the call.
        let open = || unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
            let file: IRandomAccessStream =
                CreateRandomAccessStreamOnFile(PCWSTR(wide.as_ptr()), READ)?;
            PdfDocument::LoadFromStreamAsync(&file)?.join()
        };
        open()
            .map(|doc| Pages {
                doc,
                more: OnceCell::new(),
            })
            .map_err(|e| {
                if e.code() == WRONG_PASSWORD {
                    Failed::Locked
                } else {
                    Failed::Damaged
                }
            })
    }

    pub fn count(&self) -> usize {
        self.doc.PageCount().unwrap_or(0) as usize
    }

    /// As a PNG.
    pub fn draw(&self, n: usize) -> Result<Vec<u8>> {
        let draw = || -> windows::core::Result<Vec<u8>> {
            let page = self.doc.GetPage(n as u32)?;
            let size = page.Size()?;
            let (width, height) = (f64::from(size.Width), f64::from(size.Height));
            let more = match self.more.get() {
                Some(more) => *more,
                None => {
                    // As large as it takes to see it well, and small enough to go anywhere.
                    const TRIED: f64 = 500.0;
                    let scale = TRIED / width.max(height).max(1.0);
                    let tried = drawn(&page, width * scale, height * scale)?;
                    // The width and the height are where they are in every PNG.
                    let longest = tried.get(16..24).map_or(0, |two| {
                        let (four, _) = two.as_chunks::<4>();
                        four.iter()
                            .map(|n| u32::from_be_bytes(*n))
                            .max()
                            .unwrap_or(0)
                    });
                    *self.more.get_or_init(|| f64::from(longest.max(1)) / TRIED)
                }
            };
            let scale = (DOTS / UNITS).min(MAX_SIDE / width.max(height).max(1.0)) / more;
            drawn(&page, width * scale, height * scale)
        };
        draw().map_err(|_| Failed::Damaged)
    }
}

fn drawn(page: &PdfPage, width: f64, height: f64) -> windows::core::Result<Vec<u8>> {
    let options = PdfPageRenderOptions::new()?;
    options.SetDestinationWidth(width.round().max(1.0) as u32)?;
    options.SetDestinationHeight(height.round().max(1.0) as u32)?;
    let to = InMemoryRandomAccessStream::new()?;
    page.RenderWithOptionsToStreamAsync(&to, &options)?.join()?;
    let length = u32::try_from(to.Size()?).unwrap_or(u32::MAX);
    let from = to.cast::<IRandomAccessStream>()?.GetInputStreamAt(0)?;
    let reader = DataReader::CreateDataReader(&from)?;
    let got = reader.LoadAsync(length)?.join()?;
    let mut bytes = vec![0; got as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}
