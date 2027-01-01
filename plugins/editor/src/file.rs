//! One file on disk: reading it, and writing it so that neither a crash nor another program's change loses anything.

use lang::{tr, trf, Spoken, Text};
use std::borrow::Cow;
use std::ffi::OsString;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::reason;
use crate::text::{self, Code, End, Form};

/// How many files' backups are kept, and how many bytes they have together at most.
const BACKUPS: usize = 50;
const BACKED_UP: u64 = 1 << 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Markdown,
    Text,
    Word,
    Pdf,
}

impl Kind {
    pub fn of(path: &Path) -> Kind {
        let end = path.extension().unwrap_or_default();
        let is = |known: &[&str]| known.iter().any(|k| end.eq_ignore_ascii_case(k));
        if is(&["md", "markdown", "mdown", "mkd"]) {
            Kind::Markdown
        } else if is(&["docx", "docm", "dotx"]) {
            Kind::Word
        } else if is(&["pdf"]) {
            Kind::Pdf
        } else {
            Kind::Text
        }
    }

    /// What the names of its files end with.
    pub fn end(self) -> &'static str {
        match self {
            Kind::Markdown => "md",
            Kind::Text => "txt",
            Kind::Word => "docx",
            Kind::Pdf => "pdf",
        }
    }

    /// Whether its files are text, in one encoding or another.
    pub fn text(self) -> bool {
        matches!(self, Kind::Markdown | Kind::Text)
    }

    /// Larger files are for other programs.
    fn largest(self) -> u64 {
        match self {
            Kind::Pdf => 512 << 20,
            Kind::Word => 256 << 20,
            _ => 64 << 20,
        }
    }
}

