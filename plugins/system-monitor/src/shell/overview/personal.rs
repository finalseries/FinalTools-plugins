//! Only entered from the local-only tab. No clipboard, logging or persistent representation.
#![allow(unsafe_code)]
use super::{offline::Apartment, registry, Rows};
use crate::metrics::outside::{Outside, SHORT};
use crate::words::{self, Word};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::slice::from_raw_parts;
use windows::core::PWSTR;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Playback,
};
use windows::Win32::Foundation::{NO_ERROR, WIN32_ERROR};
use windows::Win32::NetworkManagement::{IpHelper::*, Ndis::*};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_INET};
use windows::Win32::System::{
    Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE},
    RemoteDesktop::*,
};

fn add(rows: &mut Rows, label: Word, value: &str) {
    if !value.trim().is_empty() {
        rows.push((label.text(), Outside::of(value, SHORT).shown().into()));
    }
}

fn account(id: u32) -> Option<String> {
    let mut s = PWSTR::null();
    let mut n = 0;
    // SAFETY: WTS returns a buffer of n bytes, released after copying it.
    unsafe {
        WTSQuerySessionInformationW(None, id, WTSUserName, &mut s, &mut n).ok()?;
        if s.is_null() {
            return None;
        }
        let value = String::from_utf16_lossy(from_raw_parts(s.0, n as usize / 2));
        WTSFreeMemory(s.0.cast());
        let value = value.trim_end_matches('\0');
        (!value.is_empty()).then(|| value.to_owned())
    }
}

fn sessions(rows: &mut Rows) {
    if let Some(s) = account(WTS_CURRENT_SESSION) {
        add(rows, words::SYS_USER, &s);
    }
    let mut sessions = std::ptr::null_mut();
    let mut count = 0;
    // SAFETY: WTS owns the contiguous array until WTSFreeMemory.
    unsafe {
        if WTSEnumerateSessionsW(None, 0, 1, &mut sessions, &mut count).is_err()
            || sessions.is_null()
        {
            return;
        }
        for s in from_raw_parts(sessions, count as usize) {
            let Some(name) = account(s.SessionId) else {
                continue;
            };
            let state = if s.State == WTSActive {
                words::SYS_SESSION_ACTIVE
            } else if s.State == WTSDisconnected {
                words::SYS_SESSION_OFF
            } else {
                words::SYS_OTHER
            };
            let label = words::SYS_SESSION.with(&[&s.SessionId.to_string(), &state.text()]);
            rows.push((label, Outside::of(&name, SHORT).shown().into()));
        }
        WTSFreeMemory(sessions.cast());
    }
}

/// In numbers. No name is looked up for it.
pub(super) fn address(of: &SOCKADDR_INET) -> Option<IpAddr> {
    // SAFETY: which of the two it is, is looked at before it is read as that.
    unsafe {
        Some(match of.si_family {
            AF_INET => Ipv4Addr::from(of.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes()).into(),
            AF_INET6 => Ipv6Addr::from(of.Ipv6.sin6_addr.u.Byte).into(),
            _ => return None,
        })
    }
}

/// The servers in such a list, which has commas when a person wrote it and spaces when a router gave it.
pub(super) fn servers_in(list: &str) -> Vec<String> {
    let parts = list.split([',', ' ']);
    let all = parts.filter_map(|part| part.parse::<IpAddr>().ok());
    all.map(|server| server.to_string()).collect()
}

/// Where Windows keeps what it knows of an adapter for either family of addresses.
fn place(family: &str, id: &str) -> String {
    format!(r"SYSTEM\CurrentControlSet\Services\{family}\Parameters\Interfaces\{id}")
}

fn kept(family: &str, id: &str, field: &str) -> Option<String> {
    registry::string(HKEY_LOCAL_MACHINE, &place(family, id), field)
}

fn kept_number(family: &str, id: &str, field: &str) -> Option<u32> {
    registry::number(HKEY_LOCAL_MACHINE, &place(family, id), field)
}

/// The servers a router gave by DHCPv6, one after the other. None of them when that is not what it is.
pub(super) fn servers_of(data: &[u8]) -> Vec<String> {
    let (all, rest) = data.as_chunks::<16>();
    let all = all.iter().filter(|_| rest.is_empty());
    all.map(|ip| Ipv6Addr::from(*ip).to_string()).collect()
}

/// Where an adapter asks for names. What was set by hand counts before what a router gave.
fn name_servers(id: &str) -> Vec<String> {
    let list = |family, field| servers_in(&kept(family, id, field).unwrap_or_default());
    let given = || {
        let data = registry::blob(HKEY_LOCAL_MACHINE, &place("Tcpip6", id), "Dhcpv6DNSServers");
        servers_of(&data.unwrap_or_default())
    };
    let or = |one: Vec<String>, other: &dyn Fn() -> Vec<String>| match one.is_empty() {
        true => other(),
        false => one,
    };
    let mut all = or(list("Tcpip", "NameServer"), &|| {
        list("Tcpip", "DhcpNameServer")
    });
    all.extend(or(list("Tcpip6", "NameServer"), &given));
    all
}

/// A table of Windows', which is given back.
struct Table<T>(*mut T);

impl<T> Table<T> {
    fn read(ask: impl FnOnce(*mut *mut T) -> WIN32_ERROR) -> Option<Table<T>> {
        let mut table = std::ptr::null_mut();
        (ask(&mut table) == NO_ERROR && !table.is_null()).then_some(Table(table))
    }
}

