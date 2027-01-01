//! Where a Home Assistant is, as a person writes it.

use std::fmt;
use std::net::{IpAddr, Ipv6Addr};

use serde::{Deserialize, Serialize};

/// Home Assistant's own port.
const PORT: u16 = 8123;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Address {
    pub secure: bool,
    /// A name or a number, that of IPv6 without its brackets.
    pub host: String,
    pub port: u16,
}

impl Address {
    /// Reads `192.168.1.5`, `ha.local:8123` or the whole address of a page. What is not said is as is usual: a computer at
    /// home speaks HTTP on Home Assistant's port, one with a name on the internet HTTPS.
    pub fn read(text: &str) -> Option<Address> {
        let text = text.trim();
        let (scheme, rest) = match text.split_once("://") {
            Some((scheme, rest)) => (Some(scheme.to_ascii_lowercase()), rest),
            None => (None, text),
        };
        let place = rest.split(['/', '?', '#']).next()?;
        let (host, port) = match place.strip_prefix('[') {
            Some(six) => {
                let (host, port) = six.split_once(']')?;
                host.parse::<Ipv6Addr>().ok()?;
                let port = match port {
                    "" => None,
                    port => Some(port.strip_prefix(':')?),
                };
                (host, port)
            }
            None if place.parse::<Ipv6Addr>().is_ok() => (place, None),
            None => match place.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (place, None),
            },
        };
        let port = match port {
            Some(port) => Some(port.parse::<u16>().ok().filter(|p| *p > 0)?),
            None => None,
        };
        let host = host.to_ascii_lowercase();
        let number = host.parse::<IpAddr>().is_ok();
        if !number && !is_name(&host) {
            return None;
        }
        let home = number || !host.contains('.') || host.ends_with(".local");
        let (secure, usual) = match scheme.as_deref() {
            Some("http") => (false, 80),
            Some("https") => (true, 443),
            Some(_) => return None,
            None if home || port == Some(PORT) => (false, PORT),
            None => (true, 443),
        };
        let port = port.unwrap_or(usual);
        Some(Address { secure, host, port })
    }

    /// The host as it is in an address, with the port when it is not the scheme's.
    pub fn place(&self) -> String {
        let host = match self.host.contains(':') {
            true => format!("[{}]", self.host),
            false => self.host.clone(),
        };
        match (self.secure, self.port) {
            (true, 443) | (false, 80) => host,
            (_, port) => format!("{host}:{port}"),
        }
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scheme = if self.secure { "https" } else { "http" };
        write!(f, "{scheme}://{}", self.place())
    }
}

fn is_name(host: &str) -> bool {
    let part = |p: &str| {
        let ok = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
        (1..=63).contains(&p.len()) && p.bytes().all(ok)
    };
    host.len() <= 253 && host.split('.').all(part)
}

/// Whether what is sent there stays at home, or in the person's own private network: there Home Assistant is spoken to
/// without encryption.
pub fn is_home(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            // The last are of the networks a provider or Tailscale makes among its own.
            let [a, b, ..] = ip.octets();
            ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || (a == 100 && b & 0xc0 == 64)
        }
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(four) => is_home(four.into()),
            None => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_read_as_a_person_writes_it() {
        let read = |text| Address::read(text).map(|a| a.to_string());
        for (text, is) in [
            ("192.168.1.5", "http://192.168.1.5:8123"),
            (" 192.168.1.5:80 ", "http://192.168.1.5"),
            ("homeassistant.local", "http://homeassistant.local:8123"),
            ("HomeAssistant", "http://homeassistant:8123"),
            ("http://ha.local:8123/lovelace/0", "http://ha.local:8123"),
            ("http://10.0.0.2", "http://10.0.0.2"),
            ("abc.ui.nabu.casa", "https://abc.ui.nabu.casa"),
            (
                "https://ha.example.com:444/?x#y",
                "https://ha.example.com:444",
            ),
            ("ha.example.com:8123", "http://ha.example.com:8123"),
            ("fd00::5", "http://[fd00::5]:8123"),
            ("https://[fd00::5]:9/", "https://[fd00::5]:9"),
        ] {
            assert_eq!(read(text).as_deref(), Some(is), "{text}");
            // And the same again from what it writes.
            assert_eq!(read(is).as_deref(), Some(is));
        }
        for no in [
            "",
            "ftp://a",
            "a b",
            "me@host",
            "a:0",
            "a:99999",
            "a:b",
            "[1.2.3.4]",
            "[::1]x",
            "a..b",
            "http://",
            "家",
        ] {
            assert_eq!(read(no), None, "{no}");
        }
    }

    #[test]
    fn home_is_where_nobody_else_listens() {
        for (ip, home) in [
            ("192.168.0.9", true),
            ("172.31.0.1", true),
            ("100.100.1.1", true),
            ("127.0.0.1", true),
            ("169.254.3.3", true),
            ("fe80::1", true),
            ("fd12::1", true),
            ("::ffff:10.0.0.1", true),
            ("8.8.8.8", false),
            ("100.128.0.1", false),
            ("172.32.0.1", false),
            ("2001:db8::1", false),
            ("::ffff:8.8.8.8", false),
        ] {
            assert_eq!(is_home(ip.parse().unwrap()), home, "{ip}");
        }
    }
}