/// What a file is to hold.
#[derive(Clone, Copy, Debug)]
pub enum Whole<'a> {
    /// Written in the encoding of the file.
    Text(&'a str),
    Bytes(&'a [u8]),
}

impl<'a> From<&'a str> for Whole<'a> {
    fn from(text: &'a str) -> Whole<'a> {
        Whole::Text(text)
    }
}

impl<'a> From<&'a String> for Whole<'a> {
    fn from(text: &'a String) -> Whole<'a> {
        Whole::Text(text)
    }
}

type Stamp = (Option<SystemTime>, u64);

#[derive(Debug)]
pub struct File {
    pub path: Option<PathBuf>,
    pub form: Form,
    /// Why it may only be looked at.
    pub locked: Option<Text>,
    /// What the file was when it was read or written last.
    stamp: Stamp,
    hash: u64,
    backed_up: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SaveError {
    /// Another program wrote the file since it was read.
    Changed,
    /// It has no place yet, or may not be written.
    NeedsPath,
    /// The encoding of the file does not have this character.
    Unknown(char),
    Failed(Spoken),
}

const NO_BACKUP: Text = Text::new(
    "留不下备份，没有保存",
    "Not saved, because a backup couldn’t be made",
);

fn failed(what: Text) -> impl Fn(std::io::Error) -> SaveError {
    move |e| SaveError::Failed(Spoken::of(|| trf!("{what}：{}", "{what}. {}", reason(&e))))
}

fn stamp(path: &Path) -> Stamp {
    fs::metadata(path).map_or((None, 0), |m| (m.modified().ok(), m.len()))
}

pub fn hash(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

impl File {
    pub fn new(kind: Kind) -> File {
        File {
            path: None,
            form: Form {
                code: Code::Utf8,
                end: match kind {
                    Kind::Text => End::CrLf,
                    _ => End::Lf,
                },
                mixed: false,
            },
            locked: None,
            stamp: (None, 0),
            hash: 0,
            backed_up: false,
        }
    }

    /// Reads a file that is no text.
    pub fn load(path: &Path) -> Result<(File, Vec<u8>), Spoken> {
        let size =
            fs::metadata(path).map_err(|e| Spoken::of(|| trf!("打不开：{}", "{}", reason(&e))))?;
        if size.is_dir() {
            return Err(Text::new("这是一个文件夹", "This is a folder").into());
        }
        let kind = Kind::of(path);
        if size.len() > kind.largest() {
            return Err(Spoken::of(|| {
                trf!(
                    "有 {} MB，太大了",
                    "It’s {} MB, which is too large",
                    size.len() >> 20
                )
            }));
        }
        let stamp = stamp(path);
        let bytes = fs::read(path).map_err(|e| {
            Spoken::of(|| trf!("读不了：{}", "It couldn’t be read. {}", reason(&e)))
        })?;
        // What Word wrote before 2007, and what it locks with a password.
        if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
            return Err(match kind {
                Kind::Word => Text::new(
                    "有密码，或是旧格式改了名字，请先用 Word 另存为没有密码的 .docx",
                    "It has a password, or it’s an old file with a new name. Save it in Word as a .docx without a password first"
                ),
                _ => Text::new(
                    "是旧的 Office 格式，请先用 Word 或 WPS 另存为 .docx",
                    "It’s in an old Office format. Save it as a .docx in Word or WPS first"
                ),
            }
            .into());
        }
        let mut file = File::new(kind);
        file.path = Some(path.into());
        file.stamp = stamp;
        file.hash = hash(&bytes);
        Ok((file, bytes))
    }

    pub fn open(path: &Path) -> Result<(File, String), Spoken> {
        let (mut file, bytes) = File::load(path)?;
        let read = text::read(&bytes).ok_or(Text::new(
            "不是这里能打开的文件",
            "File Editor doesn’t open this kind of file",
        ))?;
        file.form = read.form;
        file.locked = read.damaged.then_some(Text::new(
            "有几个字节不是文字，保存会改掉它们",
            "A few bytes in this file aren’t text, and saving would change them",
        ));
        Ok((file, read.text))
    }

    /// The file a draft belongs to, which may be gone by now. `known` is what it was then.
    pub fn resume(path: &Path, known: u64, kind: Kind) -> File {
        let text = kind.text().then(|| File::open(path).ok()).flatten();
        let mut file = text.map_or_else(|| File::new(kind), |t| t.0);
        file.path = Some(path.into());
        // Not a time a file has, so it is looked at before it is written over.
        file.stamp = (None, u64::MAX);
        file.hash = known;
        file
    }

    pub fn name(&self) -> String {
        let name = self.path.as_deref().and_then(Path::file_name);
        name.map_or(tr!("未命名", "Untitled").into(), |n| {
            n.to_string_lossy().into()
        })
    }

    /// What the file was read or written as last, to know it again.
    pub fn known(&self) -> u64 {
        self.hash
    }

    /// Whether another program changed the file. One that only touched it did not.
    pub fn changed(&mut self) -> bool {
        let Some(path) = &self.path else { return false };
        let now = stamp(path);
        if now == self.stamp || now.0.is_none() {
            return false;
        }
        if fs::read(path).is_ok_and(|bytes| hash(&bytes) == self.hash) {
            self.stamp = now;
            return false;
        }
        true
    }

    /// Writes the file where it is. `over` is after the person said that another program's change may go.
    pub fn save<'a>(
        &mut self,
        whole: impl Into<Whole<'a>>,
        backups: &Path,
        over: bool,
    ) -> Result<(), SaveError> {
        let Some(path) = self.path.clone().filter(|_| self.locked.is_none()) else {
            return Err(SaveError::NeedsPath);
        };
        // Where a link leads, or the link would be replaced by a file.
        let path = fs::canonicalize(&path).unwrap_or(path);
        let before = held(&path)?;
        // By what it holds: its time may be what it was.
        if !over && before.as_deref().is_some_and(|b| hash(b) != self.hash) {
            return Err(SaveError::Changed);
        }
        let bytes = self.bytes(whole.into(), before.as_deref())?;
        if before.as_deref() == Some(&*bytes) {
            self.note(&path, &bytes);
            return Ok(());
        }
        if let Some(before) = before.filter(|_| !self.backed_up || over) {
            backup(&path, &before, backups).map_err(failed(NO_BACKUP))?;
        }
        replace(&path, &bytes)?;
        self.note(&path, &bytes);
        self.backed_up = true;
        Ok(())
    }

    /// Writes it to another place. `there` is what [`seen`] said of that when the person chose it.
    pub fn save_as<'a>(
        &mut self,
        to: &Path,
        there: Option<u64>,
        whole: impl Into<Whole<'a>>,
        backups: &Path,
    ) -> Result<(), SaveError> {
        let bytes = self.bytes(whole.into(), None)?;
        let place = fs::canonicalize(to).unwrap_or(to.into());
        let before = held(&place)?;
        if before.is_some() && before.as_deref().map(hash) != there {
            return Err(SaveError::Changed);
        }
        if let Some(before) = before {
            backup(&place, &before, backups).map_err(failed(NO_BACKUP))?;
        }
        replace(&place, &bytes)?;
        self.path = Some(to.into());
        self.locked = None;
        self.form.mixed = false;
        self.note(to, &bytes);
        self.backed_up = true;
        Ok(())
    }

    fn bytes<'a>(
        &self,
        whole: Whole<'a>,
        before: Option<&[u8]>,
    ) -> Result<Cow<'a, [u8]>, SaveError> {
        match whole {
            Whole::Bytes(bytes) => Ok(bytes.into()),
            Whole::Text(text) => {
                let bytes = text::write(text, &self.form, before).map_err(SaveError::Unknown)?;
                Ok(bytes.into())
            }
        }
    }

    fn note(&mut self, path: &Path, bytes: &[u8]) {
        self.stamp = stamp(path);
        self.hash = hash(bytes);
    }
}

