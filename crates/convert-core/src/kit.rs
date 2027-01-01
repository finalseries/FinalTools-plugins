//! FFmpeg, which does the sound and the moving pictures. Nobody has to install it: one the person has is taken when it can do
//! all of it, and else the one of this version is fetched once, from where it is published. Of that archive only the program is
//! asked for, which is a third of it, and it is only there under its name when it is what was published.

use std::ffi::c_void;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::{null, null_mut};

use flate2::write::DeflateDecoder;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Security::Cryptography::*;

use crate::{Failed, Go, Result};

/// What is asked for of the archive, in bytes.
pub const BYTES: u64 = PROGRAM.packed;

const HOST: &str = "github.com";
const ARCHIVE: &str = "/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-essentials_build.zip";
const PROGRAM: Piece = Piece {
    name: "ffmpeg-9.1.exe",
    start: 192,
    packed: 38_917_468,
    size: 110_590_976,
    hash: "ed8f66cb877087a96f5bbb40a2944f0e764f2ad8870d5cb647360d912e62bc07",
};
/// Whoever is given the program is given this.
const LICENSE: Piece = Piece {
    name: "ffmpeg-LICENSE.txt",
    start: 119_438_513,
    packed: 11_559,
    size: 35_147,
    hash: "8ceb4b9ee5adedde47b31e975c1d90c73ad27b6b165a1dcd80c7c545eb65b903",
};
/// What it has to be built with.
const PARTS: [&str; 8] = [
    "--enable-libx264",
    "--enable-libvpx",
    "--enable-libopus",
    "--enable-libmp3lame",
    "--enable-libvorbis",
    "--enable-libzimg",
    "--enable-libwebp",
    "--enable-libaom",
];
/// Milliseconds for finding the server, for a connection to it, and for the next bytes.
const WAIT: i32 = 15_000;
const PARTIAL: u32 = 206;
const NO_WINDOW: u32 = 0x0800_0000;

/// A file of the archive.
struct Piece {
    /// Here.
    name: &'static str,
    /// Where it begins, and how much of the archive it is.
    start: u64,
    packed: u64,
    /// Of the file itself.
    size: u64,
    hash: &'static str,
}

/// The one that was fetched into this folder, or the first the person has that will do.
pub fn find(folder: &Path) -> Option<PathBuf> {
    let own = folder.join(PROGRAM.name);
    if is(&own, &PROGRAM) {
        return Some(own);
    }
    let all = std::env::var_os("PATH")?;
    std::env::split_paths(&all)
        // One that is found from wherever this runs may be anybody's.
        .filter(|p| p.is_absolute())
        .map(|p| p.join("ffmpeg.exe"))
        .find(|p| p.is_file() && will_do(p))
}

/// Whether it is what was published, still. That takes a fifth of a second.
fn is(file: &Path, piece: &Piece) -> bool {
    let read = || -> Result<bool> {
        let mut from = File::open(file)?;
        if from.metadata()?.len() != piece.size {
            return Ok(false);
        }
        let mut checked = Checked::new(io::sink())?;
        io::copy(&mut from, &mut checked)?;
        Ok(checked.hash()? == piece.hash)
    };
    read().unwrap_or(false)
}

fn will_do(program: &Path) -> bool {
    let says = |args: &[&str]| {
        let mut run = Command::new(program);
        let said = run.args(args).creation_flags(NO_WINDOW).output();
        said.map_or(String::new(), |s| {
            String::from_utf8_lossy(&s.stdout).into_owned()
        })
    };
    has_all(&says(&["-version"]))
        && is_new(&says(&["-hide_banner", "-h", "long"]))
        && writes_avif(&says(&["-hide_banner", "-h", "muxer=avif"]))
}

/// By the newest of what it is told: that came with version 4.4.
fn is_new(help: &str) -> bool {
    help.lines().any(|l| l.starts_with("-stats_period"))
}

/// That came with version 5.1.
fn writes_avif(help: &str) -> bool {
    help.trim_start().starts_with("Muxer avif")
}

fn has_all(said: &str) -> bool {
    let words: Vec<&str> = said.split_whitespace().collect();
    said.starts_with("ffmpeg version") && PARTS.iter().all(|p| words.contains(p))
}

