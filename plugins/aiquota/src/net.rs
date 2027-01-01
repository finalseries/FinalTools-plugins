//! One question over HTTPS, by Windows' own WinHTTP: it has the person's proxy and certificates.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

/// Milliseconds for each: finding the server, a connection to it, sending, and the next bytes of its answer.
const PATIENCE: i32 = 10_000;
/// Bytes of an answer. What is asked for takes a few hundred.
const MOST: usize = 1 << 20;
const AGENT: &str = concat!("FinalTools-aiquota/", env!("CARGO_PKG_VERSION"));

/// Closed when it is dropped.
struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void) -> Option<Handle> {
        (!handle.is_null()).then_some(Handle(handle))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: it is valid, and nothing uses it any more.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// Whether it can go in a header: one with a line break would be two.
pub fn plain(pass: &str) -> bool {
    pass.bytes().all(|b| b.is_ascii_graphic())
}

/// The status and the body of the answer, or None without one. The `headers` say who asks, so an answer that leads elsewhere
/// is not followed, and no cookie is sent or kept but one that is among them.
pub fn get(url: &str, headers: &[(&str, &str)]) -> Option<(u32, Vec<u8>)> {
    let Address {
        secure,
        host,
        port,
        path,
    } = address(url)?;
    let whole = |value: &str| value.bytes().all(|b| b == b' ' || b.is_ascii_graphic());
    if !headers.iter().all(|h| whole(h.1)) {
        return None;
    }
    let lines = headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"));
    let lines = lines.collect::<String>();
    let lines: Vec<u16> = lines.encode_utf16().collect();
    let (agent, host) = (HSTRING::from(AGENT), HSTRING::from(host));
    let (path, verb) = (HSTRING::from(path), HSTRING::from("GET"));
    // SAFETY: the strings and the places that are written to live through the calls, which are told their lengths. Each handle
    // is checked before it is used, and closed after those made from it: they are dropped in the opposite order.
    unsafe {
        let none = PCWSTR::null();
        let access = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
        let session = Handle::new(WinHttpOpen(&agent, access, none, none, 0))?;
        WinHttpSetTimeouts(session.0, PATIENCE, PATIENCE, PATIENCE, PATIENCE).ok()?;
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
        WinHttpSetOption(Some(request.0), feature, Some(&not.to_ne_bytes())).ok()?;
        WinHttpAddRequestHeaders(request.0, &lines, WINHTTP_ADDREQ_FLAG_ADD).ok()?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(request.0, null_mut()).ok()?;
        let (mut status, mut size) = (0u32, size_of::<u32>() as u32);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        let to = Some((&raw mut status).cast());
        WinHttpQueryHeaders(request.0, what, none, to, &mut size, null_mut()).ok()?;
        let (mut all, mut part) = (Vec::new(), vec![0u8; 16 << 10]);
        loop {
            let (to, mut came) = (part.as_mut_ptr().cast(), 0);
            WinHttpReadData(request.0, to, part.len() as u32, &mut came).ok()?;
            if came == 0 {
                return Some((status, all));
            }
            all.extend_from_slice(&part[..came as usize]);
            if all.len() > MOST {
                return None;
            }
        }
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

    #[test]
    fn a_key_goes_only_to_a_whole_address_and_on_one_line() {
        for no in [
            "",
            "http://opencode.ai/",
            "http://127.0.0.1.example.com/",
            "https://nothing",
            "https://a:port/",
        ] {
            assert!(address(no).is_none(), "{no}");
        }
        let a = address("https://opencode.ai/inference/go/v1/usage").unwrap();
        let read = (a.secure, a.host, a.port, a.path.as_str());
        let wanted = (true, "opencode.ai", 443, "/inference/go/v1/usage");
        assert_eq!(read, wanted);
        assert_eq!(get("https://127.0.0.1/", &[("a", "a\r\nb: c")]), None);
    }
}
