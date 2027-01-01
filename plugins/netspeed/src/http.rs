//! HTTP by Windows' own WinHTTP: it has the person's proxy and certificates, and brings no crate along. A request is done
//! on the thread that asks. Nothing ends one from outside (Windows forbids that for these), but none waits longer than
//! [`LONGEST`] for the other side.

use std::ffi::c_void;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::ptr::{null, null_mut};
use std::sync::Arc;

use windows::core::{Error, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, SOCKADDR_IN, SOCKADDR_IN6};
use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::measure::Fail;
use crate::server::Server;

/// Milliseconds for finding the server, and for a connection to it.
const REACH: i32 = 5_000;
/// Milliseconds for the next bytes to go or to come.
const LONGEST: i32 = 10_000;
const AGENT: &str = concat!("FinalTools-netspeed/", env!("CARGO_PKG_VERSION"));

/// Closed when it is dropped.
struct Handle(*mut c_void);

// SAFETY: WinHTTP's handles may be used from any thread. A request's is only ever used by the thread that made it.
unsafe impl Send for Handle {}
// SAFETY: as above; of the two that threads share, session and connection, each call only reads.
unsafe impl Sync for Handle {}

impl Handle {
    fn new(handle: *mut c_void) -> Result<Handle, Fail> {
        if handle.is_null() {
            return Err(Fail::Unreachable);
        }
        Ok(Handle(handle))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: it is valid, and nothing uses it any more.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn unreachable(_: Error) -> Fail {
    Fail::Unreachable
}

/// The way to one server. Its connections stay open from one request to the next.
#[derive(Clone)]
pub struct Site {
    // Before the session it belongs to.
    connection: Arc<Handle>,
    _session: Arc<Handle>,
    secure: bool,
}

impl Site {
    /// Nothing is sent yet.
    pub fn new(server: &Server) -> Result<Site, Fail> {
        let (agent, host) = (HSTRING::from(AGENT), HSTRING::from(&server.host));
        // SAFETY: the strings live through the calls, and each handle is checked before it is used.
        unsafe {
            let access = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
            let session = WinHttpOpen(&agent, access, PCWSTR::null(), PCWSTR::null(), 0);
            let session = Handle::new(session)?;
            WinHttpSetTimeouts(session.0, REACH, REACH, LONGEST, LONGEST).map_err(unreachable)?;
            // An answer from somewhere else, such as a hotel's sign-in page, is not the server's.
            let never = WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes();
            WinHttpSetOption(
                Some(session.0),
                WINHTTP_OPTION_REDIRECT_POLICY,
                Some(&never),
            )
            .map_err(unreachable)?;
            let connection = Handle::new(WinHttpConnect(session.0, &host, server.port, 0))?;
            Ok(Site {
                connection: Arc::new(connection),
                _session: Arc::new(session),
                secure: server.secure,
            })
        }
    }

    fn request(&self, verb: &str, path: &str) -> Result<Handle, Fail> {
        let (verb, path) = (HSTRING::from(verb), HSTRING::from(path));
        let flags = if self.secure {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        // SAFETY: the strings live through the call, and the connection as long as `self`.
        Handle::new(unsafe {
            WinHttpOpenRequest(
                self.connection.0,
                &verb,
                &path,
                PCWSTR::null(),
                PCWSTR::null(),
                null(),
                flags,
            )
        })
    }

    /// The answer, once its headers are there.
    pub fn get(&self, path: &str) -> Result<Answer, Fail> {
        let request = self.request("GET", path)?;
        // SAFETY: the request is valid and has no body.
        unsafe { WinHttpSendRequest(request.0, None, None, 0, 0, 0) }.map_err(unreachable)?;
        Answer::to(request)
    }

    /// Sends `size` bytes, `chunk` again and again. `sent` hears of each part that went, and says whether to go on: `None`
    /// when it did not.
    pub fn post(
        &self,
        path: &str,
        size: u32,
        chunk: &[u8],
        mut sent: impl FnMut(u32) -> bool,
    ) -> Result<Option<Answer>, Fail> {
        let request = self.request("POST", path)?;
        let kind: Vec<u16> = "Content-Type: application/octet-stream"
            .encode_utf16()
            .collect();
        // SAFETY: the request is valid, the header lives through the call, and `size` bytes follow.
        unsafe { WinHttpSendRequest(request.0, Some(&kind), None, 0, size, 0) }
            .map_err(unreachable)?;
        let mut left = size;
        while left > 0 {
            let part = left.min(chunk.len() as u32);
            let mut went = 0;
            // SAFETY: `part` is no longer than `chunk`, which lives through the call.
            unsafe { WinHttpWriteData(request.0, Some(chunk.as_ptr().cast()), part, &mut went) }
                .map_err(unreachable)?;
            if went == 0 {
                return Err(Fail::Unreachable);
            }
            left -= went.min(left);
            if !sent(went) {
                return Ok(None);
            }
        }
        Answer::to(request).map(Some)
    }
}

/// A server's answer with the status 200. Another one is a [`Fail`].
pub struct Answer {
    request: Handle,
}

impl Answer {
    fn to(request: Handle) -> Result<Answer, Fail> {
        let (mut status, mut size) = (0u32, size_of::<u32>() as u32);
        // SAFETY: the request was sent whole; the number is written to a `u32`, whose size is given.
        unsafe {
            WinHttpReceiveResponse(request.0, null_mut()).map_err(unreachable)?;
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&raw mut status).cast()),
                &mut size,
                null_mut(),
            )
            .map_err(unreachable)?;
        }
        let answer = Answer { request };
        match status {
            200 => Ok(answer),
            429 => {
                let wait = answer.headers("Retry-After");
                let seconds = wait.first().and_then(|s| s.trim().parse().ok());
                Err(Fail::Later(seconds.unwrap_or(0)))
            }
            _ => Err(Fail::Refused(status)),
        }
    }

