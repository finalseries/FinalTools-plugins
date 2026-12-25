//! What the window fetches, by Windows' own WinHTTP: it has the person's proxy and certificates. The panel does without,
//! since FinalTools fetches for it.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};

use windows::Win32::Networking::WinHttp::*;
use windows_core::{w, HSTRING, PCWSTR};

/// Milliseconds for finding the server, for a connection to it, and for the next bytes to go or to come.
const WAIT: i32 = 8_000;
/// Many times as long as the longest answer.
const MOST: usize = 16 << 20;
const AGENT: &str = concat!("FinalTools-currency/", env!("CARGO_PKG_VERSION"));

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

/// What is at an `https` address, on the thread that asks. None for any answer but a whole one with the status 200.
pub fn get(url: &str) -> Option<Vec<u8>> {
    let (host, path) = url.strip_prefix("https://")?.split_once('/')?;
    let (agent, host) = (HSTRING::from(AGENT), HSTRING::from(host));
    let path = HSTRING::from(format!("/{path}"));
    // SAFETY: the strings and the places that are written to live through the calls, which are told their lengths. Each
    // handle is checked before it is used, and closed after those made from it.
    unsafe {
        let access = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
        let none = PCWSTR::null();
        let session = Handle::new(WinHttpOpen(&agent, access, none, none, 0))?;
        WinHttpSetTimeouts(session.0, WAIT, WAIT, WAIT, WAIT).ok()?;
        // Smaller answers where the server has them. Without it they come as they are.
        let packed = WINHTTP_DECOMPRESSION_FLAG_GZIP.to_ne_bytes();
        let _ = WinHttpSetOption(Some(session.0), WINHTTP_OPTION_DECOMPRESSION, Some(&packed));
        let port = INTERNET_DEFAULT_HTTPS_PORT;
        let connection = Handle::new(WinHttpConnect(session.0, &host, port, 0))?;
        let secure = WINHTTP_FLAG_SECURE;
        let request =
            WinHttpOpenRequest(connection.0, w!("GET"), &path, none, none, null(), secure);
        let request = Handle::new(request)?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(request.0, null_mut()).ok()?;
        let (mut status, mut size) = (0u32, size_of::<u32>() as u32);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        let to = Some((&raw mut status).cast());
        WinHttpQueryHeaders(request.0, what, none, to, &mut size, null_mut()).ok()?;
        if status != 200 {
            return None;
        }
        let mut body = Vec::new();
        let mut part = vec![0u8; 64 << 10];
        loop {
            let mut came = 0;
            let room = part.len() as u32;
            WinHttpReadData(request.0, part.as_mut_ptr().cast(), room, &mut came).ok()?;
            if came == 0 {
                return Some(body);
            }
            body.extend_from_slice(&part[..came as usize]);
            if body.len() > MOST {
                return None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::{Ask, Book};
    use crate::history::Span;
    use crate::market::Market;
    use crate::rates::Source;

    #[test]
    fn only_a_whole_https_address_is_asked() {
        for no in ["", "http://127.0.0.1/", "https://nothing", "file:///C:/"] {
            assert_eq!(get(no), None);
        }
    }

    #[test]
    #[ignore = "asks the sources, over the network"]
    fn every_source_answers() {
        let now = std::time::SystemTime::UNIX_EPOCH.elapsed().unwrap();
        let now = now.as_secs() as i64;
        let mut book = Book::default();
        let rates = Source::ALL.map(Ask::Rates);
        let prices = Market::ALL.map(Ask::Prices);
        let past = Span::ALL.map(Ask::Past);
        for ask in rates.into_iter().chain(prices).chain(past) {
            let body = get(&ask.url(now));
            println!("{ask:?} {:?}", body.as_ref().map(Vec::len));
            assert!(book.answered(ask, body.as_deref(), now).new, "{ask:?}");
        }
    }
}
