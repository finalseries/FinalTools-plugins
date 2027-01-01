//! Sound and moving pictures. FFmpeg does it, a program of its own that is asked what is in a file and then told what to make of
//! it. What is right as it is, is taken over as it is: that is quick and loses nothing.

use std::cell::Cell;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::Duration;

use crate::job::Job;
use crate::picture::Picture;
use crate::place::take_away;
use crate::{Failed, Go, Result, To};

/// A longer one would be many hundred megabytes.
const GIF_SECONDS: f64 = 60.0;
const GIF_SIDE: u32 = 480;
/// Of what was said, no more than this is kept, and of a line no more than that. What is in a file is said after all its
/// chapters, however many they are, and is kept as well.
const SAID: usize = 64 << 10;
const FACTS: usize = 1 << 20;
const LINE: usize = 4 << 10;
const FACT: [&str; 3] = ["Input #0, ", "Duration: ", "Stream #0:"];
/// It is asked so often whether to go on.
const STEP: Duration = Duration::from_millis(100);
/// It leaves the computer to who works at it.
const BELOW_NORMAL: u32 = 0x0000_4000;
const NO_WINDOW: u32 = 0x0800_0000;
/// The kinds of file it may take one for. Those that only name others, on this computer or elsewhere, are not among them.
const FORMATS: &str = "mov,matroska,avi,flv,asf,mpeg,mpegts,mpegvideo,m4v,ogg,rm,mxf,dv,mp3,wav,w64,flac,aac,aiff,caf,amr,\
    amrnb,amrwb,ape,wv,tak,tta,mpc,mpc8,ac3,eac3,dts,dtshd";

/// What is in a file.
#[derive(Debug, Default, PartialEq)]
struct About {
    /// The kind it is, by all its names.
    format: String,
    seconds: Option<f64>,
    pictures: Option<Stream>,
    sound: Option<Stream>,
    /// The picture that goes with sound.
    cover: Option<Stream>,
}

#[derive(Debug, PartialEq)]
struct Stream {
    number: u32,
    codec: String,
    /// All that is said of it.
    said: String,
}

impl Stream {
    fn is(&self, codecs: &[&str]) -> bool {
        codecs.contains(&&*self.codec)
    }
}

impl About {
    /// From what FFmpeg says of a file it opened.
    fn read(said: &str) -> Option<About> {
        let mut about = About::default();
        let mut is_there = false;
        for line in said.lines().map(str::trim) {
            if let Some(rest) = line.strip_prefix(FACT[0]) {
                is_there = true;
                about.format = rest.split(", from ").next()?.into();
            } else if let Some(rest) = line.strip_prefix(FACT[1]) {
                about.seconds = seconds(rest.split(',').next()?);
            } else if let Some(rest) = line.strip_prefix(FACT[2]) {
                about.add(rest);
            }
        }
        is_there.then_some(about)
    }

    /// `1[0x2](und): Audio: aac (LC), 44100 Hz`
    fn add(&mut self, line: &str) {
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        let Ok(number) = line[..digits].parse() else {
            return;
        };
        let of = |kind: &str| line.split_once(kind).map(|(_, said)| said);
        let stream = |said: &str| Stream {
            number,
            codec: said.split([' ', ',']).next().unwrap_or_default().to_owned(),
            said: said.to_owned(),
        };
        if let Some(said) = of(": Video: ") {
            let is_cover = said.contains("(attached pic)");
            let place = if is_cover {
                &mut self.cover
            } else {
                &mut self.pictures
            };
            place.get_or_insert_with(|| stream(said));
        } else if let Some(said) = of(": Audio: ") {
            self.sound.get_or_insert_with(|| stream(said));
        }
    }

    fn is_hdr(&self) -> bool {
        let said = self.pictures.as_ref().map_or("", |p| &p.said);
        said.contains("smpte2084") || said.contains("arib-std-b67")
    }
}

/// `00:01:02.50`
fn seconds(said: &str) -> Option<f64> {
    let mut all = 0.0;
    for part in said.trim().split(':') {
        all = all * 60.0 + part.parse::<f64>().ok()?;
    }
    (all > 0.0).then_some(all)
}

