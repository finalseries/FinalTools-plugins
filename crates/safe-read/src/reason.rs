//! Why a file does not show, as the person is told it. What Windows said is never among it.

use lang::{tr, trf};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reason {
    InUse,
    NoPermission,
    NotFound,
    /// The disk, the device or the network went away, or was not there from the start.
    Disconnected,
    /// Damaged, or not of the format it says.
    Damaged,
    TooLarge {
        size: u64,
        limit: Limit,
    },
    Unreadable,
    /// Nothing came for too long.
    TimedOut,
    DownloadFailed,
}

/// Why nothing plays of a file that is to be played.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unplayable {
    /// This Windows plays nothing at all.
    NoPlayer,
    /// It may lack something for this one, or the file is damaged: it does not say which.
    Unknown,
    /// It takes a licence.
    Protected,
    /// There is neither sound nor picture in it.
    Nothing,
    /// There is only sound in it, and this computer has nothing to be heard on.
    Unheard,
}

impl Unplayable {
    pub fn text(self) -> &'static str {
        match self {
            Unplayable::NoPlayer => tr!(
                "这台电脑的系统没有影音播放功能，无法播放",
                "Media playback isn’t available on this PC."
            ),
            Unplayable::Unknown => {
                tr!("这台电脑的系统无法播放这个文件：可能缺少对它的支持，也可能文件已损坏", "Windows couldn’t play this file. The format may not be supported, or the file may be damaged.")
            }
            Unplayable::Protected => tr!(
                "文件受到版权保护，无法预览",
                "This file is copy-protected and can’t be previewed."
            ),
            Unplayable::Nothing => tr!(
                "文件里没有可以播放的内容",
                "There’s nothing to play in this file."
            ),
            Unplayable::Unheard => tr!(
                "这台电脑没有可用的声音输出设备，无法播放",
                "This PC has no sound output device to play this on."
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Limit {
    /// Of the file itself.
    Bytes(u64),
    /// Of the memory that showing it takes.
    Memory(u64),
    /// Of a picture that is so wide and high: of its bytes, and of the dots one stored like it may have.
    Picture {
        width: u32,
        height: u32,
        bytes: u64,
        dots: u64,
    },
    /// Of the sides of a film that is so wide and high.
    Film { width: u32, height: u32, side: u32 },
}

impl Reason {
    pub fn text(self) -> String {
        match self {
            Reason::InUse => tr!("文件正由其他程序使用", "The file is in use by another app."),
            Reason::NoPermission => tr!(
                "没有权限读取这个文件",
                "You don’t have permission to open this file."
            ),
            Reason::NotFound => tr!("找不到这个文件", "The file couldn’t be found."),
            Reason::Disconnected => tr!(
                "设备或网络已断开",
                "The device or network was disconnected."
            ),
            Reason::Damaged => tr!(
                "文件已损坏，或内容与类型不符",
                "The file is damaged, or isn’t the type its name says."
            ),
            Reason::TooLarge { size, limit } => return too_large(size, limit),
            Reason::Unreadable => tr!("无法读取这个文件", "The file couldn’t be read."),
            Reason::TimedOut => tr!(
                "等待超时，一直没有收到数据",
                "Reading timed out. No data was received."
            ),
            Reason::DownloadFailed => tr!("下载没有完成", "The download didn’t finish."),
        }
        .into()
    }

    /// The same of a drive.
    pub fn of_drive(self) -> &'static str {
        match self {
            Reason::NoPermission => tr!(
                "没有权限读取这个磁盘",
                "You don’t have permission to open this drive."
            ),
            Reason::TimedOut => tr!(
                "等待超时，磁盘一直没有响应",
                "The drive didn’t respond in time."
            ),
            _ => tr!(
                "磁盘目前无法使用：可能没有放入媒体、已锁定，或已断开",
                "The drive isn’t available. It may be empty, locked, or disconnected."
            ),
        }
    }

    /// Said of a folder.
    pub fn of_folder(self) -> &'static str {
        match self {
            Reason::NoPermission => tr!(
                "没有权限列出这个文件夹",
                "You don’t have permission to open this folder."
            ),
            Reason::NotFound => tr!("找不到这个文件夹", "The folder couldn’t be found."),
            Reason::Disconnected => tr!(
                "设备或网络已断开",
                "The device or network was disconnected."
            ),
            Reason::TimedOut => tr!(
                "等待超时，一直没有收到数据",
                "Reading timed out. No data was received."
            ),
            _ => tr!(
                "无法列出这个文件夹",
                "The items in this folder couldn’t be listed."
            ),
        }
    }

    /// Its word in the problem log.
    pub fn code(self) -> &'static str {
        match self {
            Reason::InUse => "in-use",
            Reason::NoPermission => "no-permission",
            Reason::NotFound => "not-found",
            Reason::Disconnected => "disconnected",
            Reason::Damaged => "damaged",
            Reason::TooLarge { .. } => "too-large",
            Reason::Unreadable => "unreadable",
            Reason::TimedOut => "timed-out",
            Reason::DownloadFailed => "download-failed",
        }
    }