/// Puts it into this folder. `tell` hears how much of it is there, of 1.
pub(crate) fn fetch(folder: &Path, go: &Go, tell: &dyn Fn(f32)) -> Result<PathBuf> {
    fs::create_dir_all(folder)?;
    piece(folder, &LICENSE, go, &|_| ())?;
    piece(folder, &PROGRAM, go, tell)
}

fn piece(folder: &Path, piece: &Piece, go: &Go, tell: &dyn Fn(f32)) -> Result<PathBuf> {
    let to = folder.join(piece.name);
    let part = to.with_extension("part");
    let mut whole = DeflateDecoder::new(Checked::new(File::create(&part)?)?);
    let mut had = 0;
    let got = ask(piece.start, piece.packed, &mut |bytes| {
        go.on()?;
        had += bytes.len() as u64;
        // What does not unpack is not what was asked for.
        whole.write_all(bytes).map_err(|e| match e.kind() {
            io::ErrorKind::InvalidInput | io::ErrorKind::InvalidData => Failed::Offline,
            _ => Failed::File(e),
        })?;
        tell(had as f32 / piece.packed as f32);
        Ok(())
    });
    let end = got.and_then(|()| {
        let checked = whole.finish()?;
        if checked.size != piece.size || checked.hash()? != piece.hash {
            return Err(Failed::Offline);
        }
        Ok(())
    });
    if let Err(why) = end.and_then(|()| Ok(fs::rename(&part, &to)?)) {
        let _ = fs::remove_file(&part);
        return Err(why);
    }
    Ok(to)
}

/// A file, and what is written to it so far in a few bytes.
struct Checked<W> {
    file: W,
    size: u64,
    hash: BCRYPT_HASH_HANDLE,
}

impl<W: Write> Checked<W> {
    fn new(file: W) -> Result<Checked<W>> {
        let mut hash = BCRYPT_HASH_HANDLE::default();
        // SAFETY: writes the handle, which is given back when this is dropped.
        let made = unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut hash, None, None, 0) };
        made.ok().map_err(io::Error::from)?;
        Ok(Checked {
            file,
            size: 0,
            hash,
        })
    }

    fn hash(&self) -> Result<String> {
        let mut hash = [0; 32];
        // SAFETY: the handle is one, and has no more to hear after this.
        let done = unsafe { BCryptFinishHash(self.hash, &mut hash, 0) };
        done.ok().map_err(io::Error::from)?;
        Ok(hash.iter().map(|b| format!("{b:02x}")).collect())
    }
}

impl<W: Write> Write for Checked<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = self.file.write(bytes)?;
        // SAFETY: the handle is one, and the bytes live through the call.
        unsafe { BCryptHashData(self.hash, &bytes[..n], 0) }.ok()?;
        self.size += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl<W> Drop for Checked<W> {
    fn drop(&mut self) {
        // SAFETY: nothing uses it any more.
        let _ = unsafe { BCryptDestroyHash(self.hash) };
    }
}

