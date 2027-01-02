//! `plugin.json`, one per plug-in, beside its program. It names the plug-in, the keywords that summon it in the input
//! window, the program to run, and how it lives: with a panel or a window of its own, for as long as it is used or for as
//! long as FinalTools runs. It says nothing of what the plug-in may reach: a plug-in runs as the person, with everything
//! the person can do (`docs/08-plugins/native.md`).
//!
//! Every manifest passes [`decode`] before its program is started, and the store shows a person the checked
//! [`Plugin`] (name, version, author) before it installs anything. The rules are strict on purpose: a plug-in id is a
//! file name and a key, a keyword is typed, an entry is started from the plug-in's own folder and nowhere else.

use std::fmt;

use crate::url::{self, Url};
use serde::de::{DeserializeOwned, Error};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;
use serde_json::Value;

use crate::script::{self, Scripts};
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
/// Units in `amounts`: each has a few names.
pub const MAX_AMOUNTS: usize = 256;
pub const MAX_FILE_NAME: usize = 128;
pub const MAX_SERVICE: usize = 64;
pub const MAX_TOOLS: usize = 32;
pub const MAX_TOOL: usize = 128;
pub const MAX_DOMAIN: usize = 253;
/// Characters of a text the person brought along that a plug-in may ask to be asked about ([`Answers::attached`]).
pub const MAX_ATTACHED: u16 = 2_000;
/// Characters of what is typed that one with `"typed": "latin"` is asked about ([`Answers::takes_typed`]).
pub const TYPED_LATIN: std::ops::RangeInclusive<usize> = 3..=48;

/// What [`Manifest::memory`] may be.
pub const MEMORY: std::ops::RangeInclusive<u32> = 1..=1024;

/// The file as written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
    /// The units the plug-in is for, as a keyword is written but with no digit: a number beside one of them, such as
    /// `100 usd` or `$99`, summons it without a keyword, and it is given the whole line.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub amounts: Vec<String>,
    /// The `.exe` file in the plug-in's folder.
    pub entry: String,
    /// Host API 1 listed here what the sandbox let a plug-in reach. There is no such limit now, so a manifest that lists
    /// anything is refused: nobody is to take it for one.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub permissions: Value,
    /// Whether choosing the plug-in opens its panel. Without one the input window hides, and what shows is the plug-in's
    /// own.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub panel: bool,
    /// Whether a plug-in without a panel puts its window where a panel would be ([`crate::ui::Kind::Window`]). A host from
    /// before this passes it over, and the window is one like any other there.
    #[serde(default, skip_serializing_if = "is_no")]
    pub hosted: bool,
    /// Whether it is kept running with FinalTools, unless the person turns that off.
    #[serde(default, skip_serializing_if = "is_no")]
    pub background: bool,
    /// Whether the person may have it kept running, which it is not until they say so: for one with windows of its own, in those
    /// ([`crate::protocol::FromPlugin::Stay`]) or in 我的扩展. After a crash it is not started again by itself. A host from before
    /// this passes it over, and never keeps the plug-in. Nothing for one that has a panel or is a `background` one.
    #[serde(default, skip_serializing_if = "is_no")]
    pub may_stay: bool,
    /// Whether its panel is better with more room than the launcher has, as one with a long list is.
    #[serde(default, skip_serializing_if = "is_no")]
    pub large: bool,
    /// Whether what is typed in the input box while its panel is open may have line breaks, as a question with a piece of
    /// code in it does. The box grows with its lines, Shift+Enter puts one in, and a long text that is pasted stands there as
    /// a card. What the plug-in is told as the input is always the whole text.
    #[serde(default, skip_serializing_if = "is_no")]
    pub lines: bool,
    /// Whether it shows something at the end of the input row ([`crate::protocol::FromPlugin::Gauges`]), unless the
    /// person turns that off. Only one kept in the background does: with no panel open nothing else runs.
    #[serde(default, skip_serializing_if = "is_no")]
    pub gauges: bool,
    /// Whether it shows a strip over the input window ([`crate::protocol::FromPlugin::Strip`]), on the same terms.
    #[serde(default, skip_serializing_if = "is_no")]
    pub strip: bool,
    /// Whether it has settings of its own to show in 我的扩展 ([`crate::protocol::ToPlugin::SettingsOpen`]). A host from before
    /// this passes it over.
    #[serde(default, skip_serializing_if = "is_no")]
    pub settings: bool,
    /// Whether it shows the file that is selected among the results, in a window of its own beside them
    /// ([`crate::process::ToProcess::Preview`]). A host from before this passes it over.
    #[serde(default, skip_serializing_if = "is_no")]
    pub previews: bool,
    /// Whether it answers in the result list, before it is opened ([`crate::process::ToProcess::Ask`]), and what it is asked
    /// about. A host from before this passes it over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<Answers>,
    /// A `.png` in the plug-in's folder, for the store and the result rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The service the plug-in reaches through FinalTools, which makes it an app of 应用 (`docs/08-plugins/apps.md`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<App>,
    /// What the plug-in uses the person's FinalTools account for. The person is asked before the first time
    /// ([`crate::protocol::FromPlugin::Pass`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<AccountUse>,
    /// Whether its program is never ended for an update: while it runs, the person is asked to close it first.
    #[serde(default, skip_serializing_if = "is_no")]
    pub close_first: bool,
    /// The most memory it has in use while it has nothing to do, in MB ([`MEMORY`]): past it FinalTools says so, and past
    /// twice that, that something is wrong. One that is no such number says nothing, and the rest of the manifest counts all the
    /// same; a host from before this passes it over.
    #[serde(default, deserialize_with = "memory", skip_serializing_if = "Option::is_none")]
    pub memory: Option<u32>,
    /// That there is something to say or to ask before the plug-in is removed, which its own program does
    /// ([`crate::process::ToProcess::Removing`]). The text is what the person is told in its place where that program cannot be
    /// asked. Such a plug-in is not ended for its removal either.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removal: Option<String>,
    /// The same texts in English, where the ones above are in another language. A host from before this passes it over, and shows
    /// those.
    #[serde(default, deserialize_with = "object", skip_serializing_if = "Option::is_none")]
    pub en: Option<English>,
}