/// What a file holds now, to know it again; none when there is no file.
pub fn seen(path: &Path) -> Option<u64> {
    fs::read(path).ok().map(|bytes| hash(&bytes))
}

/// What a file holds that is about to be written over; none when there is no file. One that cannot be read is left alone.
fn held(path: &Path) -> Result<Option<Vec<u8>>, SaveError> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(failed(Text::new(
            "读不了原来的文件，没有保存",
            "Not saved, because the existing file couldn’t be read",
        ))(e)),
    }
}

/// Puts what a file held before it is written over into the plug-in's own folder.
fn backup(path: &Path, bytes: &[u8], folder: &Path) -> std::io::Result<()> {
    fs::create_dir_all(folder)?;
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let now = now.map_or(0, |d| d.as_millis());
    let mut name = OsString::from(format!("{now} "));
    name.push(path.file_name().unwrap_or_default());
    fs::write(folder.join(name), bytes)?;
    // The time comes first in the name, so the first are the oldest.
    let mut all: Vec<_> = fs::read_dir(folder)?.flatten().map(|e| e.path()).collect();
    all.sort();
    let mut size = 0;
    for (n, old) in all.iter().rev().enumerate() {
        size += fs::metadata(old).map_or(0, |m| m.len());
        // The one that was made just now stays, however large it is.
        if n >= BACKUPS || n > 0 && size > BACKED_UP {
            let _ = fs::remove_file(old);
        }
    }
    Ok(())
}

/// Writes beside the file, reads that back and swaps the two, so a crash leaves the old file or the new one.
pub fn replace(path: &Path, bytes: &[u8]) -> Result<(), SaveError> {
    let what = Text::new(
        "写不进去，原文件没有动",
        "Couldn’t write the file. The original is unchanged",
    );
    if fs::metadata(path).is_ok_and(|m| m.permissions().readonly()) {
        return Err(SaveError::Failed(
            Text::new(
                "这个文件是只读的，可以另存一份",
                "This file is read-only. You can save a copy",
            )
            .into(),
        ));
    }
    let (mut file, temp) = beside(path).map_err(failed(what))?;
    let done = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        if fs::read(&temp)? != bytes {
            return Err(std::io::Error::other(Spoken::from(Text::new(
                "读回来的内容不一样",
                "What was read back is different",
            ))));
        }
        swap(&temp, path)
    })();
    if done.is_err() {
        let _ = fs::remove_file(&temp);
    }
    done.map_err(failed(what))
}

