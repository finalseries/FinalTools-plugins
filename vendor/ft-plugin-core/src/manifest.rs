//! `plugin.json`, one per plug-in, beside its `.wasm` file. It names the plug-in, the keywords that summon it in the
//! input window, the module to run and what the plug-in is allowed to reach: the files the person hands it (`files`)
//! and the domains it may send HTTP requests to (`net`). What the manifest does not list, the plug-in does not get;
//! a manifest with no `permissions` describes a plug-in that reaches nothing outside its own memory.
//!
//! Every manifest passes [`decode`] before its module is loaded, and the store shows a person the checked
//! [`Plugin`] (name, version, author, permissions) before it installs anything. The rules are strict on purpose:
//! a plug-in id is a file name and a key, a keyword is typed, an entry is opened from the plug-in's own folder and
//! nowhere else, a domain is compared with a request's host byte for byte.

use std::fmt;

use crate::url::{self, Url};
use serde::{Deserialize, Serialize};

use crate::version::Version;
use crate::API;

/// The manifest's file name in a plug-in's folder.
pub const FILE: &str = "plugin.json";
/// A manifest is a few hundred bytes; anything over this is refused unread.
pub const MAX_MANIFEST: usize = 64 * 1024;
pub const MAX_ID: usize = 64;
pub const MAX_NAME: usize = 64;
pub const MAX_AUTHOR: usize = 64;
pub const MAX_DESCRIPTION: usize = 512;
pub const MAX_KEYWORDS: usize = 8;
pub const MAX_KEYWORD: usize = 32;
pub const MAX_FILE_NAME: usize = 128;
pub const MAX_DOMAINS: usize = 16;
pub const MAX_DOMAIN: usize = 253;

/// The file as written.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// The host API the plug-in was built against ([`crate::API`]).
    pub api: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    #[serde(default)]
    pub description: String,
    pub keywords: Vec<String>,
    /// The `.wasm` file in the plug-in's folder.
    pub entry: String,
    #[serde(default)]
    pub permissions: Permissions,
    /// A `.png` in the plug-in's folder, for the store and the result rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Permissions {
    #[serde(default)]
    pub files: Vec<FileAccess>,
    #[serde(default)]
    pub net: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileAccess {
    /// Read the files the person dropped on the plug-in's panel or chose for it; nothing else.
    Read,
    /// Write an output file to a place the person agreed to; nothing else.
    Write,
}

/// A manifest that passed: what the host loads, what the store shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plugin {
    pub api: u32,
    pub id: String,
    pub name: String,
    pub version: Version,
    pub author: String,
    pub description: String,
    pub keywords: Vec<String>,
    pub entry: String,
    pub files: Files,
    /// Exact host names, lower case, in the manifest's order.
    pub net: Vec<String>,
    pub icon: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Files {
    pub read: bool,
    pub write: bool,
}

impl Plugin {
    /// Whether the plug-in may send a request to `url`: an address by [`plugin_url`] whose host is one of the
    /// manifest's domains byte for byte (no sub-domains, no wildcards).
    pub fn allows_url(&self, url: &str) -> bool {
        plugin_url(url).is_some_and(|u| self.net.contains(&u.host))
    }

    /// The manifest this plug-in decodes from again.
    pub fn to_manifest(&self) -> Manifest {
        let mut files = Vec::new();
        if self.files.read {
            files.push(FileAccess::Read);
        }
        if self.files.write {
            files.push(FileAccess::Write);
        }
        Manifest {
            api: self.api,
            id: self.id.clone(),
            name: self.name.clone(),
            version: self.version.to_string(),
            author: self.author.clone(),
            description: self.description.clone(),
            keywords: self.keywords.clone(),
            entry: self.entry.clone(),
            permissions: Permissions { files, net: self.net.clone() },
            icon: self.icon.clone(),
        }
    }
}

/// An address a plug-in may ask for, read by the parser the update module sends with ([`crate::url`]): `https`
/// only, no port written, no user name, no fragment, nothing outside printable ASCII, and a host by [`is_domain`]'s
/// rules in lower case. The host is compared with the manifest's list; the path and query are checked for shape
/// only.
pub fn plugin_url(text: &str) -> Option<Url> {
    let u = url::parse(text)?;
    (u.secure && u.port.is_none() && is_domain(&u.host) && !u.host.bytes().any(|b| b.is_ascii_uppercase())).then_some(u)
}