/// A part that is an object or is not there. A list would be read as the fields in their order.
pub fn object<'de, D: Deserializer<'de>, T: DeserializeOwned>(from: D) -> Result<Option<T>, D::Error> {
    match Value::deserialize(from)? {
        Value::Null => Ok(None),
        part @ Value::Object(_) => serde_json::from_value(part).map(Some).map_err(Error::custom),
        _ => Err(Error::custom("not an object")),
    }
}

/// A number of MB in [`MEMORY`]; anything else that stands there is none.
fn memory<'de, D: Deserializer<'de>>(from: D) -> Result<Option<u32>, D::Error> {
    // As it is written: neither how deep it goes nor how large it is makes the manifest one that cannot be read.
    let written = Box::<RawValue>::deserialize(from)?;
    Ok(written.get().parse().ok().filter(|mb| MEMORY.contains(mb)))
}

/// What the person is shown of a manifest, in English: where the interface is not in Chinese ([`Plugin::name_in`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct English {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removal: Option<String>,
}

impl English {
    /// The English of what has one, for an interface in `language`, a tag such as `zh-CN`. Not for one in Chinese, which a text
    /// without English is taken to be in.
    pub fn of<'a>(en: &'a Option<English>, language: &str) -> Option<&'a English> {
        let chinese = language.split(['-', '_']).next().is_some_and(|first| first.eq_ignore_ascii_case("zh"));
        en.as_ref().filter(|_| !chinese)
    }
}

/// What a plug-in is asked about beside the text after its keyword, which it always is. It is told no other text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answers {
    /// The text the person had selected or copied when the input window came up, where it is of no more characters than this:
    /// 1 to [`MAX_ATTACHED`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attached: Option<u16>,
    /// What is typed without a keyword, where it is of this kind. One of a later host's is as none.
    #[serde(default, deserialize_with = "known", skip_serializing_if = "Option::is_none")]
    pub typed: Option<Typed>,
    /// What is typed without a keyword, where it is written in one of these that the interface is not: `["kana", "han"]`. A field beside `typed`, since a host from
    /// before it takes a `typed` it does not know as none, and passes over a field.
    #[serde(default, skip_serializing_if = "Scripts::is_empty")]
    pub scripts: Scripts,
}

/// A kind of typed text that a plug-in is asked about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Typed {
    /// A word or a few in basic Latin letters, where the interface is in a language of other ones.
    Latin,
}

fn known<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Typed>, D::Error> {
    // Serde would also take `{"latin":null}` for it.
    let kind = Some(Value::deserialize(from)?).filter(Value::is_string);
    Ok(kind.and_then(|kind| Typed::deserialize(kind).ok()))
}

impl Answers {
    /// Whether it is asked about this text the person brought along. White space at either end does not count.
    pub fn takes_attached(&self, text: &str) -> bool {
        let text = text.trim();
        !text.is_empty() && self.attached.is_some_and(|most| text.chars().nth(most.into()).is_none())
    }

    /// Whether it is asked about this text, typed without a keyword where the interface is in `language`, a tag such as `zh-CN`. Not about
    /// one in the writing of that language ([`crate::script`]). White space at either end does not count.
    pub fn takes_typed(&self, text: &str, language: &str) -> bool {
        let text = text.trim();
        let latin = match self.typed {
            Some(Typed::Latin) if !script::latin_is_own(language) => {
                TYPED_LATIN.contains(&text.len()) && text.starts_with(|c: char| c.is_ascii_alphabetic()) && text.bytes().all(|b| b.is_ascii_alphabetic() || matches!(b, b' ' | b'-' | b'\''))
            }
            _ => false,
        };
        latin || self.scripts.foreign_to(language).wrote(text)
    }
}

/// A use of the person's account that FinalTools gives passes for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountUse {
    /// Sending files with the account, and seeing and deleting the ones sent.
    Send,
    /// One of a later FinalTools: here the plug-in is told as little as by a host that lends no account.
    #[serde(other)]
    Unknown,
}

/// A service the person connects on 应用, and what the plug-in does with it. What a plug-in asks for that is not in `tools`
/// is not done. That holds it to its word where FinalTools acts for it; it is no fence around the program itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct App {
    /// The service by the name Composio has for it, such as `gmail`.
    pub service: String,
    /// The tools the plug-in calls, by Composio's names for them.
    pub tools: Vec<String>,
}

impl App {
    /// Whether this asks for something `had` did not: another service, or a tool that is not among its tools.
    pub fn asks_more_than(&self, had: Option<&App>) -> bool {
        had.is_none_or(|had| self.service != had.service || self.tools.iter().any(|t| !had.tools.contains(t)))
    }
}

