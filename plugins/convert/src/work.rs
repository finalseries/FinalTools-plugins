//! The work, in a process of its own. It is told what to do in one line and tells of each file in another. When whoever
//! started it closes the way to it, or is gone, it takes away what is not finished and ends.

use std::cell::Cell;
use std::io::{self, BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use convert_core::{convert, fetch, kind, kit, Failed, Kind, Spoken, To, Told};
use lang::{tr, trf, Lang, Text};
use serde::{Deserialize, Serialize};

/// The argument for this role.
pub const WORK: &str = "--work";
pub const NO_WINDOW: u32 = 0x0800_0000;

/// The numbers of what can be done, on the ring, in the menu and in the panel, and what it is called there. What the person gives
/// a size of their own has no number ([`crate::ask`]).
const ALL: [(To, Text); 49] = [
    (To::Jpg, Text::same("JPG")),
    (To::Png, Text::same("PNG")),
    (To::Pdf, Text::same("PDF")),
    (To::OnePdf, Text::new("合成 PDF", "Combine into PDF")),
    (To::Pages, Text::new("拆成单页", "Split into Pages")),
    (To::Mp4, Text::same("MP4")),
    (To::Webm, Text::same("WebM")),
    (To::Gif, Text::same("GIF")),
    (To::Mp3, Text::same("MP3")),
    (To::M4a, Text::same("M4A")),
    (To::Wav, Text::same("WAV")),
    (To::Flac, Text::same("FLAC")),
    (To::Word, Text::same("Word")),
    (To::Markdown, Text::same("Markdown")),
    (To::Html, Text::new("网页", "Web Page")),
    (To::Text, Text::same("TXT")),
    (To::Smaller(None), Text::new("智能压缩", "Automatic")),
    (
        To::Smaller(Some(10 << 10)),
        Text::new("不超过 10 MB", "Up to 10 MB"),
    ),
    (
        To::Smaller(Some(5 << 10)),
        Text::new("不超过 5 MB", "Up to 5 MB"),
    ),
    (
        To::Smaller(Some(3 << 10)),
        Text::new("不超过 3 MB", "Up to 3 MB"),
    ),
    (
        To::Smaller(Some(1 << 10)),
        Text::new("不超过 1 MB", "Up to 1 MB"),
    ),
    (To::Scaled(50), Text::same("50%")),
    (To::Scaled(25), Text::same("25%")),
    (To::Turned(90), Text::new("向右转 90°", "Right 90°")),
    (To::Turned(270), Text::new("向左转 90°", "Left 90°")),
    (To::Turned(180), Text::same("180°")),
    (To::Turned(45), Text::same("45°")),
    (To::Bare, Text::new("清除拍摄信息", "Remove Metadata")),
    (To::Webp, Text::same("WebP")),
    (To::Avif, Text::same("AVIF")),
    (To::Heic, Text::same("HEIC")),
    (To::Ico, Text::new("ICO 图标", "ICO Icon")),
    (To::GifPicture, Text::same("GIF")),
    (To::Bmp, Text::same("BMP")),
    (To::Svg, Text::same("SVG")),
    (To::Read, Text::new("文字识别", "Extract Text")),
    (To::Cut(false), Text::new("只去掉外围", "Outer Area Only")),
    (
        To::Cut(true),
        Text::new("中间的也去掉", "Include Enclosed Areas"),
    ),
    (To::Mov, Text::same("MOV")),
    (To::Mkv, Text::same("MKV")),
    (To::Avi, Text::same("AVI")),
    (To::Flv, Text::same("FLV")),
    (To::Aac, Text::same("AAC")),
    (To::Ogg, Text::same("OGG")),
    (To::Wma, Text::same("WMA")),
    (To::Aiff, Text::same("AIFF")),
    (
        To::Smaller(Some(50 << 10)),
        Text::new("不超过 50 MB", "Up to 50 MB"),
    ),
    (
        To::Smaller(Some(25 << 10)),
        Text::new("不超过 25 MB", "Up to 25 MB"),
    ),
    (
        To::Smaller(Some(20 << 10)),
        Text::new("不超过 20 MB（Discord）", "Up to 20 MB (Discord)"),
    ),
];

fn known(to: To) -> Option<usize> {
    ALL.iter().position(|a| a.0 == to)
}

/// One that is nothing's for what has none.
pub fn number(to: To) -> u8 {
    known(to).map_or(u8::MAX, |n| n as u8)
}

pub fn numbered(number: u8) -> Option<To> {
    ALL.get(usize::from(number)).map(|a| a.0)
}

pub fn label(to: To) -> &'static str {
    known(to).map_or("", |n| ALL[n].1.s())
}

