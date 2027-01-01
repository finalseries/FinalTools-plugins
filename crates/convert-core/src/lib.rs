//! Makes a file into another kind, beside it. Nothing here shows anything or knows who asks:
//!
//! - [`offers`]: what some files can be made into, by their names alone, for a menu that has no time to open them;
//! - [`convert`]: does it, several at once.
//!
//! - `bare`: takes away what is noted about a picture;
//! - `picture`: decodes and encodes with Windows' own codecs, a few rows at a time;
//! - `still`: writes pictures of a few other kinds;
//! - `cut`: takes a background of one colour away;
//! - `read`: what is written in a picture, by Windows' own recognizers;
//! - `render`: the pages of a PDF as pictures, drawn by Windows;
//! - `book`: writes PDFs: from pictures, from several, one for each page;
//! - `media`: sound and moving pictures, by FFmpeg;
//! - `words`: Word, Markdown and text files;
//! - [`seen`]: a picture's dots, for a window that shows it;
//! - [`photo`]: one picture as dots, for a program that changes them;
//! - [`kit`]: where FFmpeg is, or is fetched from;
//! - `place`: where a result goes. No file that is there is ever replaced, and one that is not whole never has its name.
//!
//! Files come from anywhere, so this belongs in a process of its own that ends with the work.

#![cfg(windows)]
#![deny(unsafe_code)]

mod bare;
mod book;
mod cut;
#[allow(unsafe_code)]
mod job;
#[allow(unsafe_code)]
pub mod kit;
mod media;
pub mod photo;
#[allow(unsafe_code)]
mod picture;
#[allow(unsafe_code)]
mod place;
#[allow(unsafe_code)]
mod read;
#[allow(unsafe_code)]
mod render;
mod still;
mod words;

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use lang::tr;
pub use lang::Spoken;
use serde::{Deserialize, Serialize};

/// More of a file than this is not taken into memory.
const MAX_BYTES: u64 = 1 << 30;
/// So many files at once: each may take a few hundred megabytes.
const AT_ONCE: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Picture,
    Pdf,
    /// With pictures that move, and mostly sound.
    Video,
    Sound,
    Word,
    Markdown,
    Text,
}

/// What the names of files of this kind end with, in lower case.
pub fn extensions(kind: Kind) -> &'static [&'static str] {
    const PICTURES: [&str; 28] = [
        "jpg", "jpeg", "jpe", "jfif", "png", "webp", "bmp", "dib", "gif", "tif", "tiff", "heic",
        "heif", "avif", "arw", "cr2", "cr3", "crw", "dng", "nef", "nrw", "orf", "pef", "raf",
        "raw", "rw2", "srw", "3fr",
    ];
    // Not `ts`, which is mostly something else.
    const VIDEOS: [&str; 20] = [
        "mp4", "m4v", "mov", "qt", "mkv", "webm", "avi", "wmv", "asf", "flv", "f4v", "mpg", "mpeg",
        "vob", "mts", "m2ts", "3gp", "3g2", "rm", "rmvb",
    ];
    const SOUNDS: [&str; 21] = [
        "mp3", "m4a", "m4b", "aac", "wav", "flac", "ogg", "oga", "opus", "wma", "aif", "aiff",
        "caf", "ape", "wv", "amr", "ac3", "eac3", "dts", "mka", "tta",
    ];
    match kind {
        Kind::Picture => &PICTURES,
        Kind::Pdf => &["pdf"],
        Kind::Video => &VIDEOS,
        Kind::Sound => &SOUNDS,
        Kind::Word => &["docx", "docm", "dotx"],
        Kind::Markdown => &["md", "markdown", "mdown", "mkd"],
        Kind::Text => &["txt"],
    }
}

