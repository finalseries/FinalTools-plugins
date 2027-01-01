//! The addresses of this computer, by which it is known what leaves it and what does not.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetUnicastIpAddressTable, MIB_UNICASTIPADDRESS_TABLE,
};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC};

/// Empty as long as they are not known.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Here(HashSet<IpAddr>);

impl Here {
    /// None when Windows does not say.
    pub fn read() -> Option<Here> {
        let mut table: *mut MIB_UNICASTIPADDRESS_TABLE = std::ptr::null_mut();
        // SAFETY: the place outlives the call. What Windows puts there has as many rows as it says, and is given back once
        // after they were read. Which of the two an address is of is looked at before it is read as that.
        unsafe {
            GetUnicastIpAddressTable(AF_UNSPEC, &mut table).ok().ok()?;
            let of = table.as_ref()?;
            let rows = std::slice::from_raw_parts(of.Table.as_ptr(), of.NumEntries as usize);
            let all = rows.iter().filter_map(|row| match row.Address.si_family {
                AF_INET => {
                    let number = row.Address.Ipv4.sin_addr.S_un.S_addr;
                    Some(Ipv4Addr::from(number.to_ne_bytes()).into())
                }
                AF_INET6 => Some(Ipv6Addr::from(row.Address.Ipv6.sin6_addr.u.Byte).into()),
                _ => None,
            });
            let all = Here(all.collect());
            FreeMibTable(table.cast());
            Some(all)
        }
    }

    pub fn of(all: impl IntoIterator<Item = IpAddr>) -> Here {
        Here(all.into_iter().collect())
    }

    pub fn has(&self, address: IpAddr) -> bool {
        let address = address.to_canonical();
        address.is_loopback() || self.0.contains(&address)
    }

    /// Whether what came to it was for everybody near: then it is no address of this computer.
    pub fn is_for_many(&self, address: IpAddr) -> bool {
        let is_known = match address.to_canonical() {
            IpAddr::V4(of) => of.is_multicast() || of.is_broadcast(),
            IpAddr::V6(of) => of.is_multicast(),
        };
        is_known || !self.0.is_empty() && !self.has(address)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_own_are_known_from_others() {
        let all = Here::read().unwrap();
        // Every Windows has these two.
        for own in ["127.0.0.1", "::1"] {
            let own = own.parse().unwrap();
            assert!(all.0.contains(&own), "{own}");
            assert!(!all.is_for_many(own));
        }
        let other = "198.51.100.7".parse().unwrap();
        assert!(!all.has(other) && all.is_for_many(other));
        // As long as they are not known, only what can be nothing else is for many.
        let none = Here::default();
        assert!(!none.is_for_many(other));
        for many in ["224.0.0.251", "255.255.255.255", "ff02::fb"] {
            assert!(none.is_for_many(many.parse().unwrap()));
        }
    }
}
