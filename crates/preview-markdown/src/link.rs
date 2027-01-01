//! Where the links of a document lead, by what is written alone. Only web and mail addresses can be opened, by whoever has
//! seen all of the address and says so. Everything else says why it cannot.

use lang::Text;
use safe_read::location::is_hidden;
use url::Url;

use crate::decoded;

/// The most letters an address may have to be opened.
const LONGEST: usize = 2_048;
/// What a mail may be begun with. No other field is known to be harmless: some programs attach files by one.
const FIELDS: [&str; 4] = ["to", "cc", "subject", "body"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Goes {
    Web(Web),
    Mail,
    /// To the heading of this name in the same document ([`crate::Document::heading`]).
    Here(String),
    Nowhere(Nowhere),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Web {
    /// Whose address it is, as computers write it: with `xn--` for letters other than the English ones.
    pub host: String,
    /// There are such letters in it, which may look like others.
    pub is_foreign: bool,
    /// There is a name or a password before it, which may look like whose address it is.
    pub has_login: bool,
}

/// Why a link is not opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nowhere {
    /// It is for a program that is not to be started from here.
    Blocked,
    /// It names a file.
    File,
    /// It is not as an address of its kind has to be.
    Malformed,
    /// Of a mail, it fills in more than it may.
    Fields,
    TooLong,
}

impl Nowhere {
    pub fn text(self) -> Text {
        match self {
            Nowhere::Blocked => Text::new(
                "这种链接已被封锁，不会打开",
                "This type of link is blocked and won’t open",
            ),
            Nowhere::File => {
                Text::new("不支持打开指向文件的链接", "Links to files can’t be opened")
            }
            Nowhere::Malformed => Text::new(
                "网址的写法不正确，不会打开",
                "This link isn’t valid and won’t open",
            ),
            Nowhere::Fields => Text::new(
                "邮件链接含有不允许的字段，不会打开",
                "This email link has fields that aren’t allowed and won’t open",
            ),
            Nowhere::TooLong => Text::new(
                "网址超过 2,048 个字符，不会打开",
                "This link is longer than 2,048 characters and won’t open",
            ),
        }
    }
}

/// What a link to `dest` is shown, copied and opened as, and where that goes. What cannot be seen, turns the text around or
/// would end a command is written as its number, and nothing else is changed.
pub(crate) fn judge(dest: &str) -> (String, Goes) {
    let to = written(dest);
    let goes = goes(dest, &to);
    (to, goes)
}

fn written(dest: &str) -> String {
    let mut to = String::with_capacity(dest.len());
    for c in dest.chars() {
        if matches!(c, '"' | '<' | '>') || is_hidden(c) {
            for byte in c.encode_utf8(&mut [0; 4]).bytes() {
                to.push_str(&format!("%{byte:02X}"));
            }
        } else {
            to.push(c);
        }
    }
    to
}

fn goes(dest: &str, to: &str) -> Goes {
    if let Some(name) = dest.strip_prefix('#') {
        return Goes::Here(String::from_utf8_lossy(&decoded(name)).into_owned());
    }
    // As it was written: a name that only looks right once something is taken out of it is no name we know.
    let scheme = match dest.find([':', '/', '\\', '?', '#']) {
        Some(at) if dest[at..].starts_with(':') => &dest[..at],
        _ => return Goes::Nowhere(Nowhere::File),
    };
    let is = |name: &str| scheme.eq_ignore_ascii_case(name);
    let is_web = is("http") || is("https");
    if !is_web && !is("mailto") {
        // `C:\a` and `C:a`.
        let is_drive = scheme.len() == 1 && scheme.as_bytes()[0].is_ascii_alphabetic();
        return Goes::Nowhere(if is_drive {
            Nowhere::File
        } else {
            Nowhere::Blocked
        });
    }
    // Browsers take `\` for `/` and leave out what is blank, and a program's command line ends at one or the other.
    if dest.contains(|c: char| c == '\\' || c.is_whitespace()) {
        return Goes::Nowhere(Nowhere::Malformed);
    }
    let rest = &to[scheme.len() + 1..];
    let goes = if is_web {
        web(to, rest).map(Goes::Web)
    } else {
        mail(rest).map(|()| Goes::Mail)
    };
    match goes {
        Ok(_) if to.chars().nth(LONGEST).is_some() => Goes::Nowhere(Nowhere::TooLong),
        Ok(goes) => goes,
        Err(why) => Goes::Nowhere(why),
    }
}

fn web(to: &str, rest: &str) -> Result<Web, Nowhere> {
    let rest = rest.strip_prefix("//").ok_or(Nowhere::Malformed)?;
    let whose = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if whose.is_empty() {
        return Err(Nowhere::Malformed);
    }
    let url = Url::parse(to).map_err(|_| Nowhere::Malformed)?;
    let host = url.host_str().filter(|host| !host.is_empty());
    let host = host.ok_or(Nowhere::Malformed)?.to_owned();
    Ok(Web {
        is_foreign: host.split('.').any(|part| part.starts_with("xn--")),
        has_login: whose.contains('@'),
        host,
    })
}

fn mail(rest: &str) -> Result<(), Nowhere> {
    let rest = rest.split('#').next().unwrap_or_default();
    let (to, fields) = rest.split_once('?').unwrap_or((rest, ""));
    // A line more in one of these is another field to some programs.
    let has_line = |text: &str| decoded(text).iter().any(u8::is_ascii_control);
    if has_line(to) {
        return Err(Nowhere::Malformed);
    }
    for field in fields.split('&').filter(|field| !field.is_empty()) {
        let (name, value) = field.split_once('=').unwrap_or((field, ""));
        let name = decoded(name).to_ascii_lowercase();
        let known = FIELDS.iter().find(|known| known.as_bytes() == name);
        let known = known.ok_or(Nowhere::Fields)?;
        if *known != "body" && has_line(value) {
            return Err(Nowhere::Malformed);
        }
    }
    Ok(())
}

/// Whether the text of a link looks like an address, and one of somebody else than `web`: what is read there is not where it
/// goes.
pub fn says_another(text: &str, web: &Web) -> bool {
    let text: String = text.chars().filter(|c| !is_hidden(*c)).collect();
    named(text.trim()).is_some_and(|host| bare(&host) != bare(&web.host))
}

/// `www.` is not taken for somebody else.
fn bare(host: &str) -> &str {
    host.strip_prefix("www.").unwrap_or(host)
}

/// Whose address `text` is, if it looks like one.
fn named(text: &str) -> Option<String> {
    if text.is_empty() || text.contains(char::is_whitespace) {
        return None;
    }
    let starts = |with: &str| {
        let start = text.get(..with.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(with))
    };
    let is_whole = starts("http://") || starts("https://");
    let url = if is_whole {
        Url::parse(text)
    } else if starts("//") {
        Url::parse(&format!("https:{text}"))
    } else {
        Url::parse(&format!("https://{text}"))
    };
    let host = url.ok()?.host_str()?.to_owned();
    if is_whole || starts("//") || starts("www.") {
        return Some(host);
    }
    // `setup.py` is the name of a file more often than one of Paraguay's.
    let (before, last) = host.rsplit_once('.')?;
    let whose = text.split(['/', '?', '#']).next()?;
    let is_plain = !before.is_empty() && !whose.contains('@');
    let is_name = last.starts_with("xn--")
        || TOP.contains(&last)
        || last.len() == 2
            && last.bytes().all(|b| b.is_ascii_lowercase())
            && !FILES.contains(&last);
    (is_plain && is_name).then_some(host)
}

/// Ends of names that are for everybody, those of two letters aside, which are countries'.
const TOP: [&str; 25] = [
    "app", "biz", "blog", "cloud", "club", "com", "dev", "edu", "gov", "info", "int", "link",
    "live", "mil", "net", "online", "org", "page", "shop", "site", "store", "tech", "top", "vip",
    "xyz",
];
/// Countries whose letters are at the end of files' names.
const FILES: [&str; 14] = [
    "ai", "cc", "cs", "gz", "hs", "js", "md", "ml", "mm", "pl", "ps", "py", "rs", "sh",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn nowhere(dest: &str) -> Option<Nowhere> {
        match judge(dest).1 {
            Goes::Nowhere(why) => Some(why),
            _ => None,
        }
    }

    fn whose(dest: &str) -> Web {
        match judge(dest) {
            (_, Goes::Web(web)) => web,
            other => panic!("{dest}: {other:?}"),
        }
    }

    #[test]
    fn web_and_mail_can_be_opened_as_they_are_written() {
        for dest in [
            "http://a.example",
            "HTTPS://A.example/B?c=d&e#f",
            "https://a.example:8080/%7Ea/(b)/中文",
            "https://[::1]/a",
            "mailto:a@b.example",
            "MailTo:a@b.example,c@d.example?subject=a%20b&BODY=x%0D%0Ay&cc=e@f.example&to=g@h.example",
            "mailto:?subject=a",
        ] {
            let (to, goes) = judge(dest);
            assert_eq!(to, dest);
            assert!(!matches!(goes, Goes::Nowhere(_)), "{dest}: {goes:?}");
        }
        assert_eq!(judge("mailto:a@b.example").1, Goes::Mail);
        assert_eq!(whose("HTTPS://A.example/B").host, "a.example");
    }

    #[test]
    fn what_is_shown_is_what_is_opened() {
        for (dest, to) in [
            ("https://a.example/\"&calc", "https://a.example/%22&calc"),
            ("https://a.example/<b>", "https://a.example/%3Cb%3E"),
            (
                "https://a.example/\u{202E}gpj",
                "https://a.example/%E2%80%AEgpj",
            ),
            (
                "https://a.example/a\u{200B}b",
                "https://a.example/a%E2%80%8Bb",
            ),
            ("https://a.example/\0", "https://a.example/%00"),
            ("https://a.example/%22", "https://a.example/%22"),
            ("mailto:\"a\"@b.example", "mailto:%22a%22@b.example"),
        ] {
            let (shown, goes) = judge(dest);
            assert_eq!(shown, to);
            assert!(
                matches!(goes, Goes::Web(_) | Goes::Mail),
                "{dest:?}: {goes:?}"
            );
        }
        // Also where it is not opened, and can only be copied.
        assert_eq!(judge("x:\"\u{202E}").0, "x:%22%E2%80%AE");
    }

    #[test]
    fn no_other_program_is_started() {
        for dest in [
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            "vbscript:a",
            "data:text/html,a",
            "file:///C:/a.txt",
            "FILE:a",
            "ms-settings:display",
            "shell:startup",
            "search-ms:query=a",
            "tel:1",
            "ftp://a.example",
            "view-source:https://a.example",
            "blob:https://a.example",
            ":a",
            // What is not quite one of ours is none of ours.
            "java\nscript:a",
            "\u{1}javascript:a",
            "http\u{200B}s://a.example",
            "\u{FEFF}https://a.example",
            " https://a.example",
            "https ://a.example",
            "h%74tps://a.example",
            "ｈttps://a.example",
            "httpſ://a.example",
            "\0http://a.example",
        ] {
            assert_eq!(nowhere(dest), Some(Nowhere::Blocked), "{dest:?}");
        }
    }

    #[test]
    fn a_file_is_not_opened_from_here() {
        for dest in [
            "",
            "a.md",
            "./a.md#b",
            "../a.md",
            "a/b:c",
            "?a:b",
            "/a",
            "//server/share",
            r"\\server\share",
            r"\\?\C:\a",
            r"\a",
            r"C:\a.exe",
            "C:/a.exe",
            "c:a.exe",
            "https%3A//a.example",
        ] {
            assert_eq!(nowhere(dest), Some(Nowhere::File), "{dest:?}");
        }
    }

    #[test]
    fn an_address_is_to_be_as_it_should() {
        for dest in [
            "https:",
            "https:a.example",
            "https:/a.example",
            "https://",
            "https:///a.example",
            "https://?a",
            "https://#a",
            "https://:80",
            "https://user@",
            r"https:\\a.example",
            r"https://a.example\@b.example",
            r"https://a.example/a\b",
            "https://a.example/a b",
            "https://a.example/a\nb",
            "https://a.example/a\u{A0}b",
            "https://a.example/a\u{3000}b",
            "https://a.example:99999",
            "https://[a]",
            "https://a%00b.example",
            "mailto:a b@c.example",
            r"mailto:a@b.example\",
            "mailto:a@b.example%0D%0ABcc:c@d.example",
            "mailto:a@b.example?subject=a%0ABcc:%20c@d.example",
        ] {
            assert_eq!(nowhere(dest), Some(Nowhere::Malformed), "{dest:?}");
        }
    }

    #[test]
    fn a_mail_is_not_begun_with_more_than_words() {
        for field in [
            "attach",
            "attachment",
            "Attach",
            "%61ttach",
            "bcc",
            "x",
            "=",
            "to%20",
        ] {
            let dest = format!("mailto:a@b.example?subject=a&{field}=C:/secret");
            assert_eq!(nowhere(&dest), Some(Nowhere::Fields), "{dest}");
        }
    }

    #[test]
    fn an_address_has_an_end() {
        let long = |n: usize| {
            let start = "https://a.example/";
            format!("{start}{}", "a".repeat(n - start.len()))
        };
        assert_eq!(nowhere(&long(2_048)), None);
        let (to, goes) = judge(&long(2_049));
        assert_eq!(to, long(2_049), "it can be copied");
        assert_eq!(goes, Goes::Nowhere(Nowhere::TooLong));
        // By what is opened, which this is longer as.
        let mut hidden = long(2_047);
        hidden.push('"');
        assert_eq!(nowhere(&hidden), Some(Nowhere::TooLong));
        let mail = format!("mailto:{}@b.example", "a".repeat(2_049));
        assert_eq!(nowhere(&mail), Some(Nowhere::TooLong));
    }

    #[test]
    fn whose_address_it_is_can_be_told_from_what_it_looks_like() {
        let web = |host: &str, is_foreign, has_login| Web {
            host: host.into(),
            is_foreign,
            has_login,
        };
        for (dest, is) in [
            ("https://a.example/@b", web("a.example", false, false)),
            (
                "https://bank.example@evil.example/",
                web("evil.example", false, true),
            ),
            (
                "https://a:b@evil.example/",
                web("evil.example", false, true),
            ),
            ("https://@evil.example/", web("evil.example", false, true)),
            // The second letter is Cyrillic.
            (
                "https://p\u{430}ypal.example",
                web("xn--pypal-4ve.example", true, false),
            ),
            (
                "https://例子.example",
                web("xn--fsqu00a.example", true, false),
            ),
            (
                "https://xn--fsqu00a.example",
                web("xn--fsqu00a.example", true, false),
            ),
            ("http://2130706433/", web("127.0.0.1", false, false)),
            ("https://%65vil.example", web("evil.example", false, false)),
            (
                "https://bank\u{200B}.example",
                web("bank.example", false, false),
            ),
        ] {
            assert_eq!(whose(dest), is, "{dest}");
        }
    }

    #[test]
    fn a_text_that_names_somebody_else_is_noticed() {
        let web = whose("https://evil.example/a");
        for text in [
            "https://bank.example",
            "HTTP://bank.example/evil.example",
            " https://bank.example/login ",
            "https://evil.example@bank.example",
            "//bank.example",
            "www.bank.example",
            "bank.com",
            "bank.com/login",
            "Bank.co.uk",
            "ba\u{200B}nk.com",
            "銀行.com",
            "bank.中国",
        ] {
            assert!(says_another(text, &web), "{text}");
        }
        for text in [
            "",
            "here",
            "https://evil.example",
            "https://www.evil.example/other",
            "see https://bank.example",
            "README.md",
            "setup.py",
            "v1.2",
            "1.2.3.4.5",
            "e.g.",
            "...",
            "someone@bank.com",
            "a/b.com",
        ] {
            assert!(!says_another(text, &web), "{text}");
        }
        assert!(!says_another("evil.com", &whose("https://www.evil.com")));
        assert!(!says_another("例子.com", &whose("https://xn--fsqu00a.com")));
    }

    #[test]
    fn a_name_in_the_same_document_is_read_as_it_is_meant() {
        for (dest, name) in [
            ("#a", "a"),
            ("#", ""),
            ("#%E4%B8%AD-a", "中-a"),
            ("#%2561", "%61"),
        ] {
            assert_eq!(judge(dest).1, Goes::Here(name.into()));
        }
    }
}
