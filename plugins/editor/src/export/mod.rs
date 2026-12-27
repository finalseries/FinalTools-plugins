//! The document as another kind of file. The one that is open stays what it is: nothing here changes it.
//!
//! What a document says goes through the blocks Markdown has, from whatever it is. Only a PDF of a Word document does not:
//! that one is drawn as the document is laid out here.

mod blocks;
mod docx;
mod html;
mod plain;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use gpui::{AssetSource, Window};

use crate::file::{File, Kind, SaveError, Whole};
use crate::md::{self, Block, Source};
use crate::pdf::{Drawn, Missing, Words, Written};
use crate::pictures::{self, Pictures};
use crate::word::{print, Editor};

pub use blocks::of_text;
use blocks::{of_pages, of_word};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Word,
    Pdf,
    Markdown,
    Html,
    Text,
}

impl Format {
    /// Those a kind of file can become. To its own kind it is saved.
    pub fn from(kind: Kind) -> &'static [Format] {
        use Format::*;
        match kind {
            Kind::Word => &[Pdf, Markdown, Html, Text],
            Kind::Markdown => &[Word, Pdf, Html, Text],
            Kind::Text => &[Word, Pdf, Html],
            Kind::Pdf => &[Word, Text],
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Format::Word => "Word 文档",
            Format::Pdf => "PDF",
            Format::Markdown => "Markdown",
            Format::Html => "网页",
            Format::Text => "纯文本",
        }
    }

    pub fn end(self) -> &'static str {
        match self {
            Format::Word => "docx",
            Format::Pdf => "pdf",
            Format::Markdown => "md",
            Format::Html => "html",
            Format::Text => "txt",
        }
    }

    /// Whether a name says that a file is of this format.
    pub fn is(self, path: &Path) -> bool {
        let end = path.extension().unwrap_or_default();
        end.eq_ignore_ascii_case(self.end())
            || self == Format::Html && end.eq_ignore_ascii_case("htm")
    }
}

/// The bytes of a picture, by its address in the document.
type Images<'a> = &'a dyn Fn(&str) -> Option<Vec<u8>>;

/// The name of a folder, and the files in it by their names.
type Beside = (String, Vec<(String, Vec<u8>)>);

/// A file as it is to be written.
#[derive(Default)]
pub struct Made {
    pub bytes: Vec<u8>,
    /// Pictures that go into a folder beside it.
    pub beside: Option<Beside>,
    /// What the person should know that is not in it.
    pub lacks: Option<String>,
}

/// What was taken from the window, to be made into a file elsewhere: that may take a while.
pub enum Taken {
    /// Blocks, with the pictures in them by their addresses.
    Said {
        blocks: Vec<Block>,
        pictures: HashMap<String, Vec<u8>>,
        format: Format,
        to: PathBuf,
    },
    Drawn(Drawn),
    Pages(Words, Format),
}

/// What came of it.
pub enum Next {
    Made(Made),
    /// A Word file that has to be laid out, which only the window can do ([`lay`]).
    Lay(Vec<u8>),
}

impl Taken {
    pub fn make(self) -> Result<Next, String> {
        match self {
            Taken::Said {
                blocks,
                pictures,
                format,
                to,
            } => said(blocks, &|src| pictures.get(src).cloned(), format, &to),
            Taken::Drawn(drawn) => {
                let (bytes, missing) = drawn.write()?;
                let lacks = lacks(&missing);
                Ok(Next::Made(Made {
                    bytes,
                    lacks,
                    ..Made::default()
                }))
            }
            Taken::Pages(words, format) => read(&words.read(), format),
        }
    }
}

/// The lines of a PDF as another file.
fn read(pages: &[Vec<Written>], format: Format) -> Result<Next, String> {
    if pages.iter().all(|lines| lines.is_empty()) {
        return Err("这份 PDF 里没有文字（可能是扫描件），导不出来".into());
    }
    let bytes = match format {
        Format::Word => docx::make(&of_pages(pages), &|_| None)?,
        _ => {
            let page = |lines: &Vec<Written>| {
                let lines: Vec<&str> = lines.iter().map(|l| &*l.text).collect();
                lines.join("\r\n") + "\r\n"
            };
            let pages: Vec<String> = pages.iter().map(page).collect();
            pages.join("\r\n").into_bytes()
        }
    };
    Ok(Next::Made(Made {
        bytes,
        lacks: Some("只有文字，图片、表格和版面没有带过去".into()),
        ..Made::default()
    }))
}

fn lacks(missing: &Missing) -> Option<String> {
    let Missing { letters, pictures } = missing;
    let mut out = Vec::new();
    if *pictures > 0 {
        out.push(format!("有 {pictures} 张图片读不出来，PDF 里是空白的"));
    }
    if !letters.is_empty() {
        let first: String = letters.iter().take(5).collect();
        let more = if letters.len() > 5 { "等" } else { "" };
        out.push(format!("没有字体写得出“{first}”{more}，用方框代替了"));
    }
    (!out.is_empty()).then(|| out.join("；"))
}

/// A Word document, to become another file at `to`.
pub fn word(editor: &Editor, format: Format, to: &Path, window: &Window) -> Taken {
    if format == Format::Pdf {
        return Taken::Drawn(print::pages(editor, window));
    }
    let media = |rel: &str| editor.media(rel).map(|m| m.1.to_vec());
    take(of_word(editor), &media, format, to)
}

/// Blocks from a document in `folder`, to become another file at `to`.
pub fn text(blocks: Vec<Block>, folder: Option<&Path>, format: Format, to: &Path) -> Taken {
    if format == Format::Text {
        // Plain text uses only the words of each picture.
        return Taken::Said {
            blocks: blocks::shown(blocks),
            pictures: HashMap::new(),
            format,
            to: to.into(),
        };
    }
    let near = |address: &str| {
        let name = pictures::name(folder.unwrap_or(Path::new("")), address)?;
        Some(Pictures.load(&name).ok()??.into_owned())
    };
    take(blocks::shown(blocks), &near, format, to)
}