fn yes() -> bool {
    true
}

fn is_yes(b: &bool) -> bool {
    *b
}

fn is_no(b: &bool) -> bool {
    !*b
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
    pub amounts: Vec<String>,
    pub entry: String,
    pub panel: bool,
    pub hosted: bool,
    pub background: bool,
    pub may_stay: bool,
    pub large: bool,
    pub lines: bool,
    pub gauges: bool,
    pub strip: bool,
    pub settings: bool,
    pub previews: bool,
    pub answers: Option<Answers>,
    pub icon: Option<String>,
    pub app: Option<App>,
    pub account: Option<AccountUse>,
    pub close_first: bool,
    pub memory: Option<u32>,
    pub removal: Option<String>,
    pub en: Option<English>,
}

impl Plugin {
    /// Whether choosing it opens a panel in this host: one it describes, or one with its own window in it.
    pub fn opens_panel(&self) -> bool {
        self.panel || self.hosted
    }

    /// Its name where the interface is in `language`.
    pub fn name_in(&self, language: &str) -> &str {
        English::of(&self.en, language).map_or(&self.name, |en| &en.name)
    }

    /// Its description, in the same way.
    pub fn description_in(&self, language: &str) -> &str {
        English::of(&self.en, language).map_or(&self.description, |en| &en.description)
    }

    /// The manifest this plug-in decodes from again.
    pub fn to_manifest(&self) -> Manifest {
        Manifest {
            api: self.api,
            id: self.id.clone(),
            name: self.name.clone(),
            version: self.version.to_string(),
            author: self.author.clone(),
            description: self.description.clone(),
            keywords: self.keywords.clone(),
            amounts: self.amounts.clone(),
            entry: self.entry.clone(),
            permissions: Value::Null,
            panel: self.panel,
            hosted: self.hosted,
            background: self.background,
            may_stay: self.may_stay,
            large: self.large,
            lines: self.lines,
            gauges: self.gauges,
            strip: self.strip,
            settings: self.settings,
            previews: self.previews,
            answers: self.answers,
            icon: self.icon.clone(),
            app: self.app.clone(),
            account: self.account,
            close_first: self.close_first,
            memory: self.memory,
            removal: self.removal.clone(),
            en: self.en.clone(),
        }
    }
}

/// An address a plug-in may ask for, read by the parser the update module sends with ([`crate::url`]): `https`
/// only, no port written, no user name, no fragment, nothing outside printable ASCII, and a host by [`is_domain`]'s
/// rules in lower case. The path and query are checked for shape only.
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
/// Upper-case letters are accepted here and refused by [`plugin_url`], which wants the form hosts are compared in.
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

