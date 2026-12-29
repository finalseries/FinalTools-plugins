//! One HTTP request, by Windows' own WinHTTP: it has the person's proxy and certificates. HTTP/1.1 on purpose: over HTTP/2
//! Cloudflare cuts small parts off that go beside large ones (yohaneowo.com's docs/send.md).

use std::ffi::c_void;
use std::fs::File;
use std::mem::size_of;
use std::os::windows::fs::FileExt;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

/// Milliseconds for finding the server and for a connection to it.
const CONNECT: i32 = 10_000;
/// For the next bytes to go.
const SEND: i32 = 30_000;
/// For an answer: a part's comes when it is stored.
const ANSWER: i32 = 90_000;
const MOST: usize = 4 << 20;
/// How much of a file is read, and sent, at a time.
const PIECE: usize = 128 << 10;
const AGENT: &str = concat!("FinalTools-sendlink/", env!("CARGO_PKG_VERSION"));

pub enum Body<'a> {
    None,
    Json(Vec<u8>),
    /// `bytes` of `file` from `from` on. `went` is told of each piece, and says whether to go on.
    Part {
        file: &'a File,
        from: u64,
        bytes: u64,
        went: &'a dyn Fn(u64) -> bool,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum Failed {
    /// No answer: no connection, or it broke.
    Unreachable,
    /// `went` said no.
    Stopped,
    /// The file could not be read as far as it was to be.
    File,
}

/// Closed when it is dropped.
struct Handle(*mut c_void);

// SAFETY: WinHTTP's handles are for any thread, and the one that is shared here is only used to make others from.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

