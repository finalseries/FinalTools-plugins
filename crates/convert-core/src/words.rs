//! Word, Markdown and text files, as another of these or as a web page.

use std::cell::RefCell;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use documents::blocks::{self, of_text, of_word};
use documents::md::{Block, Source};
use documents::word::Editor;
use documents::{docx, html, markdown, pictures, plain, text, Images};

use crate::{place, Failed, Go, Kind, Result, To};

/// Larger ones are for other programs.
const MAX_WORD: u64 = 256 << 20;
const MAX_TEXT: u64 = 64 << 20;
/// What is in a document may be in each other many times, and is gone through so.
const STACK: usize = 16 << 20;

pub fn make(path: &Path, kind: Kind, to: To, go: &Go) -> Result<PathBuf> {
    std::thread::scope(|all| {
        let thread = std::thread::Builder::new().stack_size(STACK);
        let made = thread.spawn_scoped(all, || read(path, kind, to, go))?;
        made.join().unwrap_or(Err(Failed::Damaged))
    })
}

fn read(path: &Path, kind: Kind, to: To, go: &Go) -> Result<PathBuf> {
    let most = match kind {
        Kind::Word => MAX_WORD,
        _ => MAX_TEXT,
    };
    // It may grow while it is read.
    let mut bytes = Vec::new();
    let read = fs::File::open(path)?
        .take(most + 1)
        .read_to_end(&mut bytes)?;
    if read as u64 > most {
        return Err(Failed::TooLarge);
    }
    go.on()?;
    if kind == Kind::Word {
        let editor = Editor::open(bytes.into()).map_err(Failed::Told)?;
        let media = RefCell::new(editor.media_reader());
        return write(
            path,
            of_word(&editor),
            to,
            &|name| media.borrow_mut()(name),
            go,
        );
    }
    let text = text::read(&bytes).ok_or(Failed::Unknown)?.text;
    drop(bytes);
    let said = match kind {
        Kind::Markdown => blocks::shown(Source::new(&text).blocks),
        _ => of_text(&text),
    };
    let folder = path.parent().unwrap_or(Path::new("."));
    write(path, said, to, &|name| pictures::near(folder, name), go)
}

fn write(path: &Path, said: Vec<Block>, to: To, images: Images, go: &Go) -> Result<PathBuf> {
    go.on()?;
    let file = |bytes: Vec<u8>| {
        place::file(&[path], to.extension(), go, |out| {
            Ok(fs::write(out, bytes)?)
        })
    };
    match to {
        To::Word => file(docx::make(&said, images).map_err(Failed::Told)?),
        To::Html => {
            let title = path.file_stem().unwrap_or_default().to_string_lossy();
            let page = html::make(&said, &title, images).map_err(Failed::Told)?;
            file(page.into_bytes())
        }
        To::Text => file(plain::make(&said).replace('\n', "\r\n").into_bytes()),
        To::Markdown => with_pictures(path, said, images, go, file),
        _ => Err(Failed::Unknown),
    }
}

/// Markdown has no pictures in it: they go into a folder beside it, if there are any.
fn with_pictures(
    path: &Path,
    mut said: Vec<Block>,
    images: Images,
    go: &Go,
    file: impl FnOnce(Vec<u8>) -> Result<PathBuf>,
) -> Result<PathBuf> {
    let mut has_some = false;
    blocks::pictures(&mut said, &mut |_| {
        has_some = true;
        true
    });
    if !has_some {
        let done = markdown(said, "", images).map_err(Failed::Told)?;
        return file(done.text.into_bytes());
    }
    let mut folder = place::Folder::beside(path)?;
    let done = markdown(said, &folder.name(), images).map_err(Failed::Told)?;
    for (name, bytes) in &done.pictures {
        go.on()?;
        folder.put(name, bytes, path)?;
    }
    let made = file(done.text.into_bytes())?;
    // One in which there is nothing, because no picture could be read, goes again.
    folder.keep = !done.pictures.is_empty();
    Ok(made)
}
