//! The addresses of this computer, by which it is known what leaves it and what does not.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetUnicastIpAddressTable, MIB_UNICASTIPADDRESS_TABLE,
};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC};

/// Empty as long as they are not known.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Here {
    own: HashSet<IpAddr>,
    /// By which everybody in one of its networks is reached.
    many: HashSet<Ipv4Addr>,
}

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
            let all = rows.iter().filter_map(|row| {
                let address = match row.Address.si_family {
                    AF_INET => {
                        let number = row.Address.Ipv4.sin_addr.S_un.S_addr;
                        Ipv4Addr::from(number.to_ne_bytes()).into()
                    }
                    AF_INET6 => Ipv6Addr::from(row.Address.Ipv6.sin6_addr.u.Byte).into(),
                    _ => return None,
                };
                Some((address, row.OnLinkPrefixLength))
            });
            let all = Here::of(all);
            FreeMibTable(table.cast());
            Some(all)
        }
    }

    /// Each with how much of it is that of its network.
    pub fn of(all: impl IntoIterator<Item = (IpAddr, u8)>) -> Here {
        let mut here = Here::default();
        for (address, long) in all {
            here.own.insert(address);
            // With less than two bits left there is nobody else in it that would be reached so.
            if let (IpAddr::V4(of), 1..=30) = (address, long) {
                here.many.insert((of.to_bits() | u32::MAX >> long).into());
            }
        }
        here
    }

    pub fn has(&self, address: IpAddr) -> bool {
        let address = address.to_canonical();
        address.is_loopback() || self.own.contains(&address)
    }

    /// Whether what came to it was for everybody near. An address that is not known may be one this computer has only just got.
    pub fn is_for_many(&self, address: IpAddr) -> bool {
        match address.to_canonical() {
            IpAddr::V4(of) if of.is_multicast() || of.is_broadcast() => true,
            // It may be the address of this computer in another of its networks.
            IpAddr::V4(of) => self.many.contains(&of) && !self.own.contains(&of.into()),
            IpAddr::V6(of) => of.is_multicast(),
        }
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
            assert!(all.own.contains(&own), "{own}");
            assert!(!all.is_for_many(own));
        }
        let other = "198.51.100.7".parse().unwrap();
        assert!(!all.has(other) && !all.is_for_many(other));
        let none = Here::default();
        for many in ["224.0.0.251", "255.255.255.255", "ff02::fb"] {
            assert!(none.is_for_many(many.parse().unwrap()));
        }
    }

    #[test]
    fn everybody_in_a_network_has_one_address_together() {
        for (own, long, many, is) in [
            ("192.0.2.1", 24, "192.0.2.255", true),
            ("192.0.2.1", 24, "192.0.3.255", false),
            ("192.0.2.65", 26, "192.0.2.127", true),
            ("192.0.2.65", 26, "192.0.2.255", false),
            ("10.1.2.3", 8, "10.255.255.255", true),
            // Of two there is none, nor of one alone, as over some tunnels.
            ("192.0.2.2", 31, "192.0.2.3", false),
            ("192.0.2.3", 32, "192.0.2.3", false),
            ("192.0.2.1", 0, "192.0.2.255", false),
        ] {
            let here = Here::of([(own.parse().unwrap(), long)]);
            assert_eq!(here.is_for_many(many.parse().unwrap()), is, "{own}/{long}");
        }
        // What is that of everybody in one network is that of this computer alone in another.
        let [one, other] = ["192.0.2.1", "192.0.2.127"].map(|of| of.parse().unwrap());
        for both in [[(one, 25), (other, 32)], [(other, 32), (one, 25)]] {
            assert!(!Here::of(both).is_for_many(other));
        }
        assert!(Here::of([(one, 25)]).is_for_many(other));
    }
}
