//! Sound and moving pictures into each other, by the FFmpeg this computer has. It makes the files to begin with, too.
//!
//!     cargo test -p convert-core --test media -- --ignored
#![cfg(windows)]

#[allow(dead_code)]
#[path = "../../preview-image/tests/common/make.rs"]
mod make;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use convert_core::{convert, kit, Failed, To, Told};

struct Room {
    folder: PathBuf,
    program: PathBuf,
}

impl Room {
    fn new() -> Room {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("convert media' {}-{n}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir(&folder).unwrap();
        let program = match std::env::var_os("FFMPEG") {
            Some(program) => program.into(),
            None => kit::find(&folder).expect("an FFmpeg on the PATH, or in FFMPEG"),
        };
        Room { folder, program }
    }

    /// Made of `args`, after a film and a tone of `seconds`.
    fn put(&self, name: &str, seconds: f32, args: &str) -> PathBuf {
        let path = self.folder.join(name);
        let film = format!("testsrc2=s=162x91:r=30:d={seconds}");
        let tone = format!("sine=440:d={seconds}");
        let done = Command::new(&self.program)
            .args(["-v", "error", "-f", "lavfi", "-i", &film, "-f", "lavfi"])
            .args(["-i", &tone])
            .args(args.split_whitespace())
            .arg(&path)
            .output()
            .unwrap();
        assert!(done.status.success(), "{name}: {done:?}");
        path
    }

    fn all(&self, file: &Path, to: To) -> (Result<PathBuf, Failed>, Vec<f32>) {
        let told = Mutex::new((None, Vec::new()));
        let files = [file.to_owned()];
        let stop = AtomicBool::new(false);
        convert(&files, to, Some(&self.program), &stop, &|t| {
            let mut told = told.lock().unwrap();
            match t {
                Told::Part(_, part) => told.1.push(part),
                Told::Done(done) => told.0 = Some(done.result),
            }
        });
        let (done, parts) = told.into_inner().unwrap();
        (done.unwrap(), parts)
    }

    #[track_caller]
    fn made(&self, file: &Path, to: To) -> String {
        let (done, _) = self.all(file, to);
        let made = done.unwrap_or_else(|e| panic!("{} to {to:?}: {e}", file.display()));
        self.about(&made)
    }

    /// What FFmpeg says of it, once it has read all of it without a complaint.
    fn about(&self, file: &Path) -> String {
        let run = |args: &[&str]| {
            let mut run = Command::new(&self.program);
            let done = run.args(args).arg("-i").arg(file);
            done.args(["-f", "null", "-"]).output().unwrap()
        };
        let read = run(&["-v", "error"]);
        let said = String::from_utf8_lossy(&read.stderr);
        assert!(read.status.success() && said.is_empty(), "{said}");
        String::from_utf8_lossy(&run(&["-hide_banner"]).stderr).into_owned()
    }

    fn names(&self) -> Vec<String> {
        let all = fs::read_dir(&self.folder).unwrap();
        let name = |e: std::io::Result<fs::DirEntry>| e.unwrap().file_name().into_string().unwrap();
        let mut all: Vec<_> = all.map(name).collect();
        all.sort();
        all
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[track_caller]
fn has(said: &str, all: &[&str]) {
    // Of the result, not of what it was read into.
    let said = said.split("Stream mapping").next().unwrap();
    for one in all {
        assert!(said.contains(one), "no {one} in {said}");
    }
}

const PLAIN: &str = "-c:v libx264 -preset ultrafast -pix_fmt yuv420p -vf scale=160:90 -c:a aac";

#[test]
#[ignore = "takes FFmpeg"]
fn a_film_becomes_every_other() {
    let room = Room::new();
    let film = room.put("旅行 100%.mov", 2.0, PLAIN);
    let mp4 = room.made(&film, To::Mp4);
    has(&mp4, &["Video: h264", "Audio: aac", "160x90", "00:00:02.0"]);
    has(
        &room.made(&film, To::Webm),
        &["webm", "Video: vp9", "Audio: opus", "160x90"],
    );
    has(
        &room.made(&film, To::Gif),
        &["Input #0, gif", "160x90", "15 tbr"],
    );
    has(&room.made(&film, To::Mp3), &["Audio: mp3"]);
    has(&room.made(&film, To::M4a), &["Audio: aac"]);
    let names = ["gif", "m4a", "mov", "mp3", "mp4", "webm"].map(|e| format!("旅行 100%.{e}"));
    assert_eq!(room.names(), names);
}

#[test]
#[ignore = "takes FFmpeg"]
fn old_and_odd_ones_become_what_everything_plays() {
    let room = Room::new();
    let plain = &["Video: h264", "yuv420p(", "162x90", "Audio: aac"];
    let old = room.put("a.avi", 1.0, "-c:v mpeg4 -c:a ac3 -ac 6");
    has(&room.made(&old, To::Mp4), plain);
    has(&room.made(&old, To::Webm), &["Audio: opus", "5.1"]);
    let hdr = "-vf setparams=color_primaries=bt2020:color_trc=arib-std-b67:colorspace=bt2020nc \
        -c:v libx265 -x265-params log-level=none -pix_fmt yuv422p10le -c:a aac -tag:v hvc1";
    let hdr = room.put("b.mov", 1.0, hdr);
    has(&room.about(&hdr), &["arib-std-b67"]);
    let made = room.made(&hdr, To::Mp4);
    has(&made, plain);
    has(&made, &["bt709"]);
    has(&room.made(&hdr, To::Gif), &["Input #0, gif"]);
    let bright =
        "-map 0:v -vf setparams=color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc \
        -c:v libvpx-vp9 -profile:v 2 -pix_fmt yuv420p10le -deadline realtime -cpu-used 8";
    let bright = room.put("d.mkv", 1.0, bright);
    has(&room.about(&bright), &["smpte2084"]);
    has(
        &room.made(&bright, To::Webm),
        &["Video: vp9", "yuv420p(", "bt709"],
    );
    let live = "-map 0:v -c:v libvpx -deadline realtime -cpu-used 8 -f webm -live 1";
    let live = room.put("e.webm", 1.0, live);
    has(&room.about(&live), &["Duration: N/A"]);
    has(&room.made(&live, To::Gif), &["Input #0, gif", "00:00:0"]);
    let turned = format!("{PLAIN} -metadata:s:v rotate=90");
    let turned = room.put("c.mov", 1.0, &turned);
    has(&room.made(&turned, To::Mp4), &["Video: h264"]);
}

#[test]
#[ignore = "takes FFmpeg"]
fn a_song_becomes_every_other_with_its_cover() {
    let room = Room::new();
    let song = room.put("a.wav", 2.0, "-map 1:a -c:a pcm_s24le");
    has(&room.made(&song, To::Flac), &["Audio: flac", "(24 bit)"]);
    has(&room.made(&song, To::Mp3), &["Audio: mp3"]);
    has(&room.made(&song, To::M4a), &["Audio: aac"]);
    let cover = "-map 1:a -map 0:v -frames:v 1 -c:v mjpeg -pix_fmt yuvj420p \
        -disposition:v attached_pic -c:a libmp3lame -metadata title=歌";
    let song = room.put("b.mp3", 2.0, cover);
    for to in [To::M4a, To::Flac] {
        has(&room.made(&song, to), &["(attached pic)", "歌"]);
    }
    has(&room.made(&song, To::Wav), &["pcm_s16le", "歌"]);
}

#[test]
#[ignore = "takes FFmpeg"]
fn it_says_why_not_and_leaves_nothing() {
    let room = Room::new();
    let silent = room.put("a.mp4", 1.0, "-map 0:v -c:v libx264 -preset ultrafast");
    let failed = |file: &Path, to| room.all(file, to).0.unwrap_err();
    assert!(matches!(failed(&silent, To::Mp3), Failed::NoSound));
    let sound = room.put("b.mp4", 1.0, "-map 1:a");
    assert!(matches!(failed(&sound, To::Mp4), Failed::NoPictures));
    let long = room.put(
        "c.mp4",
        61.0,
        "-c:v libx264 -preset ultrafast -r 1 -c:a aac",
    );
    assert!(matches!(failed(&long, To::Gif), Failed::TooLong));
    // One that was written as it was recorded does not say how long it is.
    let live = "-map 0:v -c:v libvpx -deadline realtime -cpu-used 8 -r 1 -f webm -live 1";
    let live = room.put("g.webm", 61.0 + 2.0, live);
    has(&room.about(&live), &["Duration: N/A"]);
    assert!(matches!(failed(&live, To::Gif), Failed::TooLong));
    let broken = room.folder.join("d.mp4");
    fs::write(&broken, "none").unwrap();
    assert!(matches!(failed(&broken, To::Mp4), Failed::Unknown));
    // It names another file, which is none of its business.
    let list = room.folder.join("e.mp4");
    fs::write(&list, "ffconcat version 1.0\nfile a.mp4\n").unwrap();
    assert!(matches!(failed(&list, To::Mp4), Failed::Unknown));
    let gone = room.folder.join("f.mp4");
    assert!(matches!(failed(&gone, To::Mp4), Failed::File(_)));
    assert_eq!(
        room.names(),
        ["a.mp4", "b.mp4", "c.mp4", "d.mp4", "e.mp4", "g.webm"]
    );
}

#[test]
#[ignore = "takes FFmpeg"]
fn it_tells_how_far_it_is_and_stops_at_once() {
    let room = Room::new();
    let film = room.put("a.mov", 12.0, PLAIN);
    let (done, parts) = room.all(&film, To::Webm);
    done.unwrap();
    assert!(parts.len() > 2 && parts.is_sorted(), "{parts:?}");
    assert!(parts.iter().any(|p| *p < 0.9), "{parts:?}");
    let stop = AtomicBool::new(false);
    let when = Mutex::new(None);
    let files = [film];
    convert(&files, To::Webm, Some(&room.program), &stop, &|t| match t {
        Told::Part(..) => {
            stop.store(true, Ordering::Relaxed);
            when.lock().unwrap().get_or_insert_with(Instant::now);
        }
        Told::Done(done) => assert!(matches!(done.result, Err(Failed::Cancelled))),
    });
    let took = when.into_inner().unwrap().unwrap().elapsed();
    assert!(took.as_millis() < 1500, "{took:?}");
    assert_eq!(room.names(), ["a.mov", "a.webm"]);
}

#[test]
#[ignore = "takes FFmpeg"]
fn a_picture_becomes_a_webp_and_an_avif() {
    let room = Room::new();
    let photo = room.folder.join("a.jpg");
    fs::copy("../../testdata/photo.jpg", &photo).unwrap();
    let clear = room.folder.join("b.png");
    let half =
        image::RgbaImage::from_fn(161, 91, |x, _| image::Rgba([200, 40, 90, (x + 50) as u8]));
    half.save(&clear).unwrap();
    for (to, name) in [(To::Webp, "webp"), (To::Avif, "avif")] {
        for file in [&photo, &clear] {
            let begun = Instant::now();
            let made = room.all(file, to).0.unwrap();
            assert!(made.extension().is_some_and(|e| e == name));
            let bytes = fs::metadata(&made).unwrap().len();
            println!("{name} {bytes} bytes after {:?}", begun.elapsed());
            // Of an AVIF Windows does not say what can be seen through, and it mistakes the colours
            // somewhat, those of files made by others as well.
            let back = room.folder.join("back.png");
            let both = "[0:v:0][0:v:1]alphamerge";
            let mut read = Command::new(&room.program);
            read.args(["-v", "error", "-y", "-i"]).arg(&made);
            if to == To::Avif && *file == clear {
                read.args(["-filter_complex", both]);
            }
            let read = read.args(["-frames:v", "1"]).arg(&back).output().unwrap();
            assert!(read.status.success(), "{read:?}");
            let (was, is) = (image::open(file).unwrap(), image::open(&back).unwrap());
            assert_eq!((was.width(), was.height()), (is.width(), is.height()));
            let (was, is) = (was.into_rgba8(), is.into_rgba8());
            let far: u64 = was
                .iter()
                .zip(is.iter())
                .map(|(a, b)| u64::from(a.abs_diff(*b)))
                .sum();
            let far = far as f64 / was.len() as f64;
            println!("  {far:.2} away");
            assert!(far < 4.0, "{name}: {far}");
        }
    }
    let pages = room.folder.join("scan.tif");
    let page = make::Dots::corners((60, 40));
    fs::write(&pages, make::tiff(&[page.clone(), page], None)).unwrap();
    for (to, name) in [(To::Webp, "webp"), (To::Avif, "avif")] {
        let folder = room.all(&pages, to).0.unwrap();
        for n in [1, 2] {
            assert!(folder.join(format!("scan-{n}.{name}")).is_file());
        }
    }
    let film = room.put("c.mp4", 0.2, PLAIN);
    assert!(matches!(room.all(&film, To::Webp).0, Err(Failed::Unfit)));
}
