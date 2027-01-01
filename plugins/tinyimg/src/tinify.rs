//! The Tinify service (`https://api.tinify.com`), the one address this plug-in asks: a picture goes up with the person's own
//! key, the answer names where the result is, and the result comes back from there with the same key.

use ft_plugin_guest::core::protocol::{FromPlugin, Header, Method, RequestId};
use lang::{trf, Spoken, Text};
use tinyimg_core::Probe;

use crate::work::{Fail, Made};

const HOST: &str = "api.tinify.com";
pub const SHRINK: &str = "https://api.tinify.com/shrink";

/// Seconds Tinify has for its answer once it has the picture: it compresses first.
const WAIT: u32 = 120;

/// A key goes into an HTTP header, so it is printable ASCII without spaces, or it is nothing.
pub fn key_ok(key: &str) -> bool {
    !key.is_empty() && key.len() <= 256 && key.bytes().all(|b| (0x21..0x7f).contains(&b))
}

/// The picture up, with its bytes as the payload.
pub fn upload(request: RequestId, key: &str) -> FromPlugin {
    http(request, Method::Post, SHRINK, key)
}

pub fn download(request: RequestId, location: &str, key: &str) -> FromPlugin {
    http(request, Method::Get, location, key)
}

fn http(request: RequestId, method: Method, url: &str, key: &str) -> FromPlugin {
    FromPlugin::Http {
        request,
        method,
        url: url.into(),
        headers: vec![authorization(key)],
        wait: Some(WAIT),
        after: None,
    }
}

/// HTTP Basic credentials: the user name `api`, the key as the password.
fn authorization(key: &str) -> Header {
    Header {
        name: "Authorization".into(),
        value: format!("Basic {}", base64(format!("api:{key}").as_bytes())),
    }
}

/// Standard base64 with padding.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, &b)| acc | (u32::from(b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Where the result is, when it is an address the host lets this plug-in ask for, by the host's own rules (`https`, no
/// port, no fragment, printable ASCII, a lower-case host), at Tinify. Asking for another would end the plug-in.
pub fn location(headers: &[Header]) -> Option<&str> {
    let at = header(headers, "Location")?;
    let url = ft_plugin_guest::core::manifest::plugin_url(at)?;
    (url.host == HOST).then_some(at)
}

/// How many compressions the key has had this month.
pub fn count(headers: &[Header]) -> Option<u32> {
    header(headers, "Compression-Count")?.trim().parse().ok()
}

/// A year, and a month from 0.
pub type Month = (u16, usize);

/// The month in which Tinify answered, from the `Date` every server gives: `Thu, 31 Dec 2026 23:59:59 GMT`.
pub fn month(headers: &[Header]) -> Option<Month> {
    const NAMES: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut parts = header(headers, "Date")?.split_whitespace().skip(2);
    let month = parts.next()?;
    let month = NAMES.iter().position(|name| *name == month)?;
    Some((parts.next()?.parse().ok()?, month))
}

fn header<'a>(headers: &'a [Header], name: &str) -> Option<&'a str> {
    let named = |h: &&Header| h.name.eq_ignore_ascii_case(name);
    headers.iter().find(named).map(|h| h.value.as_str())
}

/// What a status means, in the person's words; the body's `message` when it has one.
pub fn refusal(status: u16, body: &[u8]) -> Spoken {
    let detail = message(body);
    let detail = || {
        let detail = detail.as_ref().map(|m| trf!("（{m}）", ": {m}"));
        detail.unwrap_or_default()
    };
    match status {
        400 => Spoken::of(|| {
            trf!(
                "Tinify 不接受这个文件{}",
                "Tinify didn’t accept this file{}",
                detail()
            )
        }),
        401 => Text::new("Tinify API 密钥无效", "The Tinify API key isn’t valid.").into(),
        404 => Text::new(
            "Tinify 的下载地址已过期",
            "The download address from Tinify has expired.",
        )
        .into(),
        415 => Text::new(
            "Tinify 不支持这种图片",
            "Tinify doesn’t support this kind of image.",
        )
        .into(),
        429 => Text::new(
            "Tinify 本月额度已用完，或请求太快",
            "This month’s Tinify compressions are used up, or requests were sent too quickly.",
        )
        .into(),
        500..=599 => Text::new(
            "Tinify 暂时出错，请稍后再试",
            "Tinify is having a problem. Try again later.",
        )
        .into(),
        _ => Spoken::of(|| {
            trf!(
                "Tinify 回应 {status}{}",
                "Tinify responded with {status}{}",
                detail()
            )
        }),
    }
}