impl<T> Drop for Table<T> {
    fn drop(&mut self) {
        // SAFETY: Windows made it, and it is given back once.
        unsafe { FreeMibTable(self.0.cast()) }
    }
}

/// Of those that are in use. `GetAdaptersAddresses` says all of it at once, and loads a library for the network (dnsapi)
/// whatever it is asked.
fn adapters(rows: &mut Rows) -> Option<()> {
    // SAFETY: each table has as many rows as it says, and they are read while it is there.
    unsafe {
        let links = Table::read(|t| GetIfTable2(t))?;
        let addresses = Table::read(|t| GetUnicastIpAddressTable(AF_UNSPEC, t))?;
        let routes = Table::read(|t| GetIpForwardTable2(AF_UNSPEC, t))?;
        let (l, a, r) = (links.0, addresses.0, routes.0);
        let links: &[MIB_IF_ROW2] =
            from_raw_parts((&raw const (*l).Table).cast(), (*l).NumEntries as usize);
        let addresses: &[MIB_UNICASTIPADDRESS_ROW] =
            from_raw_parts((&raw const (*a).Table).cast(), (*a).NumEntries as usize);
        let routes: &[MIB_IPFORWARD_ROW2] =
            from_raw_parts((&raw const (*r).Table).cast(), (*r).NumEntries as usize);
        for link in links {
            let is_own = |luid: &NET_LUID_LH| luid.Value == link.InterfaceLuid.Value;
            let mut own = addresses
                .iter()
                .filter(|a| is_own(&a.InterfaceLuid))
                .peekable();
            // Many are only a layer of another one, and have no address.
            if link.OperStatus != IfOperStatusUp
                || link.Type == IF_TYPE_SOFTWARE_LOOPBACK
                || own.peek().is_none()
            {
                continue;
            }
            let alias = String::from_utf16_lossy(&link.Alias);
            add(rows, words::SYS_ADAPTER, alias.trim_end_matches('\0'));
            let mac = link
                .PhysicalAddress
                .get(..link.PhysicalAddressLength as usize);
            if let Some(mac) = mac.filter(|mac| !mac.is_empty()) {
                let parts: Vec<_> = mac.iter().map(|n| format!("{n:02X}")).collect();
                rows.push(("MAC".into(), parts.join(":").into()));
            }
            for row in own {
                let Some(ip) = address(&row.Address) else {
                    continue;
                };
                let label = if ip.is_ipv6() { "IPv6" } else { "IPv4" };
                let text = format!("{ip}/{}", row.OnLinkPrefixLength);
                rows.push((label.into(), text.into()));
            }
            let id = format!("{{{:?}}}", link.InterfaceGuid);
            for server in name_servers(&id) {
                rows.push(("DNS".into(), server.into()));
            }
            // By which everything goes that is not in one of its networks.
            for route in routes.iter().filter(|r| is_own(&r.InterfaceLuid)) {
                let next = address(&route.NextHop).filter(|next| !next.is_unspecified());
                if let (0, Some(next)) = (route.DestinationPrefix.PrefixLength, next) {
                    add(rows, words::SYS_GATEWAY, &next.to_string());
                }
            }
            if kept_number("Tcpip", &id, "EnableDHCP") == Some(1) {
                for server in kept("Tcpip", &id, "DhcpServer")
                    .iter()
                    .flat_map(|s| servers_in(s))
                {
                    rows.push(("DHCP".into(), server.into()));
                }
            }
            if link.Type == IF_TYPE_IEEE80211 {
                super::hardware::wireless(&link.InterfaceGuid, rows);
            }
        }
    }
    Some(())
}

fn media(rows: &mut Rows) -> Option<()> {
    let _apartment = Apartment::enter()?;
    let manager = Manager::RequestAsync().ok()?.join().ok()?;
    let session = manager.GetCurrentSession().ok()?;
    if let Ok(app) = session.SourceAppUserModelId() {
        add(rows, words::SYS_PLAYER, &app.to_string_lossy());
    }
    if let Ok(status) = session.GetPlaybackInfo().and_then(|s| s.PlaybackStatus()) {
        let state = if status == Playback::Playing {
            words::SYS_RUNNING
        } else if status == Playback::Paused {
            words::SYS_PAUSED
        } else {
            words::SYS_OTHER
        };
        rows.push((words::SYS_MEDIA_STATE.text(), state.text()));
    }
    let song = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    for (key, value) in [
        (words::SYS_TRACK, song.Title()),
        (words::SYS_ARTIST, song.Artist()),
        (words::SYS_ALBUM, song.AlbumTitle()),
    ] {
        if let Ok(s) = value {
            add(rows, key, &s.to_string_lossy());
        }
    }
    Some(())
}

pub(super) fn read() -> Rows {
    let mut rows = Rows::new();
    if let Ok(host) = std::env::var("COMPUTERNAME") {
        add(&mut rows, words::SYS_HOST, &host);
    }
    sessions(&mut rows);
    if let Some(path) = registry::string(HKEY_CURRENT_USER, r"Control Panel\Desktop", "WallPaper") {
        add(&mut rows, words::SYS_WALLPAPER, &path);
    }
    if adapters(&mut rows).is_none() {
        rows.push((words::NETWORK.text(), words::UNAVAILABLE.text()));
    }
    if media(&mut rows).is_none() {
        rows.push((words::SYS_TRACK.text(), words::SYS_NO_MEDIA.text()));
    }
    rows
}
