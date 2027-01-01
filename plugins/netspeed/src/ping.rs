//! One question to a device on the way, by Windows' own ICMP calls: they need no rights that a person does not have.

use std::ffi::c_void;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Instant;

use windows::Win32::Foundation::{HANDLE, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, IN6_ADDR, SOCKADDR, SOCKADDR_IN, SOCKADDR_IN6, SOCKADDR_INET,
};

use crate::route::{Answer, Link};

/// How long an answer may take, in milliseconds.
const WAIT: u32 = 1000;
/// What is sent along, as Windows' own `ping` does.
const DATA: [u8; 32] = [b'f'; 32];
/// Room for an answer with what was sent along, or with an error of its own, in eights of bytes.
const ROOM: usize = 64;

/// Asks the device that is `steps` away on the way to `to`, or `to` itself when that is nearer.
pub fn ask(to: IpAddr, steps: u8) -> Answer {
    let options = IP_OPTION_INFORMATION {
        Ttl: steps,
        ..Default::default()
    };
    let mut room = [0_u64; ROOM];
    let size = size_of_val(&room) as u32;
    let into = room.as_mut_ptr().cast::<c_void>();
    let data = DATA.as_ptr().cast::<c_void>();
    let long = DATA.len() as u16;
    // SAFETY: all of it on this thread. The handle is closed once. The calls wait for the answer, so what they are told
    // of, which lives to the end of this function, is not touched after them. The room is as long as said, and aligned
    // for either answer, which is only read when the call says that there is one.
    let (from, status, ms) = unsafe {
        let handle = if to.is_ipv4() {
            IcmpCreateFile()
        } else {
            Icmp6CreateFile()
        };
        let Ok(handle) = handle else {
            return Answer::None;
        };
        let handle = Opened(handle);
        let began = Instant::now();
        let options = Some(&raw const options);
        let answers = match to {
            IpAddr::V4(to) => {
                let to = u32::from_ne_bytes(to.octets());
                IcmpSendEcho2(
                    handle.0, None, None, None, to, data, long, options, into, size, WAIT,
                )
            }
            IpAddr::V6(to) => {
                let (from, to) = (end(Ipv6Addr::UNSPECIFIED), end(to));
                Icmp6SendEcho2(
                    handle.0, None, None, None, &from, &to, data, long, options, into, size, WAIT,
                )
            }
        };
        // By this clock: Windows' has whole milliseconds only.
        let ms = began.elapsed().as_secs_f64() * 1000.0;
        if answers == 0 {
            return Answer::None;
        }
        if to.is_ipv4() {
            let reply = into.cast::<ICMP_ECHO_REPLY>().read();
            let from = Ipv4Addr::from(reply.Address.to_ne_bytes());
            (IpAddr::V4(from), reply.Status, ms)
        } else {
            let reply = into.cast::<ICMPV6_ECHO_REPLY_LH>().read();
            // As it came, the high byte first.
            let from = { reply.Address.sin6_addr }.map(u16::from_be);
            (IpAddr::V6(Ipv6Addr::from(from)), reply.Status, ms)
        }
    };
    match status {
        IP_SUCCESS => Answer::Arrived(from, ms),
        IP_TTL_EXPIRED_TRANSIT => Answer::Passed(from, ms),
        // That it cannot be reached, mostly: nobody on the way has answered with that.
        _ => Answer::None,
    }
}

struct Opened(HANDLE);

impl Drop for Opened {
    fn drop(&mut self) {
        // SAFETY: it was opened for this, and is closed once.
        let _ = unsafe { IcmpCloseHandle(self.0) };
    }
}

fn end(at: Ipv6Addr) -> SOCKADDR_IN6 {
    let mut to = IN6_ADDR::default();
    to.u.Byte = at.octets();
    SOCKADDR_IN6 {
        sin6_family: AF_INET6,
        sin6_addr: to,
        ..Default::default()
    }
}

/// How this computer begins the way to `to`.
pub fn link(to: IpAddr) -> Link {
    let mut at = SOCKADDR_INET::default();
    match to {
        IpAddr::V4(to) => {
            let mut v4 = SOCKADDR_IN {
                sin_family: AF_INET,
                ..Default::default()
            };
            v4.sin_addr.S_un.S_addr = u32::from_ne_bytes(to.octets());
            at.Ipv4 = v4;
        }
        IpAddr::V6(to) => at.Ipv6 = end(to),
    }
    let mut row = MIB_IF_ROW2::default();
    // SAFETY: the address and the row live through the calls; the address is one of its family.
    let known = unsafe {
        GetBestInterfaceEx((&raw const at).cast::<SOCKADDR>(), &mut row.InterfaceIndex) == 0
            && GetIfEntry2(&mut row) == NO_ERROR
    };
    match row.Type {
        _ if !known => Link::Other,
        IF_TYPE_IEEE80211 => Link::Air,
        IF_TYPE_ETHERNET_CSMACD => Link::Wire,
        IF_TYPE_PROP_VIRTUAL | IF_TYPE_TUNNEL => Link::Vpn,
        _ => Link::Other,
    }
}
