//! The files written: `<name>.min.<ext>` beside the original, which is not touched; or, when the person chose so, in the
//! original's place, once that is in the recycle bin ([`replace_original`]). Nothing that is there is written
//! over, but for the file this plug-in wrote for the same picture a moment ago, while it still is as it was left.

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::hash::{DefaultHasher, Hasher};
use std::io::{self, ErrorKind, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use lang::{tr, trf, Spoken, Text};
use tinyimg_core::Format;

use crate::desktop::{move_new, on_fat, READ_AND_MOVE};

/// The extensions taken, in lower case.
pub const EXTENSIONS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];

/// How much of an original's name is kept in the result's, in the UTF-16 units a file system counts, which takes 255.
const MAX_STEM: usize = 200;

/// Feed the hasher the same slices in memory and on disk. A Hasher may care where each write ends.
const HASH_CHUNK: usize = 64 * 1024;

/// A file as it was when this plug-in wrote or read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    pub path: PathBuf,
    size: u64,
    /// Another file with the same bytes may hold more than these: other streams, other rights.
    modified: SystemTime,
    /// Of the bytes: another program may keep the length and the time.
    hash: u64,
}

impl Known {
    fn new(path: &Path, bytes: &[u8], modified: SystemTime) -> Known {
        Known {
            path: path.into(),
            size: bytes.len() as u64,
            modified,
            hash: hash(bytes),
        }
    }

    /// Reads a file of `most` bytes at most; a longer one is [`ErrorKind::FileTooLarge`], also one that grows meanwhile.
    pub fn read(path: &Path, most: u64) -> io::Result<(Known, Vec<u8>)> {
        let file = File::open(path)?;
        let metadata = file.metadata()?;
        let modified = metadata.modified()?;
        let bytes = read_bytes(file, metadata.len(), most)?;
        Ok((Known::new(path, &bytes, modified), bytes))
    }

    /// Both held the same bytes, wherever they are.
    pub fn same(&self, other: &Known) -> bool {
        (self.size, self.hash) == (other.size, other.hash)
    }

    /// Nobody changed it since.
    pub fn untouched(&self) -> bool {
        self.is_at(&self.path)
    }

    /// The file at `path` is this one.
    fn is_at(&self, path: &Path) -> bool {
        self.seems_at(path) && self.check_file(path).unwrap_or(false)
    }

    fn check_file(&self, path: &Path) -> io::Result<bool> {
        let file = File::open(path)?;
        let metadata = file.metadata()?;
        if metadata.len() != self.size || metadata.modified()? != self.modified {
            return Ok(false);
        }
        self.matches_contents(file)
    }

    fn matches_contents(&self, mut reader: impl Read) -> io::Result<bool> {
        let mut left = usize::try_from(self.size).map_err(|_| ErrorKind::FileTooLarge)?;
        let mut buffer = vec![0; left.min(HASH_CHUNK)];
        let mut hasher = DefaultHasher::new();
        while left > 0 {
            let part = &mut buffer[..left.min(HASH_CHUNK)];
            reader.read_exact(part)?;
            hasher.write(part);
            left -= part.len();
        }
        // A file that grew while we read it no longer matches.
        loop {
            match reader.read(&mut [0]) {
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                n => return Ok(n? == 0 && hasher.finish() == self.hash),
            }
        }
    }

    /// By its length and time alone, without reading it.
    fn seems_at(&self, path: &Path) -> bool {
        let now = fs::metadata(path).and_then(|m| Ok((m.len(), m.modified()?)));
        now.is_ok_and(|now| now == (self.size, self.modified))
    }

    /// Takes it away again, unless somebody changed it.
    pub fn remove(&self) -> io::Result<Option<Spoken>> {
        Ok(self.take_aside()?.and_then(discard))
    }

    /// Moves the file out of its place, where it still is what it was. It is looked at once more after the move, when
    /// nobody finds it by its name any more: one that somebody changed at the last moment goes back.
    fn take_aside(&self) -> io::Result<Option<PathBuf>> {
        if !self.untouched() {
            return Ok(None);
        }
        let aside = passing(&self.path);
        if move_new(&self.path, &aside).is_err() {
            return Ok(None);
        }
        if self.is_at(&aside) {
            return Ok(Some(aside));
        }
        put_back(&aside, &self.path).map(|()| None)
    }
}

