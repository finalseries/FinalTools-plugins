//! Makes a file into another kind, beside it. Nothing here shows anything or knows who asks:
//!
//! - [`offers`]: what some files can be made into, by their names alone, for a menu that has no time to open them;
//! - [`convert`]: does it, several at once.
//!
//! - `picture`: decodes and encodes with Windows' own codecs, a few rows at a time;
//! - `render`: the pages of a PDF as pictures, drawn by Windows;
//! - `book`: writes PDFs: from pictures, from several, one for each page;
//! - `place`: where a result goes. No file that is there is ever replaced, and one that is not whole never has its name.
//!
//! Files come from anywhere, so this belongs in a process of its own that ends with the work.

#![cfg(windows)]
#![deny(unsafe_code)]

mod book;
#[allow(unsafe_code)]
mod picture;
#[allow(unsafe_code)]
mod place;
#[allow(unsafe_code)]
mod render;

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

/// More of a file than this is not taken into memory.
const MAX_BYTES: u64 = 1 << 30;
/// So many files at once: each may take a few hundred megabytes.
const AT_ONCE: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Picture,
    Pdf,
}

/// What a file is, by its name.
pub fn kind(path: &Path) -> Option<Kind> {
    const PICTURES: [&str; 28] = [
        "jpg", "jpeg", "jpe", "jfif", "png", "webp", "bmp", "dib", "gif", "tif", "tiff", "heic",
        "heif", "avif", "arw", "cr2", "cr3", "crw", "dng", "nef", "nrw", "orf", "pef", "raf",
        "raw", "rw2", "srw", "3fr",
    ];
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    if extension == "pdf" {
        return Some(Kind::Pdf);
    }
    PICTURES
        .contains(&extension.as_str())
        .then_some(Kind::Picture)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum To {
    /// Each file, or each page of it.
    Png,
    Jpg,
    /// Each picture.
    Pdf,
    /// All of them, in the order given, into one PDF.
    OnePdf,
    /// Each page of a PDF into a PDF.
    Pages,
}

/// What all of these can be made into. Nothing when one of them is of no kind that is known. What a file is already is left
/// out when all are.
pub fn offers(files: &[PathBuf]) -> Vec<To> {
    let kinds: Option<Vec<Kind>> = files.iter().map(|f| kind(f)).collect();
    let Some(kinds) = kinds.filter(|k| !k.is_empty()) else {
        return Vec::new();
    };
    let all_named = |names: &[&str]| {
        files.iter().all(|f| {
            f.extension()
                .is_some_and(|e| names.iter().any(|n| e.eq_ignore_ascii_case(n)))
        })
    };
    let pictures = kinds.contains(&Kind::Picture);
    let pdfs = kinds.contains(&Kind::Pdf);
    let mut to = Vec::new();
    if !all_named(&["jpg", "jpeg", "jpe", "jfif"]) {
        to.push(To::Jpg);
    }
    if !all_named(&["png"]) {
        to.push(To::Png);
    }
    if !pdfs {
        to.push(To::Pdf);
    }
    if files.len() > 1 {
        to.push(To::OnePdf);
    }
    if !pictures {
        to.push(To::Pages);
    }
    to
}

/// Why there is no result.
#[derive(Debug)]
pub enum Failed {
    /// Not of a kind that is known, whatever its name says, or this computer has no decoder for it.
    Unknown,
    /// Part of it is missing or makes no sense.
    Damaged,
    /// It has more dots or bytes than are taken.
    TooLarge,
    /// A PDF that asks for a password.
    Locked,
    /// It cannot be read, or the result not be written.
    File(io::Error),
    Cancelled,
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failed::Unknown => write!(f, "not a kind of file that can be read here"),
            Failed::Damaged => write!(f, "damaged"),
            Failed::TooLarge => write!(f, "too large"),
            Failed::Locked => write!(f, "asks for a password"),
            Failed::File(e) => write!(f, "{e}"),
            Failed::Cancelled => write!(f, "cancelled"),
        }
    }
}

impl std::error::Error for Failed {}

impl From<io::Error> for Failed {
    fn from(error: io::Error) -> Failed {
        Failed::File(error)
    }
}

type Result<T> = std::result::Result<T, Failed>;

/// What became of a file. The result is the file that was made, or the folder when there are several.
#[derive(Debug)]
pub struct Done {
    /// Its number among those given. For [`To::OnePdf`] there is one of these, of the first file or of the one it failed at.
    pub file: usize,
    pub result: Result<PathBuf>,
}

/// Whether to go on. Asked between two steps, none of which takes long.
pub(crate) struct Go<'a>(&'a AtomicBool);

impl Go<'_> {
    fn on(&self) -> Result<()> {
        if self.0.load(Ordering::Relaxed) {
            return Err(Failed::Cancelled);
        }
        Ok(())
    }
}

