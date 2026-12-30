//! The tables Windows keeps of TCP and UDP. Nothing is sent for them, and no address is turned into a name (SM-REQ-819).

use std::mem::offset_of;
use std::net::{Ipv4Addr, Ipv6Addr};

use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR, WIN32_ERROR};
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};

use super::{End, Kind};
use crate::metrics::sys::lack;
use crate::source::Lack;

/// One row, as Windows has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raw {
    pub local: End,
    /// Of UDP there is none, and of what only listens it means nothing.
    pub remote: Option<End>,
    pub state: Option<u32>,
    pub owner: u32,
    /// In 100 ns since 1601. 0 when Windows does not say.
    pub created: i64,
}

/// As it is sent: the first byte of the number is the higher one.
fn port(of: u32) -> u16 {
    u16::from_be(of as u16)
}

fn v4(address: u32, of: u32) -> End {
    // In memory it is in the order in which it is written.
    End {
        address: Ipv4Addr::from(address.to_ne_bytes()).into(),
        zone: 0,
        port: port(of),
    }
}

fn v6(address: [u8; 16], zone: u32, of: u32) -> End {
    End {
        address: Ipv6Addr::from(address).into(),
        // Unlike the port, and unlike what is written of it, this is as any number of this computer.
        zone,
        port: port(of),
    }
}

/// # Safety
/// `T` is the table that `ask` gives, whose rows are `R` and begin `at` so many bytes.
unsafe fn table<R>(
    at: usize,
    ask: impl Fn(*mut core::ffi::c_void, &mut u32) -> u32,
    of: impl Fn(&R) -> Raw,
) -> Result<Vec<Raw>, Lack> {
    // Room for some to begin with; and for more than it was a moment ago each time that is too little.
    let mut buffer = vec![0u64; 4 << 10];
    for _ in 0..8 {
        let mut long = (buffer.len() * 8) as u32;
        let status = WIN32_ERROR(ask(buffer.as_mut_ptr().cast(), &mut long));
        if status == ERROR_INSUFFICIENT_BUFFER {
            buffer = vec![0; (long as usize + (long as usize >> 2)).div_ceil(8) + 512];
            continue;
        }
        if status != NO_ERROR {
            return Err(lack(status.to_hresult()));
        }
        // SAFETY: the number of the rows comes first, and so many follow.
        return Ok(unsafe {
            let count = *buffer.as_ptr().cast::<u32>() as usize;
            let first = buffer.as_ptr().cast::<u8>().add(at).cast::<R>();
            let rows = std::slice::from_raw_parts(first, count);
            rows.iter().map(of).collect()
        });
    }
    Err(Lack::Unknown)
}

pub fn read(kind: Kind) -> Result<Vec<Raw>, Lack> {
    let tcp = |family: u16| {
        move |place, long: &mut u32| {
            // SAFETY: the place is as long as it says.
            unsafe {
                GetExtendedTcpTable(
                    Some(place),
                    long,
                    false,
                    family.into(),
                    TCP_TABLE_OWNER_MODULE_ALL,
                    0,
                )
            }
        }
    };
    let udp = |family: u16| {
        move |place, long: &mut u32| {
            // SAFETY: the place is as long as it says.
            unsafe {
                GetExtendedUdpTable(
                    Some(place),
                    long,
                    false,
                    family.into(),
                    UDP_TABLE_OWNER_MODULE,
                    0,
                )
            }
        }
    };
    // SAFETY: each is the table of that family and class.
    unsafe {
        match kind {
            Kind::Tcp4 => table(
                offset_of!(MIB_TCPTABLE_OWNER_MODULE, table),
                tcp(AF_INET.0),
                |r: &MIB_TCPROW_OWNER_MODULE| Raw {
                    local: v4(r.dwLocalAddr, r.dwLocalPort),
                    remote: Some(v4(r.dwRemoteAddr, r.dwRemotePort)),
                    state: Some(r.dwState),
                    owner: r.dwOwningPid,
                    created: r.liCreateTimestamp,
                },
            ),
            Kind::Tcp6 => table(
                offset_of!(MIB_TCP6TABLE_OWNER_MODULE, table),
                tcp(AF_INET6.0),
                |r: &MIB_TCP6ROW_OWNER_MODULE| Raw {
                    local: v6(r.ucLocalAddr, r.dwLocalScopeId, r.dwLocalPort),
                    remote: Some(v6(r.ucRemoteAddr, r.dwRemoteScopeId, r.dwRemotePort)),
                    state: Some(r.dwState),
                    owner: r.dwOwningPid,
                    created: r.liCreateTimestamp,
                },
            ),
            Kind::Udp4 => table(
                offset_of!(MIB_UDPTABLE_OWNER_MODULE, table),
                udp(AF_INET.0),
                |r: &MIB_UDPROW_OWNER_MODULE| Raw {
                    local: v4(r.dwLocalAddr, r.dwLocalPort),
                    remote: None,
                    state: None,
                    owner: r.dwOwningPid,
                    created: r.liCreateTimestamp,
                },
            ),
            Kind::Udp6 => table(
                offset_of!(MIB_UDP6TABLE_OWNER_MODULE, table),
                udp(AF_INET6.0),
                |r: &MIB_UDP6ROW_OWNER_MODULE| Raw {
                    local: v6(r.ucLocalAddr, r.dwLocalScopeId, r.dwLocalPort),
                    remote: None,
                    state: None,
                    owner: r.dwOwningPid,
                    created: r.liCreateTimestamp,
                },
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, UdpSocket};

    /// Whatever of this process has that port.
    fn own(kind: Kind, port: u16) -> Vec<Raw> {
        let all = read(kind).unwrap().into_iter();
        let is_own = |r: &Raw| r.owner == std::process::id() && r.local.port == port;
        all.filter(is_own).collect()
    }

    #[test]
    fn what_this_process_opens_is_in_the_tables() {
        let four = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = four.local_addr().unwrap().port();
        let there = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let (_here, from) = four.accept().unwrap();
        let mut rows = own(Kind::Tcp4, port);
        rows.sort_by_key(|r| r.state);
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert_eq!(rows[0].state, Some(2));
        assert_eq!(rows[0].local.address.to_string(), "127.0.0.1");
        assert_eq!(rows[1].state, Some(5));
        assert_eq!(rows[1].remote.as_ref().unwrap().port, from.port());
        assert!(rows.iter().all(|r| r.created > 0));
        drop(there);

        let six = TcpListener::bind("[::1]:0").unwrap();
        let port = six.local_addr().unwrap().port();
        let rows = own(Kind::Tcp6, port);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].local.address.to_string(), "::1");

        for (kind, at) in [(Kind::Udp4, "127.0.0.1:0"), (Kind::Udp6, "[::1]:0")] {
            let socket = UdpSocket::bind(at).unwrap();
            let rows = own(kind, socket.local_addr().unwrap().port());
            assert_eq!(rows.len(), 1);
            assert_eq!((rows[0].state, &rows[0].remote), (None, &None));
            assert!(rows[0].created > 0);
        }
    }

    #[test]
    fn numbers_are_read_in_the_order_in_which_they_are_sent() {
        assert_eq!(port(443u16.to_be().into()), 443);
        assert_eq!(
            v4(u32::from_ne_bytes([10, 1, 2, 3]), 0).address.to_string(),
            "10.1.2.3"
        );
        let six = Ipv6Addr::LOCALHOST.octets();
        assert_eq!(v6(six, 12, 0).zone, 12);
    }
}