/// What a file is, by its name.
pub fn kind(path: &Path) -> Option<Kind> {
    use Kind::*;
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    let all = [Picture, Pdf, Video, Sound, Word, Markdown, Text];
    let of = |k: &Kind| extensions(*k).contains(&extension.as_str());
    all.into_iter().find(of)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
    Mp4,
    Webm,
    Gif,
    /// The sound of a file.
    Mp3,
    M4a,
    Wav,
    Flac,
    Word,
    Markdown,
    /// A web page that is one file.
    Html,
    Text,
    Mov,
    Mkv,
    Avi,
    Flv,
    Aac,
    Ogg,
    Wma,
    Aiff,
    /// A picture, for which FFmpeg is needed.
    Webp,
    Avif,
    /// A picture, for which Windows needs an extension.
    Heic,
    /// A picture in all sizes Windows asks for.
    Ico,
    /// One that does not move, of a picture.
    GifPicture,
    Bmp,
    /// The picture in a frame for programs that draw.
    Svg,
    /// A picture of the same kind or a film in fewer bytes, and in no more than so many kilobytes.
    Smaller(Option<u32>),
    /// A picture or a film in so many hundredths of its width and height.
    Scaled(u16),
    /// A picture or a film as large as it can be in this width and height, as wide for its height as it was. If this is false, one that
    /// is no larger already stays as it is.
    Sized(u32, u32, bool),
    /// A picture or a film turned to the right, by so many degrees.
    Turned(u16),
    /// A picture without what is noted about it. Its dots are not touched.
    Bare,
    /// What is written in a picture, as a text.
    Read,
    /// A picture of which the background was taken away, which was of one colour. If this is true, of what is inside too.
    Cut(bool),
}

/// The kinds of pictures these are for: of others there is no smaller one, or nothing is known of their notes.
pub const SMALLER: [&str; 6] = ["jpg", "jpeg", "jpe", "jfif", "png", "webp"];
pub const BARE: [&str; 9] = [
    "jpg", "jpeg", "jpe", "jfif", "png", "webp", "heic", "heif", "avif",
];

impl To {
    /// Whether FFmpeg does it, with one of these files at least.
    pub fn takes_ffmpeg(self, files: &[PathBuf]) -> bool {
        use To::*;
        match self {
            Mp4 | Webm | Gif | Mp3 | M4a | Wav | Flac | Webp | Avif => true,
            Mov | Mkv | Avi | Flv | Aac | Ogg | Wma | Aiff => true,
            _ => self.changes_film() && files.iter().any(|f| kind(f) == Some(Kind::Video)),
        }
    }

    /// Whether a film is still one after it.
    fn changes_film(self) -> bool {
        use To::*;
        matches!(self, Smaller(_) | Scaled(_) | Sized(..) | Turned(_))
    }