fn take(mut blocks: Vec<Block>, images: Images, format: Format, to: &Path) -> Taken {
    let mut pictures = HashMap::new();
    blocks::pictures(&mut blocks, &mut |src| {
        if !pictures.contains_key(src) {
            if let Some(bytes) = images(src) {
                pictures.insert(src.clone(), bytes);
            }
        }
        true
    });
    Taken::Said {
        blocks,
        pictures,
        format,
        to: to.into(),
    }
}

/// Lays out a Word file that was made.
pub fn lay(bytes: Vec<u8>, window: &Window) -> Result<Taken, String> {
    let editor = Editor::open(bytes.into())?;
    Ok(Taken::Drawn(print::pages(&editor, window)))
}

fn said(blocks: Vec<Block>, images: Images, format: Format, to: &Path) -> Result<Next, String> {
    let title = to.file_stem().unwrap_or_default().to_string_lossy();
    let mut made = Made::default();
    made.bytes = match format {
        Format::Html => html::make(&blocks, &title, images).into_bytes(),
        Format::Text => plain::make(&blocks).replace('\n', "\r\n").into_bytes(),
        Format::Word => docx::make(&blocks, images)?,
        // Set as the Word file of it would be.
        Format::Pdf => return Ok(Next::Lay(docx::make(&blocks, images)?)),
        Format::Markdown => {
            let (blocks, beside) = apart(blocks, to, images);
            let done = md::write(&Source::new(""), blocks);
            let done = done.map_err(|e| format!("Markdown 写不出“{}”这一段", e.0))?;
            made.beside = beside;
            made.lacks = (!done.lost.is_empty())
                .then(|| format!("有 {} 处格式在 Markdown 里写不出来", done.lost.len()));
            done.text.into_bytes()
        }
    };
    Ok(Next::Made(made))
}

/// Markdown has no pictures in it. They go beside it, and the blocks lead there.
fn apart(mut blocks: Vec<Block>, to: &Path, images: Images) -> (Vec<Block>, Option<Beside>) {
    let folder = free(to);
    // What is no letter or digit may mean something in an address.
    let mut address = String::new();
    for c in folder.chars() {
        if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') {
            address.push(c);
        } else {
            let mut own = [0; 4];
            let own = c.encode_utf8(&mut own).bytes();
            own.for_each(|b| address += &format!("%{b:02X}"));
        }
    }
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut known: Vec<(String, String)> = Vec::new();
    blocks::pictures(&mut blocks, &mut |src| {
        if let Some((_, name)) = known.iter().find(|k| k.0 == *src) {
            *src = format!("{address}/{name}");
            return true;
        }
        let ready = images(src).and_then(|bytes| crate::photo::ready(&bytes));
        let Some((bytes, end, _)) = ready else {
            return false;
        };
        let end = if end == "jpeg" { "jpg" } else { end };
        let name = format!("{}.{end}", files.len() + 1);
        files.push((name.clone(), bytes));
        known.push((std::mem::take(src), name.clone()));
        *src = format!("{address}/{name}");
        true
    });
    (blocks, (!files.is_empty()).then_some((folder, files)))
}

/// The name of a folder for the pictures of the file `to`, which is not there yet.
fn free(to: &Path) -> String {
    let stem = to.file_stem().unwrap_or_default().to_string_lossy();
    let mut name = format!("{stem}.files");
    let mut n = 1;
    while to.with_file_name(&name).exists() {
        n += 1;
        name = format!("{stem}.files-{n}");
    }
    name
}

/// Writes it. `there` is what [`crate::file::seen`] said of the place when the person chose it.
pub fn write(made: &Made, to: &Path, there: Option<u64>, backups: &Path) -> Result<(), String> {
    let folder = match &made.beside {
        Some((name, files)) => {
            let folder = to.with_file_name(name);
            let failed = |e: std::io::Error| format!("图片写不进去，没有导出：{e}");
            // One that somebody else made since its name was chosen is not touched.
            fs::create_dir(&folder).map_err(failed)?;
            for (n, (name, bytes)) in files.iter().enumerate() {
                let new = fs::File::create_new(folder.join(name));
                let made = new.is_ok();
                if let Err(e) = new.and_then(|mut file| file.write_all(bytes)) {
                    forget(&folder, &files[..n + usize::from(made)]);
                    return Err(failed(e));
                }
            }
            Some((folder, files))
        }
        None => None,
    };
    let mut file = File::new(Kind::Pdf);
    let done = file.save_as(to, there, Whole::Bytes(&made.bytes), backups);
    done.map_err(|why| {
        if let Some((folder, files)) = folder {
            forget(&folder, files);
        }
        match why {
            SaveError::Failed(why) => why,
            _ => "这个位置的文件刚被别的程序改过，没有导出".into(),
        }
    })
}

/// Takes back what was written into a folder that was made for it.
fn forget(folder: &Path, files: &[(String, Vec<u8>)]) {
    for (name, _) in files {
        let _ = fs::remove_file(folder.join(name));
    }
    // It stays when somebody else put something in.
    let _ = fs::remove_dir(folder);
}

/// The place for a file of `format`, with the end its name must have. True when that is not the name that was chosen.
pub fn place(mut path: PathBuf, format: Format) -> (PathBuf, bool) {
    if format.is(&path) {
        return (path, false);
    }
    let mut name = OsString::from(path.file_name().unwrap_or_default());
    name.push(format!(".{}", format.end()));
    path.set_file_name(name);
    (path, true)
}
