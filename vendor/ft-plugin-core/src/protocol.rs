//! The messages between the host and a plug-in. The host speaks first ([`ToPlugin::Open`]) and last
//! ([`ToPlugin::Close`]); in between, every message the host sends is something that happened (text typed, a
//! component used, a request answered), and every message the plug-in sends is a whole new interface tree or a
//! request the host carries out or refuses. A plug-in never reaches a file, the network or the screen except by
//! sending one of these; that is the whole of the sandbox's surface, and the engine crate enforces it.
//!
//! **Serialisation.** Each message is one JSON object (`serde_json`, already in the lockfile; no new dependency).
//! The reasons: the manifest and every settings file of the program are JSON already, so plug-in authors learn one
//! form; a message is self-describing, so a field added later is ignored by an older plug-in and omitted by an older
//! plug-in is defaulted by the host, and [`crate::API`] moves only for a change that cannot be read that way; a
//! message is small (a tree of a panel, an event, a request) and is sent when a person does something, so its
//! encoding cost does not show; and a JSON message can be read in a log or a test as it is. Bulk bytes never go
//! inside the JSON: a file's contents, an HTTP body, a picture travel as the **payload** of the frame that carries
//! the message ([`crate::wire`]), raw, so nothing is base64-ed and nothing is copied twice.
//!
//! **Requests.** A plug-in numbers each request it makes ([`RequestId`], its own choice, distinct among the requests
//! still open); the host's answer names the same number. Files are named by [`FileId`]s the host issues when files
//! are dropped; the plug-in never sees a path. Pictures a plug-in sends are named by [`PictureId`]s of its own choice.

use serde::{Deserialize, Serialize};

use crate::ui::{Event, Tree};

/// A plug-in's own number for a request; the host echoes it in the answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RequestId(pub u32);

/// A file the person handed the plug-in, as the host numbers it. Good from the event that delivered it until the
/// plug-in is closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FileId(pub u32);

/// A picture the plug-in sent, as the plug-in numbers it. Sending the same number again replaces the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PictureId(pub u32);

/// Host to plug-in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToPlugin {
    /// The first message: the person summoned the plug-in (typed its keyword and chose it). `api` is the host's
    /// [`crate::API`]. The plug-in answers with its first tree.
    Open { api: u32 },
    /// What the person typed after the keyword in the input window, whole, after each change.
    Input { text: String },
    /// The person used a component.
    Event { event: Event },
    /// The answer to a `Read`: with `Data`, the frame's payload is the file's bytes.
    File { request: RequestId, outcome: FileOutcome },
    /// The answer to a `Write`.
    Written { request: RequestId, outcome: WriteOutcome },
    /// The answer to an `Http` request: with `Response`, the frame's payload is the body.
    Http { request: RequestId, outcome: HttpOutcome },
    /// The last message: the panel is closing. The plug-in is unloaded after this whatever it answers.
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FileOutcome {
    /// The payload holds the whole file.
    Data { size: u64 },
    /// The manifest does not grant `files: read`.
    Refused,
    /// No file by that id, or the file is gone since it was dropped.
    Missing,
    /// Larger than the host's limit.
    TooLarge { size: u64 },
    /// It could not be read.
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WriteOutcome {
    /// Written under this name (the one asked for, or the host's variant of it when that name was taken).
    Written { name: String },
    /// The manifest does not grant `files: write`.
    Refused,
    /// The person did not agree to the place.
    Declined,
    /// Larger than the host's limit.
    TooLarge,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HttpOutcome {
    /// The server answered; the payload holds the body, whatever the status.
    Response { status: u16, headers: Vec<Header> },
    /// The address is not `https` to a host the manifest lists.
    Refused,
    /// No connection, no name, or the host's time limit passed.
    Unreachable,
    /// The body is larger than the host's limit.
    TooLarge,
}

/// One HTTP header, as sent or as received.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    pub name: String,
    pub value: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Method {
    Get,
    Post,
    Put,
}

/// Plug-in to host.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FromPlugin {
    /// The panel's whole interface, replacing the one before.
    Ui { tree: Tree },
    /// Read a file the person handed over; answered by `File`.
    Read { request: RequestId, file: FileId },
    /// Write the frame's payload as a file named `name` (a plain file name; the host chooses the folder the person
    /// agreed to, next to `beside` when the person's setting says so); answered by `Written`.
    Write {
        request: RequestId,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        beside: Option<FileId>,
    },
    /// Send an HTTPS request; the frame's payload is the body (empty for `GET`). Answered by `Http`.
    Http {
        request: RequestId,
        method: Method,
        url: String,
        #[serde(default)]
        headers: Vec<Header>,
    },
    /// The frame's payload is an encoded image (PNG, JPEG, GIF, BMP or WebP; the host decodes) to show as
    /// [`crate::ui::Picture::Sent`] with this id.
    Picture { picture: PictureId },
    /// A line the host shows the person outside the panel (the input window's notice).
    Notify {
        text: String,
        #[serde(default)]
        level: Level,
    },
    /// The plug-in is done; the host closes the panel and unloads it.
    Close,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    #[default]
    Info,
    Warning,
    Error,
}

/// Characters in a notice.
pub const MAX_NOTICE: usize = 256;
/// Characters in a URL.
pub const MAX_URL: usize = 2_048;
/// Headers on one request.
pub const MAX_HEADERS: usize = 32;
/// Characters in a header's name or value.
pub const MAX_HEADER: usize = 4_096;
/// Characters in a file name a plug-in asks to write.
pub const MAX_WRITE_NAME: usize = 128;

/// Why a plug-in's message is refused; the plug-in is stopped for any of these.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    Tree(crate::ui::Fault),
    /// Not a plain file name: empty, too long, starting with a dot, or with a character outside letters, digits,
    /// spaces, `.`, `_`, `-` and `()`, or a path separator.
    WriteName,
    /// Longer than [`MAX_URL`], or not `https://`.
    Url,
    /// Too many, or a name or value outside printable ASCII or over [`MAX_HEADER`].
    Header,
    /// Over [`MAX_NOTICE`] or with a control character.
    Notice,
    /// A payload where none belongs, or none where one belongs (a `Write`, a `Picture`).
    Payload,
}