    /// The next bytes, as many as there are and `into` holds; none at the end.
    pub fn read(&mut self, into: &mut [u8]) -> Result<usize, Fail> {
        let mut came = 0;
        let room = u32::try_from(into.len()).unwrap_or(u32::MAX);
        // SAFETY: at most `room` bytes are written to `into`.
        unsafe { WinHttpReadData(self.request.0, into.as_mut_ptr().cast(), room, &mut came) }
            .map_err(unreachable)?;
        Ok(came as usize)
    }

    /// What this computer is connected to for it: the server, or the proxy that Windows found for it.
    pub fn from(&self) -> Option<SocketAddr> {
        let mut info = WINHTTP_CONNECTION_INFO::default();
        let mut size = size_of_val(&info) as u32;
        info.cbSize = size;
        let to = (&raw mut info).cast();
        // SAFETY: the answer is there, and at most `size` bytes are written to the struct.
        unsafe {
            WinHttpQueryOption(
                self.request.0,
                WINHTTP_OPTION_CONNECTION_INFO,
                Some(to),
                &mut size,
            )
        }
        .ok()?;
        let at = &raw const info.RemoteAddress;
        // SAFETY: a `SOCKADDR_STORAGE` is large enough for either, and its family says which one it holds.
        let (ip, port) = unsafe {
            match info.RemoteAddress.ss_family {
                AF_INET => {
                    let at = *at.cast::<SOCKADDR_IN>();
                    let ip = u32::from_be(at.sin_addr.S_un.S_addr);
                    (IpAddr::V4(ip.into()), at.sin_port)
                }
                AF_INET6 => {
                    let at = *at.cast::<SOCKADDR_IN6>();
                    let ip = Ipv6Addr::from(at.sin6_addr.u.Byte);
                    // One of the old kind may be written as one of the new.
                    (ip.to_canonical(), at.sin6_port)
                }
                _ => return None,
            }
        };
        Some(SocketAddr::new(ip, u16::from_be(port)))
    }

    /// The values of each header with this name. One of more than a kilobyte ends them.
    pub fn headers(&self, name: &str) -> Vec<String> {
        let name = HSTRING::from(name);
        let (mut found, mut next) = (Vec::new(), 0u32);
        loop {
            let mut value = [0u16; 512];
            let mut size = size_of_val(&value) as u32;
            // SAFETY: at most `size` bytes are written to `value`; `next` counts the headers of the name.
            let read = unsafe {
                WinHttpQueryHeaders(
                    self.request.0,
                    WINHTTP_QUERY_CUSTOM,
                    &name,
                    Some(value.as_mut_ptr().cast()),
                    &mut size,
                    &mut next,
                )
            };
            if read.is_err() {
                return found;
            }
            found.push(String::from_utf16_lossy(&value[..size as usize / 2]));
        }
    }
}

/// The person's clock: `12-24 17:30`.
pub fn now() -> String {
    // SAFETY: it only returns the time.
    let now = unsafe { GetLocalTime() };
    format!(
        "{:02}-{:02} {:02}:{:02}",
        now.wMonth, now.wDay, now.wHour, now.wMinute
    )
}