    fn extension(self) -> &'static str {
        match self {
            To::Png => "png",
            To::Jpg => "jpg",
            To::Pdf | To::OnePdf | To::Pages => "pdf",
            To::Mp4 => "mp4",
            To::Webm => "webm",
            To::Gif => "gif",
            To::Mp3 => "mp3",
            To::M4a => "m4a",
            To::Wav => "wav",
            To::Flac => "flac",
            To::Mov => "mov",
            To::Mkv => "mkv",
            To::Avi => "avi",
            To::Flv => "flv",
            To::Aac => "aac",
            To::Ogg => "ogg",
            To::Wma => "wma",
            To::Aiff => "aiff",
            To::Word => "docx",
            To::Markdown => "md",
            To::Html => "html",
            To::Text | To::Read => "txt",
            To::Webp => "webp",
            To::Avif => "avif",
            To::Heic => "heic",
            To::Ico => "ico",
            To::GifPicture => "gif",
            To::Bmp => "bmp",
            To::Svg => "svg",
            // That of its original.
            To::Smaller(_) | To::Scaled(_) | To::Sized(..) | To::Turned(_) | To::Bare => "",
            To::Cut(_) => "png",
        }
    }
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
    let is_media = |k: &Kind| matches!(k, Kind::Video | Kind::Sound);
    if kinds.iter().any(is_media) {
        // Together with others there is nothing all of them can be.
        if kinds.iter().all(is_media) {
            let all = |kind| kinds.iter().all(|k| *k == kind);
            let more: &[To] = match (all(Kind::Video), all(Kind::Sound)) {
                (true, _) => &[To::Mp4, To::Gif, To::Mp3, To::Webm, To::M4a],
                (_, true) => &[To::Mp3, To::Wav, To::Flac, To::M4a],
                _ => &[To::Mp3, To::M4a],
            };
            let is_new = |t: &&To| !all_named(&[t.extension()]);
            to.extend(more.iter().filter(is_new));
        }
        return to;
    }
    let is_words = |k: &Kind| matches!(k, Kind::Word | Kind::Markdown | Kind::Text);
    if kinds.iter().any(is_words) {
        if kinds.iter().all(is_words) {
            if !kinds.contains(&Kind::Word) {
                to.push(To::Word);
            }
            if kinds.iter().all(|k| *k == Kind::Word) {
                to.push(To::Markdown);
            }
            to.push(To::Html);
            if !kinds.contains(&Kind::Text) {
                to.push(To::Text);
            }
        }
        return to;
    }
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
    /// Windows has nothing here that reads what is written in a picture.
    NoReader,
    /// Nothing is written there.
    NoWords,
    /// What is around is not of one colour, or nothing else is there.
    NotPlain,
    /// Nothing is around it already.
    NoBackground,
    /// Windows has nothing here that makes a HEIC.
    NoHeif,
    /// It has more dots or bytes than are taken.
    TooLarge,
    /// This is not done with files of its kind.
    Unfit,
    /// It moves, and one that does not would be made of it.
    Moves,
    /// However much is given up, there are more bytes than were asked for.
    NotSoSmall,
    /// A PDF that asks for a password.
    Locked,
    /// There are no moving pictures in it.
    NoPictures,
    NoSound,
    /// It goes on for longer than is taken for a GIF.
    TooLong,
    /// FFmpeg is not here.
    NoFfmpeg,
    /// FFmpeg did not come, or is not what was asked for.
    Offline,
    /// What FFmpeg said when it did not do it: mostly that something is wrong with the file.
    Said(String),
    /// What is wrong with a document, in words for a person.
    Told(Spoken),
    /// It cannot be read, or the result not be written.
    File(io::Error),
    Cancelled,
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failed::Unknown => write!(f, "not a kind of file that can be read here"),
            Failed::Damaged => write!(f, "damaged"),
            Failed::NoReader => write!(f, "no recognizer for what is written"),
            Failed::NoWords => write!(f, "nothing is written there"),
            Failed::NotPlain => write!(f, "no background of one colour"),
            Failed::NoBackground => write!(f, "has no background"),
            Failed::NoHeif => write!(f, "no encoder for HEIC"),
            Failed::TooLarge => write!(f, "too large"),
            Failed::Unfit => write!(f, "not for files of this kind"),
            Failed::Moves => write!(f, "moves"),
            Failed::NotSoSmall => write!(f, "cannot be made as small as asked"),
            Failed::Locked => write!(f, "asks for a password"),
            Failed::NoPictures => write!(f, "has no moving pictures"),
            Failed::NoSound => write!(f, "has no sound"),
            Failed::TooLong => write!(f, "too long"),
            Failed::NoFfmpeg => write!(f, "no FFmpeg"),
            Failed::Offline => write!(f, "FFmpeg could not be fetched"),
            Failed::Said(said) => write!(f, "FFmpeg: {}", said.trim()),
            Failed::Told(why) => write!(f, "{why}"),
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

/// What became of a file. The result is the file that was made, or the folder when there are several. One that is as small as it
/// gets is its own result for [`To::Smaller`], and one that is small enough for [`To::Sized`].
#[derive(Debug)]
pub struct Done {
    /// Its number among those given. For [`To::OnePdf`] there is one of these, of the first file or of the one it failed at.
    pub file: usize,
    pub result: Result<PathBuf>,
}