impl Handle {
    fn new(handle: *mut c_void) -> Result<Handle, Failed> {
        if handle.is_null() {
            Err(Failed::Unreachable)
        } else {
            Ok(Handle(handle))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: it is valid, and nothing uses it any more.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// Keeps its connections from one request to the next.
#[derive(Default)]
pub struct Line(OnceLock<Handle>);

impl Line {
    fn session(&self) -> Result<*mut c_void, Failed> {
        if self.0.get().is_none() {
            // Of two made at once one is let go.
            let _ = self.0.set(open()?);
        }
        Ok(self.0.get().map_or(null_mut(), |h| h.0))
    }

    /// The status and the body of the answer. `pass` goes with it as the bearer; an answer that leads elsewhere is not followed.
    pub fn ask(
        &self,
        verb: &str,
        url: &str,
        pass: Option<&str>,
        body: Body,
    ) -> Result<(u32, Vec<u8>), Failed> {
        let Address {
            secure,
            host,
            port,
            path,
        } = address(url).ok_or(Failed::Unreachable)?;
        let mut lines = String::new();
        if let Some(pass) = pass {
            // One with a line break would be two headers.
            if !pass.bytes().all(|b| b.is_ascii_graphic()) {
                return Err(Failed::Unreachable);
            }
            lines += &format!("Authorization: Bearer {pass}\r\n");
        }
        if matches!(body, Body::Json(_)) {
            lines += "Content-Type: application/json\r\n";
        }
        let lines: Vec<u16> = lines.encode_utf16().collect();
        let length = match &body {
            Body::None => 0,
            Body::Json(json) => json.len() as u64,
            Body::Part { bytes, .. } => *bytes,
        };
        let length = u32::try_from(length).map_err(|_| Failed::File)?;
        let (host, path, verb) = (
            HSTRING::from(host),
            HSTRING::from(path),
            HSTRING::from(verb),
        );
        let lost = |_| Failed::Unreachable;
        // SAFETY: the strings and the places that are written to live through the calls, which are told their lengths. Each
        // handle is checked before it is used, and closed after those made from it. It is not asynchronous, so nothing of a
        // piece is read once the call that sends it is over.
        unsafe {
            let none = PCWSTR::null();
            let connection = Handle::new(WinHttpConnect(self.session()?, &host, port, 0))?;
            let flags = if secure {
                WINHTTP_FLAG_SECURE
            } else {
                WINHTTP_OPEN_REQUEST_FLAGS(0)
            };
            let request = WinHttpOpenRequest(connection.0, &verb, &path, none, none, null(), flags);
            let request = Handle::new(request)?;
            let not = WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS;
            let feature = WINHTTP_OPTION_DISABLE_FEATURE;
            WinHttpSetOption(Some(request.0), feature, Some(&not.to_ne_bytes())).map_err(lost)?;
            if !lines.is_empty() {
                WinHttpAddRequestHeaders(request.0, &lines, WINHTTP_ADDREQ_FLAG_ADD)
                    .map_err(lost)?;
            }
            WinHttpSendRequest(request.0, None, None, 0, length, 0).map_err(lost)?;
            let write = |bytes: &[u8]| {
                let mut went = 0;
                let from = Some(bytes.as_ptr().cast());
                WinHttpWriteData(request.0, from, bytes.len() as u32, &mut went).map_err(lost)
            };
            match body {
                Body::None => {}
                Body::Json(json) => write(&json)?,
                Body::Part {
                    file,
                    from,
                    bytes,
                    went,
                } => {
                    let mut piece = vec![0; PIECE];
                    let mut at = 0;
                    while at < bytes {
                        let room = piece.len().min((bytes - at) as usize);
                        let read = file.seek_read(&mut piece[..room], from + at);
                        let read = read.ok().filter(|n| *n > 0).ok_or(Failed::File)?;
                        write(&piece[..read])?;
                        at += read as u64;
                        if !went(read as u64) {
                            return Err(Failed::Stopped);
                        }
                    }
                }
            }
            WinHttpReceiveResponse(request.0, null_mut()).map_err(lost)?;
            let (mut status, mut size) = (0u32, size_of::<u32>() as u32);
            let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
            let to = Some((&raw mut status).cast());
            WinHttpQueryHeaders(request.0, what, none, to, &mut size, null_mut()).map_err(lost)?;
            let (mut all, mut part) = (Vec::new(), vec![0u8; 64 << 10]);
            loop {
                let (to, mut came) = (part.as_mut_ptr().cast(), 0);
                WinHttpReadData(request.0, to, part.len() as u32, &mut came).map_err(lost)?;
                if came == 0 {
                    return Ok((status, all));
                }
                all.extend_from_slice(&part[..came as usize]);
                if all.len() > MOST {
                    return Err(Failed::Unreachable);
                }
            }
        }
    }
}

fn open() -> Result<Handle, Failed> {
    let agent = HSTRING::from(AGENT);
    // SAFETY: the strings live through the calls, and the handle is checked before it is used.
    unsafe {
        let access = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
        let none = PCWSTR::null();
        let session = Handle::new(WinHttpOpen(&agent, access, none, none, 0))?;
        WinHttpSetTimeouts(session.0, CONNECT, CONNECT, SEND, ANSWER)
            .map_err(|_| Failed::Unreachable)?;
        // HTTP/1.1 alone, whatever this Windows would begin with. One that does not know the option has nothing else.
        let only = WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL;
        let _ = WinHttpSetOption(Some(session.0), only, Some(&0u32.to_ne_bytes()));
        Ok(session)
    }
}

struct Address<'a> {
    secure: bool,
    host: &'a str,
    port: u16,
    path: String,
}

/// An `https` address. In a debug build one of this computer without it too, for the tests.
fn address(url: &str) -> Option<Address<'_>> {
    let secure = url.strip_prefix("https://");
    let local = url
        .strip_prefix("http://")
        .filter(|rest| cfg!(debug_assertions) && rest.starts_with("127.0.0.1:"));
    let (rest, port) = (secure.or(local)?, if secure.is_some() { 443 } else { 80 });
    let (host, path) = rest.split_once('/')?;
    let (host, port) = match host.split_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (host, port),
    };
    let named = |b: u8| b.is_ascii_alphanumeric() || b == b'.' || b == b'-';
    let fits = !host.is_empty() && host.bytes().all(named);
    let one_line = path.bytes().all(|b| b.is_ascii_graphic());
    (fits && one_line).then(|| Address {
        secure: secure.is_some(),
        host,
        port,
        path: format!("/{path}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_address_is_asked() {
        for no in [
            "",
            "http://yohaneowo.com/",
            "http://127.0.0.1.example.com/",
            "https://nothing",
            "https:///x",
            "https://a b/",
            "https://a@b/",
            "https://a/x\r\ny",
            "https://a:port/",
            "file:///C:/",
        ] {
            assert!(address(no).is_none(), "{no}");
        }
        let a = address("https://send.example.com:8443/x?part=1").unwrap();
        let read = (a.secure, a.host, a.port, a.path.as_str());
        assert_eq!(read, (true, "send.example.com", 8443, "/x?part=1"));
        let two = Line::default().ask("GET", "https://127.0.0.1/", Some("a\r\nb: c"), Body::None);
        assert_eq!(two, Err(Failed::Unreachable));
    }
}
