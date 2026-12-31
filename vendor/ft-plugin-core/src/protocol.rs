//! The messages between the host and a plug-in. The host speaks first ([`ToPlugin::Open`]) and last
//! ([`ToPlugin::Close`]); in between, every message the host sends is something that happened (text typed, a
//! component used, a request answered), and every message the plug-in sends is a whole new interface tree or a
//! request the host carries out or says why not. The requests are services, not a fence: a plug-in is a program that may
//! read a file or open a connection itself (`docs/08-plugins/native.md`).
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
//! are dropped, beside their paths. Pictures a plug-in sends are named by [`PictureId`]s of its own choice.

use serde::{Deserialize, Serialize};

use crate::moving::Around;
use crate::settings::{self, Page, Value};
use crate::strip::Strip;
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
    /// [`crate::API`]. The plug-in answers with its first tree. `record` says what the host holds for this plug-in
    /// from an earlier [`FromPlugin::Save`]; with `Data`, the frame's payload is that record. Absent from a host that
    /// keeps no records: a plug-in sends such a host no `Save` (it does not know the message and would stop the
    /// plug-in).
    /// `app` says how the service in the manifest's `app` stands. Absent for a plug-in that names none, and from a host
    /// from before it, to which a plug-in sends neither `Tool` nor `Connect` (it does not know them and would stop the
    /// plug-in): the person needs a newer FinalTools. `account` is the same for the manifest's `account`, and for `Pass`
    /// and `SignIn`. `answer`: the person opened it from its answer to the [`crate::process::ToProcess::Ask`] of this number. The
    /// whole text follows as the first `Input`, as it does without.
    Open {
        api: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        record: Option<RecordOutcome>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<AppState>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<AccountState>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answer: Option<u32>,
    },
    /// What the person typed after the keyword in the input window, whole, after each change.
    Input { text: String },
    /// The person used a component.
    Event { event: Event },
    /// The answer to a `Read`: with `Data`, the frame's payload is the file's bytes.
    File { request: RequestId, outcome: FileOutcome },
    /// The answer to a `Write`: with `Written`, the file's number, which a `Reveal` may name.
    Written { request: RequestId, outcome: WriteOutcome },
    /// The answer to an `Http` request: with `Response`, the frame's payload is the body.
    Http { request: RequestId, outcome: HttpOutcome },
    /// The answer to a `Save`.
    Saved { request: RequestId, outcome: SaveOutcome },
    /// The person connected or disconnected the plug-in's service while its panel is open. Only when `Open` carried `app`.
    App { app: AppState },
    /// The answer to a `Tool`: with `Done`, the frame's payload is what the tool gave, as JSON.
    Tool { request: RequestId, outcome: ToolOutcome },
    /// The person signed in or out, or allowed the plug-in to use their account or took that back. Only when `Open` carried
    /// `account`.
    Account { account: AccountState },
    /// The answer to a `Pass`: with `Granted`, the frame's payload is the pass.
    Pass { request: RequestId, outcome: PassOutcome },
    /// The person looks at the plug-in's settings in 我的扩展, with a panel open or not. The plug-in answers with its page
    /// ([`FromPlugin::Settings`]) under the same `session`. `record` is as in `Open`, and the payload with it: a plug-in that
    /// was started for this knows nothing yet. Only for one whose manifest says `settings`.
    SettingsOpen {
        session: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        record: Option<RecordOutcome>,
    },
    /// The person set row `id` of that page. The plug-in answers with the page as it is now, with `trouble` where it did not
    /// come about.
    Set { session: u32, id: String, value: Value },
    /// They look at it no more. A process that ran for this alone is told to end after it.
    SettingsClose { session: u32 },
    /// The last message: the panel is closing. The plug-in's program is told to end after it.
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FileOutcome {
    /// The payload holds the whole file.
    Data { size: u64 },
    /// Never sent since host API 2, which has no permissions; it keeps a plug-in's `match` as it was.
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
    /// Written under this name (the one asked for, or the host's variant of it when that name was taken), and
    /// numbered like a dropped file; the number names it to `Reveal`.
    Written { file: FileId, name: String },
    /// Never sent since host API 2.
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
    /// Never sent since host API 2.
    Refused,
    /// No connection, no name, or the host's time limit passed.
    Unreachable,
    /// The body is larger than the host's limit.
    TooLarge,
}

/// What the host holds of a plug-in's record when the plug-in opens.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RecordOutcome {
    /// The payload holds the whole record as it was last saved.
    Data { size: u64 },
    /// Nothing was saved, or the record was forgotten.
    Empty,
    /// There is a record, but it cannot be opened: it is damaged, or belongs to another Windows account. The next
    /// `Save` replaces it.
    Unreadable,
    /// It could not be read just now. The host leaves it as it is and answers every `Save` with `Failed` until the
    /// plug-in is opened again, so what is there is not written over by a plug-in that never saw it.
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SaveOutcome {
    Saved,
    /// Larger than [`MAX_RECORD`]; the record before is kept.
    TooLarge,
    /// It could not be written; the record before is kept.
    Failed,
}

/// How the service a plug-in is an app of stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AppState {
    /// Connected: the plug-in's tools may be called.
    Ready,
    /// FinalTools is signed in and the service is not connected.
    Apart,
    /// FinalTools is not signed in to what connects services.
    Out,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ToolOutcome {
    /// The tool did it; the payload holds what it gave, as JSON.
    Done,
    /// The service or the tool said no, in its own words.
    Failed { text: String },
    /// Not one of the tools in the plug-in's manifest; nothing was sent.
    Refused,
    /// As [`AppState::Apart`]: the connection is not there, or not any more.
    Apart,
    /// As [`AppState::Out`].
    Out,
    /// No connection, or the host's time limit passed. The tool may have done its work all the same.
    Unreachable,
    /// Too many calls for now, or the month's are used up; the tool did nothing.
    Busy,
    /// The arguments are longer than [`MAX_ARGUMENTS`] and nothing was sent, or what the tool gave is longer than the
    /// host's limit.
    TooLarge,
}

