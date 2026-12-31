//! Puts the DLL where Explorer has it from.

use std::hash::Hasher;
use std::io;
use std::path::{Path, PathBuf};

const NAME: &str = "file-menu-";

/// The file is named after what is in it. Those of other versions go as soon as nobody has them.
pub fn place(from: &Path, folder: &Path) -> io::Result<PathBuf> {
    let bytes = std::fs::read(from)?;
    std::fs::create_dir_all(folder)?;
    #[allow(deprecated)]
    let mut hash = std::hash::SipHasher::new();
    hash.write(&bytes);
    let name = format!("{NAME}{:016x}.dll", hash.finish());
    // Explorer works in another folder.
    let to = std::path::absolute(folder.join(&name))?;
    for entry in std::fs::read_dir(folder)?.flatten() {
        let other = entry.file_name();
        let other = other.to_string_lossy();
        // What another process is about to put there is none of them.
        if other.starts_with(NAME) && other.ends_with(".dll") && other != name {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    if std::fs::read(&to).is_ok_and(|is| is == bytes) {
        return Ok(to);
    }
    let new = folder.join(format!("{NAME}{}.new", std::process::id()));
    let placed = std::fs::write(&new, &bytes).and_then(|()| std::fs::rename(&new, &to));
    placed.inspect_err(|_| drop(std::fs::remove_file(&new)))?;
    Ok(to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_is_one_and_it_is_the_newest() {
        let folder = std::env::temp_dir().join(format!("file-menu-dll-{}", std::process::id()));
        let own = folder.join("own");
        std::fs::create_dir_all(&folder).unwrap();
        let from = folder.join("a.dll");
        std::fs::write(&from, "one").unwrap();
        let one = place(&from, &own).unwrap();
        assert_eq!(place(&from, &own).unwrap(), one);
        // Somebody else's, or half of it.
        std::fs::write(&one, "on").unwrap();
        assert_eq!(place(&from, &own).unwrap(), one);
        assert_eq!(std::fs::read(&one).unwrap(), b"one");
        let half = own.join("file-menu-1.new");
        std::fs::write(&half, "t").unwrap();
        std::fs::write(&from, "two").unwrap();
        let two = place(&from, &own).unwrap();
        assert_eq!(std::fs::read(&two).unwrap(), b"two");
        assert!(!one.exists() && half.exists());
        let part = PathBuf::from(format!("file-menu-dll-{}", std::process::id()));
        for _ in 0..2 {
            assert!(place(&from, &part).unwrap().is_absolute());
        }
        std::fs::remove_dir_all(&part).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