/// A file name a plug-in may ask the host to write: any script's letters and digits, spaces inside, `.`, `_`, `-`,
/// `(` and `)`, not starting with a dot or a space, not ending with a space or a dot, 1 to 128 characters.
pub fn is_write_name(s: &str) -> bool {
    let n = s.chars().count();
    (1..=MAX_WRITE_NAME).contains(&n)
        && !s.starts_with(['.', ' '])
        && !s.ends_with([' ', '.'])
        && s.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-' | '(' | ')'))
}

fn header_ok(h: &Header) -> bool {
    let token = |s: &str| !s.is_empty() && s.len() <= MAX_HEADER && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let value = |s: &str| s.len() <= MAX_HEADER && s.bytes().all(|b| (0x20..0x7f).contains(&b));
    token(&h.name) && value(&h.value)
}

impl FromPlugin {
    /// The shape check the host runs before it acts on a message: the tree's limits, the names, the addresses, and
    /// whether the frame carried a payload where one belongs. Permissions (`files`, `net`) are the host's check
    /// against the manifest; they are answered with `Refused`, not with a fault, so a plug-in can show the person
    /// why.
    pub fn check(&self, payload_len: usize) -> Result<(), Fault> {
        let payload_expected = matches!(self, FromPlugin::Write { .. } | FromPlugin::Picture { .. } | FromPlugin::Http { .. });
        if !payload_expected && payload_len > 0 {
            return Err(Fault::Payload);
        }
        match self {
            FromPlugin::Ui { tree } => tree.check().map_err(Fault::Tree),
            FromPlugin::Read { .. } | FromPlugin::Close => Ok(()),
            FromPlugin::Write { name, .. } => {
                if !is_write_name(name) {
                    return Err(Fault::WriteName);
                }
                (payload_len > 0).then_some(()).ok_or(Fault::Payload)
            }
            FromPlugin::Http { url, headers, method, .. } => {
                if url.len() > MAX_URL || crate::manifest::url_host(url).is_none() {
                    return Err(Fault::Url);
                }
                if headers.len() > MAX_HEADERS || !headers.iter().all(header_ok) {
                    return Err(Fault::Header);
                }
                if *method == Method::Get && payload_len > 0 {
                    return Err(Fault::Payload);
                }
                Ok(())
            }
            FromPlugin::Picture { .. } => (payload_len > 0).then_some(()).ok_or(Fault::Payload),
            FromPlugin::Notify { text, .. } => {
                let ok = text.chars().count() <= MAX_NOTICE && !text.chars().any(char::is_control);
                ok.then_some(()).ok_or(Fault::Notice)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{Kind, Node};

    fn tree() -> Tree {
        Tree { root: Node { id: "root".into(), kind: Kind::Divider } }
    }

    #[test]
    fn host_messages_are_tagged_json_objects() {
        let open = serde_json::to_string(&ToPlugin::Open { api: crate::API }).unwrap();
        assert_eq!(open, r#"{"type":"open","api":1}"#);
        assert_eq!(serde_json::to_string(&ToPlugin::Close).unwrap(), r#"{"type":"close"}"#);
        let file = ToPlugin::File { request: RequestId(3), outcome: FileOutcome::Data { size: 10 } };
        assert_eq!(serde_json::to_string(&file).unwrap(), r#"{"type":"file","request":3,"outcome":{"kind":"data","size":10}}"#);
        let ev: ToPlugin = serde_json::from_str(r#"{"type":"event","event":{"kind":"clicked","id":"go"}}"#).unwrap();
        assert_eq!(ev, ToPlugin::Event { event: Event::Clicked { id: "go".into() } });
        let http: ToPlugin = serde_json::from_str(r#"{"type":"http","request":1,"outcome":{"kind":"response","status":200,"headers":[{"name":"Content-Type","value":"image/png"}]}}"#).unwrap();
        assert_eq!(http, ToPlugin::Http { request: RequestId(1), outcome: HttpOutcome::Response { status: 200, headers: vec![Header { name: "Content-Type".into(), value: "image/png".into() }] } });
        assert!(serde_json::from_str::<ToPlugin>(r#"{"type":"reboot"}"#).is_err());
    }

    #[test]
    fn plug_in_messages_round_trip_and_default_their_optional_fields() {
        let msgs = vec![
            FromPlugin::Ui { tree: tree() },
            FromPlugin::Read { request: RequestId(1), file: FileId(2) },
            FromPlugin::Write { request: RequestId(2), name: "a (compressed).png".into(), beside: Some(FileId(2)) },
            FromPlugin::Http { request: RequestId(3), method: Method::Post, url: "https://api.example.com/shrink".into(), headers: vec![Header { name: "Authorization".into(), value: "Basic x".into() }] },
            FromPlugin::Picture { picture: PictureId(1) },
            FromPlugin::Notify { text: "done".into(), level: Level::Warning },
            FromPlugin::Close,
        ];
        for m in msgs {
            let text = serde_json::to_string(&m).unwrap();
            assert_eq!(serde_json::from_str::<FromPlugin>(&text).unwrap(), m, "{text}");
        }
        let w: FromPlugin = serde_json::from_str(r#"{"type":"write","request":1,"name":"out.png"}"#).unwrap();
        assert_eq!(w, FromPlugin::Write { request: RequestId(1), name: "out.png".into(), beside: None });
        let h: FromPlugin = serde_json::from_str(r#"{"type":"http","request":1,"method":"GET","url":"https://a.b/"}"#).unwrap();
        assert_eq!(h, FromPlugin::Http { request: RequestId(1), method: Method::Get, url: "https://a.b/".into(), headers: vec![] });
        let n: FromPlugin = serde_json::from_str(r#"{"type":"notify","text":"hi"}"#).unwrap();
        assert_eq!(n, FromPlugin::Notify { text: "hi".into(), level: Level::Info });
    }

    #[test]
    fn a_payload_belongs_to_writes_pictures_and_request_bodies_only() {
        assert_eq!(FromPlugin::Ui { tree: tree() }.check(0), Ok(()));
        assert_eq!(FromPlugin::Ui { tree: tree() }.check(1), Err(Fault::Payload));
        assert_eq!(FromPlugin::Close.check(1), Err(Fault::Payload));
        assert_eq!(FromPlugin::Read { request: RequestId(1), file: FileId(1) }.check(1), Err(Fault::Payload));
        let write = FromPlugin::Write { request: RequestId(1), name: "a.png".into(), beside: None };
        assert_eq!(write.check(0), Err(Fault::Payload));
        assert_eq!(write.check(1), Ok(()));
        assert_eq!(FromPlugin::Picture { picture: PictureId(1) }.check(0), Err(Fault::Payload));
        assert_eq!(FromPlugin::Picture { picture: PictureId(1) }.check(1), Ok(()));
        let http = |m: Method| FromPlugin::Http { request: RequestId(1), method: m, url: "https://a.b/".into(), headers: vec![] };
        assert_eq!(http(Method::Get).check(0), Ok(()));
        assert_eq!(http(Method::Get).check(1), Err(Fault::Payload));
        assert_eq!(http(Method::Post).check(0), Ok(()));
        assert_eq!(http(Method::Post).check(1), Ok(()));
        assert_eq!(http(Method::Put).check(1), Ok(()));
    }

    #[test]
    fn a_bad_tree_is_the_trees_fault() {
        let bad = Tree { root: Node { id: String::new(), kind: Kind::Divider } };
        assert_eq!(FromPlugin::Ui { tree: bad }.check(0), Err(Fault::Tree(crate::ui::Fault::Id(String::new()))));
    }

    #[test]
    fn write_names_are_plain_file_names_in_any_script() {
        for ok in ["a.png", "图片 (已压缩).png", "report_2026-12-18.txt", "noext", &"a".repeat(MAX_WRITE_NAME)] {
            assert!(is_write_name(ok), "{ok:?}");
        }
        for bad in ["", ".hidden", " a.png", "a.png ", "a.png.", "a/b.png", "a\\b.png", "C:a.png", "a:b", "a*b", "a?b", "a\"b", "a<b", "a|b", "a\nb", "..", &"a".repeat(MAX_WRITE_NAME + 1)] {
            assert!(!is_write_name(bad), "{bad:?}");
            assert_eq!(FromPlugin::Write { request: RequestId(1), name: bad.into(), beside: None }.check(1), Err(Fault::WriteName), "{bad:?}");
        }
    }

    #[test]
    fn urls_are_https_and_headers_are_printable_ascii() {
        let http = |url: &str, headers: Vec<(&str, &str)>| FromPlugin::Http {
            request: RequestId(1),
            method: Method::Get,
            url: url.into(),
            headers: headers.into_iter().map(|(n, v)| Header { name: n.into(), value: v.into() }).collect(),
        }
        .check(0);
        assert_eq!(http("https://api.example.com/v1?x=1", vec![("Accept", "image/png"), ("X-Empty", "")]), Ok(()));
        assert_eq!(http("http://api.example.com/", vec![]), Err(Fault::Url));
        assert_eq!(http("https://user@api.example.com/", vec![]), Err(Fault::Url));
        assert_eq!(http("", vec![]), Err(Fault::Url));
        assert_eq!(http(&format!("https://a.b/{}", "x".repeat(MAX_URL)), vec![]), Err(Fault::Url));
        assert_eq!(http("https://a.b/", vec![("", "x")]), Err(Fault::Header));
        assert_eq!(http("https://a.b/", vec![("Content Type", "x")]), Err(Fault::Header));
        assert_eq!(http("https://a.b/", vec![("X", "a\r\nInjected: yes")]), Err(Fault::Header));
        assert_eq!(http("https://a.b/", vec![("X", "中文")]), Err(Fault::Header));
        assert_eq!(http("https://a.b/", vec![("X", &"v".repeat(MAX_HEADER + 1))]), Err(Fault::Header));
        let many: Vec<(&str, &str)> = (0..=MAX_HEADERS).map(|_| ("X", "y")).collect();
        assert_eq!(http("https://a.b/", many), Err(Fault::Header));
    }

    #[test]
    fn notices_are_one_short_line() {
        let n = |t: &str| FromPlugin::Notify { text: t.into(), level: Level::Info }.check(0);
        assert_eq!(n("已压缩 3 个文件"), Ok(()));
        assert_eq!(n(&"x".repeat(MAX_NOTICE)), Ok(()));
        assert_eq!(n(&"x".repeat(MAX_NOTICE + 1)), Err(Fault::Notice));
        assert_eq!(n("a\nb"), Err(Fault::Notice));
    }
}