/// Makes `to` of `from`, into the file `out`. `tell` hears how much is done, of 1.
pub fn make(
    program: &Path,
    from: &Path,
    to: To,
    out: &Path,
    go: &Go,
    tell: &dyn Fn(f32),
) -> Result<()> {
    let mut about = about(program, from, go)?;
    // What was written as it was recorded does not say how long it is.
    if let (To::Gif, None, Some(pictures)) = (to, about.seconds, &about.pictures) {
        about.seconds = Some(measured(program, from, pictures, go)?);
    }
    let palette = match to {
        To::Gif => Palette::new()?,
        _ => Palette::default(),
    };
    for args in steps(&about, to, &palette.0)? {
        let last = args.is_last;
        let mut all = before(from);
        all.extend(args.words.iter().map(OsString::from));
        all.push(if last { file(out) } else { file(&palette.0) });
        let whole = about.seconds.filter(|s| last && *s > 0.0);
        // Sound and pictures are not as far as each other, and it says now the one, now the other.
        let most = Cell::new(0.0);
        run(program, &all, go, &|at| {
            // Whatever the file says of itself.
            is_short_enough(to, at)?;
            let part = whole.map_or(0.0, |w| (at / w).clamp(0.0, 1.0) as f32);
            if part > most.get() {
                most.set(part);
                tell(part);
            }
            Ok(())
        })?;
    }
    if std::fs::metadata(out)?.len() == 0 {
        return Err(Failed::Damaged);
    }
    Ok(())
}

/// Makes a WebP or an AVIF of a picture, in the colours of a screen: neither would be told of any others.
pub fn picture(program: &Path, from: &Picture, to: To, out: &Path, go: &Go) -> Result<()> {
    let (width, height) = from.size;
    let most = if to == To::Webp { 16_383 } else { 65_535 };
    if width.max(height) > most {
        return Err(Failed::TooLarge);
    }
    let dots = Palette::new()?;
    std::fs::write(&dots.0, from.rgba()?)?;
    go.on()?;
    let mut all = Words::default();
    all.say("-hide_banner -nostdin -nostats -v error -y -protocol_whitelist file");
    all.say(&format!("-f rawvideo -pix_fmt rgba -s {width}x{height} -i"));
    let mut words: Vec<OsString> = all.0.into_iter().map(OsString::from).collect();
    words.push(file(&dots.0));
    let mut how = Words::default();
    // Said of the dots and in the file: what is not said is taken for something else by the one or the other.
    let colours = "scale=out_color_matrix=bt709:out_range=pc:flags=accurate_rnd+full_chroma_int";
    match (to, from.clear) {
        (To::Webp, true) => how.say("-c:v libwebp -quality 85 -compression_level 5 -f webp"),
        (To::Webp, _) => {
            how.say("-pix_fmt yuv420p -c:v libwebp -quality 85 -compression_level 5 -f webp")
        }
        (_, clear) => {
            how.say("-filter_complex");
            if clear {
                how.add(&format!(
                    "[0:v]split[a][b];[a]{colours},format=yuv444p[c];[b]alphaextract,format=gray,\
                     setparams=colorspace=bt709:range=pc[d]"
                ));
                how.say("-map [c] -map [d]");
            } else {
                how.add(&format!("[0:v]{colours},format=yuv444p[c]"));
                how.say("-map [c]");
            }
            how.say("-c:v libaom-av1 -crf 23 -cpu-used 6 -row-mt 1 -still-picture 1");
            how.say("-color_primaries bt709 -color_trc iec61966-2-1 -colorspace bt709 -color_range pc -f avif");
        }
    }
    words.extend(how.0.iter().map(OsString::from));
    words.push(file(out));
    run(program, &words, go, &|_| Ok(()))?;
    if std::fs::metadata(out)?.len() == 0 {
        return Err(Failed::Damaged);
    }
    Ok(())
}

fn is_short_enough(to: To, seconds: f64) -> Result<()> {
    match to {
        To::Gif if seconds > GIF_SECONDS + 1.0 => Err(Failed::TooLong),
        _ => Ok(()),
    }
}

/// How long it is, by going through it. It is left as soon as it is too long for a GIF.
fn measured(program: &Path, from: &Path, pictures: &Stream, go: &Go) -> Result<f64> {
    let mut words = Words::default();
    words.map(pictures);
    words.say("-c copy -f null -");
    let mut all = before(from);
    all.extend(words.0.iter().map(OsString::from));
    let seconds = Cell::new(None);
    run(program, &all, go, &|at| {
        seconds.set(Some(at.max(seconds.get().unwrap_or(0.0))));
        is_short_enough(To::Gif, at)
    })?;
    // Nothing was seen of it.
    seconds.get().ok_or(Failed::Damaged)
}

