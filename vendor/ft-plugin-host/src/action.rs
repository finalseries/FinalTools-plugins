//! What passes between the host and the program around it.

use std::path::PathBuf;
use std::time::Duration;

use ft_plugin_core::protocol::{FileId, Header, Level, Method, PictureId, RequestId};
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

/// What the program does for the plug-in, in order. It answers `Read`, `Write`, `Http` and `Save` with the request's
/// number.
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
    /// A picture arrived or changed.
    Picture(PictureId),
    /// 打开所在文件夹: open the folder of the file at `path`, one this plug-in wrote, with the file selected
    /// (`SHOpenFolderAndSelectItems`); never the file itself. At most one for each event.
    Reveal { path: PathBuf },
    Notify { text: String, level: Level },
    /// The plug-in is done with its panel: close it.
    Close,
}

/// A file the person dropped on the panel, as the program knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dropped {
    pub path: PathBuf,
    /// The file's name with its extension.
    pub name: String,
    pub size: u64,
}
