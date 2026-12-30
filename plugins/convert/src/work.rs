//! The work, in a process of its own. It is told what to do in one line and tells of each file in another. When whoever
//! started it closes the way to it, or is gone, it takes away what is not finished and ends.

use std::io::{self, BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use convert_core::{convert, Failed, To};
use serde::{Deserialize, Serialize};

/// The argument for this role.
pub const WORK: &str = "--work";
const NO_WINDOW: u32 = 0x0800_0000;

/// The numbers of what can be made, on the ring and in the panel, and what they are called there and after "已转成".
const ALL: [(To, &str, &str); 5] = [
    (To::Jpg, "JPG", "JPG"),
    (To::Png, "PNG", "PNG"),
    (To::Pdf, "PDF", "PDF"),
    (To::OnePdf, "合成 PDF", "一个 PDF"),
    (To::Pages, "拆成单页", "单页 PDF"),
];

pub fn number(to: To) -> u8 {
    ALL.iter().position(|a| a.0 == to).unwrap_or_default() as u8
}

pub fn numbered(number: u8) -> Option<To> {
    ALL.get(usize::from(number)).map(|a| a.0)
}

pub fn label(to: To) -> &'static str {
    ALL[usize::from(number(to))].1
}

pub fn result(to: To) -> &'static str {
    ALL[usize::from(number(to))].2
}

/// On the ring: its name, a few words more if there is something to tell apart, and where it is, in degrees from the top. Each
/// is always at the same place, so that a hand learns the way.
pub fn on_ring(to: To, files: &[PathBuf]) -> (&'static str, &'static str, u16) {
    let is_pdf = |f: &PathBuf| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    let each = if files.iter().any(is_pdf) {
        "每页 1 张"
    } else {
        ""
    };
    match to {
        To::Jpg => ("JPG", each, 0),
        To::Png => ("PNG", each, 90),
        To::OnePdf => ("PDF", "合成 1 份", 180),
        To::Pdf if files.len() > 1 => ("PDF", "各 1 份", 270),
        To::Pdf => ("PDF", "", 270),
        To::Pages => ("PDF", "拆成单页", 270),
    }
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
    to: u8,
    files: Vec<PathBuf>,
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

/// Has it done by another process. `tell` hears of each file, and None when there is nothing more to hear.
pub fn start(
    files: Vec<PathBuf>,
    to: To,
    tell: impl Fn(Option<Done>) + Send + 'static,
) -> io::Result<Running> {
    let order = Order {
        to: number(to),
        files,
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
            let done = line.ok().and_then(|l| serde_json::from_str(&l).ok());
            if done.is_some() {
                tell(done);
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
    let Some(Order { to, files }) = order else {
        return;
    };
    let Some(to) = numbered(to) else {
        return;
    };
    static CANCEL: AtomicBool = AtomicBool::new(false);
    std::thread::spawn(|| {
        // Nothing more is said, so this is the end of it.
        let _ = io::stdin().lock().read_line(&mut String::new());
        CANCEL.store(true, Ordering::Relaxed);
    });
    let out = Mutex::new(io::stdout());
    convert(&files, to, &CANCEL, &|done| {
        let file = files.get(done.file);
        let done = Done {
            file: done.file,
            result: done.result.map_err(|why| because(&why, file)),
        };
        if let (Ok(mut line), Ok(mut out)) = (serde_json::to_vec(&done), out.lock()) {
            line.push(b'\n');
            let _ = out.write_all(&line).and_then(|()| out.flush());
        }
    });
}

/// In words for a person who can do something about it.
fn because(why: &Failed, file: Option<&PathBuf>) -> String {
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
            _ => "内容不是能认出的图片或 PDF",
        }
        .into(),
        Failed::Damaged => "文件不完整或已损坏".into(),
        Failed::TooLarge => "太大了，转不了".into(),
        Failed::Locked => "PDF 有密码，先去掉密码再转".into(),
        Failed::Cancelled => "已取消".into(),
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