/// Before anything of what to do.
fn before(from: &Path) -> Vec<OsString> {
    let words = [
        "-hide_banner",
        "-nostdin",
        "-nostats",
        "-v",
        "error",
        "-y",
        "-progress",
        "pipe:1",
        "-stats_period",
        "0.25",
    ];
    let mut all: Vec<OsString> = words.map(OsString::from).into();
    all.extend(input(from));
    all
}

fn input(from: &Path) -> [OsString; 6] {
    let [a, b, c, d, e] = [
        "-protocol_whitelist",
        "file",
        "-format_whitelist",
        FORMATS,
        "-i",
    ]
    .map(OsString::from);
    [a, b, c, d, e, file(from)]
}

/// Said so that nothing of a name can be taken for anything else.
fn file(path: &Path) -> OsString {
    let mut all = OsString::from("file:");
    all.push(path);
    all
}

fn about(program: &Path, from: &Path, go: &Go) -> Result<About> {
    File::open(from)?;
    let mut all: Vec<OsString> = vec!["-hide_banner".into(), "-nostdin".into()];
    all.extend(input(from));
    // It says what is there, and that it was not told what to make.
    let said = match run(program, &all, go, &|_| Ok(())) {
        Err(Failed::Said(said)) => said,
        Err(why) => return Err(why),
        Ok(()) => String::new(),
    };
    About::read(&said).ok_or(Failed::Unknown)
}

struct Step {
    words: Vec<String>,
    /// It makes the result, and not something for the next one.
    is_last: bool,
}

/// What it is to be told, once or twice.
fn steps(about: &About, to: To, palette: &Path) -> Result<Vec<Step>> {
    let pictures = || about.pictures.as_ref().ok_or(Failed::NoPictures);
    let mut all = Words::default();
    match to {
        To::Mp4 => {
            let from = pictures()?;
            all.map(from);
            // One of another kind may not say when each picture is to be seen.
            let is_timed = ["mov", "matroska", "flv"].iter().any(|f| about.has(f));
            let is_plain = ["yuv420p(", "yuv420p,", "yuvj420p(", "yuvj420p,"]
                .iter()
                .any(|p| from.said.contains(p));
            if is_timed && is_plain && from.is(&["h264"]) && !about.is_hdr() {
                all.say("-c:v copy");
            } else {
                all.say("-c:v libx264 -preset fast -crf 19 -vf");
                all.add(&format!("{}{EVEN},format=yuv420p", hdr(about)));
            }
            if let Some(sound) = &about.sound {
                all.map(sound);
                all.say(if sound.is(&["aac", "mp3"]) {
                    "-c:a copy"
                } else {
                    "-c:a aac -b:a 192k"
                });
            }
            all.say("-movflags +faststart -f mp4");
        }
        To::Webm => {
            let from = pictures()?;
            all.map(from);
            if about.has("matroska") && from.is(&["vp8", "vp9", "av1"]) && !about.is_hdr() {
                all.say("-c:v copy");
            } else {
                all.say("-c:v libvpx-vp9 -crf 31 -b:v 0 -row-mt 1 -deadline good -cpu-used 4 -vf");
                all.add(&format!("{}{EVEN},format=yuv420p", hdr(about)));
            }
            if let Some(sound) = &about.sound {
                all.map(sound);
                if sound.is(&["opus", "vorbis"]) {
                    all.say("-c:a copy");
                } else {
                    // It takes no other order of loudspeakers.
                    all.say("-c:a libopus -b:a 160k -af");
                    all.add("aformat=channel_layouts=7.1|5.1|stereo|mono");
                }
            }
            all.say("-f webm");
        }
        To::Gif => {
            let from = pictures()?;
            // One of which that is not known is not begun: `make` measures it before.
            if about.seconds.is_none_or(|s| s > GIF_SECONDS) {
                return Err(Failed::TooLong);
            }
            let looks = format!(
                "{}fps='min(15,source_fps)',scale='min({GIF_SIDE},iw)':'min({GIF_SIDE},ih)':\
                force_original_aspect_ratio=decrease:flags=lanczos",
                hdr(about)
            );
            // The colours first: of both at once all of it would be in memory.
            let mut first = Words::default();
            first.map(from);
            first.say("-vf");
            first.add(&format!("{looks},palettegen=stats_mode=diff"));
            first.say("-frames:v 1 -f image2 -c:v png");
            all.say("-f image2 -i");
            all.0.push(format!("file:{}", palette.display()));
            all.say("-filter_complex");
            all.add(&format!(
                "[0:{}]{looks}[x];[x][1:v]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle",
                from.number
            ));
            all.say("-loop 0 -f gif");
            return Ok(vec![first.step(false), all.step(true)]);
        }
        _ => {
            let from = about.sound.as_ref().ok_or(Failed::NoSound)?;
            all.map(from);
            let cover = about.cover.as_ref().filter(|c| c.is(&["mjpeg", "png"]));
            if let Some(cover) = cover.filter(|_| to != To::Wav) {
                all.map(cover);
                all.say("-c:v copy -disposition:v:0 attached_pic");
            }
            // More than 16 bits, when there really are.
            let is_fine = from.said.contains(", s32") || from.said.contains("pcm_f");
            all.say(match to {
                To::Mp3 if from.is(&["mp3"]) => "-c:a copy",
                To::Mp3 => "-c:a libmp3lame -q:a 0",
                To::M4a if from.is(&["aac"]) => "-c:a copy",
                To::M4a => "-c:a aac -b:a 256k",
                To::Flac if from.is(&["flac"]) => "-c:a copy",
                To::Flac if is_fine => "-c:a flac -sample_fmt s32",
                To::Flac => "-c:a flac -sample_fmt s16",
                _ if is_fine => "-c:a pcm_s24le",
                _ => "-c:a pcm_s16le",
            });
            all.say(match to {
                To::Mp3 => "-id3v2_version 3 -f mp3",
                To::M4a => "-movflags +faststart -f ipod",
                To::Flac => "-f flac",
                _ => "-rf64 auto -f wav",
            });
        }
    }
    Ok(vec![all.step(true)])
}