/// Leave room to check for EOF without doubling the buffer. The length may already be out of date.
fn read_bytes(file: impl Read, len: u64, most: u64) -> io::Result<Vec<u8>> {
    let hint = len.min(most).min(crate::state::MAX_FILE_BYTES);
    let capacity = usize::try_from(hint + 1).map_err(|_| ErrorKind::OutOfMemory)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(capacity)?;
    file.take(most.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > most {
        return Err(ErrorKind::FileTooLarge.into());
    }
    // A much smaller picture needn't keep the original allocation while waiting for compression.
    if bytes.len() < capacity / 2 {
        let mut smaller = Vec::new();
        if smaller.try_reserve_exact(bytes.len()).is_ok() {
            smaller.extend_from_slice(&bytes);
            return Ok(smaller);
        }
    }
    Ok(bytes)
}

/// The old name is free even if Windows refuses to delete the file under its temporary name.
fn discard(aside: PathBuf) -> Option<Spoken> {
    #[cfg(test)]
    let _lock = crate::tests::LOCK_DISCARD.replace(false).then(|| {
        OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&aside)
            .unwrap()
    });
    match fs::remove_file(&aside) {
        Ok(()) => None,
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(_) => Some(Spoken::of(|| {
            trf!(
                "旧结果未能删除，临时文件在 {}",
                "Couldn’t delete the earlier result. A temporary file is at {}",
                aside.display()
            )
        })),
    }
}

fn hash(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for part in bytes.chunks(HASH_CHUNK) {
        hasher.write(part);
    }
    hasher.finish()
}

/// A name in the same folder for a file that has it for a moment, short however long the file's own is.
fn passing(path: &Path) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    path.with_file_name(format!(".tinyimg-{}-{n}.tmp", std::process::id()))
}

/// The file is known not to be there, which is more than that it cannot be looked at.
pub fn gone(path: &Path) -> bool {
    matches!(path.try_exists(), Ok(false))
}

/// Gives a file its name back. Where another has taken that name meanwhile it gets the next free one. The error says, for
/// the person, where the file is.
fn put_back(aside: &Path, path: &Path) -> io::Result<()> {
    let part = |p: Option<&OsStr>| p.unwrap_or_default().to_string_lossy().into_owned();
    let (stem, ext) = (part(path.file_stem()), part(path.extension()));
    let mut to = path.to_path_buf();
    for n in 1..=1_000 {
        match move_new(aside, &to) {
            Ok(()) if n == 1 => return Ok(()),
            Ok(()) => {
                let now = part(to.file_name());
                let why = Spoken::of(|| {
                    trf!(
                        "原处刚有了别的文件；之前的文件现在叫 {now}",
                        "Another file just appeared there. The earlier file is now named {now}"
                    )
                });
                return Err(io::Error::other(why));
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                to = path.with_file_name(format!("{stem} ({n}).{ext}"));
            }
            Err(_) => break,
        }
    }
    let now = part(aside.file_name());
    let why: Spoken = match aside.try_exists() {
        Ok(true) => Spoken::of(|| {
            trf!(
                "之前的文件没能改回原名，现在叫 {now}",
                "The earlier file couldn’t get its name back. It’s now named {now}"
            )
        }),
        Ok(false) => Text::new("之前的文件不见了", "The earlier file is missing.").into(),
        Err(e) => Spoken::of(|| {
            trf!(
                "之前的文件没能改回原名，可能还叫 {now}，但无法确认：{}",
                "The earlier file couldn’t get its name back. It may still be named {now}, but that couldn’t be confirmed. {}",
                said(&e)
            )
        }),
    };
    Err(io::Error::other(why))
}

