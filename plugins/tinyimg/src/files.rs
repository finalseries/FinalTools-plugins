//! The files written: `<name>.min.<ext>` beside the original, which is not touched; or, when the person chose so, in the
//! original's place, once that is in the recycle bin ([`replace_original`]). Nothing that is there is written
//! over, but for the file this plug-in wrote for the same picture a moment ago, while it still is as it was left.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tinyimg_core::Format;

/// The extensions taken, in lower case.
pub const EXTENSIONS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];

/// Characters of an original's name kept in the result's: with what is added, a file system takes it.
const MAX_STEM: usize = 200;

/// A file this plug-in wrote, as it left it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub path: PathBuf,
    size: u64,
    modified: SystemTime,
}

impl Written {
    /// The file as it is now.
    pub fn of(path: PathBuf) -> io::Result<Written> {
        let meta = fs::metadata(&path)?;
        Ok(Written {
            size: meta.len(),
            modified: meta.modified()?,
            path,
        })
    }

    /// Nobody changed it since.
    pub fn untouched(&self) -> bool {
        Written::of(self.path.clone()).is_ok_and(|now| now == *self)
    }

    /// Takes it away again, unless somebody changed it.
    pub fn remove(&self) {
        if self.untouched() {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// The result for `original`, in place of `before` when there is one.
pub fn write(
    original: &Path,
    format: Format,
    before: Option<&Written>,
    bytes: &[u8],
) -> io::Result<Written> {
    if let Some(before) = before.filter(|b| b.untouched()) {
        return replace(&before.path, bytes);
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
            Ok(file) => return fill(file, &path, bytes).and_then(|()| Written::of(path)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

/// What came of putting a result where its original is.
pub enum Placed {
    /// It is there; the original is in the recycle bin, at this path.
    Replaced(Written, PathBuf),
    /// The original stayed where it is, untouched: it is read-only, or there is no recycle bin for it.
    Kept,
}

/// Puts `bytes` where `original` is, once `recycle` has it in the recycle bin. The original is never deleted: the result is
/// on the disk before it is moved, and it comes back when the result cannot take its place.
pub fn replace_original(
    original: &Path,
    bytes: &[u8],
    recycle: impl FnOnce(&Path) -> Option<PathBuf>,
) -> io::Result<Placed> {
    if fs::metadata(original)?.permissions().readonly() {
        return Ok(Placed::Kept);
    }
    let beside = beside(original, bytes)?;
    let Some(bin) = recycle(original) else {
        let _ = fs::remove_file(&beside);
        return Ok(Placed::Kept);
    };
    let placed = if original.exists() {
        // Somebody put a new file there just now.
        Err(ErrorKind::AlreadyExists.into())
    } else {
        fs::rename(&beside, original)
    };
    if let Err(e) = placed {
        if !original.exists() {
            let _ = fs::rename(&bin, original);
        }
        let _ = fs::remove_file(&beside);
        return Err(e);
    }
    Ok(Placed::Replaced(Written::of(original.into())?, bin))
}

/// Whole or not at all: a file that could not be filled goes.
fn fill(mut file: File, path: &Path, bytes: &[u8]) -> io::Result<()> {
    let filled = file.write_all(bytes);
    drop(file);
    if filled.is_err() {
        let _ = fs::remove_file(path);
    }
    filled
}

/// The old file stays until the new one is there whole.
fn replace(path: &Path, bytes: &[u8]) -> io::Result<Written> {
    let beside = beside(path, bytes)?;
    fs::rename(&beside, path).inspect_err(|_| {
        let _ = fs::remove_file(&beside);
    })?;
    Written::of(path.to_path_buf())
}

/// The bytes in a file of a passing name in the same folder, from where they take their place in one step.
fn beside(path: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let beside = path.with_file_name(format!("{name}.{}.tmp", std::process::id()));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&beside)?;
    fill(file, &beside, bytes)?;
    Ok(beside)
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
    let stem: String = stem.chars().take(MAX_STEM).collect();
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

    fn name(written: &Written) -> String {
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
        again.remove();
        assert_eq!(fs::read(&again.path).unwrap(), b"the person's edit");
        new.remove();
        assert_eq!(dir.names(), ["a.min.png", "a.png"]);
        // One that is gone is written anew.
        let back = write(&original, Format::Png, Some(&new), b"five").unwrap();
        assert_eq!(name(&back), "a.min (1).png");
    }

    #[test]
    fn an_original_is_replaced_only_once_it_is_in_the_bin() {
        let dir = Folder::new();
        let original = dir.file("a.png", b"original");
        let bin = dir.file("bin", b"").with_file_name("$R1.png");
        let kept = replace_original(&original, b"new", |_| None).unwrap();
        assert!(matches!(kept, Placed::Kept));
        assert_eq!(fs::read(&original).unwrap(), b"original");
        assert_eq!(dir.names(), ["a.png", "bin"], "nothing left over");

        // Somebody writes a file there in between: it is theirs, and the original stays in the bin.
        let taken = replace_original(&original, b"new", |from| {
            fs::rename(from, &bin).unwrap();
            fs::write(from, b"somebody's").unwrap();
            Some(bin.clone())
        });
        assert!(taken.is_err());
        assert_eq!(fs::read(&original).unwrap(), b"somebody's");
        assert_eq!(fs::read(&bin).unwrap(), b"original");
        assert_eq!(dir.names(), ["$R1.png", "a.png", "bin"]);

        let placed = replace_original(&original, b"new", |from| {
            fs::rename(from, &bin).unwrap();
            Some(bin.clone())
        });
        let Placed::Replaced(written, at) = placed.unwrap() else {
            panic!("kept");
        };
        assert_eq!((written.path.as_path(), at), (original.as_path(), bin));
        assert_eq!(fs::read(&original).unwrap(), b"new");

        let mut only_read = fs::metadata(&original).unwrap().permissions();
        only_read.set_readonly(true);
        fs::set_permissions(&original, only_read.clone()).unwrap();
        let kept = replace_original(&original, b"newer", |_| panic!("not asked")).unwrap();
        assert!(matches!(kept, Placed::Kept));
        #[allow(clippy::permissions_set_readonly_false)]
        only_read.set_readonly(false);
        fs::set_permissions(&original, only_read).unwrap();
    }

    #[test]
    fn a_picture_is_known_by_its_extension() {
        assert!(is_picture(Path::new("C:/a/b.PNG")) && is_picture(Path::new("b.jpeg")));
        assert!(!is_picture(Path::new("C:/a.png/b.gif")) && !is_picture(Path::new("png")));
    }
}
