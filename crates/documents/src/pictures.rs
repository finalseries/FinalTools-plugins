//! The pictures of a document: files beside it. An address on the network is not fetched; its words are shown.

use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf, Prefix};

/// Larger files are shown by their words.
const LARGEST: u64 = 32 << 20;
/// Before the names, so that nothing else is taken for one.
const MARK: &str = "picture/";

/// The name for [`load`] of the file an address in a document in `folder` leads to.
pub fn name(folder: &Path, address: &str) -> Option<String> {
    let address = address.split(['?', '#']).next()?;
    let address = address.strip_prefix("file:///").unwrap_or(address);
    let bytes = percent(address);
    let path = folder.join(&bytes);
    if bytes.contains("://") || !local(Path::new(&bytes)) || !local(&path) {
        return None;
    }
    let end = path.extension()?.to_str()?.to_ascii_lowercase();
    if !["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "ico"].contains(&&*end) {
        return None;
    }
    let known = fs::metadata(&path).ok()?;
    if !known.is_file() || known.len() > LARGEST {
        return None;
    }
    // The document's view takes a name with a colon for an address.
    let path = path.to_str()?.replace(':', "|");
    Some(format!("{MARK}{path}"))
}

/// Whether a path stays on this computer. Another one would be sent the name of the person who opens the file.
fn local(path: &Path) -> bool {
    if let Some(Component::Prefix(p)) = path.components().next() {
        return matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_));
    }
    // Windows takes `/` and `\` for the same, also in the two a path to another computer begins with.
    let plain = path.to_string_lossy().replace('\\', "/");
    !plain.starts_with("//") && !plain.starts_with("/??/")
}

/// `%20` and its like to the characters they stand for.
fn percent(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let code = text.get(i + 1..i + 3).filter(|_| bytes[i] == b'%');
        // A sign before a number is no part of a code.
        let code = code.filter(|c| c.bytes().all(|b| b.is_ascii_hexdigit()));
        if let Some(byte) = code.and_then(|c| u8::from_str_radix(c, 16).ok()) {
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| text.into())
}

/// What is in the file of this name; none when it is no longer one that is shown.
pub fn load(name: &str) -> io::Result<Option<Vec<u8>>> {
    let Some(path) = name.strip_prefix(MARK) else {
        return Ok(None);
    };
    let path = PathBuf::from(path.replace('|', ":"));
    if !local(&path) {
        return Ok(None);
    }
    // A file can change after its name was resolved, even while building the tree.
    let file = fs::File::open(path)?;
    let known = file.metadata()?;
    if !known.is_file() || known.len() > LARGEST {
        return Ok(None);
    }
    // Leave room for the extra byte that detects growth past the limit.
    let mut bytes = Vec::with_capacity(known.len() as usize + 1);
    file.take(LARGEST + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LARGEST {
        return Ok(None);
    }
    Ok(Some(bytes))
}

/// The picture an address in a document in `folder` leads to.
pub fn near(folder: &Path, address: &str) -> Option<Vec<u8>> {
    load(&name(folder, address)?).ok()?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_on_this_computer() {
        let folder =
            std::env::temp_dir().join(format!("documents-pictures-{}", std::process::id()));
        fs::create_dir_all(folder.join("图 片")).unwrap();
        fs::write(folder.join("图 片/a.png"), b"x").unwrap();
        fs::write(folder.join("a.txt"), b"x").unwrap();
        fs::write(folder.join("100%+a.png"), b"x").unwrap();
        assert!(name(&folder, "100%+a.png").is_some());
        let found = name(&folder, "图%20片/a.png?raw=true").unwrap();
        assert!(!found.contains(':'));
        assert_eq!(load(&found).unwrap().as_deref(), Some(&b"x"[..]));
        let path = folder.join("图 片/a.png");
        fs::File::create(&path)
            .unwrap()
            .set_len(LARGEST + 1)
            .unwrap();
        assert_eq!(name(&folder, "图%20片/a.png"), None);
        assert_eq!(load(&found).unwrap(), None);
        fs::write(&path, b"changed").unwrap();
        assert_eq!(load(&found).unwrap().as_deref(), Some(&b"changed"[..]));
        assert_eq!(load("picture///server/share/a.png").unwrap(), None);
        for no in [
            "https://a.b/c.png",
            "//server/share/a.png",
            "\\\\server\\share\\a.png",
            "/\\server/share/a.png",
            "\\/server/share/a.png",
            "%2F%5Cserver/share/a.png",
            "file:///\\/server/share/a.png",
            "/??/UNC/server/share/a.png",
            "\\??\\UNC\\server\\share\\a.png",
            "a.txt",
            "none.png",
            "",
        ] {
            assert_eq!(name(&folder, no), None, "{no}");
        }
        // A document on another computer: its pictures are there as well.
        assert!(local(&folder) && !local(Path::new("\\\\server\\share\\a.png")));
        assert_eq!(name(Path::new("\\\\localhost\\none"), "a.png"), None);
        fs::remove_dir_all(folder).unwrap();
    }
}