/// What is told while it goes on.
#[derive(Debug)]
pub enum Told {
    /// How much of the file of this number is done, of 1. Not of every one it is known.
    Part(usize, f32),
    Done(Done),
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

/// Puts FFmpeg into this folder. `tell` hears how much of it is there, of 1.
pub fn fetch(folder: &Path, cancel: &AtomicBool, tell: &dyn Fn(f32)) -> Result<PathBuf> {
    kit::fetch(folder, &Go(cancel), tell)
}

/// Makes `files` into `to`, each beside itself. `tell` hears of each when it is done, from any thread. When `cancel` is set,
/// what is not finished fails with [`Failed::Cancelled`] and leaves nothing behind. `ffmpeg` is only used for what takes it.
pub fn convert(
    files: &[PathBuf],
    to: To,
    ffmpeg: Option<&Path>,
    cancel: &AtomicBool,
    tell: &(dyn Fn(Told) + Sync),
) {
    let go = Go(cancel);
    let done = |done| tell(Told::Done(done));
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
            let part = |part| tell(Told::Part(file, part));
            let takes = to.takes_ffmpeg(std::slice::from_ref(path));
            let result = go.on().and_then(|()| match (takes, ffmpeg) {
                (false, _) => each(path, to, &go),
                (_, None) => Err(Failed::NoFfmpeg),
                (_, Some(program)) if matches!(to, To::Webp | To::Avif) => {
                    if kind(path) != Some(Kind::Picture) {
                        return Err(Failed::Unfit);
                    }
                    let from = picture::read(path)?;
                    place::several(path, to.extension(), from.count(), &go, |n, out| {
                        media::picture(program, &from.open(n)?, to, out, &go)
                    })
                }
                (_, Some(program)) if to.changes_film() => {
                    media::change(program, path, to, &go, &part)
                }
                (_, Some(program)) => place::file(&[path], to.extension(), &go, |out| {
                    media::make(program, path, to, out, &go, &part)
                }),
            });
            done(Done { file, result });
        }
    };
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get() / 2);
    // One film takes all of the computer that there is.
    let at_once = match to {
        To::Mp4 | To::Webm | To::Gif | To::Mov | To::Mkv | To::Avi | To::Flv => 1,
        _ if to.changes_film() && to.takes_ffmpeg(files) => 1,
        // All of a picture is in memory, more than once.
        To::Smaller(_) | To::Turned(_) | To::Webp | To::Avif => 2,
        To::GifPicture | To::Bmp | To::Ico | To::Cut(_) => 2,
        _ => AT_ONCE,
    };
    let threads = cores.clamp(1, at_once).min(files.len());
    std::thread::scope(|all| {
        for _ in 1..threads {
            all.spawn(work);
        }
        work();
    });
}

