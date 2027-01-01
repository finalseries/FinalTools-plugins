//! What the devices say to each other: the JSON of the LocalSend protocol, version 2, and how a text from another device is
//! made fit to be shown.

use std::collections::BTreeMap;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

pub const VERSION: &str = "2.2";
/// Where a device listens unless it says otherwise, and where all of them hear who is there.
pub const PORT: u16 = 53317;
pub const BASE: &str = "/api/localsend/v2/";
/// Bytes of a text that is sent as a message. LocalSend's own program shows no longer one.
pub const MAX_MESSAGE: usize = 16 * 1024;
/// Files of one offer.
pub const MAX_FILES: usize = 10_000;

/// A device, as it says of itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub alias: String,
    #[serde(default)]
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_type: Option<String>,
    /// With TLS the SHA-256 of its certificate, which is what counts then; without, any text.
    #[serde(default)]
    pub fingerprint: String,
    /// Absent, with the protocol, from the answer to a `register`.
    #[serde(default = "port")]
    pub port: u16,
    #[serde(default = "https")]
    pub protocol: String,
    #[serde(default)]
    pub download: bool,
    /// In a multicast message only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub announce: Option<bool>,
}

fn port() -> u16 {
    PORT
}

fn https() -> String {
    "https".into()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileInfo {
    #[serde(default)]
    pub id: String,
    /// With `/` between the folders it is in, when a folder was sent.
    pub file_name: String,
    pub size: u64,
    #[serde(default)]
    pub file_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// The text itself, when the file is a message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Times>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Times {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified: Option<String>,
}

impl FileInfo {
    /// The message this is, when it is one: its text comes with the offer, and there is nothing to send after it.
    pub fn message(&self) -> Option<&str> {
        let text = self.file_type == "text" || self.file_type.starts_with("text/");
        self.preview.as_deref().filter(|_| text)
    }

    pub fn modified(&self) -> Option<SystemTime> {
        let text = self.metadata.as_ref()?.modified.as_deref()?;
        Some(OffsetDateTime::parse(text, &Rfc3339).ok()?.into())
    }
}

/// A time as the protocol writes it.
pub fn written(at: SystemTime) -> Option<String> {
    OffsetDateTime::from(at).format(&Rfc3339).ok()
}

/// The body of `prepare-upload`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Offer {
    pub info: Info,
    pub files: BTreeMap<String, FileInfo>,
}

/// The answer to it: a token for each file that is wanted.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Accepted {
    pub session_id: String,
    pub files: BTreeMap<String, String>,
}

/// One line of at most `max` characters, for a panel or a dialog. What another device wrote may have characters that end
/// the panel or that turn what is around them.
pub fn clean(text: &str, max: usize) -> String {
    let turns = |c: char| matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
    let shown = |c: &char| !c.is_control() && !turns(*c);
    let text = text.replace(['\r', '\n', '\t'], " ");
    let mut line: String = text.trim().chars().filter(shown).take(max + 1).collect();
    if line.chars().count() > max {
        line = line.chars().take(max - 1).collect();
        line.push('…');
    }
    line
}

/// How many bytes, as a person reads it.
pub fn size(bytes: u64) -> String {
    let mut value = bytes as f64;
    for unit in ["B", "KB", "MB", "GB"] {
        if value < 1000.0 {
            let places = usize::from(unit != "B" && value < 100.0);
            return format!("{value:.places$} {unit}");
        }
        value /= 1024.0;
    }
    format!("{value:.1} TB")
}

/// The MIME type of a name. A phone puts what is a picture or a film with the others it has.
pub fn mime(name: &str) -> &'static str {
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    match ending.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "tif" | "tiff" => "image/tiff",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "avi" => "video/x-msvideo",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "txt" | "log" => "text/plain",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "htm" | "html" => "text/html",
        "json" => "application/json",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "7z" => "application/x-7z-compressed",
        "apk" => "application/vnd.android.package-archive",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "epub" => "application/epub+zip",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_reads_with_and_without_what_may_be_left_out() {
        let whole = r#"{"alias":"Nice Orange","version":"2.0","deviceModel":"Samsung","deviceType":"mobile",
            "fingerprint":"ab","port":53318,"protocol":"http","download":true,"announce":true,"more":1}"#;
        let info: Info = serde_json::from_str(whole).unwrap();
        assert_eq!(
            (info.port, info.protocol.as_str(), info.announce),
            (53318, "http", Some(true))
        );
        let info: Info = serde_json::from_str(r#"{"alias":"A","deviceModel":null}"#).unwrap();
        assert_eq!((info.port, info.protocol.as_str()), (PORT, "https"));
        let said = serde_json::to_value(&info).unwrap();
        assert!(said.get("announce").is_none() && said.get("deviceModel").is_none());
    }

    #[test]
    fn only_a_text_with_its_words_is_a_message() {
        let file = |kind: &str, preview: Option<&str>| FileInfo {
            id: "1".into(),
            file_name: "a.txt".into(),
            size: 2,
            file_type: kind.into(),
            sha256: None,
            preview: preview.map(Into::into),
            metadata: None,
        };
        assert_eq!(file("text/plain", Some("hi")).message(), Some("hi"));
        assert_eq!(file("text", Some("hi")).message(), Some("hi"));
        assert_eq!(file("text/plain", None).message(), None);
        assert_eq!(file("image/png", Some("hi")).message(), None);
    }

    #[test]
    fn what_another_device_wrote_is_one_harmless_line() {
        assert_eq!(clean(" a\r\nb\u{7}\u{202e}c\0 ", 10), "a  bc");
        assert_eq!(clean("一二三四五", 5), "一二三四五");
        assert_eq!(clean("一二三四五六", 5), "一二三四…");
        assert_eq!(clean("\u{200b}\n", 5), "");
    }

    #[test]
    fn sizes_and_times_are_written() {
        let all = [0, 999, 1000, 1536, 150 << 10, 5 << 30, 3 << 40].map(size);
        let expected = [
            "0 B", "999 B", "1.0 KB", "1.5 KB", "150 KB", "5.0 GB", "3.0 TB",
        ];
        assert_eq!(all, expected);
        let at = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        let mut file: FileInfo = serde_json::from_str(r#"{"fileName":"a","size":1}"#).unwrap();
        assert_eq!(file.modified(), None);
        let modified = written(at);
        file.metadata = Some(Times { modified });
        assert_eq!(file.modified(), Some(at));
    }

    #[test]
    fn a_type_goes_by_the_ending() {
        assert_eq!(mime("a/B.JPG"), "image/jpeg");
        assert_eq!(mime("Makefile"), "application/octet-stream");
    }
}
