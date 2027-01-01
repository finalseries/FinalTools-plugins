//! Takes a game's files to another folder, all of them or none. On one drive they only get another place. To another drive they are
//! written there first, and the old ones go once every new one is whole. Nothing that is there already is ever written over.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use lang::{tr, trf};

use crate::win::{create, delete, rename, take, Held};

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

/// Why it was not done.
#[derive(Debug)]
pub enum Trouble {
    /// Nothing was changed.
    No(io::Error),
    /// These went and could not be brought back: another program took hold of them in between.
    Apart(Vec<PathBuf>),
    /// The old ones are all there. These are copies too many, which could not be deleted.
    Left(Vec<PathBuf>),
    /// All of it is where it was to be, and some of it still where it was, too.
    Stays,
}

impl From<io::Error> for Trouble {
    fn from(e: io::Error) -> Trouble {
        Trouble::No(e)
    }
}

/// How long it is tried to bring the files back, all together, and how long apart. FinalTools waits two seconds for the end.
const BACK: (Duration, Duration) = (Duration::from_millis(900), Duration::from_millis(30));

/// Whether every old file is gone afterwards: one that may not be deleted stays where it was, too.
pub fn carry(files: &[Pair], way: &Way) -> Result<bool, Trouble> {
    way.goes()?;
    for (_, to) in files {
        // One that cannot be asked for may be there.
        if to.try_exists()? {
            return Err(io::Error::from(ErrorKind::AlreadyExists).into());
        }
        let folder = to
            .parent()
            .ok_or(io::Error::from(ErrorKind::InvalidInput))?;
        fs::create_dir_all(folder)?;
    }
    match rename_all(files, way) {
        Err(Trouble::No(e)) if e.kind() == ErrorKind::CrossesDevices => copy_all(files, way),
        done => done.map(|()| true),
    }
}

impl Way {
    fn goes(&self) -> io::Result<()> {
        match self.stop.load(Ordering::Relaxed) {
            true => Err(ErrorKind::Interrupted.into()),
            false => Ok(()),
        }
    }
}

fn rename_all(files: &[Pair], way: &Way) -> Result<(), Trouble> {
    // Nobody moves them, or puts others in their places, from here on until all of it is done.
    let held: io::Result<Vec<File>> = files.iter().map(|(from, _)| take(from)).collect();
    let held = held?;
    for (n, (file, (_, to))) in held.iter().zip(files).enumerate() {
        if let Err(e) = way.goes().and_then(|()| rename(file, to)) {
            let until = Instant::now() + BACK.0;
            // All of them, also when one of them stays.
            let gone = held.iter().zip(files).take(n);
            let apart = gone.filter(|(file, (from, _))| !bring_back(file, from, until));
            let apart: Vec<_> = apart.map(|(_, (_, to))| to.clone()).collect();
            return Err(match apart.is_empty() {
                true => e.into(),
                false => Trouble::Apart(apart),
            });
        }
    }
    Ok(())
}

fn bring_back(file: &File, from: &Path, until: Instant) -> bool {
    loop {
        if rename(file, from).is_ok() {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(BACK.1);
    }
}

/// A new file beside `to`, for what is not whole yet. Another one that is called so is somebody's.
fn beside(to: &Path) -> io::Result<(PathBuf, File)> {
    for n in 1.. {
        let mut name = to.as_os_str().to_owned();
        if n > 1 {
            name.push(format!(".{n}"));
        }
        name.push(UNDONE);
        let path = PathBuf::from(name);
        match create(&path) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            made => return Ok((path, made?)),
        }
    }
    unreachable!("there is always one more")
}

fn copy_all(files: &[Pair], way: &Way) -> Result<bool, Trouble> {
    // Nobody changes them, or puts others in their places, until they are gone.
    let old: io::Result<Vec<Held>> = files.iter().map(|(from, _)| Held::new(from)).collect();
    let old = old?;
    let mut new: Vec<(PathBuf, File)> = Vec::new();
    let mut placed = 0;
    let mut write = || -> io::Result<()> {
        for (held, (_, to)) in old.iter().zip(files) {
            new.push(beside(to)?);
            copy(&held.file, &new[new.len() - 1].1, way)?;
        }
        for ((_, file), (_, to)) in new.iter().zip(files) {
            way.goes()?;
            rename(file, to)?;
            placed += 1;
            // The old one goes after this.
            file.sync_all()?;
        }
        Ok(())
    };
    if let Err(e) = write() {
        // Only what was made here, whatever it is called by now.
        let mut left = Vec::new();
        for (n, (path, file)) in new.into_iter().enumerate() {
            if !delete(file) {
                left.push(if n < placed { files[n].1.clone() } else { path });
            }
        }
        return Err(match left.is_empty() {
            true => e.into(),
            false => Trouble::Left(left),
        });
    }
    // Every one of them, also when one stays. Until then the new ones are held: nobody puts something else there.
    let stay = old.into_iter().map(Held::delete).filter(|gone| !gone);
    let stay = stay.count();
    drop(new);
    Ok(stay == 0)
}

