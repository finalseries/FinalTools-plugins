//! `MAJOR.MINOR.PATCH`, the only form a plug-in's version takes. The store (another pull request) orders versions
//! with it to tell an update from what is installed, so nothing looser is accepted.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    /// Three decimal numbers joined by dots, no sign, no spaces, no leading zero on a number other than `0` itself.
    pub fn parse(text: &str) -> Option<Version> {
        let mut parts = text.split('.');
        let v = Version { major: number(parts.next()?)?, minor: number(parts.next()?)?, patch: number(parts.next()?)? };
        parts.next().is_none().then_some(v)
    }
}

fn number(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) || (s.len() > 1 && s.starts_with('0')) {
        return None;
    }
    s.parse().ok()
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_takes_exactly_three_plain_numbers() {
        assert_eq!(Version::parse("0.1.0"), Some(Version { major: 0, minor: 1, patch: 0 }));
        for bad in ["", "1", "1.2", "1.2.3.4", "v1.2.3", "1.2.3-beta", "1.02.3", "1.2. 3", "a.b.c", "4294967296.0.0"] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_order_is_numeric_and_the_display_round_trips() {
        let v = |s: &str| Version::parse(s).unwrap();
        assert!(v("0.9.9") < v("0.10.0"));
        assert!(v("0.10.0") < v("1.0.0"));
        assert_eq!(v("3.14.159").to_string(), "3.14.159");
    }
}