/// Neither of the two kinds takes a side of an odd number of dots.
const EVEN: &str = "scale='trunc(iw/2)*2':'trunc(ih/2)*2'";

/// Brought down to what every screen shows; otherwise it would be pale.
fn hdr(about: &About) -> &'static str {
    if !about.is_hdr() {
        return "";
    }
    "zscale=t=linear:npl=203,format=gbrpf32le,zscale=p=bt709,tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,\
        format=yuv420p,"
}

impl About {
    fn has(&self, format: &str) -> bool {
        self.format.split(',').any(|f| f == format)
    }
}

#[derive(Default)]
struct Words(Vec<String>);

impl Words {
    fn say(&mut self, words: &str) {
        self.0.extend(words.split(' ').map(str::to_owned));
    }

    /// One word, whatever is in it.
    fn add(&mut self, word: &str) {
        self.0.push(word.to_owned());
    }

    fn map(&mut self, stream: &Stream) {
        self.say(&format!("-map 0:{}", stream.number));
    }

    fn step(self, is_last: bool) -> Step {
        Step {
            words: self.0,
            is_last,
        }
    }
}

/// The colours of a GIF, in a file that is gone with this. There may be none.
#[derive(Default)]
struct Palette(PathBuf);

impl Palette {
    /// It is there from now on, so that it is nobody else's.
    fn new() -> Result<Palette> {
        let (folder, process) = (std::env::temp_dir(), std::process::id());
        for n in 0..1000 {
            let path = folder.join(format!("finaltools-convert-{process}-{n}.png"));
            match File::create_new(&path) {
                Ok(_) => return Ok(Palette(path)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
        }
        Err(io::Error::from(io::ErrorKind::AlreadyExists).into())
    }
}

impl Drop for Palette {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            take_away(&self.0);
        }
    }
}

/// What was said, or as much of it as is of use.
fn heard(from: impl Read) -> String {
    let (mut from, mut said, mut facts) = (BufReader::new(from), String::new(), 0);
    let mut line = Vec::new();
    loop {
        line.clear();
        let got = from.by_ref().take(LINE as u64).read_until(b'\n', &mut line);
        if !got.is_ok_and(|n| n > 0) {
            return said;
        }
        let mut is_whole = line.ends_with(b"\n");
        let words = String::from_utf8_lossy(&line);
        if FACT.iter().any(|f| words.trim_start().starts_with(f)) {
            facts += words.len();
            if facts < FACTS {
                said += words.trim_end();
                said.push('\n');
            }
        } else if said.len() + words.len() < SAID {
            said += words.trim_end();
            said.push('\n');
        }
        // What is left of a line is not the start of one.
        while !is_whole {
            line.clear();
            let got = from.by_ref().take(LINE as u64).read_until(b'\n', &mut line);
            is_whole = line.ends_with(b"\n") || !got.is_ok_and(|n| n > 0);
        }
    }
}