    /// What an error of Windows' comes to.
    /// <https://learn.microsoft.com/en-us/windows/win32/debug/system-error-codes>
    pub(crate) fn of(error: u32) -> Reason {
        match error {
            // SHARING_VIOLATION, LOCK_VIOLATION, USER_MAPPED_FILE
            32 | 33 | 1224 => Reason::InUse,
            // ACCESS_DENIED, NETWORK_ACCESS_DENIED, LOGON_FAILURE, FILE_ENCRYPTED… (6000 to 6002)
            5 | 65 | 1314 | 1326..=1331 | 6000..=6002 => Reason::NoPermission,
            // FILE_NOT_FOUND, PATH_NOT_FOUND, DIRECTORY, DELETE_PENDING, CANT_RESOLVE_FILENAME (links in a
            // circle)
            2 | 3 | 267 | 303 | 1921 => Reason::NotFound,
            // INVALID_DRIVE, NOT_READY, REM_NOT_LIST, BAD_NETPATH, DEV_NOT_EXIST, ADAP_HDW_ERR, UNEXP_NET_ERR,
            // NETNAME_DELETED, BAD_NET_NAME, SEM_TIMEOUT, OPERATION_ABORTED by the device, FILE_INVALID, NO_SUCH_DEVICE…
            15
            | 21
            | 51
            | 53..=59
            | 64
            | 67
            | 121
            | 433
            | 995
            | 1006
            | 1110
            | 1112
            | 1167
            | 2404 => Reason::Disconnected,
            // CONNECTION_UNAVAIL, NO_NET_OR_BAD_PATH, NETWORK_UNREACHABLE and its kind, NO_LOGON_SERVERS
            1201 | 1203 | 1222 | 1225 | 1231..=1236 | 1311 => Reason::Disconnected,
            _ => Reason::Unreadable,
        }
    }
}

fn too_large(size: u64, limit: Limit) -> String {
    let size = self::size(size);
    match limit {
        Limit::Bytes(limit) => trf!(
            "文件太大：{size}，上限 {}",
            "The file is too large: {size}. The limit is {}.",
            self::size(limit)
        ),
        Limit::Memory(limit) => trf!(
            "文件太大：{size}，显示它需要的内存超过上限 {}",
            "The file is too large: {size}. Showing it takes more than the memory limit of {}.",
            self::size(limit)
        ),
        Limit::Film {
            width,
            height,
            side,
        } => {
            trf!("文件太大：{size}，{width} × {height} 像素；视频的宽和高各不能超过 {side} 像素", "The file is too large: {size}, {width} × {height} pixels. Videos can be up to {side} pixels wide and high.")
        }
        Limit::Picture {
            width,
            height,
            bytes,
            dots,
        } => {
            let bytes = self::size(bytes);
            trf!(
                zh: (
                    "文件太大：{size}，{width} × {height} 像素；这种图片的上限是 {bytes}、{} 万像素",
                    dots / 10_000
                ),
                en: (
                    "The file is too large: {size}, {width} × {height} pixels. The limit for this type of image is {bytes} and {} megapixels.",
                    dots as f64 / 1e6
                ),
            )
        }
    }
}

