//! Only entered from the local-only tab. No clipboard, logging or persistent representation.
#![allow(unsafe_code)]
use super::{offline::Apartment, registry, Rows};
use crate::metrics::outside::{Outside, SHORT};
use crate::words::{self, Word};
use std::net::{Ipv4Addr, Ipv6Addr};
use windows::core::PWSTR;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Playback,
};
use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR};
use windows::Win32::NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, SOCKET_ADDRESS};
use windows::Win32::System::{Registry::HKEY_CURRENT_USER, RemoteDesktop::*};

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
        let value = String::from_utf16_lossy(std::slice::from_raw_parts(s.0, n as usize / 2));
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
        for s in std::slice::from_raw_parts(sessions, count as usize) {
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

// SAFETY: the socket address comes from the live adapter buffer below.
unsafe fn ip(address: SOCKET_ADDRESS) -> Option<String> {
    if address.lpSockaddr.is_null() || address.iSockaddrLength < 2 {
        return None;
    }
    // SAFETY: Windows supplies iSockaddrLength readable bytes. Do not resolve names.
    let data = unsafe {
        std::slice::from_raw_parts(
            address.lpSockaddr.cast::<u8>(),
            address.iSockaddrLength as usize,
        )
    };
    parse_ip(data)
}

pub(super) fn parse_ip(data: &[u8]) -> Option<String> {
    let family = u16::from_ne_bytes(*data.first_chunk()?);
    if family == AF_INET.0 {
        Some(Ipv4Addr::from(*data.get(4..)?.first_chunk::<4>()?).to_string())
    } else if family == AF_INET6.0 {
        Some(Ipv6Addr::from(*data.get(8..)?.first_chunk::<16>()?).to_string())
    } else {
        None
    }
}

fn adapters(rows: &mut Rows) {
    let mut size = 16_384u32;
    for _ in 0..3 {
        if !(1..=16_777_216).contains(&size) {
            break;
        }
        let mut storage = vec![0u64; (size as usize).div_ceil(8)];
        let mut ptr = storage.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: aligned buffer, and all linked records and strings are consumed before it drops.
        unsafe {
            let status = GetAdaptersAddresses(
                0,
                GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST,
                None,
                Some(ptr),
                &mut size,
            );
            if status == ERROR_BUFFER_OVERFLOW.0 {
                continue;
            }
            if status != NO_ERROR.0 {
                break;
            }
            while let Some(a) = ptr.as_ref() {
                ptr = a.Next;
                if a.OperStatus != IfOperStatusUp || a.IfType == IF_TYPE_SOFTWARE_LOOPBACK {
                    continue;
                }
                if !a.FriendlyName.is_null() {
                    add(
                        rows,
                        words::SYS_ADAPTER,
                        &a.FriendlyName.to_string().unwrap_or_default(),
                    );
                }
                if let Some(mac) = a
                    .PhysicalAddress
                    .get(..a.PhysicalAddressLength as usize)
                    .filter(|v| !v.is_empty())
                {
                    rows.push((
                        "MAC".into(),
                        mac.iter()
                            .map(|n| format!("{n:02X}"))
                            .collect::<Vec<_>>()
                            .join(":")
                            .into(),
                    ));
                }
                let mut addr = a.FirstUnicastAddress;
                while let Some(v) = addr.as_ref() {
                    if let Some(s) = ip(v.Address) {
                        let label = if s.contains(':') { "IPv6" } else { "IPv4" };
                        rows.push((label.into(), format!("{s}/{}", v.OnLinkPrefixLength).into()));
                    }
                    addr = v.Next;
                }
                let mut dns = a.FirstDnsServerAddress;
                while let Some(v) = dns.as_ref() {
                    if let Some(s) = ip(v.Address) {
                        rows.push(("DNS".into(), s.into()));
                    }
                    dns = v.Next;
                }
                let mut gateway = a.FirstGatewayAddress;
                while let Some(v) = gateway.as_ref() {
                    if let Some(s) = ip(v.Address) {
                        add(rows, words::SYS_GATEWAY, &s);
                    }
                    gateway = v.Next;
                }
                if let Some(dhcp) = ip(a.Dhcpv4Server) {
                    rows.push(("DHCP".into(), dhcp.into()));
                }
                if a.IfType == IF_TYPE_IEEE80211 {
                    let mut guid = Default::default();
                    if ConvertInterfaceLuidToGuid(&a.Luid, &mut guid) == NO_ERROR {
                        super::hardware::wireless(&guid, rows);
                    }
                }
            }
            return;
        }
    }
    rows.push((words::NETWORK.text(), words::UNAVAILABLE.text()));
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
    adapters(&mut rows);
    if media(&mut rows).is_none() {
        rows.push((words::SYS_TRACK.text(), words::SYS_NO_MEDIA.text()));
    }
    rows
}