/// A new file next to `path`. One that is there already is somebody's.
fn beside(path: &Path) -> std::io::Result<(fs::File, PathBuf)> {
    let mut n = 0;
    loop {
        let mut name = OsString::from(path.file_name().unwrap_or_default());
        name.push(format!(".{}-{n}.tmp", std::process::id()));
        let temp = path.with_file_name(name);
        match fs::File::create_new(&temp) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists && n < 100 => n += 1,
            made => return Ok((made?, temp)),
        }
    }
}

/// `temp` becomes `path`, which keeps who may read it, its tags and its streams.
#[cfg(windows)]
fn swap(temp: &Path, path: &Path) -> std::io::Result<()> {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::{ReplaceFileW, REPLACEFILE_IGNORE_MERGE_ERRORS};
    if path.exists() {
        // SAFETY: both are paths that end in a zero, and nothing else is given.
        let done = unsafe {
            ReplaceFileW(
                &HSTRING::from(path),
                &HSTRING::from(temp),
                None,
                REPLACEFILE_IGNORE_MERGE_ERRORS,
                None,
                None,
            )
        };
        if done.is_ok() {
            return Ok(());
        }
        // Some network drives do not know how.
        if !temp.exists() {
            return Err(std::io::Error::from(done.unwrap_err()));
        }
    }
    fs::rename(temp, path)
}