/// Whether `name`'s stem (before the first dot, trailing spaces and dots dropped) is a name Windows gives a device
/// whatever the folder and extension: `CON`, `PRN`, `AUX`, `NUL`, `COM0` to `COM9`, `LPT0` to `LPT9`, and the
/// console's `CONIN$` and `CONOUT$`, in any letter case, with the superscript digits `¹`, `²`, `³` counting as digits.
/// Such a name is never a plug-in's id, entry, icon or output file.
pub fn is_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end_matches([' ', '.']);
    let upper: String = stem
        .chars()
        .map(|c| match c {
            '\u{b9}' => '1',
            '\u{b2}' => '2',
            '\u{b3}' => '3',
            c => c.to_ascii_uppercase(),
        })
        .collect();
    match upper.as_str() {
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" => true,
        s if s.len() == 4 && (s.starts_with("COM") || s.starts_with("LPT")) => s.as_bytes()[3].is_ascii_digit(),
        _ => false,
    }
}

/// A host name as the manifest writes it: ASCII letters, digits and hyphens in labels of 1 to 63 joined by dots,
/// no label starting or ending with a hyphen, at least two labels, the last one not all digits, at most 253 bytes.
/// Upper-case letters are accepted here and refused by [`decode`], which wants the manifest to carry the form the
/// host compares with.
pub fn is_domain(s: &str) -> bool {
    if s.is_empty() || s.len() > MAX_DOMAIN {
        return false;
    }
    let labels: Vec<&str> = s.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    let label_ok = |l: &str| {
        !l.is_empty() && l.len() <= 63 && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') && !l.starts_with('-') && !l.ends_with('-')
    };
    labels.iter().all(|l| label_ok(l)) && !labels[labels.len() - 1].bytes().all(|b| b.is_ascii_digit())
}

/// A plug-in id: 1 to 64 of `a-z`, `0-9` and `-`, starting with a letter, not ending with `-`, no `--`, not a
/// device name. It names the plug-in's folder and keys every record about it.
pub fn is_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_ID
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && s.as_bytes()[0].is_ascii_lowercase()
        && !s.ends_with('-')
        && !s.contains("--")
        && !is_device_name(s)
}

/// A file inside the plug-in's folder and nowhere else: 1 to 128 bytes of ASCII letters, digits, `.`, `_` and `-`,
/// not starting with `.`, not a device name, ending with `.<ext>`.
pub fn is_plain_file(s: &str, ext: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_FILE_NAME
        && !s.starts_with('.')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
        && s.len() > ext.len() + 1
        && s.ends_with(ext)
        && s.as_bytes()[s.len() - ext.len() - 1] == b'.'
        && !is_device_name(s)
}