/// How the person's FinalTools account stands for a plug-in that uses it. Nothing else of the account is told: neither whose
/// it is nor how it is signed in to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AccountState {
    /// Signed in, and the person allowed this plug-in to use the account.
    Ready,
    /// Signed in, and the person was not asked yet, or did not allow it: a `Pass` sent while handling an `Event` has
    /// FinalTools ask them.
    Ask,
    /// The site's page is open in the browser, and the person has not allowed the sign-in there yet.
    Waiting,
    /// Not signed in.
    Out,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PassOutcome {
    /// The payload holds the pass, good for so many seconds. It is a credential: not for a file, a log or the panel.
    Granted { seconds: u32 },
    /// The person did not allow it, or was not asked, since the plug-in was not handling an `Event`.
    Declined,
    /// Not signed in.
    Out,
    /// Signed in, but from before an account could be used for this: the person is to sign in once more (`SignIn`).
    Again,
    /// The site gives no passes now.
    Unavailable,
    /// No connection, or the host's time limit passed.
    Unreachable,
    /// The plug-in's manifest does not name this use of the account.
    Refused,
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
    /// Send an HTTPS request; the frame's payload is the body (empty for `GET`). Answered by `Http`. `wait` is how many
    /// seconds the server has for its status and headers, whole, once the request is sent, and again for each further
    /// part of the body, before the host gives up ([`DEFAULT_WAIT`] when left out, 1 to [`MAX_WAIT`]): for a service
    /// that works on a request before it answers. `after` is how many seconds the host holds the
    /// request before it sends it (0 when left out, at most [`MAX_WAIT`]): for a service that said to come back later,
    /// since a plug-in has no timer. A host from before the two ignores them.
    Http {
        request: RequestId,
        method: Method,
        url: String,
        #[serde(default)]
        headers: Vec<Header>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wait: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<u32>,
    },
    /// Keep the frame's payload as this plug-in's record, replacing the one before; an empty payload forgets it.
    /// Answered by `Saved`, and handed back with the next `Open`. The host encrypts it for the person's Windows
    /// account and removes it with the plug-in. For settings, a key the person typed and a short list of what was
    /// done, not for files. Only when `Open` or `SettingsOpen` carried `record`.
    Save { request: RequestId },
    /// The frame's payload is an encoded image (PNG, JPEG, GIF, BMP or WebP; the host decodes) to show as
    /// [`crate::ui::Picture::Sent`] with this id.
    Picture { picture: PictureId },
    /// 打开所在文件夹: open the folder of a file this plug-in wrote (by the number `Written` gave; a dropped file's
    /// number is refused) with the file selected. Only while handling an `Event` (something the person did), at most
    /// one per host message; one at any other time is passed over. No answer; the host ends a plug-in that names any other
    /// number.
    Reveal { file: FileId },
    /// Put the frame's payload, 1 to [`MAX_PASTE`] bytes of UTF-8 text without a NUL, where the person was before the input window came up: the
    /// panel and the window go, the text is on the clipboard and pasted there once. Where that place is gone it stays on the
    /// clipboard, and the person is told. Only while handling an `Event`, at most one per host message, as `Reveal`; one at any
    /// other time is passed over, and so is one for which the person changed the text of the box or of a field since that `Event`.
    /// No answer. Only to a host whose `Hello` said `pastes`.
    Paste,
    /// Call a tool of the service the plug-in is an app of, one its manifest names; the frame's payload is the arguments, a
    /// JSON object. Answered by `Tool`. The host sends it with the person's sign-in, which the plug-in never sees. Only when
    /// `Open` carried `app`.
    Tool { request: RequestId, tool: String },
    /// Show the person where the plug-in's service is connected. Only while handling an `Event`, at most one per host
    /// message, as `Reveal`; one at any other time is passed over. No answer: an `App` says when it is connected. Only when
    /// `Open` carried `app`.
    Connect,
    /// A pass for the use of the account that the manifest names, to send with the plug-in's own requests to the site.
    /// Answered by `Pass`. The first time, FinalTools asks the person in the panel's place, which takes as long as they do; only
    /// a `Pass` sent while handling an `Event` has it ask, at most one per host message, as `Reveal`. With no panel open too,
    /// for a plug-in that goes on without one. Only when `Open` carried `account`.
    Pass { request: RequestId },
    /// Open the sign-in in the person's browser, or its page again while it waits. Only while handling an `Event`, at most one
    /// per host message, as `Reveal`; one at any other time is passed over. No answer: an `Account` says how it went. Only when
    /// `Open` carried `account`.
    SignIn,
    /// A line the host shows the person outside the panel (the input window's notice).
    Notify {
        text: String,
        #[serde(default)]
        level: Level,
    },
    /// What the plug-in shows at the end of the input row while the box is empty, replacing what it showed before; none
    /// takes it away. With a panel open or not. The payload is the icons (PNG) one after the other, each as long as its
    /// gauge says, and after each what moves around that gauge. Only to a host whose `Hello` said that it takes them, from a plug-in whose manifest says `gauges`.
    Gauges { gauges: Vec<Gauge> },
    /// What the plug-in shows over the input window, replacing what it showed before; none takes it away. With a panel open or
    /// not. The payload is its picture or, with `blocks`, the pictures of the layout in order. Only to a host whose `Hello` said that it takes one, from a plug-in whose
    /// manifest says `strip`.
    Strip {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        strip: Option<Box<Strip>>,
    },
    /// The plug-in's settings, whole, in place of the page before, with its pictures one after the other in the payload. The
    /// answer to `SettingsOpen` and to each `Set`, and sent unasked when something else changed them. One of a `session` that is
    /// over is passed over. Only to a host whose `Hello` said that it takes them.
    Settings { session: u32, page: Box<Page> },
    /// The person pressed the plug-in's own window in the panel ([`crate::ui::Kind::Window`]) while another program was in front:
    /// the input window comes to the front, and has the keyboard again. The plug-in lets it first (the SDK does), for it is
    /// the one that was pressed. Passed over while the panel is no such window.
    Front,
    /// `window`, one of the plug-in's own, shows something of the file of the [`crate::process::ToProcess::Preview`] with this
    /// `number`: its content, or why there is none. The host puts the window beside the results, gives it its size and shows it; the
    /// plug-in does none of that. 0 where there is no window to show, for `trouble`, a sentence that says so; where that is empty the
    /// host has one of its own. With a panel open or not. Passed over when another file is wanted by then. Only to a host whose
    /// `Hello` said `previews`, from a plug-in whose manifest says so.
    Preview {
        number: u32,
        window: u64,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        trouble: String,
    },
    /// The answer to [`crate::process::ToProcess::Ask`] of this number, or that there is nothing to say; at most one for each. Passed over
    /// where another was asked since, or none of this number was. With a panel open or not. Only to a host that asked.
    Answer {
        ask: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answer: Option<Answer>,
    },
    /// The answer to [`crate::process::ToProcess::Removing`], after everything the plug-in had to do for it: whether it is to be
    /// removed. The host ends it. Passed over where nothing was asked.
    Removal { go: bool },
    /// The person turned running in the background on or off in the plug-in's own window. Of several in a row the last counts, and
    /// one [`crate::process::ToProcess::Stays`] may answer them all. Only to a host whose `Hello` said `stays`, from a plug-in whose manifest says
    /// `may_stay`.
    Stay { on: bool },
    /// A window of the plug-in's is up that no `Open` asked for, as after a click on its icon in the taskbar: the person may be at
    /// work there until its `Close`. On the same terms as `Stay`.
    Opened,
    /// The plug-in is done; the host closes the panel and ends it.
    Close,
}

/// What a plug-in says to what the person brought along or typed, in a row of the result list. Each is one line.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    /// What it is about, such as the word: 1 to [`MAX_ANSWER_TITLE`] characters.
    pub title: String,
    /// Behind the title in the muted colour, such as how the word is said: up to [`MAX_ANSWER_TITLE`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The answer itself, under the title: up to [`MAX_ANSWER`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// What Enter does on that row, in a word or two, up to [`MAX_ANSWER_ENTER`]. Empty is 打开.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub enter: String,
    /// It is no answer yet, but something the plug-in can do with the text once the person wants it. It stands after the
    /// answers.
    #[serde(default, skip_serializing_if = "is_no")]
    pub offer: bool,
}

