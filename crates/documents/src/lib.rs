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

use md::{Block, Source};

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
pub fn markdown(mut blocks: Vec<Block>, folder: &str, images: Images) -> Result<Markdown, String> {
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
    let done = done.map_err(|e| format!("Markdown 写不出“{}”这一段", e.0))?;
    Ok(Markdown {
        text: done.text,
        pictures,
        lost: done.lost.len(),
    })
}
