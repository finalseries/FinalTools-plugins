//! `https://host[:port][/path][?query]`, the one way an address is read in the program: the update module sends its
//! `GET`s through it and a plug-in's requests are checked against it, so the host a request is allowed for is the
//! host the request goes to. Stricter than the standards on purpose: no user name, no fragment (`#` never goes on
//! the wire and parsers differ on where the host ends before it), no `\`, no space, no control character, nothing
//! outside ASCII anywhere; the host is letters, digits, dots and hyphens; a port is one to five digits.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Url {
    pub secure: bool,
    pub host: String,
    /// The port as written, if one was.
    pub port: Option<u16>,
    /// From the first `/` (or `/` alone), with the query if any.
    pub path: String,
}

impl Url {
    pub fn port(&self) -> u16 {
        self.port.unwrap_or(if self.secure { 443 } else { 80 })
    }
}

/// `http://` or `https://`, then the host, an optional `:port`, then the path and query. Nothing else is accepted.
pub fn parse(url: &str) -> Option<Url> {
    let (secure, rest) = match url.strip_prefix("https://") {
        Some(r) => (true, r),
        None => (false, url.strip_prefix("http://")?),
    };
    if !rest.bytes().all(path_byte) {
        return None;
    }
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    let (host, port) = match authority.split_once(':') {
        Some((h, p)) => (h, Some(port(p)?)),
        None => (authority, None),
    };
    if host.is_empty() || !host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') {
        return None;
    }
    let path = if path.is_empty() { "/".to_string() } else if path.starts_with('?') { format!("/{path}") } else { path.to_string() };
    Some(Url { secure, host: host.to_string(), port, path })
}

/// One to five digits, 1 to 65535.
fn port(s: &str) -> Option<u16> {
    ((1..=5).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok()).flatten().filter(|p| *p != 0)
}

/// What may appear after the scheme: RFC 3986's unreserved, sub-delims, `:`, `@`, `/`, `?` and `%`; not `#`, not
/// `\`, not `"`, `<`, `>`, `^`, `` ` ``, `{`, `|`, `}`, not a space, not a control character, nothing outside ASCII.
fn path_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"-._~:/?@!$&'()*+,;=%[]".contains(&b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_takes_the_two_schemes_with_host_port_and_path() {
        let u = parse("https://github.com/finalseries/FinalTools/releases/latest/download/FinalTools-update.json").unwrap();
        assert!(u.secure);
        assert_eq!((u.host.as_str(), u.port(), u.path.as_str()), ("github.com", 443, "/finalseries/FinalTools/releases/latest/download/FinalTools-update.json"));
        assert_eq!(u.port, None);
        let u = parse("http://127.0.0.1:8080").unwrap();
        assert!(!u.secure);
        assert_eq!((u.host.as_str(), u.port, u.path.as_str()), ("127.0.0.1", Some(8080), "/"));
        assert_eq!(parse("http://localhost?x=1").unwrap().path, "/?x=1");
        assert_eq!(parse("http://h/a?b=c").unwrap().path, "/a?b=c");
        assert_eq!(parse("http://h").unwrap().port(), 80);
        assert_eq!(parse("https://a.b/x%20y?q=1&r=[2]").unwrap().path, "/x%20y?q=1&r=[2]");
        assert_eq!(parse("https://api.example.com?@evil.com").unwrap().host, "api.example.com", "the query is not the host");
    }

    #[test]
    fn what_is_not_an_address_here_is_refused_whole() {
        for bad in [
            "ftp://x/",
            "github.com/x",
            "https://",
            "https:///x",
            "http://user@host/",
            "http://host:port/",
            "http://host:0/",
            "http://host:65536/",
            "http://host:/",
            "http://ho st/",
            "https://api.example.com/\r\nHost: evil.com",
            "https://api.example.com/\0",
            "https://api.example.com/a b",
            r"https://api.example.com/\evil.com",
            "https://api.example.com#.evil.com:8443/",
            "https://api.example.com/#top",
            "https://api.example.com/?x=1#y",
            "https://api.example.com/路径",
            "https://api.example.com/{x}",
            "https://api.example.com/x|y",
            "https://[::1]/",
        ] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }
}
