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

use convert_core::{convert, film_seen, kit, Failed, To, Told};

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

const PLAIN: &str =
    "-c:v libx264 -preset ultrafast -pix_fmt yuv420p -vf scale=160:90,setsar=1 -c:a aac";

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
    for to in [To::M4a, To::Flac, To::Aiff] {
        has(&room.made(&song, to), &["(attached pic)", "歌"]);
    }
    has(&room.made(&song, To::Wav), &["pcm_s16le", "歌"]);
    has(&room.made(&song, To::Wma), &["wmav2", "歌"]);
    has(&room.made(&song, To::Ogg), &["vorbis", "歌"]);
    has(&room.made(&song, To::Aac), &["Audio: aac"]);
}

#[test]
#[ignore = "takes FFmpeg"]
fn a_film_goes_into_other_kinds_of_file() {
    let room = Room::new();
    let film = room.put("a.mp4", 1.0, PLAIN);
    has(&room.made(&film, To::Mov), &["Video: h264", "Audio: aac"]);
    let mkv = room.made(&film, To::Mkv);
    has(&mkv, &["Input #0, matroska", "Video: h264", "Audio: aac"]);
    let avi = room.made(&film, To::Avi);
    has(&avi, &["Input #0, avi", "Video: mpeg4", "Audio: mp3"]);
    has(
        &room.made(&film, To::Flv),
        &["Input #0, flv", "Video: h264"],
    );
    // From one that does not say when each picture is to be seen.
    let old = room.folder.join("a.avi");
    for (to, sound) in [(To::Mov, "mp3"), (To::Mkv, "mp3"), (To::Flv, "aac")] {
        let sound = format!("Audio: {sound}");
        has(&room.made(&old, to), &["Video: h264", &sound, "00:00:01"]);
    }
}

#[test]
#[ignore = "takes FFmpeg"]
fn every_sound_and_subtitle_goes_into_an_mkv() {
    let room = Room::new();
    let text = room.folder.join("a.srt");
    fs::write(&text, "1\n00:00:00,100 --> 00:00:00,900\n你好\n").unwrap();
    let film = room.put("b.mp4", 1.0, PLAIN);
    let all = room.folder.join("c.mp4");
    let done = Command::new(&room.program)
        .args(["-v", "error", "-i"])
        .arg(&film)
        .arg("-i")
        .arg(&text)
        .args("-map 0 -map 0:a -map 1 -c copy -c:a:1 ac3 -c:s mov_text".split(' '))
        .arg(&all)
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
    let three = ["Audio: aac", "Audio: ac3", "Subtitle: subrip"];
    has(&room.made(&all, To::Mkv), &three);
    let small = room.made(&room.folder.join("c.mkv"), To::Scaled(50));
    has(&small, &three);
    has(&small, &[", 80x44"]);
}

#[test]
#[ignore = "takes FFmpeg"]
fn a_sound_goes_into_other_kinds_of_file() {
    let room = Room::new();
    let film = room.put("a.mp4", 1.0, PLAIN);
    let song = room.put("b.wav", 1.0, "-map 1:a -c:a pcm_f32le -ac 6 -ar 96000");
    for file in [&film, &song] {
        has(&room.made(file, To::Aac), &["Input #0, aac", "Audio: aac"]);
        has(
            &room.made(file, To::Ogg),
            &["Input #0, ogg", "Audio: vorbis"],
        );
        let wma = room.made(file, To::Wma);
        has(&wma, &["Input #0, asf", "Audio: wmav2"]);
        has(&room.made(file, To::Aiff), &["Input #0, aiff", "pcm_s"]);
    }
}