fn is_no(b: &bool) -> bool {
    !*b
}

impl Answer {
    pub fn fits(&self) -> bool {
        let line = |text: &str, most: usize| text.chars().nth(most).is_none() && !text.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'));
        !self.title.trim().is_empty() && line(&self.title, MAX_ANSWER_TITLE) && line(&self.note, MAX_ANSWER_TITLE) && line(&self.text, MAX_ANSWER) && line(&self.enter, MAX_ANSWER_ENTER)
    }
}

/// An icon with up to three rings around it, each filled as far as something is left.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gauge {
    /// How many bytes of the payload are its icon.
    pub icon: u32,
    /// The outer one first. Without any the icon is drawn faint: nothing is known.
    pub rings: Vec<Ring>,
    /// What it says in words while the pointer is on it.
    pub text: String,
    /// One or two characters in its corner that tell it from another with the same icon, or none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub badge: String,
    /// Something of it is over soon. Drawn around the rings, over none of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glow: Option<Glow>,
    /// The same as `text` and more, one thing under another: a card that is shown in place of `text`. A host from before it
    /// shows `text`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<GaugeCard>,
    /// It asks to be seen, with light in this colour around the rings: `info` is blue. Not where there is a `glow`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub halo: Option<Level>,
    /// Others with the same icon, the nearest first, which stand over it while the pointer is on it. Only with a `card`. Only to a
    /// host whose `Hello` said `stacks`: one from before it does not show them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub others: Vec<GaugeOther>,
    /// A picture of the plug-in's own that moves around the rings, in place of the glow and the halo: over the middle of the gauge
    /// and 48 units wide, so with something to spare for a 200 % screen its frames are 96 pixels wide and high. The glow is still what
    /// colours its words, and stands there under high contrast and where the picture cannot be read. Only to a host whose
    /// `Hello` said `moving`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moving: Option<Around>,
}

/// One that stands over a [`Gauge`] while the pointer is on that: its rings around the same icon, and beside them what it is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GaugeOther {
    pub title: String,
    /// Under the title, in the colour of the glow or the halo when there is one.
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub rings: Vec<Ring>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub badge: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glow: Option<Glow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub halo: Option<Level>,
}

/// What a gauge and one that stands over it have in common, within its limits.
fn rings_fit(rings: &[Ring], badge: &str, glow: Option<Glow>) -> bool {
    rings.len() <= MAX_RINGS && rings.iter().all(Ring::fits) && badge.chars().count() <= MAX_BADGE && !badge.chars().any(char::is_control) && glow.is_none_or(|g| g.fits())
}

impl Gauge {
    /// Within the limits, whatever its icon is.
    pub(crate) fn looks_right(&self) -> bool {
        rings_fit(&self.rings, &self.badge, self.glow)
            && self.text.chars().count() <= MAX_GAUGE_TEXT
            && !self.text.chars().any(char::is_control)
            && self.card.as_ref().is_none_or(GaugeCard::fits)
            && self.others.len() <= MAX_GAUGE_OTHERS
            && self.others.iter().all(GaugeOther::fits)
            && (self.others.is_empty() || self.card.is_some())
    }

    /// How many bytes of the payload are its own.
    fn bytes(&self) -> usize {
        self.icon as usize + self.moving.as_ref().map_or(0, Around::bytes)
    }
}

impl GaugeOther {
    pub fn fits(&self) -> bool {
        rings_fit(&self.rings, &self.badge, self.glow) && [&self.title, &self.note].into_iter().all(|t| t.chars().count() <= MAX_GAUGE_TEXT && !t.chars().any(char::is_control))
    }
}

/// What a gauge says while the pointer is on it. What is empty takes no room; a line that is too long is cut off.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GaugeCard {
    pub title: String,
    /// Whose it is, in the hint style.
    #[serde(default)]
    pub subtitle: String,
    /// Each limit, with how much of it is left and when it starts anew.
    #[serde(default)]
    pub lines: Vec<GaugeLine>,
    /// Under them, and in the colour of the glow when there is one.
    #[serde(default)]
    pub foot: String,
}

/// One line of a [`GaugeCard`]: a name and a value with a bar under them, and a note under that.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GaugeLine {
    pub left: String,
    pub right: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ring: Option<Ring>,
    #[serde(default)]
    pub note: String,
}

impl GaugeCard {
    pub fn fits(&self) -> bool {
        let lines = self.lines.iter().flat_map(|l| [&l.left, &l.right, &l.note]);
        let mut texts = [&self.title, &self.subtitle, &self.foot].into_iter().chain(lines);
        self.lines.len() <= MAX_GAUGE_LINES
            && self.lines.iter().all(|l| l.ring.as_ref().is_none_or(Ring::fits))
            && texts.all(|t| t.chars().count() <= MAX_GAUGE_TEXT && !t.chars().any(char::is_control))
    }
}

/// That something is over soon, and how it asks to be seen for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Glow {
    /// 1 to [`MAX_GLOW`], louder each step.
    pub step: u8,
    /// Hours left, of the `of` there were when it first asked to be seen.
    pub left: u16,
    pub of: u16,
    #[serde(default)]
    pub look: GlowLook,
}

impl Glow {
    pub fn fits(&self) -> bool {
        (1..=MAX_GLOW).contains(&self.step) && self.of > 0 && self.left <= self.of
    }
}

/// What a [`Glow`] looks like. One of a later host is drawn as stripes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GlowLook {
    /// It crumbles away, as far as time is gone.
    Crumble,
    /// Dust goes round it and falls in at last.
    Dust,
    /// A mark for each day left, and for each hour on the last.
    Count,
    /// A fuse burns, as far as time is gone.
    Fuse,
    /// Warning stripes, and a sign at the corner.
    #[default]
    #[serde(other)]
    Stripes,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ring {
    /// How much of the ring is filled, in percent.
    pub value: u8,
    /// The colour: `info` is all well.
    #[serde(default)]
    pub level: Level,
    /// Where a mark stands across the ring, in percent of it: what `value` is compared with, such as how much of the time is left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<u8>,
}