fn each(path: &Path, to: To, go: &Go) -> Result<PathBuf> {
    match (kind(path).ok_or(Failed::Unknown)?, to) {
        (Kind::Picture, To::Smaller(most)) => smaller(path, most, go),
        (Kind::Picture, To::Scaled(percent)) => {
            let more = format!("-{percent}%");
            changed(path, &more, go, |one| one.scaled(percent))
        }
        (Kind::Picture, To::Sized(wide, high, grows)) => sized(path, (wide, high), grows, go),
        (Kind::Picture, To::Turned(degrees)) => {
            let more = format!("-{degrees}°");
            changed(path, &more, go, |one| one.turned(degrees))
        }
        (Kind::Picture, To::Bare) => {
            let made = bare::bare(&bytes(path)?)?;
            place::named(
                &[path],
                tr!("-无信息", "-no-metadata"),
                own(path),
                go,
                |to| Ok(std::fs::write(to, &made)?),
            )
        }

        (Kind::Picture, To::Cut(inside)) => cut(path, inside, go),
        (Kind::Picture, To::Read) => read(path, go),
        (Kind::Picture, To::Png | To::Jpg | To::Heic) => pictures(path, to, go),
        (Kind::Picture, To::Ico | To::GifPicture | To::Bmp | To::Svg) => {
            let from = picture::read(path)?;
            place::several(path, to.extension(), from.count(), go, |n, out| {
                still::save(from.open(n)?, to, out)
            })
        }
        (
            _,
            To::Smaller(_)
            | To::Scaled(_)
            | To::Sized(..)
            | To::Turned(_)
            | To::Bare
            | To::Read
            | To::Cut(_)
            | To::Heic
            | To::Ico
            | To::GifPicture
            | To::Bmp
            | To::Svg,
        ) => Err(Failed::Unfit),
        (Kind::Picture, _) => {
            let mut book = book::Book::new();
            picture::read(path)?.each(go, |one| book.picture(one))?;
            place::file(&[path], "pdf", go, |to| book.save(to))
        }
        (Kind::Pdf, To::Png | To::Jpg) => pages(path, to, go),
        (kind @ (Kind::Word | Kind::Markdown | Kind::Text), _) => words::make(path, kind, to, go),
        (Kind::Video | Kind::Sound, _) => Err(Failed::Unknown),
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

/// What its name ends with.
fn own(path: &Path) -> &str {
    let extension = path.extension().and_then(|e| e.to_str());
    extension.unwrap_or_default()
}

fn smaller(path: &Path, most: Option<u32>, go: &Go) -> Result<PathBuf> {
    use tinyimg_core::{compress_up_to, Error, Options, Outcome, Unsupported};
    /// What a phone takes at its best. Four bytes each are 240 MB, a few times.
    const DOTS: u64 = 60_000_000;
    let max_bytes = most.map(|n| u64::from(n) << 10);
    let options = Options {
        max_bytes,
        ..Options::default()
    };
    let from = bytes(path)?;
    if picture::ends_early(&from) {
        return Err(Failed::Damaged);
    }
    let made = match compress_up_to(&from, &options, DOTS) {
        Ok(Outcome::Shrunk { bytes, .. }) => bytes,
        Ok(Outcome::AlreadySmall { .. }) => return Ok(path.into()),
        Err(Error::Unrecognised) => return Err(Failed::Unfit),
        Err(Error::Unsupported(Unsupported::Animated)) => return Err(Failed::Moves),
        Err(Error::Unsupported(_)) => return Err(Failed::Unfit),
        Err(Error::TooLarge { .. }) => return Err(Failed::TooLarge),
        Err(Error::Decode(_) | Error::Encode(_)) => return Err(Failed::Damaged),
    };
    if max_bytes.is_some_and(|most| made.len() as u64 > most) {
        return Err(Failed::NotSoSmall);
    }
    place::named(&[path], tr!("-压缩", "-compressed"), own(path), go, |to| {
        Ok(std::fs::write(to, &made)?)
    })
}

fn sized(path: &Path, room: (u32, u32), grows: bool, go: &Go) -> Result<PathBuf> {
    let from = picture::read(path)?;
    if from.count() > 1 {
        return Err(Failed::Unfit);
    }
    let one = from.open(0)?;
    if !grows && one.size.0 <= room.0 && one.size.1 <= room.1 {
        return Ok(path.into());
    }
    let size = within(one.size, room);
    let more = format!("-{}×{}", size.0, size.1);
    save_changed(path, &more, go, one, |one| one.sized(size))
}

/// The largest size in `room` of the same shape as `size`.
pub fn within(size: (u32, u32), room: (u32, u32)) -> (u32, u32) {
    let wide = (room.0, beside(room.0, size.1, size.0));
    let high = (beside(room.1, size.0, size.1), room.1);
    // Both may fit where a side was rounded.
    if wide.1 > room.1 || (high.0 == wide.0 && high.1 > wide.1) {
        return high;
    }
    wide
}

/// The side that goes with `side`, where `of` and `to` are the same two of the original: `to` for `of`.
pub fn beside(side: u32, to: u32, of: u32) -> u32 {
    let (side, to, of) = (u64::from(side), u64::from(to), u64::from(of.max(1)));
    ((side * to + of / 2) / of).clamp(1, u32::MAX.into()) as u32
}

/// The dots of a picture in the colours of a screen: red, green, blue and how much is seen of it.
pub struct Dots {
    pub size: (u32, u32),
    pub rgba: Vec<u8>,
}

/// The size of a picture, the right way up, and its dots: all of them, or so few that neither side has more than `most`. Of a
/// file with more than one it is the first.
pub fn seen(path: &Path, most: Option<u32>) -> Result<((u32, u32), Dots)> {
    /// Four bytes each are 600 MB.
    const ALL: u64 = 150_000_000;
    let mut one = picture::read(path)?.open(0)?;
    let size = one.size;
    match most {
        Some(most) if size.0.max(size.1) > most => one = one.sized(within(size, (most, most)))?,
        None if u64::from(size.0) * u64::from(size.1) > ALL => return Err(Failed::TooLarge),
        _ => {}
    }
    let (size_now, rgba) = (one.size, one.rgba()?);
    let dots = Dots {
        size: size_now,
        rgba,
    };
    Ok((size, dots))
}

/// The same of a film: its size as it is seen, and one of its pictures, small.
pub fn film_seen(program: &Path, path: &Path, most: u32) -> Result<((u32, u32), Dots)> {
    media::seen(program, path, most, &Go(&AtomicBool::new(false)))
}

/// What a side of a film may have, and a size as a film can have it.
pub use media::{even, SIDE as FILM_SIDE};

/// A JPEG is made of a JPEG. Of others a PNG, unless they lost something already and nothing can be seen through.
fn changed(
    path: &Path,
    more: &str,
    go: &Go,
    change: impl Fn(picture::Picture) -> Result<picture::Picture>,
) -> Result<PathBuf> {
    let from = picture::read(path)?;
    if from.count() > 1 {
        return Err(Failed::Unfit);
    }
    save_changed(path, more, go, from.open(0)?, change)
}

fn save_changed(
    path: &Path,
    more: &str,
    go: &Go,
    one: picture::Picture,
    change: impl Fn(picture::Picture) -> Result<picture::Picture>,
) -> Result<PathBuf> {
    let to = match one.is_lossy && !one.clear {
        true => To::Jpg,
        false => To::Png,
    };
    let one = change(one)?;
    place::named(&[path], more, to.extension(), go, |out| {
        one.save(to, out, go)
    })
}

fn pictures(path: &Path, to: To, go: &Go) -> Result<PathBuf> {
    let from = picture::read(path)?;
    place::several(path, to.extension(), from.count(), go, |n, out| {
        from.open(n)?.save(to, out, go)
    })
}

fn pages(path: &Path, to: To, go: &Go) -> Result<PathBuf> {
    let from = render::Pages::open(path)?;
    place::several(path, to.extension(), from.count(), go, |n, out| {
        let png = from.draw(n)?;
        picture::of_bytes(png)?.open(0)?.save(to, out, go)
    })
}

fn cut(path: &Path, inside: bool, go: &Go) -> Result<PathBuf> {
    let from = picture::read(path)?;
    if from.count() > 1 {
        return Err(Failed::Unfit);
    }
    let one = from.open(0)?;
    let (mut dots, size) = (one.rgba()?, one.size);
    cut::background(&mut dots, size.0 as usize, one.is_lossy, inside)?;
    go.on()?;
    let made = one.on_screen(&dots, size, true)?;
    place::named(
        &[path],
        tr!("-去背景", "-no-background"),
        To::Png.extension(),
        go,
        |out| made.save(To::Png, out, go),
    )
}

/// Of all pages into one, with a line between them.
fn read(path: &Path, go: &Go) -> Result<PathBuf> {
    let readers = read::Readers::new()?;
    let from = picture::read(path)?;
    let mut texts = Vec::new();
    for n in 0..from.count() {
        go.on()?;
        texts.push(readers.read(from.open(n)?, go)?);
    }
    texts.retain(|t| !t.is_empty());
    if texts.is_empty() {
        return Err(Failed::NoWords);
    }
    let text = texts.join("\n\n") + "\n";
    place::file(&[path], To::Read.extension(), go, |out| {
        Ok(std::fs::write(out, text.replace('\n', "\r\n"))?)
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
                _ => Err(Failed::Unknown),
            }
        };
        add().map_err(|why| (n, why))?;
    }
    let all: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    place::file(&all, "pdf", go, |to| book.save(to)).map_err(|why| (0, why))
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
    fn a_side_that_was_rounded_goes_back_to_the_same_size() {
        for size in [(4032, 3024), (10_000, 11), (11, 10_000), (1001, 667)] {
            for side in [1, 7, 500, 4000] {
                let high = beside(side, size.1, size.0);
                assert_eq!(within(size, (side, high)), (side, high), "{size:?}");
                let wide = beside(side, size.0, size.1);
                assert_eq!(within(size, (wide, side)), (wide, side), "{size:?}");
            }
        }
        assert_eq!(within((4032, 3024), (1920, 1080)), (1440, 1080));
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
        let film = [To::Mp4, To::Gif, To::Mp3, To::Webm, To::M4a];
        assert_eq!(of(&["a.MOV", "b.mp4"]), film);
        assert_eq!(of(&["a.mp4"]), film[1..]);
        assert_eq!(of(&["a.mp3"]), [To::Wav, To::Flac, To::M4a]);
        assert_eq!(of(&["a.mp3", "b.mkv"]), [To::Mp3, To::M4a]);
        assert_eq!(of(&["a.mp4", "b.png"]), []);
        assert_eq!(of(&["a.md"]), [To::Word, To::Html, To::Text]);
        assert_eq!(of(&["a.docx"]), [To::Markdown, To::Html, To::Text]);
        assert_eq!(of(&["a.TXT"]), [To::Word, To::Html]);
        assert_eq!(of(&["a.txt", "b.md"]), [To::Word, To::Html]);
        assert_eq!(of(&["a.docx", "b.md"]), [To::Html, To::Text]);
        assert_eq!(of(&["a.docx", "b.txt"]), [To::Html]);
        assert_eq!(of(&["a.docx", "b.pdf"]), []);
        assert_eq!(of(&[]), []);
    }
}
