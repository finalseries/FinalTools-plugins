//! What is fetched from the internet, which is the words of a song ([`crate::lyrics`]) and what YouTube is asked
//! ([`crate::tube`]), with the programs that takes. By Windows' own WinHTTP: it has the person's proxy and certificates.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

/// Milliseconds for finding the server, for a connection to it, and for the next bytes to go or to come.
const WAIT: i32 = 8_000;
/// The same for the next bytes of an answer that is told bit by bit, in which something comes twice a minute.
const FOLLOWS: i32 = 75_000;
/// Many times as long as the longest answer.
const MOST: usize = 16 << 20;
const AGENT: &str = concat!("FinalTools-roon/", env!("CARGO_PKG_VERSION"));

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

/// What is at an `https` address, on the thread that asks: the answer's status and all of it. None when there is no telling.
pub fn get(url: &str) -> Option<(u32, Vec<u8>)> {
    ask(url, &[], None)
}

/// The same with headers of one's own, and with something to send. Those go to that address and to no other: an answer that
/// leads elsewhere is not followed.
pub fn ask(
    url: &str,
    headers: &[(&'static str, String)],
    body: Option<&[u8]>,
) -> Option<(u32, Vec<u8>)> {
    all(url, headers, body, MOST, &mut |_| ())
}

/// The same as [`get`] for a file, of which there may be `most`. `on` is told how much of it is there, of a hundred, each time
/// that is more.
pub fn fetch(url: &str, most: usize, on: &mut dyn FnMut(u8)) -> Option<(u32, Vec<u8>)> {
    all(url, &[], None, most, on)
}

/// What is at an address whose answer goes on for minutes, each part as it comes, for as long as `on` wants more. The status,
/// once it is over.
pub fn follow(
    url: &str,
    headers: &[(&'static str, String)],
    on: &mut dyn FnMut(&[u8]) -> bool,
) -> Option<u32> {
    go(url, headers, None, true, &mut |_, part| on(part))
}

fn all(
    url: &str,
    headers: &[(&'static str, String)],
    body: Option<&[u8]>,
    most: usize,
    on: &mut dyn FnMut(u8),
) -> Option<(u32, Vec<u8>)> {
    let (mut told, mut all, mut fits) = (0, Vec::new(), true);
    let status = go(url, headers, body, false, &mut |whole, part| {
        all.extend_from_slice(part);
        fits = all.len() <= most;
        let there = (all.len() as u64 * 100).checked_div(whole.into());
        let there = there.map_or(0, |t| t.min(100) as u8);
        if there > told {
            told = there;
            on(there);
        }
        fits
    })?;
    fits.then_some((status, all))
}

/// Asks, and hands over each part of the answer with how long all of it is, if that was said. With `slow` they are whatever is
/// there by then.
fn go(
    url: &str,
    headers: &[(&'static str, String)],
    body: Option<&[u8]>,
    slow: bool,
    on: &mut dyn FnMut(u32, &[u8]) -> bool,
) -> Option<u32> {
    let (host, path) = url.strip_prefix("https://")?.split_once('/')?;
    let (agent, host) = (HSTRING::from(AGENT), HSTRING::from(host));
    let path = HSTRING::from(format!("/{path}"));
    let mut lines = String::new();
    for (name, value) in headers {
        // One with a line break would be two.
        if value.chars().any(char::is_control) {
            return None;
        }
        lines += &format!("{name}: {value}\r\n");
    }
    let lines: Vec<u16> = lines.encode_utf16().collect();
    let length = body.map_or(0, <[u8]>::len) as u32;
    // SAFETY: the strings and the places that are written to live through the calls, which are told their lengths. Each
    // handle is checked before it is used, and closed after those made from it. It is not asynchronous, so nothing of
    // `body` is read once the call that sends it is over.
    unsafe {
        let access = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
        let none = PCWSTR::null();
        let session = Handle::new(WinHttpOpen(&agent, access, none, none, 0))?;
        let comes = if slow { FOLLOWS } else { WAIT };
        WinHttpSetTimeouts(session.0, WAIT, WAIT, WAIT, comes).ok()?;
        // Smaller answers where the server has them. Without it they come as they are, and at once.
        let packed = WINHTTP_DECOMPRESSION_FLAG_GZIP.to_ne_bytes();
        let packs = WINHTTP_OPTION_DECOMPRESSION;
        let _ = !slow && WinHttpSetOption(Some(session.0), packs, Some(&packed)).is_ok();
        let port = INTERNET_DEFAULT_HTTPS_PORT;
        let connection = Handle::new(WinHttpConnect(session.0, &host, port, 0))?;
        let secure = WINHTTP_FLAG_SECURE;
        let verb = if body.is_some() {
            w!("POST")
        } else {
            w!("GET")
        };
        let request = WinHttpOpenRequest(connection.0, verb, &path, none, none, null(), secure);
        let request = Handle::new(request)?;
        if !lines.is_empty() {
            let not = (WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS).to_ne_bytes();
            let feature = WINHTTP_OPTION_DISABLE_FEATURE;
            WinHttpSetOption(Some(request.0), feature, Some(&not)).ok()?;
            WinHttpAddRequestHeaders(request.0, &lines, WINHTTP_ADDREQ_FLAG_ADD).ok()?;
        }
        let sent = body.map(|b| b.as_ptr().cast());
        WinHttpSendRequest(request.0, None, sent, length, length, 0).ok()?;
        WinHttpReceiveResponse(request.0, null_mut()).ok()?;
        let (mut status, mut size) = (0u32, size_of::<u32>() as u32);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        let to = Some((&raw mut status).cast());
        WinHttpQueryHeaders(request.0, what, none, to, &mut size, null_mut()).ok()?;
        // Not every answer says so.
        let mut whole = 0u32;
        let what = WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER;
        let to = Some((&raw mut whole).cast());
        size = size_of::<u32>() as u32;
        let _ = WinHttpQueryHeaders(request.0, what, none, to, &mut size, null_mut());
        let mut part = vec![0u8; 64 << 10];
        loop {
            // As much as there is: a read waits until all it has room for came.
            let mut room = part.len() as u32;
            if slow {
                WinHttpQueryDataAvailable(request.0, &mut room).ok()?;
                room = room.min(part.len() as u32);
            }
            let mut came = 0;
            if room > 0 {
                WinHttpReadData(request.0, part.as_mut_ptr().cast(), room, &mut came).ok()?;
            }
            if came == 0 || !on(whole, &part[..came as usize]) {
                return Some(status);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_https_address_is_asked() {
        for no in ["", "http://127.0.0.1/", "https://nothing", "file:///C:/"] {
            assert_eq!(get(no), None);
        }
        let two = [("X-One", "1\r\nX-Two: 2".to_string())];
        assert_eq!(ask("https://127.0.0.1/", &two, None), None);
    }
}