fn message(body: &[u8]) -> Option<String> {
    let json: serde_json::Value = serde_json::from_slice(body).ok()?;
    let said = json.get("message")?.as_str()?;
    let said: String = said.chars().filter(|c| !c.is_control()).take(120).collect();
    (!said.is_empty()).then_some(said)
}

/// What came back, admitted only when it is a whole picture of the original's format and size. `None`: one no smaller
/// than the original. `room` gives the room for the original's pixels, which is asked for once the header says that these
/// are as many.
pub fn check<R>(
    body: Vec<u8>,
    original: Probe,
    size: u64,
    room: impl FnOnce() -> R,
) -> Result<Option<Made>, Fail> {
    if body.is_empty() {
        return Err(Fail::again(Text::new(
            "Tinify 回传了空内容",
            "Tinify sent back an empty file.",
        )));
    }
    let broken = |_| {
        Fail::again(Text::new(
            "Tinify 回传的文件不完整或无法解码",
            "The file from Tinify is incomplete or can’t be read.",
        ))
    };
    let same = |back: Probe| {
        let other = || {
            Fail::again(Text::new(
                "Tinify 回传的图片格式或尺寸与原图不符",
                "The image from Tinify has a different format or size than the original.",
            ))
        };
        (back == original).then_some(back).ok_or_else(other)
    };
    same(tinyimg_core::probe(&body).map_err(broken)?)?;
    let _room = room();
    // A lenient decoder fills in what a cut-off file lacks; the file's own structure says whether it is whole.
    let decoded = tinyimg_core::decode_complete(&body).map_err(broken)?;
    let back = same(Probe {
        format: decoded.format,
        width: decoded.image.width,
        height: decoded.image.height,
    })?;
    let made = Made {
        bytes: body,
        format: back.format,
        width: back.width,
        height: back.height,
    };
    Ok(Some(made).filter(|m| (m.bytes.len() as u64) < size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_is_the_standard_one() {
        for (from, to) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(from.as_bytes()), to);
        }
        assert_eq!(
            authorization("abc123XYZ").value,
            "Basic YXBpOmFiYzEyM1hZWg=="
        );
    }

    #[test]
    fn only_an_address_the_host_takes_is_asked_for() {
        let at = |url: &str| {
            let headers = [Header {
                name: "location".into(),
                value: url.into(),
            }];
            location(&headers).is_some()
        };
        for bad in [
            "https://api.tinify.com/result#foo",
            "http://api.tinify.com/output/a",
            "https://api.tinify.com:443/output/a",
            "https://API.tinify.com/output/a",
            "https://api.tinify.com.example.com/output/a",
            "https://user@api.tinify.com/output/a",
            "https://api.tinify.com/out put",
            "/output/a",
        ] {
            assert!(!at(bad), "{bad}");
        }
        assert!(at("https://api.tinify.com/output/a") && at("https://api.tinify.com/output/a?x=1"));
    }

    /// Regression: a picture of any size was decoded in the room of the original's.
    #[test]
    fn a_picture_of_another_size_is_not_decoded() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/");
        let photo = std::fs::read(format!("{dir}photo.jpg")).unwrap();
        let mut original = tinyimg_core::probe(&photo).unwrap();
        let size = photo.len() as u64 + 1;
        let made = check(photo.clone(), original, size, || ()).unwrap();
        assert_eq!(made.unwrap().bytes, photo);
        original.width -= 1;
        let refused = check(photo, original, size, || panic!("no room is taken"));
        assert!(refused.unwrap_err().why.contains("尺寸与原图不符"));
    }

    #[test]
    fn a_whole_png_with_no_pixel_data_is_a_failed_download() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/");
        let png = std::fs::read(format!("{dir}icon.png")).unwrap();
        let original = tinyimg_core::probe(&png).unwrap();
        // Keep IHDR and IEND, with a single empty IDAT and its correct CRC in between.
        let mut body = png[..33].to_vec();
        body.extend_from_slice(b"\0\0\0\0IDAT\x35\xaf\x06\x1e");
        body.extend_from_slice(&png[png.len() - 12..]);
        assert_eq!(tinyimg_core::probe(&body), Ok(original));
        let failure = check(body, original, png.len() as u64, || ()).unwrap_err();
        assert_eq!(failure.why, "Tinify 回传的文件不完整或无法解码");
        assert!(failure.retry);
    }

    #[test]
    fn a_refusal_says_why() {
        let body = br#"{"error":"BadRequest","message":"Image is too \"big\"."}"#;
        assert_eq!(
            refusal(400, body),
            "Tinify 不接受这个文件（Image is too \"big\".）"
        );
        assert_eq!(refusal(503, b"oops"), "Tinify 暂时出错，请稍后再试");
        assert_eq!(refusal(418, b"{}"), "Tinify 回应 418");
    }
}