#[test]
#[ignore = "takes FFmpeg"]
fn a_film_gets_another_size_or_is_turned() {
    let room = Room::new();
    let film = room.put("a.mp4", 1.0, PLAIN);
    has(
        &room.made(&film, To::Scaled(50)),
        &["Video: h264", ", 80x44"],
    );
    has(&room.made(&film, To::Sized(320, 999, true)), &[", 320x180"]);
    has(&room.made(&film, To::Turned(90)), &[", 90x160"]);
    has(&room.made(&film, To::Turned(180)), &[", 160x90"]);
    has(&room.made(&film, To::Turned(45)), &[", 176x17"]);
    let same = room.all(&film, To::Sized(160, 90, false)).0.unwrap();
    assert_eq!(same, film);
    let none = room.all(&film, To::Sized(1, 1, false)).0;
    assert!(matches!(none, Err(Failed::Unfit)));
    let far = To::Sized(20_000, 20_000, true);
    assert!(matches!(room.all(&film, far).0, Err(Failed::TooLarge)));
    let names = ["a-180°", "a-320×180", "a-45°", "a-50%", "a-90°", "a"];
    assert_eq!(room.names(), names.map(|n| format!("{n}.mp4")));
    // As a phone does it: on its side, with a note to turn it.
    let phone = room.folder.join("b.mov");
    let done = Command::new(&room.program)
        .args(["-v", "error", "-display_rotation", "90", "-i"])
        .arg(&film)
        .args(["-c", "copy"])
        .arg(&phone)
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
    for to in [To::Flv, To::Mkv] {
        let made = room.made(&phone, to);
        has(&made, &[", 90x160"]);
        assert!(!made.contains("rotation of"), "{made}");
    }
    let half = room.made(&phone, To::Scaled(50));
    has(&half, &["Input #0, mov", ", 44x80"]);
    assert!(!half.contains("rotation of"), "{half}");
    let (size, dots) = film_seen(&room.program, &phone, 80).unwrap();
    assert_eq!((size, dots.size), ((90, 160), (45, 80)));
    // Dots that are not as wide as high.
    let wide = room.put(
        "c.mpg",
        1.0,
        "-vf scale=720:576,setsar=64/45 -c:v mpeg2video",
    );
    has(
        &room.made(&wide, To::Scaled(50)),
        &["Input #0, mov", ", 512x288 [SAR 1:1"],
    );
    let quick = "-pix_fmt yuv420p -deadline realtime -cpu-used 8";
    for (name, args, codec) in [("d.mkv", PLAIN, "h264"), ("e.webm", quick, "vp9")] {
        let film = room.put(name, 1.0, args);
        let codec = format!("Video: {codec}");
        has(
            &room.made(&film, To::Turned(90)),
            &["Input #0, matroska", &codec],
        );
    }
    let bright = "-vf setparams=color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc \
        -c:v libx264 -preset ultrafast -pix_fmt yuv420p10le -c:a aac";
    let bright = room.put("g.mp4", 1.0, bright);
    has(&room.about(&bright), &["smpte2084"]);
    for to in [To::Scaled(50), To::Smaller(Some(40))] {
        has(&room.made(&bright, to), &["yuv420p(", "bt709"]);
    }
    let sound = room.put("f.mp4", 1.0, "-map 1:a");
    assert!(matches!(
        room.all(&sound, To::Turned(90)).0,
        Err(Failed::NoPictures)
    ));
}

#[test]
#[ignore = "takes FFmpeg"]
fn a_film_has_no_more_bytes_than_it_may() {
    let room = Room::new();
    // With noise: what is easy has too few anyway.
    let noisy = "-c:v libx264 -preset ultrafast -crf 16 -pix_fmt yuv420p -c:a aac \
        -vf scale=1280:720,noise=alls=10:allf=t";
    let film = room.put("a.mp4", 8.0, noisy);
    let had = fs::metadata(&film).unwrap().len();
    assert!(had > 5 << 20, "{had}");
    for most in [2048, 700] {
        let (made, parts) = room.all(&film, To::Smaller(Some(most)));
        let made = made.unwrap();
        let bytes = fs::metadata(&made).unwrap().len();
        println!(
            "{most} KB: {bytes} bytes, {}",
            room.about(&made).lines().count()
        );
        assert!(bytes <= u64::from(most) << 10, "{bytes}");
        assert!(bytes > u64::from(most) * 700, "{bytes} is too little");
        assert!(parts.is_sorted() && parts.len() > 2, "{parts:?}");
        has(
            &room.about(&made),
            &["Video: h264", "Audio: aac", "00:00:08"],
        );
    }
    let small = room.all(&film, To::Smaller(None)).0.unwrap();
    assert!(fs::metadata(&small).unwrap().len() < had);
    let enough = To::Smaller(Some(1 << 20));
    assert_eq!(room.all(&film, enough).0.unwrap(), film);
    let never = room.all(&film, To::Smaller(Some(20))).0;
    assert!(matches!(never, Err(Failed::NotSoSmall)));
    // One that is as small as it gets is its own result.
    let easy = room.put(
        "b.mp4",
        1.0,
        "-c:v libx264 -crf 40 -pix_fmt yuv420p -c:a aac",
    );
    assert_eq!(room.all(&easy, To::Smaller(None)).0.unwrap(), easy);
    let names = ["a-压缩 (1)", "a-压缩 (2)", "a-压缩", "a", "b"];
    assert_eq!(room.names(), names.map(|n| format!("{n}.mp4")));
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