/// Makes `files` into `to`, each beside itself. `done` is told of each when it is, from any thread. When `cancel` is set, what
/// is not finished fails with [`Failed::Cancelled`] and leaves nothing behind.
pub fn convert(files: &[PathBuf], to: To, cancel: &AtomicBool, done: &(dyn Fn(Done) + Sync)) {
    let go = Go(cancel);
    if to == To::OnePdf {
        let (file, result) = match one(files, &go) {
            Ok(path) => (0, Ok(path)),
            Err((file, why)) => (file, Err(why)),
        };
        return done(Done { file, result });
    }
    let next = AtomicUsize::new(0);
    let work = || {
        while let Some((file, path)) = {
            let n = next.fetch_add(1, Ordering::Relaxed);
            files.get(n).map(|f| (n, f))
        } {
            let result = go.on().and_then(|()| each(path, to, &go));
            done(Done { file, result });
        }
    };
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get() / 2);
    let threads = cores.clamp(1, AT_ONCE).min(files.len());
    std::thread::scope(|all| {
        for _ in 1..threads {
            all.spawn(work);
        }
        work();
    });
}

fn each(path: &Path, to: To, go: &Go) -> Result<PathBuf> {
    match (kind(path).ok_or(Failed::Unknown)?, to) {
        (Kind::Picture, To::Png | To::Jpg) => pictures(path, to, go),
        (Kind::Picture, _) => {
            let mut book = book::Book::new();
            picture::read(path)?.each(go, |one| book.picture(one))?;
            place::file(path, "pdf", go, |to| book.save(to))
        }
        (Kind::Pdf, To::Png | To::Jpg) => pages(path, to, go),
        (Kind::Pdf, _) => {
            let from = book::Source::read(path)?;
            place::several(path, "pdf", from.count(), go, |n, to| {
                let mut book = book::Book::new();
                book.pages(&from, n..n + 1, None)?;
                book.save(to)
            })
        }
    }
}

fn extension(to: To) -> &'static str {
    match to {
        To::Png => "png",
        To::Jpg => "jpg",
        _ => "pdf",
    }
}

fn pictures(path: &Path, to: To, go: &Go) -> Result<PathBuf> {
    let from = picture::read(path)?;
    place::several(path, extension(to), from.count(), go, |n, out| {
        from.open(n)?.save(to, out, go)
    })
}

fn pages(path: &Path, to: To, go: &Go) -> Result<PathBuf> {
    let from = render::Pages::open(path)?;
    place::several(path, extension(to), from.count(), go, |n, out| {
        let png = from.draw(n)?;
        picture::of_bytes(png)?.open(0)?.save(to, out, go)
    })
}

/// The number is that of the file it failed at.
fn one(files: &[PathBuf], go: &Go) -> std::result::Result<PathBuf, (usize, Failed)> {
    let mut book = book::Book::new();
    for (n, path) in files.iter().enumerate() {
        let mut add = || {
            go.on()?;
            match kind(path).ok_or(Failed::Unknown)? {
                Kind::Picture => {
                    book.mark(path);
                    picture::read(path)?.each(go, |one| book.picture(one))
                }
                Kind::Pdf => {
                    let from = book::Source::read(path)?;
                    book.pages(&from, 0..from.count(), Some(path))
                }
            }
        };
        add().map_err(|why| (n, why))?;
    }
    let first = files.first().ok_or((0, Failed::Unknown))?;
    let book = Mutex::new(book);
    let save = |to: &Path| book.lock().map_err(|_| Failed::Damaged)?.save(to);
    place::file(first, "pdf", go, save).map_err(|why| (0, why))
}

/// All of a file, if it is not too large.
fn bytes(path: &Path) -> Result<Vec<u8>> {
    if std::fs::metadata(path)?.len() > MAX_BYTES {
        return Err(Failed::TooLarge);
    }
    Ok(std::fs::read(path)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(names: &[&str]) -> Vec<To> {
        offers(&names.iter().map(PathBuf::from).collect::<Vec<_>>())
    }

    #[test]
    fn only_what_fits_all_of_them_is_offered() {
        assert_eq!(of(&["a.HEIC"]), [To::Jpg, To::Png, To::Pdf]);
        assert_eq!(of(&["a.jpg"]), [To::Png, To::Pdf]);
        assert_eq!(of(&["a.jpg", "b.JPEG"]), [To::Png, To::Pdf, To::OnePdf]);
        assert_eq!(
            of(&["a.jpg", "b.png"]),
            [To::Jpg, To::Png, To::Pdf, To::OnePdf]
        );
        assert_eq!(of(&["a.pdf"]), [To::Jpg, To::Png, To::Pages]);
        assert_eq!(of(&["a.pdf", "b.png"]), [To::Jpg, To::Png, To::OnePdf]);
        assert_eq!(of(&["a.pdf", "b.exe"]), []);
        assert_eq!(of(&["png"]), []);
        assert_eq!(of(&[]), []);
    }
}