/// A keyword as typed in the input window: 1 to 32 characters, no white space, no control character. Any script.
pub fn is_keyword(s: &str) -> bool {
    let n = s.chars().count();
    (1..=MAX_KEYWORD).contains(&n) && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// A name, an author or a description: no control character, no white space at either end, at most `max` characters.
fn is_text(s: &str, max: usize, required: bool) -> bool {
    let n = s.chars().count();
    (!required || n > 0) && n <= max && !s.chars().any(char::is_control) && s.trim() == s
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Longer than [`MAX_MANIFEST`].
    TooLong,
    /// Not the JSON object of a manifest.
    Json,
    /// A required field is not there.
    Missing(String),
    /// Built against a host API this build does not speak.
    Api(u32),
    Id,
    Name,
    Version,
    Author,
    Description,
    /// None, too many, or a repeat.
    Keywords,
    Keyword(String),
    Entry,
    /// A repeated `files` entry.
    Files,
    /// Too many, a repeat, or not a lower-case host name.
    Domain(String),
    Icon,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::TooLong => write!(f, "plugin.json is longer than {MAX_MANIFEST} bytes"),
            Refusal::Json => write!(f, "plugin.json is not the JSON object of a manifest"),
            Refusal::Missing(field) => write!(f, "plugin.json has no {field}"),
            Refusal::Api(n) => write!(f, "the plug-in needs host API {n}; this build speaks {API}"),
            Refusal::Id => write!(f, "id is not 1 to {MAX_ID} of a-z, 0-9 and single hyphens starting with a letter"),
            Refusal::Name => write!(f, "name is empty, longer than {MAX_NAME} characters, or has control characters or outer spaces"),
            Refusal::Version => write!(f, "version is not MAJOR.MINOR.PATCH"),
            Refusal::Author => write!(f, "author is empty, longer than {MAX_AUTHOR} characters, or has control characters or outer spaces"),
            Refusal::Description => write!(f, "description is longer than {MAX_DESCRIPTION} characters or has control characters or outer spaces"),
            Refusal::Keywords => write!(f, "keywords must be 1 to {MAX_KEYWORDS} distinct entries"),
            Refusal::Keyword(k) => write!(f, "keyword {k:?} is not 1 to {MAX_KEYWORD} characters without spaces"),
            Refusal::Entry => write!(f, "entry is not a plain .wasm file name"),
            Refusal::Files => write!(f, "permissions.files repeats an entry"),
            Refusal::Domain(d) => write!(f, "permissions.net entry {d:?} is not a distinct lower-case host name, or there are more than {MAX_DOMAINS}"),
            Refusal::Icon => write!(f, "icon is not a plain .png file name"),
        }
    }
}

impl std::error::Error for Refusal {}

pub fn encode(m: &Manifest) -> String {
    serde_json::to_string_pretty(m).unwrap_or_default()
}

/// The whole check: the text is a manifest and every field is as it must be.
pub fn decode(text: &str) -> Result<Plugin, Refusal> {
    if text.len() > MAX_MANIFEST {
        return Err(Refusal::TooLong);
    }
    let m: Manifest = serde_json::from_str(text).map_err(|e| {
        // serde's own words for a field that is not there: "missing field `name`".
        let text = e.to_string();
        match text.strip_prefix("missing field `").and_then(|r| r.split_once('`')) {
            Some((field, _)) => Refusal::Missing(field.to_string()),
            None => Refusal::Json,
        }
    })?;
    check(&m)
}

pub fn check(m: &Manifest) -> Result<Plugin, Refusal> {
    if m.api != API {
        return Err(Refusal::Api(m.api));
    }
    if !is_id(&m.id) {
        return Err(Refusal::Id);
    }
    if !is_text(&m.name, MAX_NAME, true) {
        return Err(Refusal::Name);
    }
    let version = Version::parse(&m.version).ok_or(Refusal::Version)?;
    if !is_text(&m.author, MAX_AUTHOR, true) {
        return Err(Refusal::Author);
    }
    if !is_text(&m.description, MAX_DESCRIPTION, false) {
        return Err(Refusal::Description);
    }
    if m.keywords.is_empty() || m.keywords.len() > MAX_KEYWORDS || repeats(&m.keywords) {
        return Err(Refusal::Keywords);
    }
    if let Some(k) = m.keywords.iter().find(|k| !is_keyword(k)) {
        return Err(Refusal::Keyword(k.clone()));
    }
    if !is_plain_file(&m.entry, "wasm") {
        return Err(Refusal::Entry);
    }
    let files = Files {
        read: m.permissions.files.contains(&FileAccess::Read),
        write: m.permissions.files.contains(&FileAccess::Write),
    };
    if m.permissions.files.len() != usize::from(files.read) + usize::from(files.write) {
        return Err(Refusal::Files);
    }
    if m.permissions.net.len() > MAX_DOMAINS {
        return Err(Refusal::Domain(m.permissions.net[MAX_DOMAINS].clone()));
    }
    for (i, d) in m.permissions.net.iter().enumerate() {
        if !is_domain(d) || d.bytes().any(|b| b.is_ascii_uppercase()) || m.permissions.net[..i].contains(d) {
            return Err(Refusal::Domain(d.clone()));
        }
    }
    if let Some(icon) = &m.icon {
        if !is_plain_file(icon, "png") {
            return Err(Refusal::Icon);
        }
    }
    Ok(Plugin {
        api: m.api,
        id: m.id.clone(),
        name: m.name.clone(),
        version,
        author: m.author.clone(),
        description: m.description.clone(),
        keywords: m.keywords.clone(),
        entry: m.entry.clone(),
        files,
        net: m.permissions.net.clone(),
        icon: m.icon.clone(),
    })
}

