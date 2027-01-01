//! The work, in a process of its own. It is told what to do in one line and tells of each file in another. When whoever
//! started it closes the way to it, or is gone, it takes away what is not finished and ends.

use std::cell::Cell;
use std::io::{self, BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use convert_core::{convert, fetch, kind, kit, Failed, Kind, To, Told};
use serde::{Deserialize, Serialize};

/// The argument for this role.
pub const WORK: &str = "--work";
pub const NO_WINDOW: u32 = 0x0800_0000;

/// The numbers of what can be done, on the ring, in the menu and in the panel, and what it is called there and after "已转成", or
/// after "已" if it stays of its kind. What the person gives a size of their own has no number ([`crate::ask`]).
const ALL: [(To, &str, &str); 49] = [
    (To::Jpg, "JPG", "JPG"),
    (To::Png, "PNG", "PNG"),
    (To::Pdf, "PDF", "PDF"),
    (To::OnePdf, "合成 PDF", "一个 PDF"),
    (To::Pages, "拆成单页", "单页 PDF"),
    (To::Mp4, "MP4", "MP4"),
    (To::Webm, "WebM", "WebM"),
    (To::Gif, "GIF", "GIF"),
    (To::Mp3, "MP3", "MP3"),
    (To::M4a, "M4A", "M4A"),
    (To::Wav, "WAV", "WAV"),
    (To::Flac, "FLAC", "FLAC"),
    (To::Word, "Word", "Word"),
    (To::Markdown, "Markdown", "Markdown"),
    (To::Html, "网页", "网页"),
    (To::Text, "TXT", "TXT"),
    (To::Smaller(None), "智能压缩", "压缩"),
    (To::Smaller(Some(10 << 10)), "不超过 10 MB", "压缩"),
    (To::Smaller(Some(5 << 10)), "不超过 5 MB", "压缩"),
    (To::Smaller(Some(3 << 10)), "不超过 3 MB", "压缩"),
    (To::Smaller(Some(1 << 10)), "不超过 1 MB", "压缩"),
    (To::Scaled(50), "50%", "缩小到 50%"),
    (To::Scaled(25), "25%", "缩小到 25%"),
    (To::Turned(90), "向右转 90°", "向右转 90°"),
    (To::Turned(270), "向左转 90°", "向左转 90°"),
    (To::Turned(180), "180°", "旋转 180°"),
    (To::Turned(45), "45°", "旋转 45°"),
    (To::Bare, "清除拍摄信息", "清除拍摄信息"),
    (To::Webp, "WebP", "WebP"),
    (To::Avif, "AVIF", "AVIF"),
    (To::Heic, "HEIC", "HEIC"),
    (To::Ico, "ICO 图标", "ICO"),
    (To::GifPicture, "GIF", "GIF"),
    (To::Bmp, "BMP", "BMP"),
    (To::Svg, "SVG", "SVG"),
    (To::Read, "文字识别", "识别文字"),
    (To::Cut(false), "只去掉外围", "去除背景"),
    (To::Cut(true), "中间的也去掉", "去除背景"),
    (To::Mov, "MOV", "MOV"),
    (To::Mkv, "MKV", "MKV"),
    (To::Avi, "AVI", "AVI"),
    (To::Flv, "FLV", "FLV"),
    (To::Aac, "AAC", "AAC"),
    (To::Ogg, "OGG", "OGG"),
    (To::Wma, "WMA", "WMA"),
    (To::Aiff, "AIFF", "AIFF"),
    (To::Smaller(Some(50 << 10)), "不超过 50 MB", "压缩"),
    (To::Smaller(Some(25 << 10)), "不超过 25 MB", "压缩"),
    (
        To::Smaller(Some(20 << 10)),
        "不超过 20 MB（Discord）",
        "压缩",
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
    known(to).map_or("", |n| ALL[n].1)
}

fn result(to: To) -> String {
    match (known(to), to) {
        (Some(n), _) => ALL[n].2.into(),
        (_, To::Smaller(_)) => "压缩".into(),
        (_, To::Scaled(n)) if n > 100 => format!("放大到 {n}%"),
        (_, To::Scaled(n)) => format!("缩小到 {n}%"),
        (_, To::Sized(wide, high, true)) => format!("调整到 {wide} × {high}"),
        (_, To::Sized(wide, high, false)) => format!("缩小到 {wide} × {high} 以内"),
        _ => String::new(),
    }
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

/// "转成" and what it is made into, or what is done to it.
pub fn into(to: To) -> String {
    let made = result(to);
    if !is_other(to) {
        return made;
    }
    // Between Chinese words there is no space.
    let space = if made.is_ascii() { " " } else { "" };
    format!("转成{space}{made}")
}

/// On the ring: its name, a few words more if there is something to tell apart, and where it is, in degrees from the top. Each
/// is always at the same place for the same kind of file, so that a hand learns the way, and what is wanted most is at the top.
/// None for what is only in the panel.
pub fn on_ring(to: To, files: &[PathBuf]) -> Option<(&'static str, &'static str, u16)> {
    let is_film = files.iter().all(|f| kind(f) == Some(Kind::Video));
    let is_pdf = |f: &PathBuf| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    let each = if files.iter().any(is_pdf) {
        "每页 1 张"
    } else {
        ""
    };
    Some(match to {
        To::Mp4 => ("MP4", "", 0),
        To::Gif => ("GIF", "", 90),
        To::Mp3 if is_film => ("MP3", "只留声音", 180),
        To::Webm => ("WebM", "", 270),
        // Five would be crowded, and it is as good as the other.
        To::M4a if is_film => return None,
        To::Mp3 => ("MP3", "", 0),
        To::Wav => ("WAV", "", 90),
        To::Flac => ("FLAC", "", 180),
        To::M4a => ("M4A", "", 270),
        To::Word => ("Word", "", 0),
        To::Markdown => ("MD", "Markdown", 0),
        To::Html => ("HTML", "网页", 90),
        To::Text => ("TXT", "", 180),
        To::Jpg => ("JPG", each, 0),
        To::Png => ("PNG", each, 90),
        To::OnePdf => ("PDF", "合成 1 份", 180),
        To::Pdf if files.len() > 1 => ("PDF", "各 1 份", 270),
        To::Pdf => ("PDF", "", 270),
        To::Pages => ("PDF", "拆成单页", 270),
        To::Smaller(_) | To::Scaled(_) | To::Sized(..) | To::Turned(_) => return None,
        To::Bare | To::Read | To::Cut(_) => return None,
        To::Webp | To::Avif | To::Heic | To::Ico => return None,
        To::GifPicture | To::Bmp | To::Svg => return None,
        To::Mov | To::Mkv | To::Avi | To::Flv => return None,
        To::Aac | To::Ogg | To::Wma | To::Aiff => return None,
    })
}

/// A reason in two parts that fit on the ring: what it is, and more of it.
pub fn briefly(why: &str) -> (String, String) {
    const WHAT: usize = 8;
    let (what, then) = why.split_once(['，', '：', '（']).unwrap_or((why, ""));
    let what = what.trim_end_matches('）');
    if what.chars().count() > WHAT {
        return ("没有转成".into(), what.into());
    }
    let then = then.trim_end_matches('）');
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

/// What became of the file of this number.
#[derive(Debug, Serialize, Deserialize)]
pub struct Done {
    pub file: usize,
    pub result: Result<PathBuf, String>,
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
                        let result = Err(why.clone());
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

/// In words for a person who can do something about it.
pub fn because(why: &Failed, file: Option<&PathBuf>) -> String {
    let extension = file.and_then(|f| f.extension()).unwrap_or_default();
    let extension = extension.to_string_lossy().to_ascii_lowercase();
    match why {
        Failed::Unknown => match extension.as_str() {
            "heic" | "heif" => {
                "这台电脑还不能解码 HEIC：在微软商店安装「HEIF 图像扩展」和「HEVC 视频扩展」后再试"
            }
            "avif" => "这台电脑还不能解码 AVIF：在微软商店安装「AV1 Video Extension」后再试",
            "arw" | "cr2" | "cr3" | "crw" | "dng" | "nef" | "nrw" | "orf" | "pef" | "raf"
            | "raw" | "rw2" | "srw" | "3fr" => {
                "这台电脑还不能解码这种 RAW：在微软商店安装「原始图像扩展」后再试"
            }
            _ if matches!(file.and_then(|f| kind(f)), Some(Kind::Video | Kind::Sound)) => {
                "内容不是能认出的视频或音频"
            }
            _ if matches!(
                file.and_then(|f| kind(f)),
                Some(Kind::Text | Kind::Markdown)
            ) =>
            {
                "内容不是文字"
            }
            _ => "内容不是能认出的图片或 PDF",
        }
        .into(),
        Failed::Damaged => "文件不完整或已损坏".into(),
        Failed::NoHeif => {
            "这台电脑还不能做 HEIC：在微软商店安装「HEIF 图像扩展」和「HEVC 视频扩展」后再试".into()
        }
        Failed::NoReader => {
            "这台电脑还不能识别文字：在「设置 › 时间和语言 › 语言和区域」里加上要识别的语言后再试"
                .into()
        }
        Failed::NoWords => "没有找到文字".into(),
        Failed::NotPlain => "没有纯色背景，四周不是一种颜色".into(),
        Failed::NoBackground => "背景已经是透明的".into(),
        Failed::TooLarge => "太大了，处理不了".into(),
        Failed::Unfit => "这种文件不能这样处理".into(),
        Failed::Moves => "是动图，压缩后会不动".into(),
        Failed::NotSoSmall => "压不到这么小".into(),
        Failed::Locked => "PDF 有密码，先去掉密码再转".into(),
        Failed::Cancelled => "已取消".into(),
        Failed::NoPictures => "里面没有画面".into(),
        Failed::NoSound => "里面没有声音".into(),
        Failed::TooLong => "超过 1 分钟，做成 GIF 会太大，先剪短再转".into(),
        Failed::NoFfmpeg => "还缺 FFmpeg".into(),
        Failed::Offline => "FFmpeg 没下载成，检查网络后再试".into(),
        Failed::Said(_) => "转不了，文件可能已损坏".into(),
        Failed::Told(why) => why.clone(),
        Failed::File(e) => say(e),
    }
}

pub fn say(e: &io::Error) -> String {
    match (e.kind(), e.raw_os_error()) {
        (io::ErrorKind::NotFound, _) => "找不到文件，可能已经移走".into(),
        (io::ErrorKind::PermissionDenied, _) => "没有权限读取文件或写入这个文件夹".into(),
        (io::ErrorKind::StorageFull, _) => "磁盘空间不够".into(),
        (_, Some(32 | 33)) => "文件正被别的程序使用".into(),
        (_, Some(code)) => format!("读写失败（错误 {code}）"),
        _ => "读写失败".into(),
    }
}

/// The name without its folder.
pub fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}