#[cfg(not(windows))]
fn swap(temp: &Path, path: &Path) -> std::io::Result<()> {
    fs::rename(temp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let folder = format!("ft-editor-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(folder);
            fs::create_dir_all(&folder).unwrap();
            Folder(folder)
        }

        fn count(&self, folder: &str) -> usize {
            fs::read_dir(self.0.join(folder)).map_or(0, |d| d.count())
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn damaged_text_stays_locked_when_a_draft_is_resumed() {
        let folder = Folder::new("damaged");
        let backups = folder.0.join("backups");
        for name in ["a.txt", "a.md"] {
            let path = folder.0.join(name);
            let bytes = b"\xEF\xBB\xBFa\xFF\r\n";
            fs::write(&path, bytes).unwrap();
            let (file, text) = File::open(&path).unwrap();
            assert_eq!(text, "a\u{fffd}\n");
            let resumed = File::resume(&path, file.known(), Kind::of(&path));
            for mut file in [file, resumed] {
                assert!(file.locked.is_some());
                assert_eq!(file.form.code, Code::Marked);
                assert_eq!(file.form.end, End::CrLf);
                assert_eq!(file.save(&text, &backups, true), Err(SaveError::NeedsPath));
            }
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
    }

    #[test]
    fn a_save_leaves_a_backup_and_nothing_else() {
        let folder = Folder::new("save");
        let (path, backups) = (folder.0.join("笔记.md"), folder.0.join("backups"));
        fs::write(&path, "旧\r\n").unwrap();
        let (mut file, text) = File::open(&path).unwrap();
        assert_eq!(text, "旧\n");
        file.save(&text, &backups, false).unwrap();
        assert_eq!(
            folder.count("backups"),
            0,
            "an unchanged file is not written"
        );
        file.save("新\n", &backups, false).unwrap();
        file.save("更新\n", &backups, false).unwrap();
        assert_eq!(fs::read(&path).unwrap(), "更新\r\n".as_bytes());
        assert_eq!(folder.count("backups"), 1);
        let kept = fs::read_dir(&backups).unwrap().next().unwrap().unwrap();
        assert_eq!(fs::read(kept.path()).unwrap(), "旧\r\n".as_bytes());
        assert_eq!(folder.count(""), 2, "no temporary file is left");
    }

    #[test]
    fn a_change_from_elsewhere_is_not_written_over() {
        let folder = Folder::new("changed");
        let (path, backups) = (folder.0.join("a.txt"), folder.0.join("backups"));
        fs::write(&path, "one").unwrap();
        let (mut file, _) = File::open(&path).unwrap();
        fs::write(&path, "another").unwrap();
        assert!(file.changed());
        assert_eq!(file.save("mine", &backups, false), Err(SaveError::Changed));
        assert_eq!(fs::read(&path).unwrap(), b"another");
        file.save("mine", &backups, true).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"mine");
        assert_eq!(folder.count("backups"), 1);
        assert!(!file.changed());
        // As long and as old as it was.
        let old = fs::metadata(&path).unwrap().modified().unwrap();
        fs::write(&path, "your").unwrap();
        let there = fs::File::options().write(true).open(&path).unwrap();
        there.set_modified(old).unwrap();
        drop(there);
        assert_eq!(file.save("more", &backups, false), Err(SaveError::Changed));
        assert_eq!(fs::read(&path).unwrap(), b"your");
        // Gone, there is nothing to write over.
        fs::remove_file(&path).unwrap();
        file.save("again", &backups, false).unwrap();
        // A draft of what the file still is, and one of what it was once.
        let mut same = File::resume(&path, file.known(), Kind::Text);
        assert!(!same.changed());
        let mut other = File::resume(&path, 7, Kind::Text);
        assert_eq!(other.save("x", &backups, false), Err(SaveError::Changed));
        assert_eq!(fs::read(&path).unwrap(), b"again");
    }

    #[test]
    fn only_its_own_files_are_touched() {
        let folder = Folder::new("beside");
        let (path, backups) = (folder.0.join("a.txt"), folder.0.join("backups"));
        fs::write(&path, "old").unwrap();
        let theirs = folder.0.join(format!("a.txt.{}-0.tmp", std::process::id()));
        fs::write(&theirs, "theirs").unwrap();
        let (mut file, _) = File::open(&path).unwrap();
        file.save("new", &backups, false).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(fs::read(&theirs).unwrap(), b"theirs");
        assert_eq!(folder.count(""), 3);
        // What cannot be read has no backup, so it is not written over.
        let no = file.save_as(&backups, None, "x", &backups);
        assert!(matches!(no, Err(SaveError::Failed(_))), "{no:?}");
        assert_eq!(file.path.as_deref(), Some(&*path));
        // Nor is one that came after the place was chosen.
        let no = file.save_as(&theirs, None, "x", &backups);
        assert_eq!(no, Err(SaveError::Changed));
        assert_eq!(fs::read(&theirs).unwrap(), b"theirs");
        file.save_as(&theirs, seen(&theirs), "x", &backups).unwrap();
        assert_eq!(fs::read(&theirs).unwrap(), b"x");
    }

    #[test]
    fn what_cannot_be_written_stays() {
        let folder = Folder::new("not");
        let (path, backups) = (folder.0.join("a.txt"), folder.0.join("backups"));
        let old = encoding_rs::GB18030.encode("中文文字").0;
        fs::write(&path, &old).unwrap();
        let (mut file, _) = File::open(&path).unwrap();
        file.form.code = Code::Old(encoding_rs::BIG5);
        let no = file.save("😀", &backups, false);
        assert_eq!(no, Err(SaveError::Unknown('😀')));
        assert_eq!(fs::read(&path).unwrap(), *old);
        assert_eq!(
            File::new(Kind::Text).save("a", &backups, false),
            Err(SaveError::NeedsPath)
        );
        let mut access = fs::metadata(&path).unwrap().permissions();
        access.set_readonly(true);
        fs::set_permissions(&path, access.clone()).unwrap();
        let no = file.save("a", &backups, false);
        assert!(matches!(no, Err(SaveError::Failed(_))), "{no:?}");
        #[allow(clippy::permissions_set_readonly_false)]
        access.set_readonly(false);
        fs::set_permissions(&path, access).unwrap();
        assert_eq!(fs::read(&path).unwrap(), *old);
        assert!(File::open(&folder.0).is_err());
    }
}