/// What went wrong, in the language in use. Windows' own words are in the one it is in.
pub fn said(e: &io::Error) -> String {
    match (e.kind(), e.raw_os_error()) {
        (ErrorKind::PermissionDenied, _) => tr!(
            "没有权限，或文件正被别的程序占用",
            "You don’t have permission, or another app is using the file"
        )
        .into(),
        (ErrorKind::StorageFull, _) => tr!("磁盘满了", "The disk is full").into(),
        (ErrorKind::NotFound, _) => tr!("找不到这个位置", "This location can’t be found").into(),
        (_, Some(32 | 33)) => tr!("文件正被别的程序占用", "Another app is using the file").into(),
        (_, Some(code)) => trf!("错误 {code}", "Error {code}"),
        _ => e.to_string(),
    }
}

/// Brings an original back from the recycle bin. The error says, for the person, where it is.
fn bring_back(bin: &Path, path: &Path) -> io::Result<()> {
    move_new(bin, path).map_err(|e| {
        let why: Spoken = match bin.try_exists() {
            Ok(false) => Text::new(
                "没能替换，原图也已经不在回收站里",
                "Couldn’t replace the original, and it’s no longer in the Recycle Bin."
            ).into(),
            Ok(true) if e.kind() == ErrorKind::AlreadyExists => {
                Text::new(
                    "原处刚有了别的文件；原图在回收站里",
                    "Another file just appeared there. The original is in the Recycle Bin."
                ).into()
            }
            Ok(true) => Spoken::of(|| trf!(
                "没能把原图放回原处；原图在回收站里：{}",
                "Couldn’t put the original back. It’s in the Recycle Bin. {}",
                said(&e)
            )),
            Err(e) => Spoken::of(|| trf!(
                "没能把原图放回原处；原图应该在回收站里，但无法确认：{}",
                "Couldn’t put the original back. It should be in the Recycle Bin, but that couldn’t be confirmed. {}",
                said(&e)
            )),
        };
        io::Error::other(why)
    })
}