/// A number of bytes as people read it.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return trf!(zh: ("{bytes} 字节"), en: ("{}", lang::count(bytes, "byte", "bytes")));
    }
    let mut n = bytes as f64 / 1024.0;
    let mut unit = 0;
    while n >= 1023.95 && unit < UNITS.len() - 1 {
        n /= 1024.0;
        unit += 1;
    }
    let n = format!("{n:.1}");
    format!("{} {}", n.trim_end_matches(".0"), UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) const ALL: [Reason; 11] = [
        Reason::InUse,
        Reason::NoPermission,
        Reason::NotFound,
        Reason::Disconnected,
        Reason::Damaged,
        Reason::TooLarge {
            size: 3 << 30,
            limit: Limit::Bytes(64 << 20),
        },
        Reason::TooLarge {
            size: 5_000,
            limit: Limit::Memory(256 << 20),
        },
        Reason::TooLarge {
            size: 5_000,
            limit: Limit::Picture {
                width: 20_000,
                height: 15_000,
                bytes: 400_000_000,
                dots: 256_000_000,
            },
        },
        Reason::Unreadable,
        Reason::TimedOut,
        Reason::DownloadFailed,
    ];

    #[test]
    fn the_person_reads_words_and_no_code() {
        for reason in ALL {
            let text = reason.text();
            assert!(!text.is_empty() && !text.contains("0x"), "{text}");
            let latin = text.replace("GB", "").replace("MB", "").replace("KB", "");
            assert!(!latin.contains(|c: char| c.is_ascii_alphabetic()), "{text}");
            assert!(reason.of_drive().contains("磁盘"));
            assert!(!reason.of_folder().contains("文件") || reason.of_folder().contains("文件夹"));
        }
        assert_eq!(ALL[5].text(), "文件太大：3 GB，上限 64 MB");
    }

    #[test]
    fn they_are_in_english_too() {
        lang::with(lang::Lang::En, || {
            for reason in ALL {
                for text in [&reason.text(), reason.of_drive(), reason.of_folder()] {
                    assert!(!lang::has_chinese(text) && text.ends_with('.'), "{text}");
                }
            }
            let is = "The file is too large: 3 GB. The limit is 64 MB.";
            assert_eq!(ALL[5].text(), is);
            assert!(ALL[7].text().ends_with("is 381.5 MB and 256 megapixels."));
            let small = Limit::Picture {
                width: 2_000,
                height: 1_000,
                bytes: 1 << 20,
                dots: 1_500_000,
            };
            let small = Reason::TooLarge {
                size: 5_000,
                limit: small,
            };
            assert!(small.text().ends_with("is 1 MB and 1.5 megapixels."));
            let sizes = [size(1), size(1023), size(1536)];
            assert_eq!(sizes, ["1 byte", "1,023 bytes", "1.5 KB"]);
        });
    }

    #[test]
    fn errors_are_told_apart() {
        for (error, reason) in [
            (32, Reason::InUse),
            (33, Reason::InUse),
            (5, Reason::NoPermission),
            (2, Reason::NotFound),
            (3, Reason::NotFound),
            (1921, Reason::NotFound),
            (21, Reason::Disconnected),
            (53, Reason::Disconnected),
            (64, Reason::Disconnected),
            (1167, Reason::Disconnected),
            // Stopped by the virus scanner, a bad sector, and what nobody thought of.
            (225, Reason::Unreadable),
            (23, Reason::Unreadable),
            (u32::MAX, Reason::Unreadable),
        ] {
            assert_eq!(Reason::of(error), reason, "{error}");
        }
    }

    #[test]
    fn sizes_read_well() {
        for (bytes, text) in [
            (0, "0 字节"),
            (1023, "1023 字节"),
            (1024, "1 KB"),
            (1536, "1.5 KB"),
            ((1 << 20) - 1, "1 MB"),
            (20 << 30, "20 GB"),
        ] {
            assert_eq!(size(bytes), text);
        }
    }
}
