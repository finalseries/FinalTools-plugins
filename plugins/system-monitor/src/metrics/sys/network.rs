//! The network interfaces and what has gone through them, from the table Windows keeps. Nothing is sent for it and no
//! address is looked at.

use windows::Win32::Foundation::NO_ERROR;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;

use super::super::outside::{Outside, SHORT};
use super::super::rate::Taken;
use super::taken;
use crate::source::Lack;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interface {
    /// Its own as long as it is there (`NET_LUID`), and that of the adapter.
    pub key: (u64, u128),
    pub name: Outside,
    /// What kind of adapter it says it is.
    pub kind: Outside,
    /// It is a piece of hardware, and not something a program made up.
    pub is_hardware: bool,
    pub received: u64,
    pub sent: u64,
}

/// Those that are connected.
pub fn interfaces() -> Result<(Vec<Interface>, Taken), Lack> {
    let (table, taken) = taken(|| {
        let mut table = std::ptr::null_mut();
        // SAFETY: a place that outlives the call.
        let status = unsafe { GetIfTable2(&mut table) };
        (status, table)
    });
    let (status, table) = table;
    if status != NO_ERROR || table.is_null() {
        return Err(super::lack(status.to_hresult()));
    }
    // SAFETY: the table has as many rows as it says, and is freed once, after they were copied.
    let all = unsafe {
        let count = (*table).NumEntries as usize;
        let rows = std::slice::from_raw_parts((&raw const (*table).Table).cast(), count);
        let all = rows.iter().filter(is_connected).map(interface).collect();
        FreeMibTable(table.cast());
        all
    };
    Ok((all, taken))
}

/// Bits of `InterfaceAndOperStatusFlags`, of netioapi.h.
const HARDWARE: u8 = 1;
const FILTER: u8 = 1 << 1;
/// `IF_TYPE_SOFTWARE_LOOPBACK`
const LOOPBACK: u32 = 24;

fn flags(row: &MIB_IF_ROW2) -> u8 {
    row.InterfaceAndOperStatusFlags._bitfield
}

fn is_connected(row: &&MIB_IF_ROW2) -> bool {
    // What a program puts between Windows and an interface is listed as one more, with the same traffic once again.
    row.OperStatus == IfOperStatusUp && row.Type != LOOPBACK && flags(row) & FILTER == 0
}

fn interface(row: &MIB_IF_ROW2) -> Interface {
    let text = |units: &[u16]| {
        let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
        Outside::new(&units[..end], SHORT)
    };
    Interface {
        // SAFETY: the number as a whole, of which the other view has the parts.
        key: (
            unsafe { row.InterfaceLuid.Value },
            row.InterfaceGuid.to_u128(),
        ),
        name: text(&row.Alias),
        kind: text(&row.Description),
        is_hardware: flags(row) & HARDWARE != 0,
        received: row.InOctets,
        sent: row.OutOctets,
    }
}