/// The result for `original`, in place of `before` when there is one, and any cleanup warning.
pub fn write(
    original: &Path,
    format: Format,
    before: Option<&Known>,
    bytes: &[u8],
) -> io::Result<(Known, Option<Spoken>)> {
    if let Some(before) = before.filter(|b| b.seems_at(&b.path)) {
        if let Some(written) = replace(before, bytes)? {
            return Ok(written);
        }
    }
    let name = original.file_name().unwrap_or_default().to_string_lossy();
    let (stem, ext) = output_name(&name, format);
    for n in 0..1_000 {
        let name = match n {
            0 => format!("{stem}.{ext}"),
            n => format!("{stem} ({n}).{ext}"),
        };
        let path = original.with_file_name(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((fill(file, &path, bytes)?.known, None)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

/// What came of putting a result where its original is.
pub enum Placed {
    /// It is there; the original is in the recycle bin, at this path.
    Replaced(Known, PathBuf),
    /// The result is nowhere yet, for this reason.
    Kept(Text),
}

/// Puts `bytes` where `original` is, once `recycle` has it in the recycle bin. The original is never deleted: the result is
/// on the disk before it is moved, and it comes back when the result cannot take its place, or when it turns out in the bin
/// that somebody changed it at the last moment ([`ErrorKind::ResourceBusy`]).
pub fn replace_original(
    original: &Known,
    bytes: &[u8],
    recycle: impl FnOnce(&Path) -> Option<PathBuf>,
) -> io::Result<Placed> {
    let path = original.path.as_path();
    if fs::metadata(path).is_ok_and(|m| m.permissions().readonly()) {
        return Ok(Placed::Kept(Text::new(
            "原图只读，没有替换",
            "The original is read-only, so it wasn’t replaced",
        )));
    }
    let new = New::beside(path, bytes)?;
    let placed = || {
        if !original.untouched() {
            return Err(ErrorKind::ResourceBusy.into());
        }
        let Some(bin) = recycle(path) else {
            return Ok(Placed::Kept(if gone(path) {
                Text::new(
                    "原图不见了，没有替换",
                    "The original is missing, so it wasn’t replaced",
                )
            } else {
                Text::new(
                    "原图不能移到回收站，没有替换",
                    "The original can’t be moved to the Recycle Bin, so it wasn’t replaced",
                )
            }));
        };
        let moved = if original.is_at(&bin) {
            move_new(&new.known.path, path)
        } else {
            Err(ErrorKind::ResourceBusy.into())
        };
        if let Err(e) = moved {
            // Where somebody has put a new file meanwhile, that one stays.
            return Err(bring_back(&bin, path).err().unwrap_or(e));
        }
        Ok(Placed::Replaced(new.known_at(path), bin))
    };
    let placed = placed();
    if !matches!(placed, Ok(Placed::Replaced(..))) {
        new.remove();
    }
    placed
}

/// `now` as the drive the file is on can keep it. FAT keeps whole even seconds, and what is finer may be gone only once the
/// file is closed.
fn time_to_keep(file: &File, now: SystemTime) -> SystemTime {
    if !on_fat(file) {
        return now;
    }
    let since = now.duration_since(UNIX_EPOCH).unwrap_or_default();
    UNIX_EPOCH + Duration::from_secs(since.as_secs() / 2 * 2)
}

/// Whole or not at all: a file that could not be filled goes.
fn fill(mut file: File, path: &Path, bytes: &[u8]) -> io::Result<New> {
    let written = if bytes.is_empty() {
        Err(ErrorKind::InvalidData.into())
    } else {
        file.write_all(bytes)
    };
    // Set by hand the time is final, whenever the file is closed.
    let filled = written.and_then(|()| {
        file.set_modified(time_to_keep(&file, SystemTime::now()))?;
        file.metadata()?.modified()
    });
    match filled {
        Ok(modified) => Ok(New {
            known: Known::new(path, bytes, modified),
            file,
        }),
        Err(e) => {
            drop(file);
            let _ = fs::remove_file(path);
            Err(e)
        }
    }
}

/// The old file goes when the new one is there whole. `None`: somebody changed the old one, which stays.
fn replace(before: &Known, bytes: &[u8]) -> io::Result<Option<(Known, Option<Spoken>)>> {
    let new = New::beside(&before.path, bytes)?;
    let placed = before.take_aside().and_then(|old| {
        let Some(old) = old else { return Ok(None) };
        match move_new(&new.known.path, &before.path) {
            Ok(()) => Ok(Some(old)),
            Err(e) => Err(put_back(&old, &before.path).err().unwrap_or(e)),
        }
    });
    let Ok(Some(old)) = placed else {
        new.remove();
        return placed.map(|_| None);
    };
    Ok(Some((new.known_at(&before.path), discard(old))))
}

/// A file just written, and still open.
struct New {
    known: Known,
    file: File,
}

impl New {
    /// The result in a file of a passing name in the same folder, from where it takes its place in one step. Until this is
    /// dropped nobody else can write to it.
    fn beside(path: &Path, bytes: &[u8]) -> io::Result<New> {
        let path = passing(path);
        let mut options = OpenOptions::new();
        options
            .write(true)
            .create_new(true)
            .share_mode(READ_AND_MOVE);
        fill(options.open(&path)?, &path, bytes)
    }

    /// Once it was moved to `path`.
    fn known_at(&self, path: &Path) -> Known {
        Known {
            path: path.into(),
            ..self.known.clone()
        }
    }

    fn remove(self) {
        drop(self.file);
        let _ = fs::remove_file(self.known.path);
    }
}

/// `<stem>.min` and the extension, from the original's name. The extension is the original's when it has one (`.jpeg`
/// stays `.jpeg`), else the format's. A name that ends in `.min` already gets no second one.
fn output_name(original: &str, format: Format) -> (String, String) {
    let (stem, ext) = match original.rsplit_once('.') {
        Some((stem, ext))
            if !stem.is_empty()
                && !ext.is_empty()
                && ext.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            (stem, ext)
        }
        _ => (original, format.extension()),
    };
    let stem = stem.strip_suffix(".min").unwrap_or(stem);
    let mut length = 0;
    let fits = |c: &char| {
        length += c.len_utf16();
        length <= MAX_STEM
    };
    let stem: String = stem.chars().take_while(fits).collect();
    (format!("{stem}.min"), ext.into())
}

/// Whether the name has one of the [`EXTENSIONS`].
pub fn is_picture(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Folder;

    fn write(
        original: &Path,
        format: Format,
        before: Option<&Known>,
        bytes: &[u8],
    ) -> io::Result<Known> {
        let (written, warning) = super::write(original, format, before, bytes)?;
        assert_eq!(warning, None);
        Ok(written)
    }

    fn name(written: &Known) -> String {
        written
            .path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn output_names_keep_the_extension() {
        for (from, to) in [
            ("a.png", "a.min.png"),
            ("照片 #1.JPEG", "照片 #1.min.JPEG"),
            ("no-extension", "no-extension.min.png"),
            (".png", ".png.min.png"),
            ("a.min.png", "a.min.png"),
            ("v1.2 final", "v1.2 final.min.png"),
        ] {
            let (stem, ext) = output_name(from, Format::Png);
            assert_eq!(format!("{stem}.{ext}"), to);
        }
        let long = output_name(&format!("{}.png", "长".repeat(250)), Format::Png).0;
        assert_eq!(long.chars().count(), MAX_STEM + 4);
        let long = output_name(&format!("{}.png", "𠮷".repeat(120)), Format::Png).0;
        assert_eq!(long.encode_utf16().count(), MAX_STEM + 4);
    }

    #[test]
    fn an_empty_result_never_reaches_the_recycle_bin_or_the_output() {
        let dir = Folder::new();
        let original = dir.file("a.png", b"original");
        let (known, _) = Known::read(&original, 100).unwrap();
        let recycle = |_: &Path| panic!("the original must stay where it is");
        assert!(replace_original(&known, &[], recycle).is_err());
        assert!(write(&original, Format::Png, None, &[]).is_err());
        assert_eq!(dir.names(), ["a.png"]);
        assert_eq!(fs::read(&original).unwrap(), b"original");
    }

    #[test]
    fn nothing_that_is_there_is_written_over() {
        let dir = Folder::new();
        let original = dir.file("a.png", b"original");
        let taken = dir.file("a.min.png", b"somebody's");
        let first = write(&original, Format::Png, None, b"one").unwrap();
        assert_eq!(name(&first), "a.min (1).png");
        let second = write(&original, Format::Png, None, b"two").unwrap();
        assert_eq!(name(&second), "a.min (2).png");
        assert_eq!(fs::read(&original).unwrap(), b"original");
        assert_eq!(fs::read(&taken).unwrap(), b"somebody's");
        assert_eq!(fs::read(&first.path).unwrap(), b"one");
    }

    #[test]
    fn its_own_file_is_replaced_until_somebody_changes_it() {
        let dir = Folder::new();
        let original = dir.file("a.png", b"original");
        let first = write(&original, Format::Png, None, b"one").unwrap();
        let again = write(&original, Format::Png, Some(&first), b"three").unwrap();
        assert_eq!(again.path, first.path);
        assert_eq!(fs::read(&again.path).unwrap(), b"three");
        assert_eq!(dir.names(), ["a.min.png", "a.png"], "nothing left over");

        fs::write(&again.path, b"the person's edit").unwrap();
        let new = write(&original, Format::Png, Some(&again), b"four").unwrap();
        assert_eq!(name(&new), "a.min (1).png");
        again.remove().unwrap();
        assert_eq!(fs::read(&again.path).unwrap(), b"the person's edit");
        new.remove().unwrap();
        assert_eq!(dir.names(), ["a.min.png", "a.png"]);
        // One that is gone is written anew.
        let back = write(&original, Format::Png, Some(&new), b"five").unwrap();
        assert_eq!(name(&back), "a.min (1).png");
    }

    /// Regression: it could be written to until it had its place, and was then taken for the result.
    #[test]
    fn nobody_writes_to_a_result_on_its_way() {
        let dir = Folder::new();
        let place = dir.file("a.png", b"");
        let new = New::beside(&place, b"new").unwrap();
        assert!(fs::write(&new.known.path, b"other").is_err());
        assert_eq!(fs::read(&new.known.path).unwrap(), b"new");
        let to = dir.0.join("b.png");
        move_new(&new.known.path, &to).unwrap();
        assert!(fs::write(&to, b"other").is_err());
        let known = new.known_at(&to);
        drop(new);
        assert_eq!(fs::read(&to).unwrap(), b"new");
        assert!(known.untouched(), "closing it changes nothing");
        New::beside(&place, b"new").unwrap().remove();
        assert_eq!(dir.names(), ["a.png", "b.png"]);
    }

    /// Regression: the times were whole even seconds everywhere, so that a program that copies what is newer passed over a
    /// second result.
    #[test]
    fn a_result_has_the_time_it_was_written_at() {
        let dir = Folder::new();
        let original = dir.file("a.png", b"");
        let first = write(&original, Format::Png, None, b"one").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let second = write(&original, Format::Png, Some(&first), b"two").unwrap();
        assert_eq!(first.path, second.path);
        if !on_fat(&File::open(&original).unwrap()) {
            assert!(second.modified > first.modified);
        }
    }

    /// Regression: the bytes alone were compared, and what else the other file held went with it.
    #[test]
    fn another_file_with_the_same_bytes_is_not_this_one() {
        let dir = Folder::new();
        let original = dir.file("a.png", b"");
        let written = write(&original, Format::Png, None, b"one").unwrap();
        fs::remove_file(&written.path).unwrap();
        fs::write(&written.path, b"one").unwrap();
        let stream = format!("{}:note", written.path.display());
        fs::write(&stream, b"the person's").unwrap();
        let file = OpenOptions::new().write(true).open(&written.path).unwrap();
        file.set_modified(written.modified + Duration::from_secs(60))
            .unwrap();
        drop(file);
        written.remove().unwrap();
        let next = write(&original, Format::Png, Some(&written), b"two").unwrap();
        assert_eq!(name(&next), "a.min (1).png");
        assert_eq!(fs::read(&stream).unwrap(), b"the person's");
    }

    #[test]
    fn verification_reads_whole_chunks_even_across_short_reads() {
        let dir = Folder::new();
        let n = HASH_CHUNK;
        for len in [0, 1, n - 1, n, n + 1, 2 * n] {
            let bytes: Vec<_> = (0..len).map(|i| (i % 251) as u8).collect();
            let path = dir.file("a.png", &bytes);
            let (known, _) = Known::read(&path, len as u64).unwrap();
            assert!(known.untouched());
            let (first, rest) = bytes.split_at(len.min(3));
            assert!(known.matches_contents(first.chain(rest)).unwrap());
            let longer = bytes.as_slice().chain(&b"x"[..]);
            assert!(!known.matches_contents(longer).unwrap());
            if len > 0 {
                let short = known.matches_contents(&bytes[..len - 1]).unwrap_err();
                assert_eq!(short.kind(), ErrorKind::UnexpectedEof);
            }
        }
    }

    #[test]
    fn a_read_error_is_not_the_end_of_the_file() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("read failed"))
            }
        }
        let known = Known::new(Path::new("a.png"), b"abc", UNIX_EPOCH);
        assert!(known.matches_contents((&b"ab"[..]).chain(Broken)).is_err());
        assert!(known.matches_contents((&b"abc"[..]).chain(Broken)).is_err());
    }

    fn edit_at_same_time(path: &Path, bytes: &[u8], modified: SystemTime) {
        let mut file = File::create(path).unwrap();
        file.write_all(bytes).unwrap();
        file.set_modified(modified).unwrap();
    }

    #[test]
    fn a_last_moment_edit_to_the_original_comes_back_from_the_bin() {
        let dir = Folder::new();
        let mut bytes = vec![1; HASH_CHUNK + 1];
        let path = dir.file("a.png", &bytes);
        let (original, _) = Known::read(&path, bytes.len() as u64).unwrap();
        bytes[HASH_CHUNK] = 2;
        let changed = replace_original(&original, b"new", |from| {
            let bin = dir.0.join("bin.png");
            move_new(from, &bin).unwrap();
            edit_at_same_time(&bin, &bytes, original.modified);
            assert!(original.seems_at(&bin));
            Some(bin)
        });
        assert_eq!(changed.err().unwrap().kind(), ErrorKind::ResourceBusy);
        assert_eq!(dir.names(), ["a.png"]);
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }

    /// Regression: length and time alone were compared.
    #[test]
    fn a_change_of_the_same_length_and_time_is_seen() {
        let dir = Folder::new();
        let path = dir.file("a.png", b"original");
        let mut bytes = vec![1; 2 * HASH_CHUNK + 1];
        let written = write(&path, Format::Png, None, &bytes).unwrap();
        assert!(written.untouched());
        for i in [0, HASH_CHUNK, bytes.len() - 1] {
            bytes[i] = 2;
            edit_at_same_time(&written.path, &bytes, written.modified);
            assert!(written.seems_at(&written.path));
            assert!(!written.untouched());
            written.remove().unwrap();
            assert_eq!(fs::read(&written.path).unwrap(), bytes);
            bytes[i] = 1;
        }
        let next = write(&path, Format::Png, Some(&written), b"new").unwrap();
        assert_eq!(name(&next), "a.min (1).png");
        assert_eq!(fs::read(path).unwrap(), b"original");
    }

    /// Regression: it stayed under its passing name, and nobody was told.
    #[test]
    fn a_file_whose_name_was_taken_gets_one_that_can_be_found() {
        let dir = Folder::new();
        let place = dir.file("a.min.png", b"somebody's");
        dir.file("a.min (1).png", b"another");
        let aside = dir.file(".tinyimg-1-1.tmp", b"ours");
        let said = put_back(&aside, &place).unwrap_err();
        assert!(said.to_string().ends_with("现在叫 a.min (2).png"));
        let names = ["a.min (1).png", "a.min (2).png", "a.min.png"];
        assert_eq!(dir.names(), names);
        assert_eq!(fs::read(dir.0.join(names[1])).unwrap(), b"ours");
    }

    #[test]
    fn every_name_is_tried() {
        let dir = Folder::new();
        let place = dir.file("a.png", b"");
        for n in 1..999 {
            dir.file(&format!("a ({n}).png"), b"");
        }
        let aside = dir.file("aside.tmp", b"ours");
        let said = put_back(&aside, &place).unwrap_err().to_string();
        assert!(said.ends_with("现在叫 a (999).png"), "{said}");
        let aside = dir.file("aside.tmp", b"ours");
        let said = put_back(&aside, &place).unwrap_err().to_string();
        assert!(said.ends_with("现在叫 aside.tmp"), "{said}");
    }

    /// Regression: whatever went wrong was told as a name that was taken, also of a file that was gone.
    #[test]
    fn a_file_that_cannot_go_back_is_told_as_it_is() {
        let dir = Folder::new();
        let (aside, place) = (dir.0.join("aside.tmp"), dir.0.join("a.png"));
        let said = |e: io::Result<()>| e.unwrap_err().to_string();
        assert_eq!(said(put_back(&aside, &place)), "之前的文件不见了");
        let gone = said(bring_back(&aside, &place));
        assert_eq!(gone, "没能替换，原图也已经不在回收站里");
        // Another reason than the name: there is no such folder.
        dir.file("aside.tmp", b"ours");
        let nowhere = dir.0.join("none").join("a.png");
        assert!(said(put_back(&aside, &nowhere)).ends_with("现在叫 aside.tmp"));
        let back = || said(bring_back(&aside, &nowhere));
        assert!(back().starts_with("没能把原图放回原处"));
        // Regression: why it was so was in the language Windows is in.
        let back = lang::with(lang::Lang::En, back);
        assert!(back.ends_with("This location can’t be found"), "{back}");
        assert_eq!(fs::read(&aside).unwrap(), b"ours");
    }

    #[test]
    fn no_more_is_read_than_asked_for() {
        let dir = Folder::new();
        let path = dir.file("a.png", b"12345");
        assert_eq!(Known::read(&path, 5).unwrap().1, b"12345");
        let long = Known::read(&path, 4).unwrap_err();
        assert_eq!(long.kind(), ErrorKind::FileTooLarge);
    }

    #[test]
    fn read_checks_the_limit_even_when_the_file_grows() {
        let mut input = &b"123456"[..];
        let err = read_bytes(&mut input, 2, 4).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::FileTooLarge);
        assert_eq!(input, b"6");
        assert_eq!(read_bytes(input, 0, 1).unwrap(), b"6");
    }

    #[test]
    fn read_uses_the_actual_size_when_the_file_shrinks() {
        let bytes = read_bytes(&b"abc"[..], u64::MAX, 65_536).unwrap();
        assert_eq!(bytes, b"abc");
        assert!(bytes.capacity() < 65_536);
        let dir = Folder::new();
        let path = dir.file("empty.png", b"");
        assert!(Known::read(&path, 0).unwrap().1.is_empty());
        assert!(Known::read(&path, u64::MAX).unwrap().1.is_empty());
    }

    #[test]
    fn an_original_is_replaced_only_once_it_is_in_the_bin() {
        let dir = Folder::new();
        // As long as a name may be: the passing one is short.
        let long = format!("{}.png", "a".repeat(251));
        let path = dir.file(&long, b"original");
        let original = Known::read(&path, 100).unwrap().0;
        let bin = path.with_file_name("$R1.png");
        let to_bin = |from: &Path| {
            fs::rename(from, &bin).unwrap();
            Some(bin.clone())
        };
        let kept = replace_original(&original, b"new", |_| None).unwrap();
        assert!(matches!(kept, Placed::Kept(why) if why.contains("回收站")));
        assert_eq!(fs::read(&path).unwrap(), b"original");
        assert_eq!(dir.names(), [long.as_str()], "nothing left over");

        // Changed after the last look at it: it comes back out of the bin.
        let changed = replace_original(&original, b"new", |from| {
            fs::write(from, b"the person's edit").unwrap();
            to_bin(from)
        });
        assert_eq!(changed.err().unwrap().kind(), ErrorKind::ResourceBusy);
        assert_eq!(fs::read(&path).unwrap(), b"the person's edit");
        // And before it: the bin is not asked.
        let changed = replace_original(&original, b"new", |_| panic!("not asked"));
        assert_eq!(changed.err().unwrap().kind(), ErrorKind::ResourceBusy);
        assert_eq!(dir.names(), [long.as_str()]);

        // Somebody writes a file there in between: it is theirs, and the original stays in the bin.
        dir.file(&long, b"original");
        let original = Known::read(&path, 100).unwrap().0;
        let taken = replace_original(&original, b"new", |from| {
            let bin = to_bin(from);
            fs::write(from, b"somebody's").unwrap();
            bin
        });
        let taken = taken.err().unwrap();
        assert_eq!(taken.to_string(), "原处刚有了别的文件；原图在回收站里");
        assert_eq!(fs::read(&path).unwrap(), b"somebody's");
        assert_eq!(fs::read(&bin).unwrap(), b"original");
        assert_eq!(dir.names(), ["$R1.png", long.as_str()]);
        fs::remove_file(&bin).unwrap();

        // Gone, and nobody knows where to.
        let original = Known::read(&path, 100).unwrap().0;
        let lost = replace_original(&original, b"new", |from| {
            fs::remove_file(from).unwrap();
            None
        });
        assert!(matches!(lost, Ok(Placed::Kept(why)) if why.contains("不见了")));
        assert_eq!(dir.names(), [""; 0]);

        dir.file(&long, b"original");
        let original = Known::read(&path, 100).unwrap().0;
        let Placed::Replaced(written, at) = replace_original(&original, b"new", to_bin).unwrap()
        else {
            panic!("kept");
        };
        assert_eq!((&written.path, &at), (&path, &bin));
        assert_eq!(fs::read(&path).unwrap(), b"new");

        let mut only_read = fs::metadata(&path).unwrap().permissions();
        only_read.set_readonly(true);
        fs::set_permissions(&path, only_read.clone()).unwrap();
        let kept = replace_original(&written, b"newer", |_| panic!("not asked")).unwrap();
        assert!(matches!(kept, Placed::Kept(why) if why.contains("只读")));
        #[allow(clippy::permissions_set_readonly_false)]
        only_read.set_readonly(false);
        fs::set_permissions(&path, only_read).unwrap();
    }

    #[test]
    fn a_picture_is_known_by_its_extension() {
        assert!(is_picture(Path::new("C:/a/b.PNG")) && is_picture(Path::new("b.jpeg")));
        assert!(!is_picture(Path::new("C:/a.png/b.gif")) && !is_picture(Path::new("png")));
    }
}