/// Runs it to its end, or until `tell`, which hears at which second of the result it is, wants no more of it. When it did not do what it was told, there is what it
/// said ([`Failed::Said`]), if that is not known to mean something else.
fn run(program: &Path, args: &[OsString], go: &Go, tell: &dyn Fn(f64) -> Result<()>) -> Result<()> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let (mut child, job) = Job::start(&mut command, NO_WINDOW | BELOW_NORMAL)?;
    let (Some(out), Some(errors)) = (child.stdout.take(), child.stderr.take()) else {
        return Err(io::Error::from(io::ErrorKind::BrokenPipe).into());
    };
    let (send, lines) = channel();
    let ears = std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(io::Result::ok) {
            let _ = send.send(line);
        }
    });
    // To its end: it must not wait for somebody to hear the rest.
    let said = std::thread::spawn(move || heard(errors));
    let mut stopped = Ok(());
    loop {
        stopped = stopped.and(go.on());
        if stopped.is_err() {
            job.stop();
            break;
        }
        match lines.recv_timeout(STEP) {
            Ok(line) => {
                let at = line.strip_prefix("out_time_us=");
                if let Some(at) = at.and_then(|a| a.trim().parse::<f64>().ok()) {
                    stopped = stopped.and(tell(at / 1e6));
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    // It said all it had to say, or was stopped; until it is gone its files are its own.
    let ended = child.wait();
    let _ = ears.join();
    let said = said.join().unwrap_or_default();
    stopped?;
    if ended?.success() {
        return Ok(());
    }
    if said.contains("No space left on device") {
        return Err(io::Error::from(io::ErrorKind::StorageFull).into());
    }
    Err(Failed::Said(said))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHONE: &str = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'file:C:\\a, from b.mov':
  Metadata:
    title           : Stream #0:9: Audio: nothing
  Duration: 00:01:04.50, start: 0.000000, bitrate: 642 kb/s
  Stream #0:0[0x1](und): Video: hevc (Main 10) (hvc1 / 0x31637668), yuv420p10le(tv, bt2020nc/bt2020/arib-std-b67), 1920x1080
      Display Matrix: rotation of -90.00 degrees
  Stream #0:1[0x2](und): Audio: aac (LC) (mp4a / 0x6134706D), 44100 Hz, stereo, fltp, 68 kb/s (default)
  Stream #0:2[0x3](und): Data: none (mebx / 0x7862656D) (default)
At least one output file must be specified";
    const SONG: &str = "Input #0, flac, from 'file:a.flac':
  Duration: 00:03:00.00, bitrate: 92 kb/s
  Stream #0:0: Audio: flac, 96000 Hz, stereo, s32 (24 bit)
  Stream #0:1: Video: mjpeg (Baseline), yuvj420p(pc), 300x300, 90k tbr (attached pic)";

    fn told(said: &str, to: To) -> Vec<String> {
        let about = About::read(said).unwrap();
        let steps = steps(&about, to, Path::new("p.png")).unwrap();
        steps.iter().map(|s| s.words.join(" ")).collect()
    }

    #[test]
    fn what_is_in_a_file_is_understood() {
        let about = About::read(PHONE).unwrap();
        assert!(about.has("mov") && about.is_hdr());
        assert_eq!(about.seconds, Some(64.5));
        let (pictures, sound) = (about.pictures.unwrap(), about.sound.unwrap());
        assert_eq!((pictures.number, &*pictures.codec), (0, "hevc"));
        assert_eq!((sound.number, &*sound.codec), (1, "aac"));
        assert_eq!(about.cover, None);
        let song = About::read(SONG).unwrap();
        assert!(song.pictures.is_none() && !song.is_hdr());
        assert_eq!(song.cover.unwrap().codec, "mjpeg");
        assert_eq!(
            About::read("file:a.mp4: Invalid data found when processing input"),
            None
        );
        assert_eq!(seconds("N/A"), None);
    }

    #[test]
    fn what_is_in_it_is_heard_after_any_number_of_chapters() {
        let (first, rest) = PHONE.split_once('\n').unwrap();
        let chapter = "    Chapter #0:1: start 0.0, end 1.0\r\n";
        let long = format!(
            "    comment : {}Stream #0:7: Audio: none\n",
            "x".repeat(LINE - 14)
        );
        let said = format!("{first}\n{long}{}{rest}", chapter.repeat(5000));
        let heard = heard(said.as_bytes());
        assert!(heard.len() < SAID + 1000);
        assert_eq!(About::read(&heard), About::read(PHONE));
    }

    #[test]
    fn what_is_too_bright_is_never_taken_over() {
        let film = |codec: &str| {
            let said = "Input #0, matroska,webm, from 'a':\n  Duration: N/A, start: 0\n  Stream #0:0: Video: ";
            format!("{said}{codec}, yuv420p(tv, bt2020nc/bt2020/smpte2084), 640x360")
        };
        for (codec, to) in [("vp9", To::Webm), ("av1", To::Webm), ("h264", To::Mp4)] {
            let bright = told(&film(codec), to).remove(0);
            assert!(bright.contains("tonemap") && !bright.contains("copy"));
            let plain = film(codec).replace("smpte2084", "bt709");
            assert!(told(&plain, to)[0].contains("-c:v copy"));
        }
    }

    #[test]
    fn a_palette_is_its_own_and_gone_afterwards() {
        let (a, b) = (Palette::new().unwrap(), Palette::new().unwrap());
        assert!(a.0 != b.0 && a.0.exists());
        let path = a.0.clone();
        drop(a);
        assert!(!path.exists());
    }

    #[test]
    fn what_is_right_already_is_taken_over() {
        let told_once = |said: &str, to| told(said, to).remove(0);
        let phone = told_once(PHONE, To::Mp4);
        assert!(phone.contains("libx264") && phone.contains("tonemap"));
        assert!(phone.contains("-map 0:1 -c:a copy"), "{phone}");
        let plain = PHONE.replace("hevc (Main 10)", "h264 (High)").replace(
            "yuv420p10le(tv, bt2020nc/bt2020/arib-std-b67)",
            "yuv420p(tv)",
        );
        assert!(told_once(&plain, To::Mp4).contains("-map 0:0 -c:v copy"));
        assert!(!told_once(&plain, To::Webm).contains("copy"));
        let deep = plain.replace("yuv420p(tv)", "yuv420p10le(tv)");
        assert!(told_once(&deep, To::Mp4).contains("libx264"));
        let old = plain.replace("mov,mp4,m4a,3gp,3g2,mj2", "avi");
        assert!(told_once(&old, To::Mp4).contains("libx264"));
        assert!(told_once(PHONE, To::M4a).starts_with("-map 0:1 -c:a copy"));
    }

    #[test]
    fn a_song_keeps_its_cover_and_what_is_fine_in_it() {
        let mp3 = told(SONG, To::Mp3).remove(0);
        assert!(mp3.contains("-map 0:1 -c:v copy") && mp3.contains("libmp3lame"));
        let wav = told(SONG, To::Wav).remove(0);
        assert!(wav.contains("pcm_s24le") && !wav.contains("0:1"));
        assert!(told(SONG, To::Flac)[0].contains("-c:a copy"));
    }

    #[test]
    fn a_gif_takes_two_steps_and_no_whole_film() {
        let short = PHONE.replace("00:01:04.50", "00:00:59.00");
        let steps = told(&short, To::Gif);
        assert!(steps[0].contains("palettegen") && steps[1].contains("[0:0]"));
        let failed = |said: &str, to| {
            steps_of(said, to)
                .err()
                .map(|e| e.to_string())
                .unwrap_or_default()
        };
        assert_eq!(failed(PHONE, To::Gif), Failed::TooLong.to_string());
        let live = PHONE.replace("00:01:04.50", "N/A");
        assert_eq!(failed(&live, To::Gif), Failed::TooLong.to_string());
        assert_eq!(failed(SONG, To::Mp4), Failed::NoPictures.to_string());
        let silent = "Input #0, avi, from 'a':\n Stream #0:0: Video: mpeg4, yuv420p, 640x360";
        assert_eq!(failed(silent, To::Mp3), Failed::NoSound.to_string());
        fn steps_of(said: &str, to: To) -> Result<Vec<Step>> {
            super::steps(&About::read(said).unwrap(), to, Path::new("p.png"))
        }
    }
}