fn copy(mut old: &File, mut new: &File, way: &Way) -> io::Result<()> {
    let about = old.metadata()?;
    let mut part = vec![0; PART];
    let mut long = 0;
    loop {
        way.goes()?;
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
    new.sync_all()
}

/// Why it was not done, for the person.
pub fn why(trouble: &Trouble) -> String {
    let say = |all: &[PathBuf]| {
        let all: Vec<_> = all.iter().map(|p| p.display().to_string()).collect();
        all.join(lang::comma())
    };
    let e = match trouble {
        Trouble::Stays => {
            return tr!(
                "已经放好，但原来的那份删不掉，还留在原处",
                "It was moved, but the original couldn’t be deleted and is still there"
            )
            .into()
        }
        Trouble::Apart(all) => {
            return trf!(
                "只移了一部分，请把这些移回来：{}",
                "Only some files were moved. Move these back: {}",
                say(all)
            )
        }
        Trouble::Left(all) => {
            return trf!(
                "没有移成，原来的都在。那边多出来的请删掉：{}",
                "It wasn’t moved, and the originals are still there. Delete these extra copies: {}",
                say(all)
            );
        }
        Trouble::No(e) => e,
    };
    match e.kind() {
        ErrorKind::AlreadyExists => tr!(
            "那边已经有同名的文件",
            "A file with the same name is already there"
        ),
        ErrorKind::Interrupted => tr!(
            "已停止，原来的文件没有动",
            "Stopped. The original files weren’t changed"
        ),
        ErrorKind::StorageFull => tr!("那边的磁盘放不下", "That disk doesn’t have enough space"),
        ErrorKind::NotFound => tr!("找不到这个文件", "Couldn’t find the file"),
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => {
            tr!("没有权限移动它", "You don’t have permission to move it")
        }
        // Another program has it: `ERROR_SHARING_VIOLATION`, `ERROR_LOCK_VIOLATION`.
        _ if matches!(e.raw_os_error(), Some(32 | 33)) => {
            tr!("它正被别的程序使用", "Another app is using it")
        }
        _ => tr!(
            "读写磁盘时出了错",
            "Something went wrong while reading or writing the disk"
        ),
    }
    .into()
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
        type Carries = fn(&[Pair]) -> Result<bool, Trouble>;
        let ways: [Carries; 2] = [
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

            // Somebody else's file that is called as ours would be stays.
            let own = Temporary::new();
            let files = two(&own.0);
            fs::create_dir_all(own.0.join("psx")).unwrap();
            let theirs = own.0.join("psx/Disc.bin.ft-moving");
            fs::write(&theirs, "theirs").unwrap();
            assert!(carries(&files).unwrap());
            assert_eq!(fs::read(&theirs).unwrap(), b"theirs");
            assert_eq!(there(&own.0, "psx").len(), 3);
        }
    }

    #[test]
    fn what_was_stopped_leaves_everything_as_it_was() {
        let own = Temporary::new();
        let files = two(&own.0);
        fs::create_dir_all(own.0.join("psx")).unwrap();
        let way = Way::default();
        way.stop.store(true, Ordering::Relaxed);
        for carries in [carry, copy_all] {
            let e = carries(&files, &way).unwrap_err();
            assert!(why(&e).contains("没有动"));
            assert_eq!(there(&own.0, "a").len(), 2);
            assert_eq!(there(&own.0, "psx"), [""; 0]);
        }
    }

    #[test]
    fn nobody_changes_what_is_taken() {
        let own = Temporary::new();
        let files = two(&own.0);
        let from = &files[0].0;
        let held = Held::new(from).unwrap();
        assert!(fs::write(from, "new").is_err() && fs::remove_file(from).is_err());
        assert!(fs::read(from).is_ok());
        assert!(held.delete() && !from.exists());
        // One that is not to be written to goes as well.
        let from = &files[1].0;
        let mut may = fs::metadata(from).unwrap().permissions();
        may.set_readonly(true);
        fs::set_permissions(from, may).unwrap();
        assert!(Held::new(from).unwrap().delete() && !from.exists());
    }

    #[test]
    fn it_is_said_what_could_not_be_brought_back() {
        let own = Temporary::new();
        let files = two(&own.0);
        fs::create_dir_all(own.0.join("psx")).unwrap();
        let file = take(&files[0].0).unwrap();
        rename(&file, &files[0].1).unwrap();
        // Another one is where it was.
        fs::write(&files[0].0, "new").unwrap();
        assert!(!bring_back(&file, &files[0].0, Instant::now()));
        assert_eq!(fs::read(&files[0].1).unwrap(), b"Disc.cue");
        assert_eq!(fs::read(&files[0].0).unwrap(), b"new");
        let words = why(&Trouble::Apart(files.map(|f| f.1).to_vec()));
        assert!(words.contains("Disc.cue") && words.contains("Disc.bin"));
        let words = why(&Trouble::Left(vec!["X:\\copy".into()]));
        assert!(words.contains("X:\\copy") && words.contains("原来的都在"));
    }

    /// What was moved or written is what is brought back or deleted: no other program puts its own in the place of it meanwhile.
    #[test]
    fn nobody_puts_another_in_the_place_of_what_is_moved() {
        let own = Temporary::new();
        let files = two(&own.0);
        fs::create_dir_all(own.0.join("psx")).unwrap();
        let (path, made) = beside(&own.0.join("Disc.bin")).unwrap();
        let to = own.0.join("Disc.bin");
        let aside = own.0.join("aside");
        assert!(fs::rename(&path, &aside).is_err() && fs::remove_file(&path).is_err());
        rename(&made, &to).unwrap();
        assert!(fs::rename(&to, &aside).is_err() && fs::write(&to, "theirs").is_err());

        let taken = take(&files[0].0).unwrap();
        assert!(fs::rename(&files[0].0, &aside).is_err());
        rename(&taken, &files[0].1).unwrap();
        assert!(fs::rename(&files[0].1, &aside).is_err());
        // It is never written over another one.
        assert!(rename(&taken, &files[1].0).is_err());
        assert_eq!(fs::read(&files[1].0).unwrap(), b"Disc.bin");
        assert!(bring_back(&taken, &files[0].0, Instant::now()));
        assert!(delete(made) && !to.exists());
        assert_eq!(there(&own.0, "a").len(), 2);
    }

    /// The second has something in its place that came after it was looked there.
    #[test]
    fn what_went_comes_back() {
        let own = Temporary::new();
        let files = two(&own.0);
        fs::create_dir_all(own.0.join("psx")).unwrap();
        fs::write(&files[1].1, "another").unwrap();
        let way = Way::default();
        assert!(matches!(rename_all(&files, &way), Err(Trouble::No(_))));
        assert_eq!(there(&own.0, "a"), ["Disc.bin", "Disc.cue"]);
        assert_eq!(there(&own.0, "psx"), ["Disc.bin"]);
        assert_eq!(fs::read(&files[1].1).unwrap(), b"another");
    }

    /// To a path that is too long for most programs.
    #[test]
    fn a_long_way_is_gone_as_well() {
        let own = Temporary::new();
        let files = two(&own.0);
        let deep = own.0.join("d".repeat(120)).join("e".repeat(120));
        let to = deep.join("Disc.cue");
        assert!(carry(&[(files[0].0.clone(), to.clone())], &Way::default()).unwrap());
        assert_eq!(fs::read(&to).unwrap(), b"Disc.cue");
    }

    #[test]
    fn a_link_is_not_taken_for_what_it_leads_to() {
        let own = Temporary::new();
        let (real, link) = (own.0.join("real.iso"), own.0.join("link.iso"));
        fs::write(&real, "x").unwrap();
        // Not everybody may make one.
        if std::os::windows::fs::symlink_file(&real, &link).is_ok() {
            assert!(Held::new(&link).is_err() && real.is_file());
            let to = own.0.join("psx.iso");
            assert!(copy_all(&[(link, to.clone())], &Way::default()).is_err());
            assert!(real.is_file() && !to.exists());
        }
    }

    #[test]
    fn one_that_another_program_has_stays() {
        use std::os::windows::fs::OpenOptionsExt;
        for carries in [carry, copy_all] {
            let own = Temporary::new();
            let files = two(&own.0);
            fs::create_dir_all(own.0.join("psx")).unwrap();
            let mut alone = fs::OpenOptions::new();
            let alone = alone.write(true).share_mode(1).open(&files[1].0).unwrap();
            let e = carries(&files, &Way::default()).unwrap_err();
            assert!(why(&e).contains("别的程序"), "{e:?}");
            assert_eq!(there(&own.0, "a").len(), 2);
            assert_eq!(there(&own.0, "psx"), [""; 0]);
            drop(alone);
        }
    }

    /// `FT_OTHER` is a folder on another drive than the one for what is temporary.
    #[test]
    #[ignore = "needs a second drive"]
    fn a_game_is_taken_to_another_drive() {
        let own = Temporary::new();
        let name = format!("ft-retro-test-{}", std::process::id());
        let there = PathBuf::from(std::env::var_os("FT_OTHER").unwrap()).join(name);
        // It is new, and so all in it is of this test.
        fs::create_dir(&there).unwrap();
        let mut files = two(&own.0);
        for (_, to) in &mut files {
            *to = there.join(to.file_name().unwrap());
        }
        let way = Way::default();
        let e = rename_all(&files, &way).unwrap_err();
        assert!(matches!(e, Trouble::No(e) if e.kind() == ErrorKind::CrossesDevices));
        assert!(carry(&files, &way).unwrap());
        assert_eq!(way.done.load(Ordering::Relaxed), 16);
        assert_eq!(super::tests::there(&own.0, "a"), [""; 0]);
        assert_eq!(fs::read(&files[0].1).unwrap(), b"Disc.cue");
        fs::remove_dir_all(there).unwrap();
    }
}
