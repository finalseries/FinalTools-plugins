//! Windows' own record of what is received and sent, heard while it is written. Nothing of it goes to the disk. To begin one
//! takes an administrator, or the system.

use std::mem::{offset_of, size_of};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use windows::core::{GUID, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Diagnostics::Etw::*;

use super::here::Here;
use super::{Event, Tally, ASKED};
use crate::metrics::sys::lack;
use crate::source::Lack;

/// Microsoft-Windows-Kernel-Network.
const PROVIDER: GUID = GUID::from_u128(0x7dd42a49_5329_4832_8dfd_43d979153a88);
const FOUR_AND_SIX: u64 = 0x10 | 0x20;
/// Of these Windows takes two for each processor at least.
const BUFFER_KB: u32 = 64;
const BUFFERS: u32 = 128;
/// In seconds: what came is heard so late at most.
const FLUSHED: u32 = 1;
/// What is written in front of a handle that could not be had.
const NONE: u64 = u64::MAX;

/// With room for its name behind it, which Windows writes there.
#[repr(C)]
struct Properties {
    of: EVENT_TRACE_PROPERTIES,
    name: [u16; 128],
}

impl Properties {
    fn new() -> Box<Properties> {
        let mut all = Box::new(Properties {
            of: EVENT_TRACE_PROPERTIES::default(),
            name: [0; 128],
        });
        all.of.Wnode.BufferSize = size_of::<Properties>() as u32;
        all.of.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        // By the counter that is as exact as any.
        all.of.Wnode.ClientContext = 1;
        all.of.BufferSize = BUFFER_KB;
        all.of.MaximumBuffers = BUFFERS;
        all.of.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        all.of.FlushTimer = FLUSHED;
        all.of.LoggerNameOffset = offset_of!(Properties, name) as u32;
        all
    }

    /// Of whichever is there by that name.
    fn control(name: &HSTRING, what: EVENT_TRACE_CONTROL) -> Result<Box<Properties>, WIN32_ERROR> {
        Properties::ask(CONTROLTRACE_HANDLE::default(), Some(name), what)
    }

    /// By its handle, or its name if there is one.
    fn ask(
        handle: CONTROLTRACE_HANDLE,
        name: Option<&HSTRING>,
        what: EVENT_TRACE_CONTROL,
    ) -> Result<Box<Properties>, WIN32_ERROR> {
        let mut all = Properties::new();
        let name = name.map_or(PCWSTR::null(), |name| PCWSTR(name.as_ptr()));
        // SAFETY: the name and the properties outlive the call, and the latter are as long as they say.
        let status = unsafe {
            let of = (&raw mut *all).cast();
            ControlTraceW(handle, name, of, what)
        };
        match status {
            ERROR_SUCCESS => Ok(all),
            _ => Err(status),
        }
    }
}

/// One that was left behind by a process that was ended by force.
pub fn end_left(name: &str) {
    let _ = Properties::control(&HSTRING::from(name), EVENT_TRACE_CONTROL_STOP);
}

#[cfg(test)]
pub fn is_there(name: &str) -> bool {
    Properties::control(&HSTRING::from(name), EVENT_TRACE_CONTROL_QUERY).is_ok()
}

/// What came, and which addresses are this computer's.
#[derive(Default)]
struct Hearing {
    tally: Tally,
    here: Here,
}

/// Ends when it is let go of.
pub struct Trace {
    handle: CONTROLTRACE_HANDLE,
    /// Which one it is. A later one may have its name, and its handle, too.
    guid: GUID,
    /// Given to Windows for as long as the thread is there, which has a share of it.
    heard: Arc<Mutex<Hearing>>,
    thread: Option<JoinHandle<()>>,
}

impl Trace {
    /// One of a name there is once on the computer. Left by a process that was ended, it is ended first.
    pub fn begin(name: &str) -> Result<Trace, Lack> {
        let name = HSTRING::from(name);
        let guid = GUID::new().map_err(|e| lack(e.code()))?;
        let start = || {
            let mut handle = CONTROLTRACE_HANDLE::default();
            let mut all = Properties::new();
            all.of.Wnode.Guid = guid;
            // SAFETY: the name, the properties and the place for the handle outlive the call.
            let status = unsafe { StartTraceW(&mut handle, &name, (&raw mut *all).cast()) };
            (status, handle)
        };
        let (mut status, mut handle) = start();
        if status == ERROR_ALREADY_EXISTS {
            let _ = Properties::control(&name, EVENT_TRACE_CONTROL_STOP);
            (status, handle) = start();
        }
        if status != ERROR_SUCCESS {
            return Err(lack(status.to_hresult()));
        }
        // From here on it is ended whatever happens.
        let mut trace = Trace {
            handle,
            guid,
            heard: Arc::default(),
            thread: None,
        };
        trace.look_around();
        enable(handle)?;
        trace.thread = Some(listen(&name, trace.heard.clone())?);
        Ok(trace)
    }

    /// What came since the last time.
    pub fn take(&self) -> Tally {
        self.look_around();
        std::mem::take(&mut self.hearing().tally)
    }

    fn hearing(&self) -> MutexGuard<'_, Hearing> {
        self.heard.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The addresses come and go. Those that were known stay so when Windows does not say.
    fn look_around(&self) {
        if let Some(here) = Here::read() {
            self.hearing().here = here;
        }
    }

    /// How it is, unless it has ended.
    fn is(&self) -> Option<Box<Properties>> {
        let all = Properties::ask(self.handle, None, EVENT_TRACE_CONTROL_QUERY).ok()?;
        (all.of.Wnode.Guid == self.guid).then_some(all)
    }

    /// How many of Windows' events had no room since it began. With any, the sums are too low.
    pub fn lost(&self) -> Option<u64> {
        let all = self.is()?;
        Some(u64::from(all.of.EventsLost) + u64::from(all.of.RealTimeBuffersLost))
    }

    /// Whether it is still heard: anybody with the rights may end it.
    pub fn goes_on(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }
}

impl Drop for Trace {
    fn drop(&mut self) {
        // Never another one that has its name by now. The thread ends by itself when there is no more to hear.
        if self.is().is_some() {
            let _ = Properties::ask(self.handle, None, EVENT_TRACE_CONTROL_STOP);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Only what is asked for is written at all: of the rest there is as much again.
fn enable(handle: CONTROLTRACE_HANDLE) -> Result<(), Lack> {
    #[repr(C)]
    struct Only {
        is_in: u8,
        reserved: u8,
        count: u16,
        ids: [u16; ASKED.len()],
    }
    const { assert!(offset_of!(Only, ids) == offset_of!(EVENT_FILTER_EVENT_ID, Events)) };
    let only = Only {
        is_in: 1,
        reserved: 0,
        count: ASKED.len() as u16,
        ids: ASKED,
    };
    let mut filter = EVENT_FILTER_DESCRIPTOR {
        Ptr: (&raw const only) as u64,
        Size: size_of::<Only>() as u32,
        Type: EVENT_FILTER_TYPE_EVENT_ID,
    };
    let with = ENABLE_TRACE_PARAMETERS {
        Version: ENABLE_TRACE_PARAMETERS_VERSION_2,
        EnableFilterDesc: &mut filter,
        FilterDescCount: 1,
        ..Default::default()
    };
    // SAFETY: the handle is of the trace that was begun, and all else outlives the call.
    let status = unsafe {
        EnableTraceEx2(
            handle,
            &PROVIDER,
            EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
            TRACE_LEVEL_INFORMATION as u8,
            FOUR_AND_SIX,
            0,
            0,
            Some(&with),
        )
    };
    match status {
        ERROR_SUCCESS => Ok(()),
        _ => Err(lack(status.to_hresult())),
    }
}

/// # Safety
/// Windows calls it with an event, whose context is the one that `listen` gave.
unsafe extern "system" fn hear(event: *mut EVENT_RECORD) {
    // SAFETY: as above; the data is as long as the event says, and the tally is there until `ProcessTrace` has returned.
    let (id, of, heard) = unsafe {
        let Some(event) = event.as_ref() else { return };
        // The first of all is about the trace itself.
        if event.EventHeader.ProviderId != PROVIDER || event.UserData.is_null() {
            return;
        }
        let of = std::slice::from_raw_parts(
            event.UserData.cast::<u8>(),
            usize::from(event.UserDataLength),
        );
        let Some(heard) = event.UserContext.cast::<Mutex<Hearing>>().as_ref() else {
            return;
        };
        (event.EventHeader.EventDescriptor.Id, of, heard)
    };
    if let Some(event) = Event::read(id, of) {
        let mut heard = heard.lock().unwrap_or_else(PoisonError::into_inner);
        let Hearing { tally, here } = &mut *heard;
        tally.add(event, here);
    }
}

fn listen(name: &HSTRING, heard: Arc<Mutex<Hearing>>) -> Result<JoinHandle<()>, Lack> {
    let mut of = EVENT_TRACE_LOGFILEW {
        LoggerName: PWSTR(name.as_ptr().cast_mut()),
        Context: Arc::as_ptr(&heard).cast_mut().cast(),
        ..Default::default()
    };
    of.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
    of.Anonymous2.EventRecordCallback = Some(hear);
    // SAFETY: the name is only read, and it and all else outlive the call.
    let handle = unsafe { OpenTraceW(&mut of) };
    if handle.Value == NONE {
        return Err(lack(windows::core::Error::from_thread().code()));
    }
    let thread = std::thread::Builder::new()
        .name("flows".into())
        .spawn(move || {
            // SAFETY: the handle is open and only used here; `heard` is kept until no more is heard.
            unsafe {
                let _ = ProcessTrace(&[handle], None, None);
                let _ = CloseTrace(handle);
            }
            drop(heard);
        });
    thread.map_err(|_| {
        // SAFETY: nobody else has the handle.
        unsafe {
            let _ = CloseTrace(handle);
        }
        Lack::Unknown
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flows::Sums;
    use crate::links::{tests as links, End, Key};
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpListener, TcpStream, UdpSocket};
    use std::time::{Duration, Instant};

    fn end(of: SocketAddr) -> End {
        End {
            address: of.ip(),
            zone: 0,
            port: of.port(),
        }
    }

    fn key(is_udp: bool, local: SocketAddr, remote: Option<SocketAddr>) -> Key {
        links::key(is_udp, std::process::id(), end(local), remote.map(end))
    }

    /// Sends so much from one to the other, and gives the row of each.
    fn tcp(at: &str, long: usize) -> (Key, Key) {
        let listener = TcpListener::bind(at).unwrap();
        let mut from = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut to, _) = listener.accept().unwrap();
        let keys = [&from, &to].map(|s| {
            let (local, remote) = (s.local_addr().unwrap(), s.peer_addr().unwrap());
            key(false, local, Some(remote))
        });
        let reads = std::thread::spawn(move || {
            let mut all = vec![0; long];
            to.read_exact(&mut all).unwrap();
        });
        from.write_all(&vec![7; long]).unwrap();
        reads.join().unwrap();
        keys.into()
    }

    fn udp(at: &str, long: usize, times: usize) -> (Key, Key) {
        let (from, to) = (UdpSocket::bind(at).unwrap(), UdpSocket::bind(at).unwrap());
        let (here, there) = (from.local_addr().unwrap(), to.local_addr().unwrap());
        for _ in 0..times {
            from.send_to(&vec![7; long], there).unwrap();
            to.recv_from(&mut [0; 2048]).unwrap();
        }
        (key(true, here, None), key(true, there, None))
    }

    /// It needs an administrator, as the runners of GitHub are. For anybody else it is refused, which is looked at instead.
    #[test]
    fn what_is_sent_is_counted_to_the_byte() {
        let name = format!("FinalTools flows test {}", std::process::id());
        let trace = Trace::begin(&name);
        if !crate::system::is_elevated() {
            assert_eq!(trace.err(), Some(Lack::Administrator));
            // There it is never to pass without having counted anything.
            assert!(std::env::var_os("CI").is_none(), "no administrator");
            return;
        }
        let trace = trace.unwrap();
        let (a, b) = (tcp("127.0.0.1:0", 3_000_000), tcp("127.0.0.1:0", 70_000));
        let (c, d) = (tcp("[::1]:0", 500_000), udp("127.0.0.1:0", 900, 50));
        let e = udp("[::1]:0", 700, 20);
        let sent = [
            (&a, 3_000_000),
            (&b, 70_000),
            (&c, 500_000),
            (&d, 45_000),
            (&e, 14_000),
        ];
        // It is late by as much as the buffers wait.
        let (mut all, began) = (Tally::default(), Instant::now());
        let is_all = |all: &Tally| {
            sent.iter().all(|((from, to), long)| {
                let rows = all.by_row();
                rows.of(from).all.sent >= *long && rows.of(to).all.received >= *long
            })
        };
        while !is_all(&all) && began.elapsed() < Duration::from_secs(15) {
            std::thread::sleep(Duration::from_millis(200));
            all.join(&trace.take());
        }
        for ((from, to), long) in sent {
            let (received, nothing) = (0, 0);
            let first = Sums {
                received,
                sent: long,
            };
            let second = Sums {
                received: long,
                sent: nothing,
            };
            assert_eq!(
                (all.by_row().of(from).all, all.by_row().of(to).all),
                (first, second),
                "{from:?}"
            );
        }
        assert_eq!(trace.lost(), Some(0));
        assert!(trace.goes_on());

        // One that was left behind is taken over, and nothing stays when it is let go of.
        let next = Trace::begin(&name).unwrap();
        assert!(next.goes_on());
        assert_eq!(trace.lost(), None, "it is another one's");
        // The older one leaves the newer one alone, though it has its name.
        drop(trace);
        assert_eq!(next.lost(), Some(0));
        assert!(is_there(&name) && next.goes_on());
        drop(next);
        assert!(!is_there(&name));
    }
}