impl Ring {
    pub fn fits(&self) -> bool {
        self.value <= 100 && self.mark.is_none_or(|m| m <= 100)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    #[default]
    Info,
    Warning,
    Error,
}

/// Characters of an [`Answer`]'s title, and of its note.
pub const MAX_ANSWER_TITLE: usize = 80;
/// Characters of an [`Answer`]'s text.
pub const MAX_ANSWER: usize = 200;
/// Characters of what an [`Answer`] says Enter does.
pub const MAX_ANSWER_ENTER: usize = 12;
/// Bytes of a [`FromPlugin::Paste`].
pub const MAX_PASTE: usize = 16 << 10;
/// Characters in a notice.
pub const MAX_NOTICE: usize = 256;
/// Gauges the input row has room for.
pub const MAX_GAUGES: usize = 6;
/// Rings around one icon.
pub const MAX_RINGS: usize = 3;
/// Characters of a gauge's badge.
pub const MAX_BADGE: usize = 2;
/// The loudest step of a [`Glow`].
pub const MAX_GLOW: u8 = 3;
/// Bytes of a gauge's icon.
pub const MAX_GAUGE_ICON: usize = 64 << 10;
/// Characters of what a gauge says.
pub const MAX_GAUGE_TEXT: usize = 64;
/// Lines of a gauge's card.
pub const MAX_GAUGE_LINES: usize = 4;
/// Those that stand over a gauge.
pub const MAX_GAUGE_OTHERS: usize = 24;
/// Characters in a URL.
pub const MAX_URL: usize = 2_048;
/// Headers on one request.
pub const MAX_HEADERS: usize = 32;
/// Characters in a header's name or value.
pub const MAX_HEADER: usize = 4_096;
/// Characters in a file name a plug-in asks to write.
pub const MAX_WRITE_NAME: usize = 128;

/// The `wait` of an `Http` that does not say, in seconds.
pub const DEFAULT_WAIT: u32 = 15;
/// The longest `wait` of an `Http` and the longest `after`, in seconds.
pub const MAX_WAIT: u32 = 300;
/// Bytes of a plug-in's record. A larger one is answered with [`SaveOutcome::TooLarge`].
pub const MAX_RECORD: usize = 8 * 1024 * 1024;
/// Bytes of a tool's arguments. Longer ones are answered with [`ToolOutcome::TooLarge`].
pub const MAX_ARGUMENTS: usize = 1024 * 1024;

/// Why a plug-in's message is refused; the plug-in is stopped for any of these.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    Tree(crate::ui::Fault),
    /// Not a name the host writes ([`is_write_name`]): empty, too long, starting with a dot, a character outside
    /// letters, digits, spaces, `.`, `_`, `-` and `()`, a path separator, a device name, or an extension of
    /// [`BLOCKED_EXTENSIONS`].
    WriteName,
    /// Longer than [`MAX_URL`], or not an address by [`crate::manifest::plugin_url`].
    Url,
    /// Too many, a name or value outside printable ASCII or over [`MAX_HEADER`], or a header of
    /// [`BLOCKED_HEADERS`] (or `Proxy-*`).
    Header,
    /// A `wait` of no seconds, or a `wait` or an `after` over [`MAX_WAIT`].
    Wait,
    /// Over [`MAX_NOTICE`] or with a control character.
    Notice,
    /// Over [`MAX_GAUGES`], [`MAX_RINGS`], [`MAX_GAUGE_ICON`], [`MAX_GAUGE_TEXT`], [`MAX_GAUGE_LINES`], [`MAX_GAUGE_OTHERS`], [`MAX_BADGE`] or [`MAX_GLOW`], a ring over 100, a control
    /// character, others without a card, or a payload that is not as long as the icons together.
    Gauges,
    /// Not a strip the host takes ([`Strip::fits`]).
    Strip,
    /// Not a page of settings the host takes ([`Page::check`]).
    Settings(settings::Fault),
    /// Not a tool's name ([`crate::manifest::is_tool`]).
    Tool,
    /// Without a title, over a limit of [`Answer`], or with a control character.
    Answer,
    /// Nothing, over [`MAX_PASTE`], no UTF-8, or with a NUL.
    Paste,
    /// A payload where none belongs, or none where one belongs (a `Write`, a `Picture`, a `Tool`).
    Payload,
}

/// Extensions the host never writes for a plug-in: what Windows runs, what the shell follows, what
/// configures a folder or a program, and the disk images that open as a drive. Compared without regard to letter
/// case against the text after the last dot.
pub const BLOCKED_EXTENSIONS: [&str; 52] = [
    "exe", "com", "bat", "cmd", "ps1", "psm1", "psd1", "ps1xml", "vbs", "vbe", "js", "jse", "wsf", "wsh", "wsc", "hta", "cpl", "msi", "msp", "mst", "msc", "scr", "pif", "lnk", "url", "dll", "sys", "drv",
    "ocx", "inf", "ini", "reg", "application", "appref-ms", "gadget", "jar", "vb", "settingcontent-ms", "appx", "msix", "diagcab", "chm", "hlp", "library-ms",
    "website", "search-ms", "searchconnector-ms", "xll", "iso", "img", "vhd", "vhdx",
];

/// Headers a plug-in may not set: the host names the host, WinHTTP frames the request, the person's cookies are
/// not the plug-in's. `Proxy-*` is refused as a prefix.
pub const BLOCKED_HEADERS: [&str; 11] = ["host", "content-length", "transfer-encoding", "connection", "keep-alive", "upgrade", "te", "trailer", "expect", "cookie", "cookie2"];

/// A file name a plug-in may ask the host to write: any script's letters and digits, spaces inside, `.`, `_`, `-`,
/// `(` and `)`, not starting with a dot or a space, not ending with a space or a dot, 1 to 128 characters, not a
/// device name ([`crate::manifest::is_device_name`]), not an extension of [`BLOCKED_EXTENSIONS`].
pub fn is_write_name(s: &str) -> bool {
    let n = s.chars().count();
    (1..=MAX_WRITE_NAME).contains(&n)
        && !s.starts_with(['.', ' '])
        && !s.ends_with([' ', '.'])
        && s.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-' | '(' | ')'))
        && !crate::manifest::is_device_name(s)
        && !s.rsplit_once('.').is_some_and(|(_, ext)| BLOCKED_EXTENSIONS.iter().any(|b| ext.eq_ignore_ascii_case(b)))
}

/// A header a plug-in may set: a token name not in [`BLOCKED_HEADERS`] and not `Proxy-*`, a printable ASCII value.
pub fn header_ok(h: &Header) -> bool {
    let token = |s: &str| !s.is_empty() && s.len() <= MAX_HEADER && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let value = |s: &str| s.len() <= MAX_HEADER && s.bytes().all(|b| (0x20..0x7f).contains(&b));
    let lower = h.name.to_ascii_lowercase();
    token(&h.name) && value(&h.value) && !BLOCKED_HEADERS.contains(&lower.as_str()) && !lower.starts_with("proxy-")
}

/// The text of a tool's arguments: a JSON object, and nothing beside it.
pub fn object(payload: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(payload).ok()?;
    serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(text).ok().map(|_| text)
}