/// Closed when it is dropped.
struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void) -> Result<Handle> {
        if handle.is_null() {
            return Err(Failed::Offline);
        }
        Ok(Handle(handle))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: it is valid, and nothing uses it any more.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// So many bytes of the archive from there on, each part as it comes. By Windows' own WinHTTP, which has the person's proxy
/// and certificates.
fn ask(start: u64, length: u64, on: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()> {
    let agent = w!("FinalTools-convert");
    let host = HSTRING::from(HOST);
    let path = HSTRING::from(ARCHIVE);
    let range = format!("Range: bytes={start}-{}\r\n", start + length - 1);
    let range: Vec<u16> = range.encode_utf16().collect();
    let off = |_| Failed::Offline;
    // SAFETY: the strings and the places that are written to live through the calls, which are told their lengths. Each handle
    // is checked before it is used, and closed after those made from it. Nothing of it is asynchronous.
    unsafe {
        let none = PCWSTR::null();
        let access = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
        let session = Handle::new(WinHttpOpen(agent, access, none, none, 0))?;
        WinHttpSetTimeouts(session.0, WAIT, WAIT, WAIT, WAIT).map_err(off)?;
        let port = INTERNET_DEFAULT_HTTPS_PORT;
        let connection = Handle::new(WinHttpConnect(session.0, &host, port, 0))?;
        let secure = WINHTTP_FLAG_SECURE;
        let get = w!("GET");
        let request = WinHttpOpenRequest(connection.0, get, &path, none, none, null(), secure);
        let request = Handle::new(request)?;
        // It goes along to where the answer leads.
        WinHttpAddRequestHeaders(request.0, &range, WINHTTP_ADDREQ_FLAG_ADD).map_err(off)?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(off)?;
        WinHttpReceiveResponse(request.0, null_mut()).map_err(off)?;
        let (mut status, mut size) = (0u32, size_of::<u32>() as u32);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        let to = Some((&raw mut status).cast());
        WinHttpQueryHeaders(request.0, what, none, to, &mut size, null_mut()).map_err(off)?;
        if status != PARTIAL {
            return Err(Failed::Offline);
        }
        let mut part = vec![0u8; 64 << 10];
        let mut left = length;
        while left > 0 {
            let mut came = 0;
            let room = left.min(part.len() as u64) as u32;
            WinHttpReadData(request.0, part.as_mut_ptr().cast(), room, &mut came).map_err(off)?;
            if came == 0 {
                return Err(Failed::Offline);
            }
            on(&part[..came as usize])?;
            left -= u64::from(came);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let name = format!("convert-kit-{}-{name}", std::process::id());
            let path = std::env::temp_dir().join(name);
            fs::create_dir(&path).unwrap();
            Folder(path)
        }

        fn is_empty(&self) -> bool {
            fs::read_dir(&self.0).unwrap().next().is_none()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn one_that_lacks_something_will_not_do() {
        let all = format!("ffmpeg version 9.1\nconfiguration: {}", PARTS.join(" "));
        assert!(has_all(&all));
        assert!(!has_all(&all.replace("--enable-libopus", "")));
        assert!(!has_all(
            &all.replace("--enable-libvpx", "--enable-libvpx-not")
        ));
        assert!(!has_all(&all.replace("ffmpeg", "other")));
        assert!(!has_all(""));
    }

    #[test]
    fn one_that_is_too_old_will_not_do() {
        assert!(is_new("Advanced options:\n-stats_period <time>  set the"));
        assert!(!is_new("Advanced options:\n-stats              print"));
    }

    #[test]
    fn one_that_was_changed_since_is_not_taken() {
        let folder = Folder::new("changed");
        let file = folder.0.join("a");
        let abc = Piece {
            size: 3,
            hash: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ..LICENSE
        };
        assert!(!is(&file, &abc));
        fs::write(&file, "abc").unwrap();
        assert!(is(&file, &abc));
        fs::write(&file, "abd").unwrap();
        assert!(!is(&file, &abc));
    }

    #[test]
    fn what_is_written_is_what_is_checked() {
        let folder = Folder::new("checked");
        let mut checked = Checked::new(File::create(folder.0.join("a")).unwrap()).unwrap();
        checked.write_all(b"a").unwrap();
        checked.write_all(b"bc").unwrap();
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!((checked.size, &*checked.hash().unwrap()), (3, abc));
        assert_eq!(fs::read(folder.0.join("a")).unwrap(), b"abc");
    }

    #[test]
    #[ignore = "asks GitHub"]
    fn a_piece_comes_as_it_was_published() {
        let folder = Folder::new("piece");
        let cancel = AtomicBool::new(false);
        let got = piece(&folder.0, &LICENSE, &Go(&cancel), &|_| ()).unwrap();
        assert!(fs::read_to_string(got).unwrap().contains("GNU GENERAL"));
        let other = Piece {
            name: "other.txt",
            hash: "00",
            ..LICENSE
        };
        let got = piece(&folder.0, &other, &Go(&cancel), &|_| ());
        assert!(matches!(got, Err(Failed::Offline)), "{got:?}");
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
    }

    #[test]
    #[ignore = "asks GitHub for 37 MB"]
    fn all_of_it_comes_and_does() {
        let folder = Folder::new("all");
        let cancel = AtomicBool::new(false);
        let stop = |part: f32| cancel.store(part > 0.02, Ordering::Relaxed);
        let got = piece(&folder.0, &PROGRAM, &Go(&cancel), &stop);
        assert!(matches!(got, Err(Failed::Cancelled)), "{got:?}");
        assert!(folder.is_empty());
        let got = fetch(&folder.0, &Go(&AtomicBool::new(false)), &|_| ()).unwrap();
        assert!(will_do(&got));
        assert_eq!(find(&folder.0), Some(got));
    }
}
