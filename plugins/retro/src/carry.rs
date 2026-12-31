//! Takes a game's files to another folder, all of them or none. On one drive they only get another place. To another drive they are
//! written there first, and the old ones go once every new one is whole. Nothing that is there already is ever written over.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::win::rename;

/// How much is written before it is asked again whether the person wants it to stop.
const PART: usize = 4 << 20;
/// What a file that is not whole yet is called, which no console takes for a game.
const UNDONE: &str = ".ft-moving";

/// How far it is, for another thread.
#[derive(Debug, Default)]
pub struct Way {
    /// In bytes, of all that has to be written to another drive.
    pub done: AtomicU64,
    /// The person wants it no more. What is not whole goes, and what was there stays.
    pub stop: AtomicBool,
}

/// From where and to where.
pub type Pair = (PathBuf, PathBuf);

/// Whether every old file is gone afterwards: one that may not be deleted stays where it was, too. An error is one of which nothing
/// was changed.
pub fn carry(files: &[Pair], way: &Way) -> io::Result<bool> {
    for (_, to) in files {
        // One that cannot be asked for may be there.
        if to.try_exists()? {
            return Err(ErrorKind::AlreadyExists.into());
        }
        fs::create_dir_all(to.parent().ok_or(ErrorKind::InvalidInput)?)?;
    }
    match rename_all(files) {
        Err(e) if e.kind() == ErrorKind::CrossesDevices => copy_all(files, way),
        done => done.map(|()| true),
    }
}

fn rename_all(files: &[Pair]) -> io::Result<()> {
    for (n, (from, to)) in files.iter().enumerate() {
        if let Err(e) = rename(from, to) {
            for (from, to) in &files[..n] {
                let _ = rename(to, from);
            }
            return Err(e);
        }
    }
    Ok(())
}

fn undone(to: &Path) -> PathBuf {
    let mut name = to.as_os_str().to_owned();
    name.push(UNDONE);
    name.into()
}

fn copy_all(files: &[Pair], way: &Way) -> io::Result<bool> {
    let new: Vec<Pair> = files
        .iter()
        .map(|(_, to)| (undone(to), to.clone()))
        .collect();
    let write = || {
        for ((from, _), (beside, _)) in files.iter().zip(&new) {
            copy(from, beside, way)?;
        }
        rename_all(&new)
    };
    if let Err(e) = write() {
        for (beside, _) in &new {
            let _ = fs::remove_file(beside);
        }
        return Err(e);
    }
    Ok(files
        .iter()
        .fold(true, |all, (from, _)| fs::remove_file(from).is_ok() && all))
}

fn copy(from: &Path, to: &Path, way: &Way) -> io::Result<()> {
    let mut old = File::open(from)?;
    let about = old.metadata()?;
    let mut new = File::create(to)?;
    let mut part = vec![0; PART];
    let mut long = 0;
    loop {
        if way.stop.load(Ordering::Relaxed) {
            return Err(ErrorKind::Interrupted.into());
        }
        let count = match old.read(&mut part) {
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            count => count?,
        };
        if count == 0 {
            break;
        }
        new.write_all(&part[..count])?;
        long += count as u64;
        way.done.fetch_add(count as u64, Ordering::Relaxed);
    }
    if long != about.len() {
        return Err(ErrorKind::UnexpectedEof.into());
    }
    if let Ok(at) = about.modified() {
        let _ = new.set_modified(at);
    }
    // The old one goes after this.
    new.sync_all()
}

