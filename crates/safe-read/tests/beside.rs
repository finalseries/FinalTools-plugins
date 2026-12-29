//! What a file names beside it is read only where it really is in that file's folder.
#![cfg(windows)]

mod common;

use std::fs;
use std::os::windows::fs::{symlink_dir, symlink_file, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use common::*;
use safe_read::beside::{find, Refused};
use safe_read::reason::Reason;
use safe_read::source::{Fault, Source};
use safe_read::survey::{survey, Surveyed};
use windows::core::HSTRING;
use windows::Win32::Storage::FileSystem::*;

const INSIDE: &[u8] = b"inside";
const OUTSIDE: &[u8] = b"OUTSIDE";

/// `doc` with `a.txt` and `in.png` in it and `sub\deep.png` below, and `out` beside it with `out.png`.
struct Place {
    folder: Folder,
    chosen: Surveyed,
}

impl Place {
    fn new(name: &str) -> Place {
        let folder = Folder::new(name);
        fs::create_dir_all(folder.path(r"doc\sub")).unwrap();
        fs::create_dir(folder.path("out")).unwrap();
        folder.file(r"doc\a.txt", "text");
        folder.file(r"doc\in.png", INSIDE);
        folder.file(r"doc\sub\deep.png", INSIDE);
        folder.file(r"out\out.png", OUTSIDE);
        folder.file(r"out\in.png", OUTSIDE);
        let chosen = survey(folder.path(r"doc\a.txt").as_os_str(), false).unwrap();
        Place { folder, chosen }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path(name)
    }

    fn read(&self, names: &str) -> Result<Vec<u8>, Refused> {
        read_from(&self.chosen, names)
    }
}

/// As [`safe_read::worker::Input::beside`] does it.
fn read_from(chosen: &Surveyed, names: &str) -> Result<Vec<u8>, Refused> {
    let names: Vec<&str> = names.split('/').collect();
    let file = find(chosen, &names)?;
    let mut bytes = vec![0; 1 << 10];
    let read = Source::new(file, false).and_then(|mut source| source.read(0, &mut bytes));
    match read {
        Ok(n) => bytes.truncate(n),
        Err(Fault::Failed(reason)) => return Err(Refused::Failed(reason)),
        Err(fault) => panic!("{names:?}: {fault:?}"),
    }
    Ok(bytes)
}

const NOT_FOUND: Refused = Refused::Failed(Reason::NotFound);

#[test]
fn what_is_in_the_folder_or_below_is_read() {
    let place = Place::new("beside");
    for names in ["in.png", "IN.Png", "sub/deep.png", "SUB/DEEP.PNG"] {
        assert_eq!(place.read(names).as_deref(), Ok(INSIDE), "{names}");
    }
    for names in [
        "none.png",
        "none/in.png",
        "sub",
        "in.png/in.png",
        "sub/in.png",
    ] {
        assert_eq!(place.read(names), Err(NOT_FOUND), "{names}");
    }
    // One with two names is a file like any other.
    fs::hard_link(place.path(r"out\out.png"), place.path(r"doc\hard.png")).unwrap();
    assert_eq!(place.read("hard.png").as_deref(), Ok(OUTSIDE));
}

#[test]
fn no_name_is_taken_for_another_or_leads_out() {
    let place = Place::new("names");
    place.folder.file(r"doc\%2e%2e", INSIDE);
    for names in [
        "",
        "..",
        "../out/out.png",
        "sub/../in.png",
        "./in.png",
        "sub//deep.png",
        "/in.png",
        "in.png.",
        "in.png ",
        "sub /deep.png",
        "in.png:x",
        "in.png::$DATA",
        "C:/in.png",
        r"sub\deep.png",
        r"..\out\out.png",
        "NUL",
        "con.png",
        "sub/COM1",
        "in.*",
        "in.pn?",
        "in\"png",
    ] {
        assert_eq!(place.read(names), Err(Refused::NotAllowed), "{names:?}");
    }
    assert_eq!(find(&place.chosen, &[]), Err(Refused::NotAllowed));
    assert_eq!(place.read("%2e%2e").as_deref(), Ok(INSIDE), "a name");
}

#[test]
fn a_junction_counts_by_where_it_leads() {
    let place = Place::new("junctions");
    let link = |name: &str, to: &str| junction(&place.path(name), &place.path(to));
    link(r"doc\here", r"doc\sub");
    link(r"doc\self", "doc");
    link(r"doc\away", "out");
    // Out and in again, by one link more each time.
    link(r"out\back", "doc");
    link(r"doc\round", r"out\back");
    // Inside is what it says, and outside what it leads to.
    link(r"doc\sub\over", r"doc\away");
    link(r"doc\above", "");
    link(r"doc\gone", r"doc\never");
    link(r"doc\lost", r"out\never");
    for names in [
        "here/deep.png",
        "HERE/deep.png",
        "self/in.png",
        "self/self/self/sub/deep.png",
        "round/in.png",
        "round/here/deep.png",
        "away/back/in.png",
        "above/doc/in.png",
    ] {
        assert_eq!(place.read(names).as_deref(), Ok(INSIDE), "{names}");
    }
    for names in [
        "away/out.png",
        "away/in.png",
        "sub/over/out.png",
        "above/out/out.png",
        "round/away/out.png",
        // Neither is said whether it is there.
        "away/none.png",
        "away/sub/none.png",
        "above/none/in.png",
        "lost/in.png",
        "away",
    ] {
        assert_eq!(place.read(names), Err(Refused::NotAllowed), "{names}");
    }
    assert_eq!(
        place.read("here/none.png"),
        Err(Refused::Failed(Reason::NotFound))
    );
    assert_eq!(place.read("here"), Err(Refused::Failed(Reason::NotFound)));

    // Its own name for good: found through a link, it is read by where it is.
    let found = find(&place.chosen, &["round", "here", "deep.png"]).unwrap();
    assert!(
        found.at.shown().ends_with(r"\doc\sub\deep.png"),
        "{found:?}"
    );
}

#[test]
fn junctions_in_a_circle_come_to_an_end() {
    let place = Place::new("circles");
    junction(&place.path(r"doc\one"), &place.path(r"doc\two"));
    junction(&place.path(r"doc\two"), &place.path(r"doc\one"));
    let deep = place.path(r"doc\deep");
    junction(&deep, &deep.join("deep"));
    let began = Instant::now();
    for names in ["one/in.png", "deep/in.png"] {
        assert!(place.read(names).is_err(), "{names}");
    }
    assert!(began.elapsed() < SOON);
}

/// The root of a disk that is a folder here, by the disk's own name: what `mountvol` makes.
#[test]
fn a_mount_point_counts_by_where_it_leads() {
    let place = Place::new("mounts");
    let root = place.folder.0.ancestors().last().unwrap().to_path_buf();
    let mut volume = [0; 64];
    // SAFETY: the name is NUL terminated, and no more is written than there is room for.
    unsafe { GetVolumeNameForVolumeMountPointW(&HSTRING::from(root.as_path()), &mut volume) }
        .unwrap();
    let end = volume.iter().position(|c| *c == 0).unwrap();
    let volume = String::from_utf16(&volume[..end]).unwrap();
    junction(&place.path(r"doc\disk"), Path::new(&volume));
    let below: Vec<_> = place.folder.0.strip_prefix(&root).unwrap().iter().collect();
    let below = below.join("/".as_ref()).into_string().unwrap();
    let inside = place.read(&format!("disk/{below}/doc/in.png"));
    assert_eq!(inside.as_deref(), Ok(INSIDE));
    let outside = place.read(&format!("disk/{below}/out/out.png"));
    assert_eq!(outside, Err(Refused::NotAllowed));
}

#[test]
fn a_symbolic_link_counts_by_where_it_leads() {
    let place = Place::new("symlinks");
    let file = |name: &str, to: &str| symlink_file(to, place.path(name));
    let whole = |name: &str| place.path(name).into_os_string().into_string().unwrap();
    if let Err(e) = file(r"doc\here.png", "in.png") {
        return cannot(&format!("this person may not make links: {e}"));
    }
    file(r"doc\whole.png", &whole(r"doc\in.png")).unwrap();
    file(r"doc\round.png", r"..\out\back.png").unwrap();
    file(r"out\back.png", r"..\doc\here.png").unwrap();
    file(r"doc\away.png", r"..\out\out.png").unwrap();
    file(r"doc\far.png", &whole(r"out\out.png")).unwrap();
    file(r"doc\none.png", r"..\out\none.png").unwrap();
    file(r"doc\circle.png", "circle.png").unwrap();
    symlink_dir("sub", place.path(r"doc\folder")).unwrap();
    symlink_dir(r"..\out", place.path(r"doc\out")).unwrap();
    junction(&place.path(r"doc\mixed"), &place.path(r"doc\out"));
    for names in [
        "here.png",
        "whole.png",
        "round.png",
        "folder/deep.png",
        "out/back.png",
    ] {
        assert_eq!(place.read(names).as_deref(), Ok(INSIDE), "{names}");
    }
    for names in [
        "away.png",
        "far.png",
        "none.png",
        "out/out.png",
        "mixed/out.png",
    ] {
        assert_eq!(place.read(names), Err(Refused::NotAllowed), "{names}");
    }
    assert!(place.read("circle.png").is_err());

    // A server nobody has: it is not even looked for, which would take seconds.
    let began = Instant::now();
    for (n, far) in [
        r"\\no-such-computer.invalid\share\a.png",
        r"\\?\UNC\no-such-computer.invalid\share\a.png",
        r"\\no-such-computer.invalid\pipe\a.png",
    ]
    .into_iter()
    .enumerate()
    {
        let name = format!("{n}.png");
        file(&format!(r"doc\{name}"), far).unwrap();
        assert_eq!(place.read(&name), Err(Refused::NotAllowed), "{far}");
    }
    symlink_dir(
        r"\\no-such-computer.invalid\share",
        place.path(r"doc\share"),
    )
    .unwrap();
    assert_eq!(place.read("share/a.png"), Err(Refused::NotAllowed));
    assert!(began.elapsed() < Duration::from_secs(1));
}

/// The chosen file is where it really is, whatever way the person took.
#[test]
fn the_folder_is_the_one_the_chosen_file_is_really_in() {
    let place = Place::new("behind");
    junction(&place.path("way"), &place.path("doc"));
    let chosen = survey(place.path(r"way\a.txt").as_os_str(), false).unwrap();
    assert_eq!(read_from(&chosen, "in.png").as_deref(), Ok(INSIDE));
    assert_eq!(
        read_from(&chosen, "../out/out.png"),
        Err(Refused::NotAllowed)
    );

    let link = place.path(r"out\a.txt");
    if let Err(e) = symlink_file(place.path(r"doc\a.txt"), &link) {
        return cannot(&format!("this person may not make links: {e}"));
    }
    let chosen = survey(link.as_os_str(), false).unwrap();
    assert_eq!(read_from(&chosen, "in.png").as_deref(), Ok(INSIDE));
    assert_eq!(read_from(&chosen, "out.png"), Err(NOT_FOUND));
}

/// A folder that is called a drive, as `subst` makes them, until this is dropped.
struct Drive {
    device: HSTRING,
    to: HSTRING,
}

impl Drive {
    fn new(letter: char, to: &Path) -> Drive {
        let device = HSTRING::from(format!("{letter}:"));
        let to = HSTRING::from(to);
        // SAFETY: both are NUL terminated.
        unsafe { DefineDosDeviceW(DEFINE_DOS_DEVICE_FLAGS(0), &device, &to) }.unwrap();
        Drive { device, to }
    }
}

impl Drop for Drive {
    fn drop(&mut self) {
        let how = DDD_REMOVE_DEFINITION | DDD_EXACT_MATCH_ON_REMOVE;
        // SAFETY: as above. It has to be named as Windows keeps it.
        let _ = unsafe {
            let to = HSTRING::from(format!(r"\??\{}", self.to.to_string_lossy()));
            DefineDosDeviceW(how | DDD_RAW_TARGET_PATH, &self.device, &to)
        };
    }
}

#[test]
fn a_drive_that_is_a_folder_leads_where_that_is() {
    let place = Place::new("drives");
    // SAFETY: only asks.
    let taken = unsafe { GetLogicalDrives() };
    let letter = (b'D'..=b'Z').rev().find(|l| taken & 1 << (l - b'A') == 0);
    let letter = char::from(letter.unwrap());
    let drive = Drive::new(letter, &place.folder.0);
    let root = PathBuf::from(format!(r"{letter}:\"));
    let chosen = survey(root.join(r"doc\a.txt").as_os_str(), false).unwrap();
    assert_eq!(read_from(&chosen, "in.png").as_deref(), Ok(INSIDE));
    // `mklink` makes no junction to one.
    if symlink_dir(&root, place.path(r"doc\drive")).is_err() {
        return cannot("this person may not make links");
    }
    assert_eq!(place.read("drive/doc/in.png").as_deref(), Ok(INSIDE));
    assert_eq!(place.read("drive/out/out.png"), Err(Refused::NotAllowed));
    drop(drive);
    assert!(!root.exists());
}

#[test]
fn nothing_beside_a_file_on_another_computer_is_read() {
    let place = Place::new("far");
    let doc = place.path("doc");
    let doc = doc.to_str().unwrap();
    let share = format!(r"\\localhost\{}$\{}", &doc[..1], &doc[3..]);
    let path = Path::new(&share).join("a.txt");
    if !path.exists() {
        return cannot("this computer does not share its disk with itself");
    }
    let chosen = survey(path.as_os_str(), false).unwrap();
    assert_eq!(read_from(&chosen, "in.png"), Err(Refused::Network));
    // And no link leads there, though it is this very folder.
    if symlink_dir(&share, place.path(r"doc\share")).is_err() {
        return cannot("this person may not make links");
    }
    assert_eq!(place.read("share/in.png"), Err(Refused::NotAllowed));
}

/// What was found is put out of the way, and a link to somewhere else in its place.
#[test]
fn a_link_that_takes_the_place_of_what_was_found_is_not_gone_through() {
    let place = Place::new("swapped");
    place.folder.file(r"out\deep.png", OUTSIDE);
    let found = find(&place.chosen, &["sub", "deep.png"]).unwrap();
    let mut source = Source::new(found.clone(), false).unwrap();
    let mut into = [0; 16];
    assert_eq!(source.read(0, &mut into), Ok(INSIDE.len()));
    source.rest();
    fs::rename(place.path(r"doc\sub"), place.path("was")).unwrap();
    junction(&place.path(r"doc\sub"), &place.path("out"));
    assert_eq!(source.read(0, &mut into), Err(Fault::Replaced));
    drop(source);
    let mut source = Source::new(found.clone(), false).unwrap();
    assert_eq!(source.read(0, &mut into), Err(Fault::Replaced));
    drop(source);

    // The same file by a link that leads to it: it is not there by itself any more.
    fs::remove_dir(place.path(r"doc\sub")).unwrap();
    junction(&place.path(r"doc\sub"), &place.path("was"));
    let mut source = Source::new(found, false).unwrap();
    assert_eq!(source.read(0, &mut into), Err(Fault::Replaced));
    assert_eq!(place.read("sub/deep.png"), Err(Refused::NotAllowed));
}

#[test]
fn never_is_a_byte_from_outside_read_whenever_the_folder_is_swapped() {
    let place = Place::new("race");
    place.folder.file(r"out\deep.png", OUTSIDE);
    let link = place.path(r"doc\link");
    junction(&link, &place.path("out"));
    swap(&place, &link, "sub", &["sub", "deep.png"]);
}

#[test]
fn never_is_a_byte_from_outside_read_whenever_the_file_is_swapped() {
    let place = Place::new("race-file");
    let link = place.path(r"doc\link");
    if let Err(e) = symlink_file(place.path(r"out\in.png"), &link) {
        return cannot(&format!("this person may not make links: {e}"));
    }
    swap(&place, &link, "in.png", &["in.png"]);
}

/// No link this time: a folder like any other has the place of the one the chosen file was in.
#[test]
fn a_folder_that_takes_the_place_of_the_chosen_files_is_not_its_folder() {
    let place = Place::new("moved");
    fs::rename(place.path("doc"), place.path("was")).unwrap();
    fs::rename(place.path("out"), place.path("doc")).unwrap();
    assert_eq!(place.read("in.png"), Err(NOT_FOUND));
    // Nor by a link to what is there now, and the right one is no longer where it was.
    junction(&place.path(r"doc\was"), &place.path("was"));
    assert_eq!(place.read("was/in.png"), Err(NOT_FOUND));
    fs::remove_dir(place.path(r"doc\was")).unwrap();
    fs::rename(place.path("doc"), place.path("out")).unwrap();
    fs::rename(place.path("was"), place.path("doc")).unwrap();
    assert_eq!(place.read("in.png").as_deref(), Ok(INSIDE), "it is back");
}

/// Puts what is called `what` and `link` in the same place, again and again, while the file `names` is looked for and read.
fn swap(place: &Place, link: &Path, what: &str, names: &[&str]) {
    let here = place.path("doc").join(what);
    let away = place.path("away");
    let (done, swaps) = (AtomicBool::new(false), AtomicU32::new(0));
    let by = Instant::now() + Duration::from_secs(40);
    // Somebody may have it open just then. What goes on failing is told, and nobody waits for it for good.
    let until = |from: &Path, to: &Path| loop {
        match fs::rename(from, to) {
            Err(e) if Instant::now() > by => panic!("{} to {}: {e}", from.display(), to.display()),
            Err(_) => std::thread::yield_now(),
            Ok(()) => return,
        }
    };
    let (mut inside, mut refused, mut rounds, mut wrong) = (0, 0, 0, None);
    std::thread::scope(|scope| {
        let swapping = scope.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                until(&here, &away);
                until(link, &here);
                swaps.fetch_add(1, Ordering::Relaxed);
                std::thread::yield_now();
                until(&here, link);
                until(&away, &here);
                std::thread::yield_now();
            }
        });
        // It is to have been swapped often enough to mean something, however slow this computer is.
        while (rounds < 1_000 || swaps.load(Ordering::Relaxed) < 100)
            && Instant::now() < by
            && !swapping.is_finished()
        {
            rounds += 1;
            let mut bytes = [0; 16];
            let read = find(&place.chosen, names)
                .map(|file| Source::new(file, false).and_then(|mut s| s.read(0, &mut bytes)));
            match read {
                Ok(Ok(n)) if bytes[..n] == *INSIDE => inside += 1,
                Ok(Ok(n)) => wrong = Some(bytes[..n].to_vec()),
                _ => refused += 1,
            }
        }
        done.store(true, Ordering::Relaxed);
    });
    assert_eq!(wrong, None);
    let swaps = swaps.into_inner();
    eprintln!("{rounds} rounds, {swaps} swaps: {inside} inside, {refused} refused");
    assert!(rounds >= 1_000 && swaps >= 100, "{rounds} {swaps}");
    assert!(inside > 0 && refused > 0, "{inside} {refused}");
}