/// Composio's name for a service: 1 to 64 of `a-z`, `0-9`, `_` and `-`.
pub fn is_service(s: &str) -> bool {
    (1..=MAX_SERVICE).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// Composio's name for a tool: 1 to 128 of `A-Z`, `0-9` and `_`.
pub fn is_tool(s: &str) -> bool {
    (1..=MAX_TOOL).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

/// A name, an author or a description: no control character, no white space at either end, at most `max` characters.
pub(crate) fn is_text(s: &str, max: usize, required: bool) -> bool {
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
    /// Too many, a repeat, or one that is not a unit.
    Amounts,
    Entry,
    /// It lists permissions, which this host API has none of.
    Permissions,
    /// `attached` is 0 or over [`MAX_ATTACHED`].
    Answers,
    Icon,
    /// The service or a tool is not a name of one, or there are no tools, too many, or a repeat.
    App,
    Removal,
    /// One of its texts is not as the one it is the English of has to be, or stands for none.
    English,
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
            Refusal::Amounts => write!(f, "amounts must be at most {MAX_AMOUNTS} distinct units of 1 to {MAX_KEYWORD} characters without spaces or digits"),
            Refusal::Entry => write!(f, "entry is not a plain .exe file name"),
            Refusal::Permissions => write!(f, "permissions are not part of host API {API}: a plug-in runs with everything the person can do"),
            Refusal::Answers => write!(f, "answers.attached is not 1 to {MAX_ATTACHED}"),
            Refusal::Icon => write!(f, "icon is not a plain .png file name"),
            Refusal::App => write!(f, "app is not a service of 1 to {MAX_SERVICE} of a-z, 0-9, _ and - with 1 to {MAX_TOOLS} distinct tools of 1 to {MAX_TOOL} of A-Z, 0-9 and _"),
            Refusal::Removal => write!(f, "removal is empty, longer than {MAX_DESCRIPTION} characters, or has control characters or outer spaces"),
            Refusal::English => write!(f, "en has a name, a description or a removal that could not be the plug-in's own, or one that it has none of"),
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
    let is_unit = |s: &String| is_keyword(s) && !s.chars().any(char::is_numeric);
    if m.amounts.len() > MAX_AMOUNTS || repeats(&m.amounts) || !m.amounts.iter().all(is_unit) {
        return Err(Refusal::Amounts);
    }
    if !is_plain_file(&m.entry, "exe") {
        return Err(Refusal::Entry);
    }
    if lists_anything(&m.permissions) {
        return Err(Refusal::Permissions);
    }
    if m.answers.and_then(|a| a.attached).is_some_and(|most| !(1..=MAX_ATTACHED).contains(&most)) {
        return Err(Refusal::Answers);
    }
    if let Some(icon) = &m.icon {
        if !is_plain_file(icon, "png") {
            return Err(Refusal::Icon);
        }
    }
    if let Some(app) = &m.app {
        let tools = &app.tools;
        if !is_service(&app.service) || !(1..=MAX_TOOLS).contains(&tools.len()) || repeats(tools) || !tools.iter().all(|t| is_tool(t)) {
            return Err(Refusal::App);
        }
    }
    if m.removal.as_ref().is_some_and(|text| !is_text(text, MAX_DESCRIPTION, true)) {
        return Err(Refusal::Removal);
    }
    if m.en.as_ref().is_some_and(|en| !is_english(en, m)) {
        return Err(Refusal::English);
    }
    Ok(Plugin {
        api: m.api,
        id: m.id.clone(),
        name: m.name.clone(),
        version,
        author: m.author.clone(),
        description: m.description.clone(),
        keywords: m.keywords.clone(),
        amounts: m.amounts.clone(),
        entry: m.entry.clone(),
        panel: m.panel,
        hosted: m.hosted,
        background: m.background,
        may_stay: m.may_stay && !m.background && !m.panel && !m.hosted,
        large: m.large,
        lines: m.lines,
        gauges: m.gauges,
        strip: m.strip,
        settings: m.settings,
        previews: m.previews,
        answers: m.answers,
        icon: m.icon.clone(),
        app: m.app.clone(),
        account: m.account,
        close_first: m.close_first,
        memory: m.memory.filter(|mb| MEMORY.contains(mb)),
        removal: m.removal.clone(),
        en: m.en.clone(),
    })
}

/// Whether the English says what the manifest says, no less and no more, each by the rule of the text it stands for.
fn is_english(en: &English, m: &Manifest) -> bool {
    let description = is_text(&en.description, MAX_DESCRIPTION, false) && en.description.is_empty() == m.description.is_empty();
    let removal = en.removal.as_ref().is_none_or(|text| is_text(text, MAX_DESCRIPTION, true)) && en.removal.is_some() == m.removal.is_some();
    is_text(&en.name, MAX_NAME, true) && description && removal
}

/// What a `plugin.json` says is to be told before its plug-in is removed, also where the rest of it does not pass [`decode`]:
/// the person may remove one that does not load. In English where it has that and the interface is in `language`.
pub fn removal_in(text: &str, language: &str) -> Option<String> {
    let whole = (text.len() <= MAX_MANIFEST).then(|| serde_json::from_str::<Value>(text).ok()).flatten()?;
    let said = |of: &Value| of.get("removal")?.as_str().filter(|said| is_text(said, MAX_DESCRIPTION, true)).map(str::to_string);
    let own = said(&whole)?;
    let en = Some(English { removal: whole.get("en").and_then(said), ..English::default() });
    Some(English::of(&en, language).and_then(|en| en.removal.clone()).unwrap_or(own))
}

fn repeats(items: &[String]) -> bool {
    items.iter().enumerate().any(|(i, k)| items[..i].contains(k))
}

/// Whether `permissions` says more than that there are none: anything but nothing at all, `{}` or `[]`. A name with an
/// empty list is something too: of one written twice only the last is here, and the first may have had more in it.
fn lists_anything(permissions: &Value) -> bool {
    match permissions {
        Value::Null => false,
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
        _ => true,
    }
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
            amounts: vec!["usd".into(), "$".into()],
            entry: "echo.exe".into(),
            permissions: Value::Null,
            panel: true,
            hosted: true,
            background: true,
            may_stay: false,
            large: true,
            lines: true,
            gauges: true,
            strip: true,
            settings: true,
            previews: true,
            answers: Some(Answers { attached: Some(MAX_ATTACHED), typed: Some(Typed::Latin), scripts: Scripts::named(["kana"]) }),
            icon: Some("icon.png".into()),
            app: Some(app("gmail", &["GMAIL_FETCH_EMAILS"])),
            account: Some(AccountUse::Send),
            close_first: true,
            memory: Some(100),
            removal: Some("它的笔记留在「文档」里。".into()),
            en: Some(English { name: "Echo Tool".into(), description: "Shows what you drop on it.".into(), removal: Some("It keeps its notes in Documents.".into()) }),
        }
    }

    fn app(service: &str, tools: &[&str]) -> App {
        App { service: service.into(), tools: tools.iter().map(|t| t.to_string()).collect() }
    }

    #[test]
    fn its_texts_are_in_english_where_the_interface_is_not_in_chinese() {
        let p = check(&good()).unwrap();
        for (language, name) in [("zh-CN", "Echo"), ("ZH", "Echo"), ("zh_TW", "Echo"), ("en", "Echo Tool"), ("en_US", "Echo Tool"), ("ja", "Echo Tool"), ("", "Echo Tool")] {
            assert_eq!(p.name_in(language), name, "{language}");
        }
        assert_eq!((p.description_in("zh-CN"), p.description_in("en")), ("Shows the files you drop on it.", "Shows what you drop on it."));
        let text = encode(&good());
        assert_eq!(removal_in(&text, "zh-CN").unwrap(), "它的笔记留在「文档」里。");
        assert_eq!(removal_in(&text, "en").unwrap(), "It keeps its notes in Documents.");
        let alone = Manifest { en: None, ..good() };
        let p = check(&alone).unwrap();
        assert_eq!((p.name_in("en"), p.description_in("en")), ("Echo", "Shows the files you drop on it."), "what there is");
        assert_eq!(removal_in(&encode(&alone), "en"), alone.removal);
        assert!(!encode(&alone).contains("\"en\""), "what is not there is not written");
    }

    #[test]
    fn the_english_is_held_to_the_rules_of_what_it_stands_for() {
        let with = |change: &dyn Fn(&mut English)| {
            let mut m = good();
            change(m.en.as_mut().unwrap());
            check(&m).map(drop)
        };
        assert_eq!(with(&|_| ()), Ok(()));
        for change in [
            &(|en: &mut English| en.name.clear()) as &dyn Fn(&mut English),
            &|en| en.name = "x".repeat(MAX_NAME + 1),
            &|en| en.name = " Echo".into(),
            &|en| en.description = "two\nlines".into(),
            &|en| en.description = "x".repeat(MAX_DESCRIPTION + 1),
            &|en| en.description.clear(),
            &|en| en.removal = None,
            &|en| en.removal = Some(String::new()),
        ] {
            assert_eq!(with(change), Err(Refusal::English));
        }
        assert_eq!(check(&Manifest { removal: None, ..good() }), Err(Refusal::English), "there is nothing it stands for");
        let written = |en: Value| {
            let mut whole = serde_json::to_value(good()).unwrap();
            whole["en"] = en;
            decode(&whole.to_string()).map(|p| p.en.is_some())
        };
        assert_eq!(written(serde_json::json!({ "name": "Echo", "description": "Shows it.", "removal": "It stays." })), Ok(true));
        assert_eq!(written(Value::Null), Ok(false));
        for off in [serde_json::json!(["Echo", "Shows it.", "It stays."]), "Echo".into()] {
            assert_eq!(written(off), Err(Refusal::Json));
        }
    }

    #[test]
    fn a_use_of_the_account_is_send_or_one_of_a_later_host() {
        let with = |value: &str| decode(&encode(&good()).replace(r#""account": "send""#, &format!(r#""account": {value}"#))).map(|p| p.account);
        assert_eq!(with(r#""send""#), Ok(Some(AccountUse::Send)));
        assert_eq!(with(r#""of a later host""#), Ok(Some(AccountUse::Unknown)));
        assert_eq!(with("null"), Ok(None));
        assert!(!encode(&Manifest { account: None, ..good() }).contains("account"), "what is not there is not written");
    }

    #[test]
    fn what_it_answers_is_bounded_and_a_kind_of_a_later_host_is_none() {
        let with = |value: &str| {
            let mut whole = serde_json::to_value(good()).unwrap();
            whole["answers"] = serde_json::from_str(value).unwrap();
            decode(&whole.to_string()).map(|p| p.answers)
        };
        let answers = |attached, typed| Ok(Some(Answers { attached, typed, ..Answers::default() }));
        assert_eq!(with(r#"{"attached":2000,"typed":"latin"}"#), answers(Some(2000), Some(Typed::Latin)));
        assert_eq!(with(r#"{"attached":1}"#), answers(Some(1), None));
        assert_eq!(with("{}"), answers(None, None), "after its keyword alone");
        assert_eq!(with("null"), Ok(None));
        for later in [r#""kana""#, r#"["latin","kana"]"#, r#"{"latin":null}"#, "7", "null"] {
            assert_eq!(with(&format!(r#"{{"typed":{later},"files":true}}"#)), answers(None, None), "{later}");
        }
        // A host from before `scripts` reads the rest as it always did.
        let both = with(r#"{"typed":"latin","scripts":["kana","of a later host"]}"#).unwrap().unwrap();
        assert_eq!(both, Answers { typed: Some(Typed::Latin), scripts: Scripts::named(["kana"]), ..Answers::default() });
        assert!(both.takes_typed("love", "zh-CN") && both.takes_typed(" 食べる ", "zh-CN") && !both.takes_typed("사랑", "zh-CN"));
        let kana = Answers { typed: None, ..both };
        assert!(kana.takes_typed("食べる", "zh-CN") && !kana.takes_typed("love", "zh-CN"));
        for bad in [0, 2001, u16::MAX] {
            assert_eq!(with(&format!(r#"{{"attached":{bad}}}"#)), Err(Refusal::Answers), "{bad}");
        }
        for bad in [r#"{"attached":-1}"#, r#"{"attached":65536}"#, r#"{"attached":"all"}"#, "true"] {
            assert_eq!(with(bad), Err(Refusal::Json), "{bad}");
        }
        assert!(!encode(&Manifest { answers: None, ..good() }).contains("answers"), "what is not there is not written");
        let none = serde_json::to_string(&Answers::default()).unwrap();
        assert_eq!(none, "{}");
    }

    #[test]
    fn what_is_typed_is_asked_about_where_it_looks_like_words_in_latin_letters() {
        let latin = Answers { typed: Some(Typed::Latin), ..Answers::default() };
        let (longest, longer) = ("a".repeat(48), "a".repeat(49));
        for (text, asked) in [
            ("love", true),
            ("  love\t", true),
            ("abc", true),
            ("give up", true),
            ("well-known", true),
            ("don't", true),
            ("ABC", true),
            (longest.as_str(), true),
            (longer.as_str(), false),
            ("ab", false),
            (" ab ", false),
            ("", false),
            ("   ", false),
            ("-able", false),
            ("'tis", false),
            ("win11", false),
            ("a.b", false),
            ("c:\\", false),
            ("don’t", false),
            ("café", false),
            ("give\tup", false),
            ("give\nup", false),
            ("苹果树", false),
        ] {
            assert_eq!(latin.takes_typed(text, "zh-CN"), asked, "{text:?}");
            assert!(!Answers { attached: Some(2000), ..Answers::default() }.takes_typed(text, "zh-CN"), "{text:?}");
        }
    }

    #[test]
    fn what_is_typed_in_the_interface_s_own_writing_is_asked_of_nobody() {
        let all = Answers { typed: Some(Typed::Latin), scripts: Scripts::named(["kana", "han", "hangul"]), ..Answers::default() };
        for (language, asked, not) in [
            ("zh-CN", "love|食べる|사랑", "爱|苹果树|東京|手紙"),
            ("en", "爱|苹果树|東京|食べる|사랑", "love|give up"),
            ("ja", "love|사랑", "食べる|東京|ねこ"),
            ("ko", "love|爱|食べる", "사랑"),
        ] {
            assert!(asked.split('|').all(|text| all.takes_typed(text, language)), "{language}");
            assert!(!not.split('|').any(|text| all.takes_typed(text, language)), "{language}");
        }
    }

    #[test]
    fn a_text_brought_along_is_asked_about_up_to_its_length_in_characters() {
        let upto = |attached| Answers { attached, typed: Some(Typed::Latin), ..Answers::default() };
        for (most, text, asked) in [
            (Some(5), "hello", true),
            (Some(5), " \nhello\r\n", true),
            (Some(5), "hello!", false),
            (Some(5), "一二三四五", true),
            (Some(5), "一二三四五六", false),
            (Some(5), "a\nb", true),
            (Some(5), "", false),
            (Some(5), " \n\u{3000}", false),
            (Some(1), "x", true),
            (Some(1), "xy", false),
            (None, "hello", false),
        ] {
            assert_eq!(upto(most).takes_attached(text), asked, "{most:?} {text:?}");
        }
        assert!(upto(Some(MAX_ATTACHED)).takes_attached(&"词".repeat(2000)) && !upto(Some(MAX_ATTACHED)).takes_attached(&"词".repeat(2001)));
    }

    #[test]
    fn what_is_said_before_a_removal_is_a_text_and_is_found_in_a_broken_manifest_too() {
        let with = |said: &str| Manifest { removal: Some(said.into()), ..good() };
        let longest = "停".repeat(MAX_DESCRIPTION);
        assert_eq!(check(&with(&longest)).map(|p| p.removal), Ok(Some(longest)));
        for bad in ["", " a", "a\nb", &"停".repeat(MAX_DESCRIPTION + 1)] {
            assert_eq!(check(&with(bad)), Err(Refusal::Removal), "{bad:?}");
            assert_eq!(removal_in(&encode(&with(bad)), "zh-CN"), None, "{bad:?}");
        }
        let other = encode(&Manifest { api: API + 1, ..with("Items stay off.") });
        assert_eq!(decode(&other), Err(Refusal::Api(API + 1)));
        assert_eq!(removal_in(&other, "zh-CN").as_deref(), Some("Items stay off."));
        assert_eq!(removal_in(r#"{"removal":"Items stay off."}"#, "zh-CN").as_deref(), Some("Items stay off."));
        for none in ["", "[]", "{", r#"{"removal":true}"#, &encode(&Manifest { removal: None, ..good() })] {
            assert_eq!(removal_in(none, "zh-CN"), None, "{none:?}");
        }
        let plain = encode(&Manifest { removal: None, en: None, close_first: false, ..good() });
        assert!(!plain.contains("removal") && !plain.contains("close_first"), "what is not there is not written");
    }

    #[test]
    fn an_app_names_one_service_and_its_distinct_tools() {
        let of = |a: App| check(&Manifest { app: Some(a), ..good() }).map(|p| p.app);
        let many: Vec<String> = (0..=MAX_TOOLS).map(|n| format!("T_{n}")).collect();
        let most = App { service: "s".repeat(MAX_SERVICE), tools: many[1..].to_vec() };
        for ok in [app("google_drive-2", &["A"]), app("gmail", &[&"T".repeat(MAX_TOOL), "B_2"]), most] {
            assert_eq!(of(ok.clone()), Ok(Some(ok)));
        }
        for bad in [app("", &["A"]), app("Gmail", &["A"]), app("g mail", &["A"]), app("../x", &["A"]), app(&"s".repeat(MAX_SERVICE + 1), &["A"])] {
            assert_eq!(of(bad.clone()), Err(Refusal::App), "{bad:?}");
        }
        for bad in [&[][..], &["A", "A"], &["a"], &[""], &["A B"], &["A/B"], &[&"T".repeat(MAX_TOOL + 1)]] {
            assert_eq!(of(app("gmail", bad)), Err(Refusal::App), "{bad:?}");
        }
        assert_eq!(of(App { service: "gmail".into(), tools: many }), Err(Refusal::App));
        assert_eq!(check(&Manifest { app: None, ..good() }).map(|p| p.app), Ok(None));
        assert!(!encode(&Manifest { app: None, ..good() }).contains("app\""), "what is not there is not written");
        let text = encode(&good()).replace("\"tools\"", "\"later\": 1, \"tools\"");
        assert_eq!(decode(&text).map(|p| p.app), Ok(good().app), "a field of a later host's is passed over");
    }

    #[test]
    fn an_app_asks_for_more_with_a_new_tool_or_another_service() {
        let had = app("gmail", &["A", "B"]);
        for no_more in [app("gmail", &["B", "A"]), app("gmail", &["A"])] {
            assert!(!no_more.asks_more_than(Some(&had)), "{no_more:?}");
        }
        assert!(app("gmail", &["A", "C"]).asks_more_than(Some(&had)));
        assert!(app("slack", &["A"]).asks_more_than(Some(&had)));
        assert!(had.asks_more_than(None), "it was no app");
    }

    #[test]
    fn a_good_manifest_round_trips_through_text_and_back() {
        let p = decode(&encode(&good())).unwrap();
        assert_eq!(p.id, "echo");
        assert_eq!(p.version, Version { major: 0, minor: 1, patch: 0 });
        assert_eq!((p.panel, p.hosted, p.background, p.large, p.lines, p.gauges, p.strip, p.settings, p.previews), (true, true, true, true, true, true, true, true, true));
        assert_eq!(p.to_manifest(), good());
    }

    #[test]
    fn a_limit_that_is_none_leaves_the_rest_of_the_manifest_as_it_is() {
        let of = |memory: &str| decode(&encode(&good()).replace("\"memory\": 100", &format!("\"memory\": {memory}"))).map(|p| p.memory);
        for (written, is) in [("1", Some(1)), ("1024", Some(1024)), ("0", None), ("1025", None), ("-3", None), ("99999999999", None), ("1e400", None), ("-1e400", None), ("1e2", None), ("1.5", None), ("\"100\"", None), ("null", None), ("true", None), ("[7]", None), ("{\"a\": 7}", None)] {
            assert_eq!(of(written), Ok(is), "{written}");
        }
        for (open, close) in [("[", "]"), ("{\"a\":", "}")] {
            assert_eq!(of(&format!("{}7{}", open.repeat(1000), close.repeat(1000))), Ok(None), "however deep it goes");
        }
        assert_eq!(check(&Manifest { memory: Some(0), ..good() }).map(|p| p.memory), Ok(None));
        assert!(!encode(&Manifest { memory: None, ..good() }).contains("memory"), "what is not there is not written");
    }

    #[test]
    fn only_one_with_windows_of_its_own_that_is_not_kept_anyway_may_be_asked_about() {
        let of = |panel, hosted, background| {
            let m = Manifest { panel, hosted, background, may_stay: true, ..good() };
            decode(&encode(&m)).unwrap().may_stay
        };
        assert!(of(false, false, false));
        assert!(!of(true, false, false) && !of(false, true, false) && !of(false, false, true));
        assert!(!encode(&good()).contains("may_stay"), "what is as usual is not written");
    }

    #[test]
    fn the_smallest_manifest_has_a_panel_no_background_and_no_icon() {
        let text = r#"{"api":2,"id":"a","name":"A","version":"1.0.0","author":"B","keywords":["a"],"entry":"a.exe"}"#;
        let p = decode(text).unwrap();
        assert_eq!((p.panel, p.hosted, p.background, p.large, p.lines, p.gauges, p.strip, p.settings, p.previews), (true, false, false, false, false, false, false, false, false));
        assert_eq!(encode(&p.to_manifest()).matches("background").count(), 0, "what is as usual is not written");
        assert_eq!(encode(&p.to_manifest()).matches("large").count(), 0);
        assert_eq!(encode(&p.to_manifest()).matches("gauges").count(), 0);
        assert_eq!(encode(&p.to_manifest()).matches("strip").count(), 0);
        assert_eq!(encode(&p.to_manifest()).matches("previews").count(), 0);
        assert_eq!(p.icon, None);
        assert_eq!(p.description, "");
    }

    #[test]
    fn amounts_are_distinct_units_without_digits() {
        let amounts = |v: Vec<String>| check(&Manifest { amounts: v, ..good() });
        assert!(amounts(vec![]).unwrap().amounts.is_empty());
        assert!(amounts(vec!["日元".into(), "HK$".into()]).is_ok());
        for bad in [vec!["".into()], vec!["a b".into()], vec!["m2".into()], vec!["$".into(), "$".into()], vec!["x".repeat(MAX_KEYWORD + 1)]] {
            assert_eq!(amounts(bad.clone()), Err(Refusal::Amounts), "{bad:?}");
        }
        let letters = |i: usize| ["a", "b"][i % 2].repeat(i / 2 % 16 + 1) + &"c".repeat(i / 32);
        assert!(amounts((0..MAX_AMOUNTS).map(letters).collect()).is_ok());
        assert_eq!(amounts((0..=MAX_AMOUNTS).map(letters).collect()), Err(Refusal::Amounts));
    }

    #[test]
    fn unknown_fields_are_ignored_and_missing_ones_refused() {
        let text = r#"{"api":2,"id":"a","name":"A","version":"1.0.0","author":"B","keywords":["a"],"entry":"a.exe","later":true}"#;
        assert!(decode(text).is_ok());
        assert_eq!(decode(r#"{"api":2,"id":"a"}"#), Err(Refusal::Missing("name".into())));
        assert_eq!(decode(r#"{"id":"a","name":"A","version":"1.0.0","author":"B","keywords":["a"]}"#), Err(Refusal::Missing("api".into())));
        assert_eq!(decode(r#"{"api":"1","id":"a","name":"A","version":"1.0.0","author":"B","keywords":["a"],"entry":"a.exe"}"#), Err(Refusal::Json));
        assert_eq!(decode("[]"), Err(Refusal::Json));
        assert_eq!(decode(""), Err(Refusal::Json));
        assert_eq!(decode(&" ".repeat(MAX_MANIFEST + 1)), Err(Refusal::TooLong));
    }

    #[test]
    fn another_host_api_is_refused_by_number() {
        let m = Manifest { api: API + 1, ..good() };
        assert_eq!(check(&m), Err(Refusal::Api(API + 1)));
        // One of the sandbox's, whose entry and permissions this build would refuse too: told by its API.
        let old = r#"{"api":1,"id":"a","name":"A","version":"1.0.0","author":"B","keywords":["a"],"entry":"a.wasm","permissions":{"files":["read"]}}"#;
        assert_eq!(decode(old), Err(Refusal::Api(1)));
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
        assert!(check(&Manifest { description: String::new(), en: None, ..good() }).is_ok());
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
        for ok in ["echo.exe", "my-plugin_1.exe", "a.b.exe", "console.exe", "com.exe", "lpt.exe", "nul2.exe"] {
            assert!(is_plain_file(ok, "exe"), "{ok:?}");
        }
        for bad in ["", ".exe", ".echo.exe", "echo.EXE", "echo.exe ", "sub/echo.exe", "sub\\echo.exe", "..\\echo.exe", "C:echo.exe", "回声.exe", "echo.png", "con.exe", "NUL.exe", "Com1.exe", "lpt9.x.exe"] {
            assert!(!is_plain_file(bad, "exe"), "{bad:?}");
            assert_eq!(check(&Manifest { entry: bad.into(), ..good() }), Err(Refusal::Entry), "{bad:?}");
        }
        assert_eq!(check(&Manifest { entry: format!("{}.exe", "a".repeat(MAX_FILE_NAME - 3)), ..good() }), Err(Refusal::Entry));
        assert!(check(&Manifest { entry: format!("{}.exe", "a".repeat(MAX_FILE_NAME - 4)), ..good() }).is_ok());
        assert_eq!(check(&Manifest { icon: Some("icon.jpg".into()), ..good() }), Err(Refusal::Icon));
        assert_eq!(check(&Manifest { icon: Some("nul.png".into()), ..good() }), Err(Refusal::Icon));
        assert_eq!(check(&Manifest { icon: Some("../icon.png".into()), ..good() }), Err(Refusal::Icon));
    }

    /// The installer looks at the manifests of what is installed by itself.
    #[test]
    fn the_installer_knows_the_same_api_and_limit() {
        let script = include_str!("../../../installer/FinalTools.iss");
        for line in [format!("  PLUGIN_API = '{API}';"), format!("  MAX_MANIFEST = {MAX_MANIFEST};")] {
            assert!(script.lines().any(|l| l == line), "{line}");
        }
    }

    #[test]
    fn a_manifest_that_lists_permissions_is_refused() {
        let of = |text: &str| check(&Manifest { permissions: serde_json::from_str(text).unwrap(), ..good() }).map(|_| ());
        for none in ["null", "{}", "[]"] {
            assert_eq!(of(none), Ok(()), "{none}");
        }
        for some in [r#"{"files":["read"]}"#, r#"{"files":["read"],"files":[]}"#, r#"{"files":[]}"#, r#"{"net":["a.com"],"files":[]}"#, r#"{"clipboard":true}"#, r#""all""#, "1"] {
            assert_eq!(of(some), Err(Refusal::Permissions), "{some}");
        }
    }

    #[test]
    fn a_domain_is_labels_joined_by_dots() {
        for ok in ["api.tinify.com", "example.org", "a-b.c-d.io", "xn--fiqs8s.cn", "API.tinify.com"] {
            assert!(is_domain(ok), "{ok:?}");
        }
        for bad in ["", "localhost", "https://api.tinify.com", "api.tinify.com/", "api.tinify.com:443", "-a.com", "a-.com", "a..com", ".a.com", "a.com.", "1.2.3.4", "a_b.com", "api.tinify.com "] {
            assert!(!is_domain(bad), "{bad:?}");
        }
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
    fn a_plug_ins_address_is_https_with_nothing_beside_host_path_and_query() {
        let ok = |u: &str| plugin_url(u).is_some();
        assert!(ok("https://api.example.com/shrink") && ok("https://api.example.com") && ok("https://api.example.com?x=1"));
        assert!(!ok("https://api.example.com#top"), "a fragment never goes on the wire");
        for bad in [
            "http://api.example.com/",
            "https://API.example.com/",
            "https://api.example.com:443/",
            "https://user@api.example.com/",
            "https:///api.example.com",
            "api.example.com",
            "",
            "https://api.example.com/\r\nHost: evil.com",
            "https://api.example.com#.evil.com:8443/",
            "https://api.example.com/x#top",
            "https://api.example.com/a b",
            "https://api.example.com/\u{0}",
        ] {
            assert!(!ok(bad), "{bad:?}");
        }
        assert_eq!(plugin_url("https://api.example.com?@evil.com").map(|u| u.host), Some("api.example.com".into()), "the query is not the host");
        assert_eq!(plugin_url("https://a.b/c").map(|u| (u.host, u.path)), Some(("a.b".into(), "/c".into())));
        assert_eq!(plugin_url("https://a.b").map(|u| u.path), Some("/".into()));
        assert_eq!(plugin_url("https://a.b@c.d/"), None);
        assert_eq!(plugin_url("https://a.b:443/"), None);
        assert_eq!(plugin_url("http://a.b/"), None);
    }
}