fn repeats(items: &[String]) -> bool {
    items.iter().enumerate().any(|(i, k)| items[..i].contains(k))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good() -> Manifest {
        Manifest {
            api: API,
            id: "echo".into(),
            name: "Echo".into(),
            version: "0.1.0".into(),
            author: "FinalTools".into(),
            description: "Shows the files you drop on it.".into(),
            keywords: vec!["echo".into(), "回声".into()],
            entry: "echo.wasm".into(),
            permissions: Permissions { files: vec![FileAccess::Read], net: vec!["api.example.com".into()] },
            icon: Some("icon.png".into()),
        }
    }

    #[test]
    fn a_good_manifest_round_trips_through_text_and_back() {
        let p = decode(&encode(&good())).unwrap();
        assert_eq!(p.id, "echo");
        assert_eq!(p.version, Version { major: 0, minor: 1, patch: 0 });
        assert_eq!(p.files, Files { read: true, write: false });
        assert_eq!(p.net, vec!["api.example.com".to_string()]);
        assert_eq!(p.to_manifest(), good());
    }

    #[test]
    fn the_smallest_manifest_has_no_permissions_and_no_icon() {
        let text = r#"{"api":1,"id":"a","name":"A","version":"1.0.0","author":"B","keywords":["a"],"entry":"a.wasm"}"#;
        let p = decode(text).unwrap();
        assert_eq!(p.files, Files::default());
        assert!(p.net.is_empty());
        assert_eq!(p.icon, None);
        assert_eq!(p.description, "");
    }

    #[test]
    fn unknown_fields_are_ignored_and_missing_ones_refused() {
        let text = r#"{"api":1,"id":"a","name":"A","version":"1.0.0","author":"B","keywords":["a"],"entry":"a.wasm","later":true}"#;
        assert!(decode(text).is_ok());
        assert_eq!(decode(r#"{"api":1,"id":"a"}"#), Err(Refusal::Missing("name".into())));
        assert_eq!(decode(r#"{"id":"a","name":"A","version":"1.0.0","author":"B","keywords":["a"]}"#), Err(Refusal::Missing("api".into())));
        assert_eq!(decode(r#"{"api":"1","id":"a","name":"A","version":"1.0.0","author":"B","keywords":["a"],"entry":"a.wasm"}"#), Err(Refusal::Json));
        assert_eq!(decode("[]"), Err(Refusal::Json));
        assert_eq!(decode(""), Err(Refusal::Json));
        assert_eq!(decode(&" ".repeat(MAX_MANIFEST + 1)), Err(Refusal::TooLong));
    }

    #[test]
    fn another_host_api_is_refused_by_number() {
        let m = Manifest { api: 2, ..good() };
        assert_eq!(check(&m), Err(Refusal::Api(2)));
        let m = Manifest { api: 0, ..good() };
        assert_eq!(check(&m), Err(Refusal::Api(0)));
    }

    #[test]
    fn ids_are_lower_case_hyphenated_words() {
        for ok in ["a", "tinyimg", "unit-convert", "x1-2-3", &"a".repeat(MAX_ID)] {
            assert!(is_id(ok), "{ok:?}");
        }
        for bad in ["", "Echo", "1abc", "-a", "a-", "a--b", "a_b", "a.b", "a b", "回声", "con", "nul", "aux", "prn", "com1", "lpt9", "com0", &"a".repeat(MAX_ID + 1)] {
            assert!(!is_id(bad), "{bad:?}");
            assert_eq!(check(&Manifest { id: bad.into(), ..good() }), Err(Refusal::Id));
        }
    }

    #[test]
    fn names_and_authors_are_trimmed_single_line_text() {
        for bad in ["", " Echo", "Echo ", "Ec\tho", "Ec\nho", &"回".repeat(MAX_NAME + 1)] {
            assert_eq!(check(&Manifest { name: bad.into(), ..good() }), Err(Refusal::Name), "{bad:?}");
            assert_eq!(check(&Manifest { author: bad.into(), ..good() }), Err(Refusal::Author), "{bad:?}");
        }
        assert!(check(&Manifest { name: "回".repeat(MAX_NAME), ..good() }).is_ok());
        assert_eq!(check(&Manifest { description: "a\nb".into(), ..good() }), Err(Refusal::Description));
        assert_eq!(check(&Manifest { description: "a".repeat(MAX_DESCRIPTION + 1), ..good() }), Err(Refusal::Description));
        assert!(check(&Manifest { description: String::new(), ..good() }).is_ok());
    }

    #[test]
    fn versions_follow_the_release_form() {
        assert_eq!(check(&Manifest { version: "1.0".into(), ..good() }), Err(Refusal::Version));
        assert_eq!(check(&Manifest { version: "v1.0.0".into(), ..good() }), Err(Refusal::Version));
    }

    #[test]
    fn keywords_are_one_to_eight_distinct_words_of_any_script() {
        let kw = |v: &[&str]| check(&Manifest { keywords: v.iter().map(|s| s.to_string()).collect(), ..good() });
        assert!(kw(&["tr", "翻译", "TR"]).is_ok());
        assert_eq!(kw(&[]), Err(Refusal::Keywords));
        assert_eq!(kw(&["a", "b", "c", "d", "e", "f", "g", "h", "i"]), Err(Refusal::Keywords));
        assert_eq!(kw(&["a", "a"]), Err(Refusal::Keywords));
        assert_eq!(kw(&["ok", ""]), Err(Refusal::Keyword("".into())));
        assert_eq!(kw(&["a b"]), Err(Refusal::Keyword("a b".into())));
        assert_eq!(kw(&["a\u{3000}"]), Err(Refusal::Keyword("a\u{3000}".into())));
        assert_eq!(kw(&["a\u{1}"]), Err(Refusal::Keyword("a\u{1}".into())));
        let long = "k".repeat(MAX_KEYWORD + 1);
        assert_eq!(kw(&[&long]), Err(Refusal::Keyword(long.clone())));
        assert!(kw(&[&"k".repeat(MAX_KEYWORD)]).is_ok());
    }

    #[test]
    fn the_entry_and_the_icon_are_plain_file_names_in_the_plug_ins_folder() {
        for ok in ["echo.wasm", "my-plugin_1.wasm", "a.b.wasm", "console.wasm", "com.wasm", "lpt.wasm", "nul2.wasm"] {
            assert!(is_plain_file(ok, "wasm"), "{ok:?}");
        }
        for bad in ["", ".wasm", ".echo.wasm", "echo.WASM", "echo.wasm ", "sub/echo.wasm", "sub\\echo.wasm", "..\\echo.wasm", "C:echo.wasm", "回声.wasm", "echo.png", "con.wasm", "NUL.wasm", "Com1.wasm", "lpt9.x.wasm"] {
            assert!(!is_plain_file(bad, "wasm"), "{bad:?}");
            assert_eq!(check(&Manifest { entry: bad.into(), ..good() }), Err(Refusal::Entry), "{bad:?}");
        }
        assert_eq!(check(&Manifest { entry: format!("{}.wasm", "a".repeat(MAX_FILE_NAME - 4)), ..good() }), Err(Refusal::Entry));
        assert!(check(&Manifest { entry: format!("{}.wasm", "a".repeat(MAX_FILE_NAME - 5)), ..good() }).is_ok());
        assert_eq!(check(&Manifest { icon: Some("icon.jpg".into()), ..good() }), Err(Refusal::Icon));
        assert_eq!(check(&Manifest { icon: Some("nul.png".into()), ..good() }), Err(Refusal::Icon));
        assert_eq!(check(&Manifest { icon: Some("../icon.png".into()), ..good() }), Err(Refusal::Icon));
    }

    #[test]
    fn file_permissions_are_a_set() {
        let files = |v: Vec<FileAccess>| check(&Manifest { permissions: Permissions { files: v, net: vec![] }, ..good() });
        assert_eq!(files(vec![]).unwrap().files, Files::default());
        assert_eq!(files(vec![FileAccess::Write, FileAccess::Read]).unwrap().files, Files { read: true, write: true });
        assert_eq!(files(vec![FileAccess::Read, FileAccess::Read]), Err(Refusal::Files));
        assert_eq!(serde_json::from_str::<Permissions>(r#"{"files":["execute"]}"#).ok(), None);
    }

    #[test]
    fn domains_are_distinct_lower_case_host_names() {
        let net = |v: &[&str]| check(&Manifest { permissions: Permissions { files: vec![], net: v.iter().map(|s| s.to_string()).collect() }, ..good() });
        assert!(net(&["api.tinify.com", "example.org", "a-b.c-d.io", "xn--fiqs8s.cn"]).is_ok());
        for bad in ["", "localhost", "API.tinify.com", "https://api.tinify.com", "api.tinify.com/", "api.tinify.com:443", "-a.com", "a-.com", "a..com", ".a.com", "a.com.", "1.2.3.4", "a_b.com", "api.tinify.com "] {
            assert_eq!(net(&[bad]), Err(Refusal::Domain(bad.into())), "{bad:?}");
        }
        assert_eq!(net(&["a.com", "a.com"]), Err(Refusal::Domain("a.com".into())));
        let many: Vec<String> = (0..=MAX_DOMAINS).map(|i| format!("d{i}.com")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert_eq!(net(&many), Err(Refusal::Domain(format!("d{MAX_DOMAINS}.com"))));
        assert!(net(&many[..MAX_DOMAINS]).is_ok());
        let label = "a".repeat(63);
        assert!(is_domain(&format!("{label}.com")));
        assert!(!is_domain(&format!("{label}a.com")));
        let long = format!("{}.{}.{}.{}.com", label, label, label, "b".repeat(57));
        assert_eq!(long.len(), MAX_DOMAIN);
        assert!(is_domain(&long));
        assert!(!is_domain(&format!("a{long}")));
    }

    #[test]
    fn device_names_are_known_in_every_spelling_windows_takes() {
        for d in ["CON", "con", "Con", "PRN", "AUX", "NUL", "COM1", "com9", "LPT1", "lpt0", "COM\u{b9}", "LPT\u{b2}", "con.png", "NUL.tar.gz", "com1 ", "nul.", "aux .", "CONIN$", "conout$.txt"] {
            assert!(is_device_name(d), "{d:?}");
        }
        for ok in ["", "console", "con1", "com", "com10", "lpt", "lptx", "nul2", "a.con", "con-", "conin", "clock$"] {
            assert!(!is_device_name(ok), "{ok:?}");
        }
    }

    #[test]
    fn a_url_is_allowed_only_to_a_listed_host_over_https() {
        let p = check(&good()).unwrap();
        assert!(p.allows_url("https://api.example.com/shrink"));
        assert!(p.allows_url("https://api.example.com"));
        assert!(p.allows_url("https://api.example.com?x=1"));
        assert!(!p.allows_url("https://api.example.com#top"), "a fragment never goes on the wire");
        for bad in [
            "http://api.example.com/",
            "https://API.example.com/",
            "https://api.example.com:443/",
            "https://user@api.example.com/",
            "https://api.example.com.evil.net/",
            "https://sub.api.example.com/",
            "https://example.com/",
            "https:///api.example.com",
            "api.example.com",
            "",
            "https://api.example.com/\r\nHost: evil.com",
            "https://api.example.com#.evil.com:8443/",
            "https://api.example.com/x#top",
            "https://api.example.com/a b",
            "https://api.example.com/\u{0}",
        ] {
            assert!(!p.allows_url(bad), "{bad:?}");
        }
        assert!(p.allows_url("https://api.example.com?@evil.com"), "the query is not the host");
        assert_eq!(plugin_url("https://a.b/c").map(|u| (u.host, u.path)), Some(("a.b".into(), "/c".into())));
        assert_eq!(plugin_url("https://a.b").map(|u| u.path), Some("/".into()));
        assert_eq!(plugin_url("https://a.b@c.d/"), None);
        assert_eq!(plugin_url("https://a.b:443/"), None);
        assert_eq!(plugin_url("http://a.b/"), None);
    }
}