#[test]
fn a_file_beside_belongs_to_everybody_while_it_is_read() {
    let place = Place::new("everybody");
    let mut into = [0; 16];
    let hold = |names: &[&str]| {
        let mut source = Source::new(find(&place.chosen, names).unwrap(), false).unwrap();
        assert_eq!(source.read(0, &mut [0; 16]), Ok(INSIDE.len()));
        source
    };
    // Held between two pieces, and let go of at once.
    let mut source = hold(&["in.png"]);
    fs::write(place.path(r"doc\in.png"), "INSIDE").unwrap();
    assert_eq!(source.read(0, &mut into), Ok(INSIDE.len()));
    assert!(source.changed());
    fs::rename(place.path(r"doc\in.png"), place.path(r"doc\new.png")).unwrap();
    assert_eq!(source.read(0, &mut into), Err(NOT_FOUND_FAULT));
    drop(source);
    let source = hold(&["sub", "deep.png"]);
    fs::remove_file(place.path(r"doc\sub\deep.png")).unwrap();
    drop(source);
    fs::remove_dir(place.path(r"doc\sub")).unwrap();

    // Another one takes its place.
    place.folder.file(r"doc\in.png", INSIDE);
    let mut source = hold(&["in.png"]);
    let new = place.folder.file(r"doc\other", INSIDE);
    fs::rename(&new, place.path(r"doc\in.png")).unwrap();
    assert_eq!(source.read(0, &mut into), Err(Fault::Replaced));
    drop(source);

    // Nobody else gets at it.
    let locked = fs::File::options()
        .read(true)
        .share_mode(0)
        .open(place.path(r"doc\in.png"))
        .unwrap();
    assert_eq!(place.read("in.png"), Err(Refused::Failed(Reason::InUse)));
    drop(locked);
    assert_eq!(place.read("in.png").as_deref(), Ok(INSIDE));
    // Nothing is left open: the folder can go.
    fs::rename(place.path("doc"), place.path("moved")).unwrap();
}