/// Whether it becomes something else.
pub fn is_other(to: To) -> bool {
    !matches!(
        to,
        To::Smaller(_)
            | To::Scaled(_)
            | To::Sized(..)
            | To::Turned(_)
            | To::Bare
            | To::Read
            | To::Cut(_)
    )
}

/// One that becomes something else, as it is said after "to".
fn made(to: To) -> &'static str {
    match to {
        To::OnePdf => tr!("一个 PDF", "one PDF"),
        To::Pages => tr!("单页 PDF", "single-page PDFs"),
        To::Html => tr!("网页", "a web page"),
        To::Ico => "ICO",
        _ => label(to),
    }
}

/// An English verb: as it is asked for, as it goes on, and when it is done.
type Verb = [&'static str; 3];

/// What is done. In English it begins with the `n`th form of its verb.
fn deed(to: To, n: usize) -> String {
    let verb = |verb: Verb| verb[n];
    let resize = ["Resize", "Resizing", "Resized"];
    let turn = ["Rotate", "Rotating", "Rotated"];
    match to {
        To::Smaller(_) => {
            trf!(zh: ("压缩"), en: ("{}", verb(["Compress", "Compressing", "Compressed"])))
        }
        To::Scaled(part) if part > 100 => {
            trf!(zh: ("放大到 {part}%"), en: ("{} to {part}%", verb(resize)))
        }
        To::Scaled(part) => trf!(zh: ("缩小到 {part}%"), en: ("{} to {part}%", verb(resize))),
        To::Sized(wide, high, true) => {
            trf!(zh: ("调整到 {wide} × {high}"), en: ("{} to {wide} × {high}", verb(resize)))
        }
        To::Sized(wide, high, false) => trf!(
            zh: ("缩小到 {wide} × {high} 以内"),
            en: ("{} to fit {wide} × {high}", verb(resize))
        ),
        To::Turned(90) => trf!(zh: ("向右转 90°"), en: ("{} right 90°", verb(turn))),
        To::Turned(270) => trf!(zh: ("向左转 90°"), en: ("{} left 90°", verb(turn))),
        To::Turned(by) => trf!(zh: ("旋转 {by}°"), en: ("{} {by}°", verb(turn))),
        To::Bare => {
            trf!(zh: ("清除拍摄信息"), en: ("{} metadata", verb(["Remove", "Removing", "Removed"])))
        }
        To::Read => {
            trf!(zh: ("识别文字"), en: ("{} text", verb(["Extract", "Extracting", "Extracted"])))
        }
        To::Cut(_) => {
            trf!(zh: ("去除背景"), en: ("{} the background", verb(["Remove", "Removing", "Removed"])))
        }
        _ => {
            let made = made(to);
            // Between Chinese words there is no space.
            let space = if made.is_ascii() { " " } else { "" };
            trf!(
                zh: ("转成{space}{made}"),
                en: ("{} to {made}", verb(["Convert", "Converting", "Converted"]))
            )
        }
    }
}

pub fn does(to: To) -> String {
    deed(to, 0)
}

pub fn doing(to: To) -> String {
    let what = deed(to, 1);
    trf!("正在{what}", "{what}")
}

pub fn did(to: To) -> String {
    let what = deed(to, 2);
    trf!("已{what}", "{what}")
}

/// What goes on, where the ring was: in English there is not the room for all of it.
pub fn briefly_doing(to: To) -> String {
    match (to, lang::current()) {
        (To::OnePdf, _) => tr!("合成 PDF", "Combining").into(),
        (_, Lang::Zh) => does(to),
        (To::Scaled(_) | To::Sized(..), _) => "Resizing".into(),
        (To::Cut(_) | To::Bare, _) => "Cleaning up".into(),
        _ if is_other(to) && made(to).len() > 3 => "Converting".into(),
        _ => doing(to),
    }
}

/// The same when it is done.
pub fn briefly_did(to: To) -> String {
    let all = did(to);
    match (to, lang::current()) {
        (To::Cut(_), Lang::En) => "Background removed".into(),
        (To::Bare, Lang::En) => "Metadata removed".into(),
        (_, Lang::En) if all.len() > 18 => all.split(' ').take(1).collect(),
        _ => all,
    }
}

/// On the ring: its name, a few words more if there is something to tell apart, and where it is, in degrees from the top. Each
/// is always at the same place for the same kind of file, so that a hand learns the way, and what is wanted most is at the top.
/// None for what is only in the panel.
pub fn on_ring(to: To, files: &[PathBuf]) -> Option<(&'static str, &'static str, u16)> {
    let is_film = files.iter().all(|f| kind(f) == Some(Kind::Video));
    let is_pdf = |f: &PathBuf| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    let each = if files.iter().any(is_pdf) {
        tr!("每页 1 张", "1 per page")
    } else {
        ""
    };
    Some(match to {
        To::Mp4 => ("MP4", "", 0),
        To::Gif => ("GIF", "", 90),
        To::Mp3 if is_film => ("MP3", tr!("只留声音", "Audio only"), 180),
        To::Webm => ("WebM", "", 270),
        // Five would be crowded, and it is as good as the other.
        To::M4a if is_film => return None,
        To::Mp3 => ("MP3", "", 0),
        To::Wav => ("WAV", "", 90),
        To::Flac => ("FLAC", "", 180),
        To::M4a => ("M4A", "", 270),
        To::Word => ("Word", "", 0),
        To::Markdown => ("MD", "Markdown", 0),
        To::Html => ("HTML", tr!("网页", "Web page"), 90),
        To::Text => ("TXT", "", 180),
        To::Jpg => ("JPG", each, 0),
        To::Png => ("PNG", each, 90),
        To::OnePdf => ("PDF", tr!("合成 1 份", "One file"), 180),
        To::Pdf if files.len() > 1 => ("PDF", tr!("各 1 份", "One each"), 270),
        To::Pdf => ("PDF", "", 270),
        To::Pages => ("PDF", tr!("拆成单页", "By page"), 270),
        To::Smaller(_) | To::Scaled(_) | To::Sized(..) | To::Turned(_) => return None,
        To::Bare | To::Read | To::Cut(_) => return None,
        To::Webp | To::Avif | To::Heic | To::Ico => return None,
        To::GifPicture | To::Bmp | To::Svg => return None,
        To::Mov | To::Mkv | To::Avi | To::Flv => return None,
        To::Aac | To::Ogg | To::Wma | To::Aiff => return None,
    })
}

/// A reason in two parts that fit on the ring: what it is, and more of it. Of an English one that is its first sentence, which
/// is short for this, and the next.
pub fn briefly(why: &str) -> (String, String) {
    // One language: where the Chinese ones are parted.
    let (most, parts) = match lang::current() {
        Lang::Zh => (8, why.split_once(['，', '：', '（'])),
        Lang::En => (16, why.split_once(". ").or_else(|| why.split_once(" ("))),
    };
    let (what, then) = parts.unwrap_or((why, ""));
    let what = what.trim_end_matches(['）', '.']);
    if what.chars().count() > most {
        // All of an English one: what it goes on with is what can be done about it.
        let then = match lang::current() {
            Lang::Zh => what,
            Lang::En => why.trim_end_matches('.'),
        };
        return (tr!("没有转成", "Couldn’t convert").into(), then.into());
    }
    let then = then.trim_end_matches(['）', ')', '.']);
    (what.into(), then.into())
}

#[derive(Serialize, Deserialize)]
struct Order {
    to: To,
    files: Vec<PathBuf>,
    /// Where FFmpeg is if it was fetched, and whether it may be.
    folder: PathBuf,
    may_fetch: bool,
}

/// What the work tells.
#[derive(Debug, Serialize, Deserialize)]
pub enum News {
    /// There is no FFmpeg, and nothing was done.
    NoFfmpeg,
    /// So much of FFmpeg is there, of 1.
    Fetched(f32),
    /// So much of the file of this number is done.
    Part(usize, f32),
    Done(Done),
}

/// What became of the file of this number. Why not is said in Chinese and in English: it is another process that shows it, for
/// as long as the person lets it stand there.
#[derive(Debug, Serialize, Deserialize)]
pub struct Done {
    pub file: usize,
    pub result: Result<PathBuf, [String; 2]>,
}

/// Goes on until this is dropped.
pub struct Running(Option<ChildStdin>);

impl Running {
    /// What is not finished is given up. It is still heard of.
    pub fn stop(&mut self) {
        self.0 = None;
    }
}

/// Has it done by another process. `tell` hears how it goes, and None when there is nothing more to hear. FFmpeg is fetched into
/// `folder` when it takes that and it is not here, if it may be.
pub fn start(
    files: Vec<PathBuf>,
    to: To,
    folder: &Path,
    may_fetch: bool,
    tell: impl Fn(Option<News>) + Send + 'static,
) -> io::Result<Running> {
    let order = Order {
        to,
        files,
        folder: folder.into(),
        may_fetch,
    };
    let mut order = serde_json::to_vec(&order)?;
    order.push(b'\n');
    let mut child: Child = Command::new(std::env::current_exe()?)
        .arg(WORK)
        .env(lang::VARIABLE, lang::tag())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(NO_WINDOW)
        .spawn()?;
    let (Some(mut to), Some(from)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(io::ErrorKind::BrokenPipe.into());
    };
    to.write_all(&order)?;
    std::thread::spawn(move || {
        for line in BufReader::new(from).lines() {
            let news = line.ok().and_then(|l| serde_json::from_str(&l).ok());
            if news.is_some() {
                tell(news);
            }
        }
        let _ = child.wait();
        tell(None);
    });
    Ok(Running(Some(to)))
}

/// This process's work.
pub fn run() {
    let mut order = String::new();
    let read = io::stdin().lock().read_line(&mut order);
    let order = read.ok().and_then(|_| serde_json::from_str(&order).ok());
    let Some(Order {
        to,
        files,
        folder,
        may_fetch,
    }) = order
    else {
        return;
    };
    static CANCEL: AtomicBool = AtomicBool::new(false);
    std::thread::spawn(|| {
        // Nothing more is said, so this is the end of it.
        let _ = io::stdin().lock().read_line(&mut String::new());
        CANCEL.store(true, Ordering::Relaxed);
    });
    let out = Mutex::new(io::stdout());
    let tell = |news: News| {
        if let (Ok(mut line), Ok(mut out)) = (serde_json::to_vec(&news), out.lock()) {
            line.push(b'\n');
            let _ = out.write_all(&line).and_then(|()| out.flush());
        }
    };
    let done = |file: usize, result: Result<PathBuf, Failed>| {
        let result = result.map_err(|why| because(&why, files.get(file)));
        let result = result.map_err(|why| [why.zh, why.en]);
        tell(News::Done(Done { file, result }));
    };
    let mut ffmpeg = None;
    if to.takes_ffmpeg(&files) {
        ffmpeg = kit::find(&folder);
        if ffmpeg.is_none() && !may_fetch {
            return tell(News::NoFfmpeg);
        }
        if ffmpeg.is_none() {
            // Enough to be seen to move.
            let told = Cell::new(-1.0);
            tell(News::Fetched(0.0));
            let got = fetch(&folder, &CANCEL, &|part| {
                if part - told.get() >= 0.01 {
                    told.set(part);
                    tell(News::Fetched(part));
                }
            });
            match got {
                Ok(program) => ffmpeg = Some(program),
                Err(why) => {
                    let why = because(&why, None);
                    for file in 0..files.len() {
                        let result = Err([why.zh.clone(), why.en.clone()]);
                        tell(News::Done(Done { file, result }));
                    }
                    return;
                }
            }
        }
    }
    convert(&files, to, ffmpeg.as_deref(), &CANCEL, &|told| match told {
        Told::Part(file, part) => tell(News::Part(file, part)),
        Told::Done(d) => done(d.file, d.result),
    });
}

/// In words for a person who can do something about it. The first sentence is short: see [`briefly`].
pub fn because(why: &Failed, file: Option<&PathBuf>) -> Spoken {
    Spoken::of(|| words(why, file))
}

fn words(why: &Failed, file: Option<&PathBuf>) -> String {
    let extension = file.and_then(|f| f.extension()).unwrap_or_default();
    let extension = extension.to_string_lossy().to_ascii_lowercase();
    match why {
        Failed::Unknown => match extension.as_str() {
            "heic" | "heif" => {
                tr!(
                    "这台电脑还不能解码 HEIC：在微软商店安装「HEIF 图像扩展」和「HEVC 视频扩展」后再试",
                    "No HEIC support. Install HEIF Image Extensions and HEVC Video Extensions from Microsoft Store, then try again."
                )
            }
            "avif" => tr!(
                "这台电脑还不能解码 AVIF：在微软商店安装「AV1 Video Extension」后再试",
                "No AVIF support. Install AV1 Video Extension from Microsoft Store, then try again."
            ),
            "arw" | "cr2" | "cr3" | "crw" | "dng" | "nef" | "nrw" | "orf" | "pef" | "raf"
            | "raw" | "rw2" | "srw" | "3fr" => {
                tr!(
                    "这台电脑还不能解码这种 RAW：在微软商店安装「原始图像扩展」后再试",
                    "No RAW support. Install Raw Image Extension from Microsoft Store, then try again."
                )
            }
            _ if matches!(file.and_then(|f| kind(f)), Some(Kind::Video | Kind::Sound)) => {
                tr!(
                    "内容不是能认出的视频或音频",
                    "Unknown contents. This isn’t video or audio."
                )
            }
            _ if matches!(
                file.and_then(|f| kind(f)),
                Some(Kind::Text | Kind::Markdown)
            ) =>
            {
                tr!("内容不是文字", "Not a text file.")
            }
            _ => tr!(
                "内容不是能认出的图片或 PDF",
                "Unknown contents. This isn’t an image or a PDF."
            ),
        }
        .into(),
        Failed::Damaged => tr!("文件不完整或已损坏", "Damaged file. It may be incomplete.").into(),
        Failed::NoHeif => {
            tr!(
                "这台电脑还不能做 HEIC：在微软商店安装「HEIF 图像扩展」和「HEVC 视频扩展」后再试",
                "No HEIC support. To save as HEIC, install HEIF Image Extensions and HEVC Video Extensions from Microsoft Store, then try again."
            ).into()
        }
        Failed::NoReader => {
            tr!(
                "这台电脑还不能识别文字：在「设置 › 时间和语言 › 语言和区域」里加上要识别的语言后再试",
                "Can’t read text. In Settings › Time & language › Language & region, add the language you want to recognize, then try again."
            )
                .into()
        }
        Failed::NoWords => tr!("没有找到文字", "No text found.").into(),
        Failed::NotPlain => tr!(
            "没有纯色背景，四周不是一种颜色",
            "Mixed background. The edges aren’t all one color."
        ).into(),
        Failed::NoBackground => tr!(
            "背景已经是透明的",
            "No background. It’s already transparent."
        ).into(),
        Failed::TooLarge => tr!("太大了，处理不了", "Too large. It can’t be processed.").into(),
        Failed::Unfit => tr!(
            "这种文件不能这样处理",
            "Not supported. This can’t be done with this kind of file."
        ).into(),
        Failed::Moves => tr!(
            "是动图，压缩后会不动",
            "Animated image. Compressing it would stop the animation."
        ).into(),
        Failed::NotSoSmall => tr!(
            "压不到这么小",
            "Limit too small. It can’t be compressed that much."
        ).into(),
        Failed::Locked => tr!("PDF 有密码，先去掉密码再转", "Locked PDF. Remove its password.").into(),
        Failed::Cancelled => tr!("已取消", "Canceled").into(),
        Failed::NoPictures => tr!("里面没有画面", "No video found.").into(),
        Failed::NoSound => tr!("里面没有声音", "No audio found.").into(),
        Failed::TooLong => tr!(
            "超过 1 分钟，做成 GIF 会太大，先剪短再转",
            "Over 1 minute. A GIF would be too large. Trim the video first."
        ).into(),
        Failed::NoFfmpeg => tr!("还缺 FFmpeg", "Needs FFmpeg.").into(),
        Failed::Offline => tr!(
            "FFmpeg 没下载成，检查网络后再试",
            "Needs FFmpeg. It couldn’t be downloaded. Check your network connection and try again."
        ).into(),
        Failed::Said(_) => tr!("转不了，文件可能已损坏", "Couldn’t convert. The file may be damaged.").into(),
        Failed::Told(why) => why.to_string(),
        Failed::File(e) => say(e),
    }
}

pub fn say(e: &io::Error) -> String {
    match (e.kind(), e.raw_os_error()) {
        (io::ErrorKind::NotFound, _) => tr!(
            "找不到文件，可能已经移走",
            "File not found. It may have been moved."
        )
        .into(),
        (io::ErrorKind::PermissionDenied, _) => tr!(
            "没有权限读取文件或写入这个文件夹",
            "No permission. You can’t open this file or save to this folder."
        )
        .into(),
        (io::ErrorKind::StorageFull, _) => {
            tr!("磁盘空间不够", "Disk full. There isn’t enough space.").into()
        }
        (_, Some(32 | 33)) => tr!(
            "文件正被别的程序使用",
            "File in use. Another app has it open."
        )
        .into(),
        (_, Some(code)) => trf!("读写失败（错误 {code}）", "Read/write error (code {code})"),
        _ => tr!("读写失败", "Read/write error").into(),
    }
}

/// The name without its folder.
pub fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}
