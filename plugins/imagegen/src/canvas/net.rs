//! One request over HTTPS, by Windows' own WinHTTP: it has the person's proxy and certificates. The panel's go through
//! FinalTools, which has nothing to do with this window.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};

use ft_plugin_guest::core::protocol::{Header, MAX_WAIT};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

/// Milliseconds for finding the server and for a connection to it.
const CONNECT: i32 = 20_000;
/// For the next bytes to go.
const SEND: i32 = 60_000;
/// For the answer: it comes when the picture is drawn. As long as the panel's.
const ANSWER: i32 = MAX_WAIT as i32 * 1000;
/// Bytes of an answer: the largest picture as base64, and more.
const MOST: usize = 128 << 20;
const AGENT: &str = concat!("FinalTools-imagegen/", env!("CARGO_PKG_VERSION"));

pub struct Answer {
    pub status: u16,
    pub headers: Vec<Header>,
    pub body: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lost {
    /// Nothing was sent: there is no connection.
    Unsent,
    /// It was sent, wholly or in part, and there is no answer. It may have been worked on.
    Silent,
    TooLarge,
}

/// Closed when it is dropped.
struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void) -> Result<Handle, Lost> {
        if handle.is_null() {
            Err(Lost::Unsent)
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

/// An answer that leads elsewhere is not followed, for the headers say who asks. No cookie is sent or kept.
pub fn post(url: &str, headers: &[Header], body: &[u8]) -> Result<Answer, Lost> {
    let Address {
        secure,
        host,
        port,
        path,
    } = address(url).ok_or(Lost::Unsent)?;
    // One with a line break would be two.
    let whole = |text: &str| text.bytes().all(|b| b == b' ' || b.is_ascii_graphic());
    if !headers.iter().all(|h| whole(&h.name) && whole(&h.value)) {
        return Err(Lost::Unsent);
    }
    let lines = headers
        .iter()
        .map(|h| format!("{}: {}\r\n", h.name, h.value));
    let lines: Vec<u16> = lines.collect::<String>().encode_utf16().collect();
    let length = u32::try_from(body.len()).map_err(|_| Lost::Unsent)?;
    let (agent, host) = (HSTRING::from(AGENT), HSTRING::from(host));
    let (path, verb) = (HSTRING::from(path), HSTRING::from("POST"));
    let unsent = |_| Lost::Unsent;
    let silent = |_| Lost::Silent;
    // SAFETY: the strings and the places that are written to live through the calls, which are told their lengths. Each handle
    // is checked before it is used, and closed after those made from it: they are dropped in the opposite order. It is not
    // asynchronous, so nothing of the body is read once the call that sends it is over.
    unsafe {
        let none = PCWSTR::null();
        let access = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
        let session = Handle::new(WinHttpOpen(&agent, access, none, none, 0))?;
        WinHttpSetTimeouts(session.0, CONNECT, CONNECT, SEND, ANSWER).map_err(unsent)?;
        // Windows has a limit of its own for the first bytes of an answer, which is shorter.
        let first = WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT;
        WinHttpSetOption(Some(session.0), first, Some(&ANSWER.to_ne_bytes())).map_err(unsent)?;
        let connection = Handle::new(WinHttpConnect(session.0, &host, port, 0))?;
        let flags = if secure {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let request = WinHttpOpenRequest(connection.0, &verb, &path, none, none, null(), flags);
        let request = Handle::new(request)?;
        let not = WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS;
        let feature = WINHTTP_OPTION_DISABLE_FEATURE;
        WinHttpSetOption(Some(request.0), feature, Some(&not.to_ne_bytes())).map_err(unsent)?;
        if !lines.is_empty() {
            WinHttpAddRequestHeaders(request.0, &lines, WINHTTP_ADDREQ_FLAG_ADD).map_err(unsent)?;
        }
        WinHttpSendRequest(request.0, None, None, 0, length, 0).map_err(unsent)?;
        for piece in body.chunks(128 << 10) {
            let mut went = 0;
            let from = Some(piece.as_ptr().cast());
            WinHttpWriteData(request.0, from, piece.len() as u32, &mut went).map_err(silent)?;
        }
        WinHttpReceiveResponse(request.0, null_mut()).map_err(silent)?;
        let (mut status, mut size) = (0u32, size_of::<u32>() as u32);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        let to = Some((&raw mut status).cast());
        WinHttpQueryHeaders(request.0, what, none, to, &mut size, null_mut()).map_err(silent)?;
        let headers = said(&request);
        let (mut body, mut part) = (Vec::new(), vec![0u8; 256 << 10]);
        loop {
            let (to, mut came) = (part.as_mut_ptr().cast(), 0);
            WinHttpReadData(request.0, to, part.len() as u32, &mut came).map_err(silent)?;
            if came == 0 {
                return Ok(Answer {
                    status: status as u16,
                    headers,
                    body,
                });
            }
            body.extend_from_slice(&part[..came as usize]);
            if body.len() > MOST {
                return Err(Lost::TooLarge);
            }
        }
    }
}

/// The headers of the answer, or none where they cannot be read: they only say how long to wait and what time it is.
fn said(request: &Handle) -> Vec<Header> {
    let what = WINHTTP_QUERY_RAW_HEADERS_CRLF;
    let mut size = 0;
    // SAFETY: the first call writes only how many bytes there are, the second no more than that.
    let text = unsafe {
        let none = PCWSTR::null();
        let _ = WinHttpQueryHeaders(request.0, what, none, None, &mut size, null_mut());
        let mut text = vec![0u16; size as usize / 2 + 1];
        size = (text.len() * 2) as u32;
        let to = Some(text.as_mut_ptr().cast());
        match WinHttpQueryHeaders(request.0, what, none, to, &mut size, null_mut()) {
            Ok(()) => String::from_utf16_lossy(&text[..size as usize / 2]),
            Err(_) => String::new(),
        }
    };
    let each = text.lines().filter_map(|line| {
        let (name, value) = line.split_once(':')?;
        Some(Header {
            name: name.trim().into(),
            value: value.trim().into(),
        })
    });
    each.collect()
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
    let (host, path) = secure.or(local)?.split_once('/')?;
    let (host, port) = match host.split_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (host, 443),
    };
    Some(Address {
        secure: secure.is_some(),
        host,
        port,
        path: format!("/{path}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn header(name: &str, value: &str) -> Header {
        Header {
            name: name.into(),
            value: value.into(),
        }
    }

    #[test]
    fn a_request_goes_whole_and_its_answer_comes_with_its_headers() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = server.local_addr().unwrap();
        let body: Vec<u8> = (0..300_000u32).map(|n| b'a' + (n % 26) as u8).collect();
        let length = body.len();
        let serve = std::thread::spawn(move || {
            let (mut to, _) = server.accept().unwrap();
            let (mut all, mut part) = (Vec::new(), [0; 65536]);
            let end = loop {
                let came = to.read(&mut part).unwrap();
                all.extend_from_slice(&part[..came]);
                let end = all.windows(4).position(|w| w == b"\r\n\r\n");
                if let Some(end) = end.filter(|e| all.len() >= e + 4 + length) {
                    break end;
                }
            };
            let answer =
                "HTTP/1.1 429 No\r\nDate: Tue, 22 Dec 2026 00:00:10 GMT\r\nretry-after: 7\r\n\
                          Content-Length: 5\r\nConnection: close\r\n\r\nwhole";
            to.write_all(answer.as_bytes()).unwrap();
            (
                String::from_utf8(all[..end].to_vec()).unwrap(),
                all[end + 4..].to_vec(),
            )
        });
        let sent = [
            header("Authorization", "Bearer x"),
            header("Content-Type", "application/json"),
        ];
        let Ok(answer) = post(&format!("http://{at}/v1/images?a=b"), &sent, &body) else {
            panic!("no answer")
        };
        let (head, came) = serve.join().unwrap();
        assert!(
            head.starts_with("POST /v1/images?a=b HTTP/1.1\r\n"),
            "{head}"
        );
        assert!(head.contains("Authorization: Bearer x"));
        assert!(came == body);
        assert_eq!((answer.status, &answer.body[..]), (429, &b"whole"[..]));
        assert_eq!(
            crate::api::header(&answer.headers, "Retry-After"),
            Some("7")
        );
        assert_eq!(
            crate::chatgpt::sent_at(&answer.headers),
            Some(1_797_897_610)
        );
    }

    #[test]
    fn a_key_goes_only_to_a_whole_address_and_on_one_line() {
        for no in [
            "",
            "http://api.openai.com/",
            "https://nothing",
            "https://a:port/",
        ] {
            assert!(address(no).is_none(), "{no}");
        }
        let two = [header("Authorization", "a\r\nb: c")];
        let lost = post("https://127.0.0.1/", &two, b"").err();
        assert_eq!(lost, Some(Lost::Unsent));
        // Nobody listens there.
        let free = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        assert_eq!(
            post(&format!("http://{free}/"), &[], b"x").err(),
            Some(Lost::Unsent)
        );
    }
}