const NOT_FOUND_FAULT: Fault = Fault::Failed(Reason::NotFound);

#[test]
fn a_decoder_sees_what_is_beside_its_file() {
    let place = Place::new("decoder");
    let large = png(3 << 20, 3);
    place.folder.file(r"doc\sub\large.PNG", &large);
    place.folder.file(r"doc\empty", "");
    junction(&place.path(r"doc\here"), &place.path(r"doc\sub"));
    junction(&place.path(r"doc\away"), &place.path("out"));
    let names = "in.png\nhere/large.png\nempty\naway/out.png\n../out/out.png\nnone.png\n";
    let path = place.folder.file(r"doc\a.names", names);
    let preview = Preview::new();
    let sum = |bytes: &[u8]| bytes.iter().map(|b| u64::from(*b)).sum::<u64>();
    let expected = format!(
        "in.png: png 6 {}\nhere/large.png: png {} {}\nempty:  0 0\naway/out.png: Err(NotAllowed)\n\
         ../out/out.png: Err(NotAllowed)\nnone.png: Err(Failed(NotFound))\n",
        sum(INSIDE),
        large.len(),
        sum(&large),
    );
    let view = preview.show(&path);
    assert_eq!(String::from_utf8(content(&view)).unwrap(), expected);
    // Shown, and in nobody's way.
    fs::remove_dir_all(place.path(r"doc\sub")).unwrap();
    fs::remove_file(place.path(r"doc\in.png")).unwrap();
}
