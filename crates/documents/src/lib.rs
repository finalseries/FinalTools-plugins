//! Word, Markdown and text files without a window:
//!
//! - [`word`]: Word files, read and edited so that what is not understood stays as it is;
//! - [`md`]: Markdown read into blocks, and written back so that what was not changed keeps every byte;
//! - [`text`]: the bytes of a text file to text and back;
//! - [`blocks`]: what a Word or a text file says, as the blocks Markdown has;
//! - [`docx`], [`html`], [`plain`] and [`markdown`]: blocks as a file of another kind.
//!
//! Nothing here fetches anything from the network, or writes to the disk.

pub mod blocks;
pub mod docx;
pub mod html;
pub mod md;
pub mod photo;
pub mod pictures;
pub mod plain;
#[cfg(test)]
mod tests;
pub mod text;
pub mod word;

use std::collections::HashMap;
use std::io::ErrorKind;

use lang::{tr, trf, Spoken};
use md::{Block, Source};

/// Why a file cannot be had or written, in the language in use. Windows' own words are in the one it is in.
pub fn reason(e: &std::io::Error) -> String {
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

/// The bytes of a picture, by its address in the document.
pub type Images<'a> = &'a dyn Fn(&str) -> Option<Vec<u8>>;

/// Markdown has no pictures in it. They go into a folder beside it, where it leads to them.
#[derive(Debug, Default)]
pub struct Markdown {
    pub text: String,
    /// By their names in that folder. It is not needed when there are none.
    pub pictures: Vec<(String, Vec<u8>)>,
    /// How many times something was set in a way that Markdown has no word for.
    pub lost: usize,
}

/// Blocks as Markdown, whose pictures will be in the folder of this name.
pub fn markdown(mut blocks: Vec<Block>, folder: &str, images: Images) -> Result<Markdown, Spoken> {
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
    let mut pictures: Vec<(String, Vec<u8>)> = Vec::new();
    let mut known: HashMap<String, String> = HashMap::new();
    blocks::pictures(&mut blocks, &mut |src| {
        if let Some(name) = known.get(src) {
            *src = format!("{address}/{name}");
            return true;
        }
        let ready = images(src).and_then(|bytes| photo::ready(&bytes));
        let Some((bytes, end, _)) = ready else {
            return false;
        };
        let end = if end == "jpeg" { "jpg" } else { end };
        let name = format!("{}.{end}", pictures.len() + 1);
        pictures.push((name.clone(), bytes));
        let new = format!("{address}/{name}");
        known.insert(std::mem::replace(src, new), name);
        true
    });
    let done = md::write(&Source::new(""), blocks);
    let done = done.map_err(|e| {
        Spoken::of(|| {
            trf!(
                "Markdown 写不出“{}”这一段",
                "Markdown has no way to write the part “{}”",
                e.0
            )
        })
    })?;
    Ok(Markdown {
        text: done.text,
        pictures,
        lost: done.lost.len(),
    })
}