/// Why it was not done, for the person.
pub fn why(e: &io::Error) -> &'static str {
    match e.kind() {
        ErrorKind::AlreadyExists => "那边已经有同名的文件",
        ErrorKind::Interrupted => "已停止，原来的文件没有动",
        ErrorKind::StorageFull => "那边的磁盘放不下",
        ErrorKind::NotFound => "找不到这个文件",
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => "没有权限移动它",
        // Another program has it: `ERROR_SHARING_VIOLATION`, `ERROR_LOCK_VIOLATION`.
        _ if matches!(e.raw_os_error(), Some(32 | 33)) => "它正被别的程序使用",
        _ => "读写磁盘时出了错",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kept::tests::Temporary;

    fn two(own: &Path) -> [Pair; 2] {
        fs::create_dir_all(own.join("a")).unwrap();
        ["Disc.cue", "Disc.bin"].map(|name| {
            fs::write(own.join("a").join(name), name).unwrap();
            (own.join("a").join(name), own.join("psx").join(name))
        })
    }

    fn there(own: &Path, folder: &str) -> Vec<String> {
        let all = fs::read_dir(own.join(folder)).into_iter().flatten();
        let name = |e: io::Result<fs::DirEntry>| e.unwrap().file_name().into_string().unwrap();
        let mut all: Vec<_> = all.map(name).collect();
        all.sort();
        all
    }

    #[test]
    fn all_of_a_game_is_taken_or_nothing_of_it() {
        type Way1 = fn(&[Pair]) -> io::Result<bool>;
        let ways: [Way1; 2] = [
            |files| carry(files, &Way::default()),
            // As to another drive.
            |files| {
                fs::create_dir_all(files[0].1.parent().unwrap())?;
                copy_all(files, &Way::default())
            },
        ];
        for carries in ways {
            let own = Temporary::new();
            let files = two(&own.0);
            assert!(carries(&files).unwrap());
            assert_eq!(there(&own.0, "a"), [""; 0]);
            assert_eq!(there(&own.0, "psx"), ["Disc.bin", "Disc.cue"]);
            assert_eq!(fs::read(&files[1].1).unwrap(), b"Disc.bin");

            // The second is there already.
            let own = Temporary::new();
            let files = two(&own.0);
            fs::create_dir_all(own.0.join("psx")).unwrap();
            fs::write(&files[1].1, "another").unwrap();
            assert!(carries(&files).is_err());
            assert_eq!(there(&own.0, "a"), ["Disc.bin", "Disc.cue"]);
            assert_eq!(there(&own.0, "psx"), ["Disc.bin"]);
            assert_eq!(fs::read(&files[1].1).unwrap(), b"another");
        }
    }

    #[test]
    fn what_was_stopped_leaves_everything_as_it_was() {
        let own = Temporary::new();
        let files = two(&own.0);
        fs::create_dir_all(own.0.join("psx")).unwrap();
        let way = Way::default();
        way.stop.store(true, Ordering::Relaxed);
        let e = copy_all(&files, &way).unwrap_err();
        assert!(why(&e).contains("没有动"));
        assert_eq!(there(&own.0, "a").len(), 2);
        assert_eq!(there(&own.0, "psx"), [""; 0]);
    }

    #[test]
    fn one_that_another_program_has_stays() {
        use std::os::windows::fs::OpenOptionsExt;
        let own = Temporary::new();
        let files = two(&own.0);
        let alone = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&files[1].0);
        let e = carry(&files, &Way::default()).unwrap_err();
        assert!(why(&e).contains("别的程序"), "{e:?}");
        assert_eq!(there(&own.0, "a").len(), 2);
        assert_eq!(there(&own.0, "psx"), [""; 0]);
        drop(alone);
    }

    /// `FT_OTHER` is a folder on another drive than the one for what is temporary.
    #[test]
    #[ignore = "needs a second drive"]
    fn a_game_is_taken_to_another_drive() {
        let own = Temporary::new();
        let there = PathBuf::from(std::env::var_os("FT_OTHER").unwrap()).join("ft-retro-test");
        let mut files = two(&own.0);
        for (_, to) in &mut files {
            *to = there.join(to.file_name().unwrap());
        }
        fs::create_dir_all(&there).unwrap();
        let way = Way::default();
        assert_eq!(
            rename_all(&files).unwrap_err().kind(),
            ErrorKind::CrossesDevices
        );
        assert!(carry(&files, &way).unwrap());
        assert_eq!(way.done.load(Ordering::Relaxed), 16);
        assert_eq!(super::tests::there(&own.0, "a"), [""; 0]);
        assert_eq!(fs::read(&files[0].1).unwrap(), b"Disc.cue");
        fs::remove_dir_all(there).unwrap();
    }
}
