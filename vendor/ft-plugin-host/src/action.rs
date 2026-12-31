//! What passes between the host and the program around it.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use ft_plugin_core::protocol::{Answer, FileId, Gauge, Header, Level, Method, PictureId, RequestId};
use ft_plugin_core::settings::Page;
use ft_plugin_core::strip::Strip;
use ft_plugin_core::ui::Tree;
use ft_plugin_core::url::Url;

/// What the program has of the plug-in's record when it opens the panel
/// ([`ft_plugin_core::protocol::RecordOutcome`], with the bytes in it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Record {
    Data(Vec<u8>),
    Empty,
    Unreadable,
    Failed,
}

/// What the program does for the plug-in, in order. It answers `Read`, `Write`, `Http`, `Save`, `Tool` and `Pass` with
/// the request's number.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Draw this tree.
    Ui(Tree),
    /// Read the file at `path` and answer `request`.
    Read { request: RequestId, file: FileId, path: PathBuf },
    /// Write `bytes` as a file named `name` where the person agreed, next to `beside` when the setting says so.
    Write { request: RequestId, name: String, bytes: Vec<u8>, beside: Option<PathBuf> },
    /// Send this request through the system HTTP and answer `request`. `url` is the address as the plug-in wrote it and
    /// `target` is the same read by [`ft_plugin_core::url::parse`], the parser the system HTTP uses. Redirects are not
    /// followed on their own. `wait` is how long the server has for its headers and for each part of the body, `after`
    /// how long the request is held before it is sent.
    Http { request: RequestId, method: Method, url: String, target: Url, headers: Vec<Header>, body: Vec<u8>, wait: Duration, after: Duration },
    /// Keep `bytes` as the plug-in's record, or forget the record when there are none, and answer `request`.
    Save { request: RequestId, bytes: Vec<u8> },
    /// Call `tool` of the plug-in's service with `arguments`, the text of a JSON object, and answer `request`. The name is one
    /// of a tool; whether it is among those in the manifest is the program's to see, as is whose sign-in it goes with.
    Tool { request: RequestId, tool: String, arguments: String },
    /// Show where the plug-in's service is connected. At most one for each event.
    Connect,
    /// A pass for what the plug-in's manifest uses the person's account for, and answer `request`. `ask`: the person may be
    /// asked for it now, if they did not allow it yet; otherwise that is the answer.
    Pass { request: RequestId, ask: bool },
    /// Open the sign-in to the person's account in their browser. At most one for each event.
    SignIn,
    /// A picture arrived or changed.
    Picture(PictureId),
    /// 打开所在文件夹: open the folder of the file at `path`, one this plug-in wrote, with the file selected
    /// (`SHOpenFolderAndSelectItems`); never the file itself. At most one for each event.
    Reveal { path: PathBuf },
    /// Close the panel and the input window, put this on the clipboard and paste it once where the person was before
    /// ([`ft_plugin_core::protocol::FromPlugin::Paste`]). At most one for each event.
    Paste { text: String },
    Notify { text: String, level: Level },
    /// Show these at the end of the input row, in place of those before. With a panel open or not.
    Gauges(Vec<(Gauge, GaugePictures)>),
    /// Show this over the input window with the bytes of its picture, in place of the one before, or nothing. With a panel open or
    /// not.
    Strip(Option<(Box<Strip>, Vec<u8>)>),
    /// Show these settings with the bytes of their pictures, in place of those before: with a panel open or not, while the
    /// person looks at them ([`crate::Host::open_settings`]).
    Settings { session: u32, page: Arc<Page>, pictures: Arc<[u8]> },
    /// Window `window` of the plug-in's shows the file it was given with this `number` ([`crate::Host::preview`]); 0 for none, and
    /// then `trouble` says why. Never of one that is not wanted any more.
    Preview { number: u32, window: u64, trouble: String },
    /// The panel, a window of the plug-in's own, was pressed behind another program: the input window comes to the front.
    Front,
    /// What the plug-in says to the newest [`crate::Host::ask`], by the number that gave, or that there is nothing to say. Once for each,
    /// however late: whether the text it is about is still there is the program's to see.
    Answer { ask: u32, answer: Option<Answer> },
    /// What came of [`crate::Host::removing`]: whether the plug-in is to be removed. Once.
    Removal { go: bool },
    /// The person wants it kept running, or not: [`crate::Host::stays`] tells it how it is then.
    Stay { on: bool },
    /// It put up a window of its own, without having been opened. [`Action::Close`] comes when that is done.
    Opened,
    /// The plug-in is done with its panel: close it.
    Close,
}

/// The bytes of a gauge's icon, and of what moves around it: by day and in the dark, empty where there is none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GaugePictures {
    pub icon: Vec<u8>,
    pub light: Vec<u8>,
    pub dark: Vec<u8>,
}

/// A file the person dropped on the panel, as the program knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dropped {
    pub path: PathBuf,
    /// The file's name with its extension.
    pub name: String,
    pub size: u64,
}