impl FromPlugin {
    /// The shape check the host runs before it acts on a message: the tree's limits, the names, the addresses, and
    /// whether the frame carried a payload where one belongs.
    pub fn check(&self, payload_len: usize) -> Result<(), Fault> {
        let payload_expected = matches!(self, FromPlugin::Write { .. } | FromPlugin::Picture { .. } | FromPlugin::Http { .. } | FromPlugin::Save { .. } | FromPlugin::Tool { .. } | FromPlugin::Gauges { .. } | FromPlugin::Strip { .. } | FromPlugin::Settings { .. } | FromPlugin::Paste);
        if !payload_expected && payload_len > 0 {
            return Err(Fault::Payload);
        }
        match self {
            FromPlugin::Ui { tree } => tree.check().map_err(Fault::Tree),
            FromPlugin::Read { .. } | FromPlugin::Reveal { .. } | FromPlugin::Save { .. } | FromPlugin::Connect | FromPlugin::Pass { .. } | FromPlugin::SignIn | FromPlugin::Front | FromPlugin::Removal { .. } | FromPlugin::Stay { .. } | FromPlugin::Opened | FromPlugin::Close => Ok(()),
            FromPlugin::Write { name, .. } => {
                if !is_write_name(name) {
                    return Err(Fault::WriteName);
                }
                (payload_len > 0).then_some(()).ok_or(Fault::Payload)
            }
            FromPlugin::Http { url, headers, method, wait, after, .. } => {
                if url.len() > MAX_URL || crate::manifest::plugin_url(url).is_none() {
                    return Err(Fault::Url);
                }
                if headers.len() > MAX_HEADERS || !headers.iter().all(header_ok) {
                    return Err(Fault::Header);
                }
                if wait.is_some_and(|w| !(1..=MAX_WAIT).contains(&w)) || after.is_some_and(|a| a > MAX_WAIT) {
                    return Err(Fault::Wait);
                }
                if *method == Method::Get && payload_len > 0 {
                    return Err(Fault::Payload);
                }
                Ok(())
            }
            FromPlugin::Picture { .. } => (payload_len > 0).then_some(()).ok_or(Fault::Payload),
            FromPlugin::Tool { tool, .. } if !crate::manifest::is_tool(tool) => Err(Fault::Tool),
            FromPlugin::Tool { .. } => (payload_len > 0).then_some(()).ok_or(Fault::Payload),
            FromPlugin::Preview { trouble: text, .. } | FromPlugin::Notify { text, .. } => {
                let ok = text.chars().count() <= MAX_NOTICE && !text.chars().any(char::is_control);
                ok.then_some(()).ok_or(Fault::Notice)
            }
            FromPlugin::Gauges { gauges } => {
                let ok = |g: &Gauge| (1..=MAX_GAUGE_ICON).contains(&(g.icon as usize)) && g.looks_right() && g.moving.as_ref().is_none_or(Around::fits);
                let bytes = || gauges.iter().map(Gauge::bytes).sum::<usize>();
                (gauges.len() <= MAX_GAUGES && gauges.iter().all(ok) && bytes() == payload_len).then_some(()).ok_or(Fault::Gauges)
            }
            FromPlugin::Strip { strip } => strip.as_ref().map_or(payload_len == 0, |s| s.fits(payload_len)).then_some(()).ok_or(Fault::Strip),
            FromPlugin::Settings { page, .. } => page.check(payload_len).map_err(Fault::Settings),
            FromPlugin::Answer { answer, .. } => answer.as_ref().is_none_or(Answer::fits).then_some(()).ok_or(Fault::Answer),
            FromPlugin::Paste => (1..=MAX_PASTE).contains(&payload_len).then_some(()).ok_or(Fault::Paste),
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
    fn gauges_are_few_and_their_icons_are_the_payload() {
        let ring = |value| Ring { value, ..Ring::default() };
        let glow = Glow { step: MAX_GLOW, left: 24, of: 24, look: GlowLook::Fuse };
        let gauge = Gauge { icon: 3, rings: vec![ring(100), ring(0)], text: "每周剩 25%".into(), badge: "Y".into(), glow: Some(glow), ..Gauge::default() };
        let line = GaugeLine { left: "本周".into(), right: "25%".into(), ring: Some(ring(25)), note: "周一 2:00 重置".into() };
        let card = GaugeCard { title: "x".into(), subtitle: "a@b".into(), lines: vec![line.clone(); MAX_GAUGE_LINES], foot: "还剩 2 小时".into() };
        let carded = |card: GaugeCard| FromPlugin::Gauges { gauges: vec![Gauge { card: Some(card), ..gauge.clone() }] }.check(3);
        assert_eq!(carded(card.clone()), Ok(()));
        assert_eq!(carded(GaugeCard { lines: vec![line.clone(); MAX_GAUGE_LINES + 1], ..card.clone() }), Err(Fault::Gauges));
        assert_eq!(carded(GaugeCard { title: "a\nb".into(), ..card.clone() }), Err(Fault::Gauges));
        assert_eq!(carded(GaugeCard { foot: "x".repeat(MAX_GAUGE_TEXT + 1), ..card.clone() }), Err(Fault::Gauges));
        assert_eq!(carded(GaugeCard { lines: vec![GaugeLine { ring: Some(ring(101)), ..line }], ..card }), Err(Fault::Gauges));
        let other = GaugeOther { title: "a · 25%".into(), note: "x".into(), rings: vec![ring(25)], badge: "Ab".into(), glow: None, halo: Some(Level::Info) };
        let stacked = |others: Vec<GaugeOther>, card| FromPlugin::Gauges { gauges: vec![Gauge { card, others, ..gauge.clone() }] }.check(3);
        let card = || Some(GaugeCard::default());
        assert_eq!(stacked(vec![other.clone(); MAX_GAUGE_OTHERS], card()), Ok(()));
        assert_eq!(stacked(vec![other.clone(); MAX_GAUGE_OTHERS + 1], card()), Err(Fault::Gauges));
        assert_eq!(stacked(vec![other.clone()], None), Err(Fault::Gauges));
        for bad in [
            GaugeOther { title: "x".repeat(MAX_GAUGE_TEXT + 1), ..other.clone() },
            GaugeOther { note: "a\nb".into(), ..other.clone() },
            GaugeOther { badge: "abc".into(), ..other.clone() },
            GaugeOther { rings: vec![ring(1); MAX_RINGS + 1], ..other.clone() },
            GaugeOther { glow: Some(Glow { step: 0, ..glow }), ..other },
        ] {
            assert_eq!(stacked(vec![bad.clone()], card()), Err(Fault::Gauges), "{bad:?}");
        }
        let check = |gauges: Vec<Gauge>, payload| FromPlugin::Gauges { gauges }.check(payload);
        assert_eq!(check(vec![], 0), Ok(()));
        assert_eq!(check(vec![gauge.clone(); MAX_GAUGES], 3 * MAX_GAUGES), Ok(()));
        let frames = |count, fps| crate::moving::Frames { count, fps };
        let moves = |light, dark, frames| Gauge { moving: Some(Around { light, dark, frames }), ..gauge.clone() };
        assert_eq!(check(vec![moves(5, 0, frames(24, 12)), moves(5, 7, frames(2, 30))], 3 + 5 + 3 + 5 + 7), Ok(()));
        for (light, dark, frames, payload) in [(5, 0, frames(24, 12), 3), (0, 5, frames(24, 12), 8), (5, 0, frames(1, 12), 8), (5, 0, frames(24, 31), 8), (crate::moving::MAX_MOVING as u32 + 1, 0, frames(24, 12), 4 + crate::moving::MAX_MOVING)] {
            assert_eq!(check(vec![moves(light, dark, frames)], payload), Err(Fault::Gauges), "{light} {dark} {frames:?}");
        }
        assert_eq!(check(vec![Gauge { rings: vec![], text: String::new(), ..gauge.clone() }], 3), Ok(()));
        assert_eq!(check(vec![gauge.clone(); MAX_GAUGES + 1], 3 * (MAX_GAUGES + 1)), Err(Fault::Gauges));
        let bad = [
            Gauge { icon: 0, ..gauge.clone() },
            Gauge { icon: MAX_GAUGE_ICON as u32 + 1, ..gauge.clone() },
            Gauge { icon: u32::MAX, ..gauge.clone() },
            Gauge { rings: vec![ring(1); MAX_RINGS + 1], ..gauge.clone() },
            Gauge { rings: vec![ring(101)], ..gauge.clone() },
            Gauge { rings: vec![Ring { mark: Some(101), ..ring(1) }], ..gauge.clone() },
            Gauge { text: "x".repeat(MAX_GAUGE_TEXT + 1), ..gauge.clone() },
            Gauge { text: "a\nb".into(), ..gauge.clone() },
            Gauge { badge: "abc".into(), ..gauge.clone() },
            Gauge { badge: "\n".into(), ..gauge.clone() },
            Gauge { glow: Some(Glow { step: MAX_GLOW + 1, ..glow }), ..gauge.clone() },
            Gauge { glow: Some(Glow { step: 0, ..glow }), ..gauge.clone() },
            Gauge { glow: Some(Glow { left: 25, ..glow }), ..gauge.clone() },
            Gauge { glow: Some(Glow { left: 0, of: 0, ..glow }), ..gauge.clone() },
        ];
        for g in bad {
            assert_eq!(check(vec![g.clone()], g.icon as usize), Err(Fault::Gauges), "{g:?}");
        }
        for payload in [0, 2, 4] {
            assert_eq!(check(vec![gauge.clone()], payload), Err(Fault::Gauges), "{payload}");
        }
        let json = r#"{"type":"gauges","gauges":[{"icon":3,"rings":[{"value":7}],"text":"a"}]}"#;
        let read: FromPlugin = serde_json::from_str(json).unwrap();
        assert_eq!(read, FromPlugin::Gauges { gauges: vec![Gauge { icon: 3, rings: vec![ring(7)], text: "a".into(), ..Gauge::default() }] });
        assert_eq!(serde_json::to_string(&ring(7)).unwrap(), r#"{"value":7,"level":"info"}"#, "no mark is not told");
        let marked = Ring { mark: Some(100), ..ring(7) };
        assert_eq!(serde_json::from_str::<Ring>(r#"{"value":7,"mark":100}"#).unwrap(), marked);
        assert_eq!(check(vec![Gauge { rings: vec![marked], ..gauge.clone() }], 3), Ok(()));
        let look = |json: &str| serde_json::from_str::<Glow>(json).unwrap().look;
        assert_eq!(look(r#"{"step":1,"left":2,"of":3}"#), GlowLook::Stripes);
        assert_eq!(look(r#"{"step":1,"left":2,"of":3,"look":"of a later host"}"#), GlowLook::Stripes);
        for look in [GlowLook::Stripes, GlowLook::Crumble, GlowLook::Dust, GlowLook::Count, GlowLook::Fuse] {
            assert_eq!(serde_json::from_str::<GlowLook>(&serde_json::to_string(&look).unwrap()).unwrap(), look);
        }
    }

    #[test]
    fn host_messages_are_tagged_json_objects() {
        let open = serde_json::to_string(&ToPlugin::Open { api: crate::API, record: None, app: None, account: None, answer: None }).unwrap();
        assert_eq!(open, r#"{"type":"open","api":2}"#);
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
            FromPlugin::Reveal { file: FileId(9) },
            FromPlugin::Write { request: RequestId(2), name: "a (compressed).png".into(), beside: Some(FileId(2)) },
            FromPlugin::Http { request: RequestId(3), method: Method::Post, url: "https://api.example.com/shrink".into(), headers: vec![Header { name: "Authorization".into(), value: "Basic x".into() }], wait: Some(180), after: Some(20) },
            FromPlugin::Save { request: RequestId(4) },
            FromPlugin::Picture { picture: PictureId(1) },
            FromPlugin::Tool { request: RequestId(5), tool: "GMAIL_FETCH_EMAILS".into() },
            FromPlugin::Connect,
            FromPlugin::Pass { request: RequestId(6) },
            FromPlugin::SignIn,
            FromPlugin::Notify { text: "done".into(), level: Level::Warning },
            FromPlugin::Front,
            FromPlugin::Removal { go: true },
            FromPlugin::Stay { on: true },
            FromPlugin::Opened,
            FromPlugin::Answer { ask: 1, answer: None },
            FromPlugin::Answer { ask: 2, answer: Some(Answer { title: "love".into(), offer: true, ..Answer::default() }) },
            FromPlugin::Paste,
            FromPlugin::Close,
        ];
        for m in msgs {
            let text = serde_json::to_string(&m).unwrap();
            assert_eq!(serde_json::from_str::<FromPlugin>(&text).unwrap(), m, "{text}");
        }
        let w: FromPlugin = serde_json::from_str(r#"{"type":"write","request":1,"name":"out.png"}"#).unwrap();
        assert_eq!(w, FromPlugin::Write { request: RequestId(1), name: "out.png".into(), beside: None });
        let h: FromPlugin = serde_json::from_str(r#"{"type":"http","request":1,"method":"GET","url":"https://a.b/"}"#).unwrap();
        assert_eq!(h, FromPlugin::Http { request: RequestId(1), method: Method::Get, url: "https://a.b/".into(), headers: vec![], wait: None, after: None });
        let n: FromPlugin = serde_json::from_str(r#"{"type":"notify","text":"hi"}"#).unwrap();
        assert_eq!(n, FromPlugin::Notify { text: "hi".into(), level: Level::Info });
    }

    #[test]
    fn a_payload_belongs_to_writes_pictures_and_request_bodies_only() {
        assert_eq!(FromPlugin::Ui { tree: tree() }.check(0), Ok(()));
        assert_eq!(FromPlugin::Ui { tree: tree() }.check(1), Err(Fault::Payload));
        assert_eq!(FromPlugin::Close.check(1), Err(Fault::Payload));
        assert_eq!(FromPlugin::Read { request: RequestId(1), file: FileId(1) }.check(1), Err(Fault::Payload));
        assert_eq!(FromPlugin::Reveal { file: FileId(1) }.check(1), Err(Fault::Payload));
        assert_eq!(FromPlugin::Reveal { file: FileId(1) }.check(0), Ok(()));
        let write = FromPlugin::Write { request: RequestId(1), name: "a.png".into(), beside: None };
        assert_eq!(write.check(0), Err(Fault::Payload));
        assert_eq!(write.check(1), Ok(()));
        assert_eq!(FromPlugin::Picture { picture: PictureId(1) }.check(0), Err(Fault::Payload));
        assert_eq!(FromPlugin::Picture { picture: PictureId(1) }.check(1), Ok(()));
        let http = |m: Method| FromPlugin::Http { request: RequestId(1), method: m, url: "https://a.b/".into(), headers: vec![], wait: None, after: None };
        assert_eq!(http(Method::Get).check(0), Ok(()));
        assert_eq!(http(Method::Get).check(1), Err(Fault::Payload));
        assert_eq!(http(Method::Post).check(0), Ok(()));
        assert_eq!(http(Method::Post).check(1), Ok(()));
        assert_eq!(http(Method::Put).check(1), Ok(()));
    }

    #[test]
    fn open_tells_of_the_record_only_when_the_host_keeps_one() {
        let open = |record| serde_json::to_string(&ToPlugin::Open { api: 2, record, app: None, account: None, answer: None }).unwrap();
        assert_eq!(open(None), r#"{"type":"open","api":2}"#, "what a host from before records sends");
        assert_eq!(open(Some(RecordOutcome::Data { size: 3 })), r#"{"type":"open","api":2,"record":{"kind":"data","size":3}}"#);
        assert_eq!(open(Some(RecordOutcome::Empty)), r#"{"type":"open","api":2,"record":{"kind":"empty"}}"#);
        assert_eq!(serde_json::from_str::<ToPlugin>(r#"{"type":"open","api":2}"#).unwrap(), ToPlugin::Open { api: 2, record: None, app: None, account: None, answer: None });
        let saved = ToPlugin::Saved { request: RequestId(2), outcome: SaveOutcome::TooLarge };
        assert_eq!(serde_json::to_string(&saved).unwrap(), r#"{"type":"saved","request":2,"outcome":{"kind":"too_large"}}"#);
    }

    #[test]
    fn open_tells_of_the_app_only_to_one() {
        let open = ToPlugin::Open { api: 2, record: None, app: Some(AppState::Apart), account: None, answer: None };
        let text = serde_json::to_string(&open).unwrap();
        assert_eq!(text, r#"{"type":"open","api":2,"app":{"kind":"apart"}}"#);
        assert_eq!(serde_json::from_str::<ToPlugin>(&text).unwrap(), open);
        let ready = r#"{"type":"app","app":{"kind":"ready","since":"a later host's"}}"#;
        assert_eq!(serde_json::from_str::<ToPlugin>(ready).unwrap(), ToPlugin::App { app: AppState::Ready });
        let failed = ToPlugin::Tool { request: RequestId(2), outcome: ToolOutcome::Failed { text: "no".into() } };
        assert_eq!(serde_json::to_string(&failed).unwrap(), r#"{"type":"tool","request":2,"outcome":{"kind":"failed","text":"no"}}"#);
    }

    #[test]
    fn open_tells_of_the_account_only_to_one_that_uses_it() {
        let open = ToPlugin::Open { api: 2, record: None, app: None, account: Some(AccountState::Ask), answer: None };
        let text = serde_json::to_string(&open).unwrap();
        assert_eq!(text, r#"{"type":"open","api":2,"account":{"kind":"ask"}}"#);
        assert_eq!(serde_json::from_str::<ToPlugin>(&text).unwrap(), open);
        let granted = ToPlugin::Pass { request: RequestId(2), outcome: PassOutcome::Granted { seconds: 3600 } };
        assert_eq!(serde_json::to_string(&granted).unwrap(), r#"{"type":"pass","request":2,"outcome":{"kind":"granted","seconds":3600}}"#, "the pass is the payload");
        assert_eq!(serde_json::to_string(&FromPlugin::SignIn).unwrap(), r#"{"type":"sign_in"}"#);
        for m in [FromPlugin::SignIn, FromPlugin::Pass { request: RequestId(1) }] {
            assert_eq!((m.check(0), m.check(1)), (Ok(()), Err(Fault::Payload)));
        }
    }

    #[test]
    fn an_answer_is_a_few_short_lines_with_a_title() {
        let check = |answer: Answer| FromPlugin::Answer { ask: 1, answer: Some(answer) }.check(0);
        let most = Answer { title: "词".repeat(MAX_ANSWER_TITLE), note: "词".repeat(MAX_ANSWER_TITLE), text: "词".repeat(MAX_ANSWER), enter: "词".repeat(MAX_ANSWER_ENTER), offer: true };
        assert_eq!(check(most.clone()), Ok(()));
        let least = Answer { title: "a".into(), ..Answer::default() };
        assert_eq!(check(least.clone()), Ok(()));
        for bad in [
            Answer { title: String::new(), ..most.clone() },
            Answer { title: " \u{3000}".into(), ..most.clone() },
            Answer { title: "a".repeat(MAX_ANSWER_TITLE + 1), ..least.clone() },
            Answer { note: "a".repeat(MAX_ANSWER_TITLE + 1), ..least.clone() },
            Answer { text: "a".repeat(MAX_ANSWER + 1), ..least.clone() },
            Answer { enter: "a".repeat(MAX_ANSWER_ENTER + 1), ..least.clone() },
            Answer { title: "a\nb".into(), ..least.clone() },
            Answer { note: "a\u{7f}".into(), ..least.clone() },
            Answer { text: "a\tb".into(), ..least.clone() },
            // No control characters, and breaks of a line all the same.
            Answer { text: "a\u{2028}b".into(), ..least.clone() },
            Answer { note: "a\u{2029}b".into(), ..least.clone() },
            Answer { enter: "\u{0}".into(), ..least },
        ] {
            assert_eq!(check(bad.clone()), Err(Fault::Answer), "{bad:?}");
        }
        let none = FromPlugin::Answer { ask: 1, answer: None };
        assert_eq!((none.check(0), none.check(1)), (Ok(()), Err(Fault::Payload)));
        assert_eq!(serde_json::from_str::<FromPlugin>(r#"{"type":"answer","ask":1}"#).unwrap(), none);
        assert!(serde_json::from_str::<FromPlugin>(r#"{"type":"answer","ask":1,"answer":{"text":"a"}}"#).is_err(), "no title");
    }

    #[test]
    fn a_paste_is_its_payload() {
        for (bytes, fits) in [(0, false), (1, true), (MAX_PASTE, true), (MAX_PASTE + 1, false)] {
            assert_eq!(FromPlugin::Paste.check(bytes), if fits { Ok(()) } else { Err(Fault::Paste) }, "{bytes}");
        }
        assert_eq!(serde_json::to_string(&FromPlugin::Paste).unwrap(), r#"{"type":"paste"}"#);
    }

    #[test]
    fn open_tells_of_the_answer_it_was_opened_from() {
        let open = |answer| ToPlugin::Open { api: 2, record: None, app: None, account: None, answer };
        let text = serde_json::to_string(&open(Some(7))).unwrap();
        assert_eq!(text, r#"{"type":"open","api":2,"answer":7}"#);
        assert_eq!(serde_json::from_str::<ToPlugin>(&text).unwrap(), open(Some(7)));
    }

    #[test]
    fn a_tool_has_a_tools_name_and_arguments() {
        let tool = |name: &str, payload| FromPlugin::Tool { request: RequestId(1), tool: name.into() }.check(payload);
        assert_eq!(tool("GMAIL_FETCH_EMAILS", 2), Ok(()));
        assert_eq!(tool("GMAIL_FETCH_EMAILS", MAX_ARGUMENTS + 1), Ok(()), "too large is answered, not a fault");
        assert_eq!(tool("GMAIL_FETCH_EMAILS", 0), Err(Fault::Payload));
        for bad in ["", "gmail_fetch", "A/../B", "A B"] {
            assert_eq!(tool(bad, 2), Err(Fault::Tool), "{bad:?}");
        }
        assert_eq!(object(br#" {"q":"is:unread"} "#), Some(r#" {"q":"is:unread"} "#));
        for bad in [&b""[..], b"[]", b"1", b"{", b"{} {}", b"{\"a\":1},\"b\":{}", b"\xff{}"] {
            assert_eq!(object(bad), None, "{bad:?}");
        }
        assert_eq!((FromPlugin::Connect.check(0), FromPlugin::Connect.check(1)), (Ok(()), Err(Fault::Payload)));
    }

    #[test]
    fn a_record_is_saved_or_forgotten_by_its_payload() {
        assert_eq!(FromPlugin::Save { request: RequestId(1) }.check(0), Ok(()), "forgets it");
        assert_eq!(FromPlugin::Save { request: RequestId(1) }.check(MAX_RECORD + 1), Ok(()), "too large is answered, not a fault");
    }

    #[test]
    fn a_wait_is_one_second_to_the_longest_and_a_request_may_be_held_as_long() {
        let timed = |wait, after| FromPlugin::Http { request: RequestId(1), method: Method::Get, url: "https://a.b/".into(), headers: vec![], wait, after };
        let http = |wait| timed(wait, None);
        let plain = serde_json::to_string(&http(None)).unwrap();
        assert!(!plain.contains("wait") && !plain.contains("after"));
        assert_eq!(timed(None, Some(0)).check(0), Ok(()));
        assert_eq!(timed(None, Some(MAX_WAIT)).check(0), Ok(()));
        assert_eq!(timed(None, Some(MAX_WAIT + 1)).check(0), Err(Fault::Wait));
        for ok in [None, Some(1), Some(DEFAULT_WAIT), Some(MAX_WAIT)] {
            assert_eq!(http(ok).check(0), Ok(()), "{ok:?}");
        }
        for bad in [0, MAX_WAIT + 1, u32::MAX] {
            assert_eq!(http(Some(bad)).check(0), Err(Fault::Wait), "{bad}");
        }
    }

    #[test]
    fn a_bad_tree_is_the_trees_fault() {
        let bad = Tree { root: Node { id: String::new(), kind: Kind::Divider } };
        assert_eq!(FromPlugin::Ui { tree: bad }.check(0), Err(Fault::Tree(crate::ui::Fault::Id(String::new()))));
    }

    #[test]
    fn write_names_are_plain_file_names_in_any_script() {
        for ok in ["a.png", "图片 (已压缩).png", "report_2026-12-18.txt", "noext", "console.txt", "com10.png", "setup.exe.png", "a.jpeg", "notes.md", &"a".repeat(MAX_WRITE_NAME)] {
            assert!(is_write_name(ok), "{ok:?}");
        }
        for bad in ["", ".hidden", " a.png", "a.png ", "a.png.", "a/b.png", "a\\b.png", "C:a.png", "a:b", "a*b", "a?b", "a\"b", "a<b", "a|b", "a\nb", "..", &"a".repeat(MAX_WRITE_NAME + 1)] {
            assert!(!is_write_name(bad), "{bad:?}");
            assert_eq!(FromPlugin::Write { request: RequestId(1), name: bad.into(), beside: None }.check(1), Err(Fault::WriteName), "{bad:?}");
        }
    }

    #[test]
    fn device_names_and_runnable_extensions_are_never_written() {
        for bad in ["CON", "con", "NUL", "AUX", "PRN", "COM1", "com9.png", "LPT1.txt", "COM\u{b9}", "LPT\u{b2}.png", "nul.tar.gz", "Con.PNG"] {
            assert!(!is_write_name(bad), "{bad:?}");
        }
        for bad in ["setup.exe", "run.bat", "run.BAT", "x.lnk", "a.url", "a.scr", "desktop.ini", "autorun.inf", "a.ps1", "a.cmd", "a.com", "a.msi", "a.dll", "a.js", "a.vbs", "a.hta", "a.reg", "a.jar", "a.settingcontent-ms", "a.appref-ms", "a.png.exe"] {
            assert!(!is_write_name(bad), "{bad:?}");
            assert_eq!(FromPlugin::Write { request: RequestId(1), name: bad.into(), beside: None }.check(1), Err(Fault::WriteName), "{bad:?}");
        }
        for ext in BLOCKED_EXTENSIONS {
            assert!(!is_write_name(&format!("a.{ext}")), "{ext}");
        }
    }

    #[test]
    fn the_host_and_framing_headers_are_the_hosts_alone() {
        let http = |name: &str| FromPlugin::Http { request: RequestId(1), method: Method::Get, url: "https://a.b/".into(), headers: vec![Header { name: name.into(), value: "x".into() }], wait: None, after: None }.check(0);
        for bad in ["Host", "host", "HOST", "Content-Length", "Transfer-Encoding", "Connection", "Keep-Alive", "Upgrade", "TE", "Trailer", "Expect", "Cookie", "Cookie2", "Proxy-Authorization", "proxy-connection", "Proxy-Anything"] {
            assert_eq!(http(bad), Err(Fault::Header), "{bad:?}");
        }
        for ok in ["Authorization", "Accept", "Content-Type", "X-Api-Key", "Proxyless", "User-Agent"] {
            assert_eq!(http(ok), Ok(()), "{ok:?}");
        }
        for name in BLOCKED_HEADERS {
            assert_eq!(http(name), Err(Fault::Header), "{name}");
        }
    }

    #[test]
    fn urls_are_https_and_headers_are_printable_ascii() {
        let http = |url: &str, headers: Vec<(&str, &str)>| FromPlugin::Http {
            request: RequestId(1),
            method: Method::Get,
            url: url.into(),
            headers: headers.into_iter().map(|(n, v)| Header { name: n.into(), value: v.into() }).collect(),
            wait: None,
            after: None,
        }
        .check(0);
        assert_eq!(http("https://api.example.com/v1?x=1&y=%20", vec![("Accept", "image/png"), ("X-Empty", "")]), Ok(()));
        assert_eq!(http("http://api.example.com/", vec![]), Err(Fault::Url));
        assert_eq!(http("https://user@api.example.com/", vec![]), Err(Fault::Url));
        assert_eq!(http("", vec![]), Err(Fault::Url));
        assert_eq!(http("https://api.example.com/\r\nHost: evil.com", vec![]), Err(Fault::Url));
        assert_eq!(http("https://api.example.com/a b", vec![]), Err(Fault::Url));
        assert_eq!(http("https://api.example.com/x#f", vec![]), Err(Fault::Url));
        assert_eq!(http("https://api.example.com:443/", vec![]), Err(Fault::Url));
        assert_eq!(http("https://api.example.com/\u{0}", vec![]), Err(Fault::Url));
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
