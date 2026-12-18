//! One plug-in from `Open` to `Close`: the sandbox's policy around the engine. The session owns the instance, the
//! last tree, the files the person dropped (numbered for the plug-in, with their paths kept here), the pictures the
//! plug-in sent and its open requests. Every message to the plug-in goes through [`Session::send`]'s loop: the frame
//! in, the frames out, each checked, each turned into an [`Action`] for the program or answered on the spot when the
//! manifest does not allow it (`refused`) or the thing asked for is not there (`missing`). A fault stops the session
//! for good; the program drops it and the panel.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use ft_plugin_core::manifest::Plugin;
use ft_plugin_core::protocol::{self, FileId, FileOutcome, FromPlugin, Header, HttpOutcome, Level, Method, PictureId, RequestId, ToPlugin, WriteOutcome};
use ft_plugin_core::ui::{DroppedFile, Event, Kind, Tree};
use ft_plugin_core::{wire, API};

use crate::engine::{Engine, LoadError, Sandbox, Trap};
use crate::Limits;

/// Pictures a plug-in may have sent at once.
pub const MAX_PICTURES: usize = 64;

/// What the program does for the plug-in, in order. The program answers `Read`, `Write` and `Http` through
/// [`Session::file_read`], [`Session::written`] and [`Session::http`] with the request's number.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Draw this tree (also kept as [`Session::tree`]).
    Ui(Tree),
    /// Read the file at `path` and answer `request`.
    Read { request: RequestId, file: FileId, path: PathBuf },
    /// Write `bytes` as a file named `name` where the person agreed, next to `beside` when the setting says so.
    Write { request: RequestId, name: String, bytes: Vec<u8>, beside: Option<PathBuf> },
    /// Send this request through the system HTTP and answer `request`. The address passed the manifest's `net`.
    Http { request: RequestId, method: Method, url: String, headers: Vec<Header>, body: Vec<u8> },
    /// A picture arrived or changed ([`Session::picture`] has its bytes).
    Picture(PictureId),
    Notify { text: String, level: Level },
    /// The plug-in is done: close the panel and drop the session.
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

/// Why the session stopped. After one of these every call answers [`Fault::Stopped`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    Load(LoadError),
    Trap(Trap),
    /// A frame the host could not read.
    Wire(wire::Error),
    /// A message that failed [`FromPlugin::check`].
    Message(protocol::Fault),
    /// A request number still open, used again.
    Request(RequestId),
    /// More than [`MAX_PICTURES`] pictures.
    Pictures,
    /// The session had already stopped or closed.
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pending {
    Read,
    Write,
    Http,
}

pub struct Session {
    plugin: Plugin,
    limits: Limits,
    sandbox: Box<dyn Sandbox>,
    tree: Option<Tree>,
    files: BTreeMap<FileId, Dropped>,
    next_file: u32,
    requests: HashMap<RequestId, Pending>,
    pictures: HashMap<PictureId, Vec<u8>>,
    state: State,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum State {
    Open,
    Closed,
    Stopped(Fault),
}

impl Session {
    /// Loads `wasm` under `plugin`'s manifest and sends `Open`; the actions are the plug-in's first tree.
    pub fn open(engine: &Engine, plugin: Plugin, wasm: &[u8], limits: Limits) -> Result<(Session, Vec<Action>), Fault> {
        let sandbox = engine.load(wasm, &limits).map_err(Fault::Load)?;
        let mut session = Session {
            plugin,
            limits,
            sandbox,
            tree: None,
            files: BTreeMap::new(),
            next_file: 1,
            requests: HashMap::new(),
            pictures: HashMap::new(),
            state: State::Open,
        };
        let actions = session.send(ToPlugin::Open { api: API }, Vec::new())?;
        Ok((session, actions))
    }

    pub fn plugin(&self) -> &Plugin {
        &self.plugin
    }

    /// The last tree the plug-in sent.
    pub fn tree(&self) -> Option<&Tree> {
        self.tree.as_ref()
    }

    /// A picture the plug-in sent, by its number.
    pub fn picture(&self, id: PictureId) -> Option<&[u8]> {
        self.pictures.get(&id).map(Vec::as_slice)
    }

    /// A dropped file, by the number the plug-in knows it by.
    pub fn file(&self, id: FileId) -> Option<&Dropped> {
        self.files.get(&id)
    }

    /// The instance's linear memory right now, in bytes.
    pub fn memory_bytes(&self) -> usize {
        self.sandbox.memory_bytes()
    }

    pub fn is_open(&self) -> bool {
        self.state == State::Open
    }

    /// What was typed after the keyword, whole.
    pub fn input(&mut self, text: &str) -> Result<Vec<Action>, Fault> {
        self.send(ToPlugin::Input { text: text.to_string() }, Vec::new())
    }

    /// A component was used. Files dropped go through [`Session::drop_files`], which numbers them.
    pub fn event(&mut self, event: Event) -> Result<Vec<Action>, Fault> {
        if let Event::Dropped { .. } = event {
            return Ok(Vec::new());
        }
        self.send(ToPlugin::Event { event }, Vec::new())
    }

    /// Files dropped on the drop zone `zone`: the ones its `accept` takes (and only the first unless `multiple`)
    /// are numbered and told to the plug-in. Nothing is sent when the zone is not in the last tree or nothing is
    /// accepted.
    pub fn drop_files(&mut self, zone: &str, files: Vec<Dropped>) -> Result<Vec<Action>, Fault> {
        let Some(Kind::DropZone { accept, multiple, .. }) = self.tree.as_ref().and_then(|t| t.find(zone)).map(|n| &n.kind) else {
            return Ok(Vec::new());
        };
        let taken: Vec<Dropped> = files.into_iter().filter(|f| accept.is_empty() || accept.iter().any(|e| has_extension(&f.name, e))).take(if *multiple { usize::MAX } else { 1 }).collect();
        if taken.is_empty() {
            return Ok(Vec::new());
        }
        let mut told = Vec::with_capacity(taken.len());
        for f in taken {
            let id = FileId(self.next_file);
            self.next_file += 1;
            told.push(DroppedFile { file: id, name: f.name.clone(), size: f.size });
            self.files.insert(id, f);
        }
        self.send(ToPlugin::Event { event: Event::Dropped { id: zone.to_string(), files: told } }, Vec::new())
    }

    /// The program's answer to a `Read`: `bytes` with `Data`, nothing otherwise. An answer to a request that is not
    /// open is ignored.
    pub fn file_read(&mut self, request: RequestId, outcome: FileOutcome, bytes: Vec<u8>) -> Result<Vec<Action>, Fault> {
        if self.requests.remove(&request) != Some(Pending::Read) {
            return Ok(Vec::new());
        }
        let (outcome, bytes) = match outcome {
            FileOutcome::Data { size } if bytes.len() > self.payload_limit() => (FileOutcome::TooLarge { size }, Vec::new()),
            FileOutcome::Data { .. } => (FileOutcome::Data { size: bytes.len() as u64 }, bytes),
            other => (other, Vec::new()),
        };
        self.send(ToPlugin::File { request, outcome }, bytes)
    }

    /// The program's answer to a `Write`.
    pub fn written(&mut self, request: RequestId, outcome: WriteOutcome) -> Result<Vec<Action>, Fault> {
        if self.requests.remove(&request) != Some(Pending::Write) {
            return Ok(Vec::new());
        }
        self.send(ToPlugin::Written { request, outcome }, Vec::new())
    }

    /// The program's answer to an `Http`: `body` with `Response`, nothing otherwise.
    pub fn http(&mut self, request: RequestId, outcome: HttpOutcome, body: Vec<u8>) -> Result<Vec<Action>, Fault> {
        if self.requests.remove(&request) != Some(Pending::Http) {
            return Ok(Vec::new());
        }
        let (outcome, body) = match outcome {
            HttpOutcome::Response { .. } if body.len() > self.payload_limit() => (HttpOutcome::TooLarge, Vec::new()),
            HttpOutcome::Response { status, headers } => (HttpOutcome::Response { status, headers }, body),
            other => (other, Vec::new()),
        };
        self.send(ToPlugin::Http { request, outcome }, body)
    }

    /// The panel is closing: `Close` goes to the plug-in, and whatever it answers, the session is closed after. The
    /// program drops it then, which drops the instance and its memory.
    pub fn close(&mut self) -> Result<Vec<Action>, Fault> {
        let result = self.send(ToPlugin::Close, Vec::new());
        if self.state == State::Open {
            self.state = State::Closed;
        }
        result
    }

    fn payload_limit(&self) -> usize {
        self.limits.frame_bytes.saturating_sub(wire::HEADER + wire::MAX_JSON).min(wire::MAX_PAYLOAD)
    }

    /// The loop: `message` to the plug-in, its frames read, checked and acted on; the answers the session gives on
    /// its own (`refused`, `missing`) go to the plug-in in the same call, in order, until there is nothing left.
    fn send(&mut self, message: ToPlugin, payload: Vec<u8>) -> Result<Vec<Action>, Fault> {
        if self.state != State::Open {
            return Err(Fault::Stopped);
        }
        match self.run(message, payload) {
            Ok(actions) => Ok(actions),
            Err(fault) => {
                self.state = State::Stopped(fault.clone());
                Err(fault)
            }
        }
    }

    fn run(&mut self, message: ToPlugin, payload: Vec<u8>) -> Result<Vec<Action>, Fault> {
        let mut queue = std::collections::VecDeque::new();
        queue.push_back((message, payload));
        let mut actions = Vec::new();
        while let Some((message, payload)) = queue.pop_front() {
            let closing = matches!(message, ToPlugin::Close);
            let frame = wire::to_plugin(&message, &payload);
            let frames = self.sandbox.handle(&frame).map_err(Fault::Trap)?;
            for frame in frames {
                let (reply, payload) = wire::from_plugin(&frame).map_err(Fault::Wire)?;
                reply.check(payload.len()).map_err(Fault::Message)?;
                if self.state != State::Open {
                    break;
                }
                match reply {
                    FromPlugin::Ui { tree } => {
                        if !closing {
                            self.tree = Some(tree.clone());
                            actions.push(Action::Ui(tree));
                        }
                    }
                    FromPlugin::Read { request, file } => {
                        if !self.plugin.files.read {
                            queue.push_back((ToPlugin::File { request, outcome: FileOutcome::Refused }, Vec::new()));
                        } else if let Some(path) = self.files.get(&file).map(|d| d.path.clone()) {
                            self.begin(request, Pending::Read)?;
                            actions.push(Action::Read { request, file, path });
                        } else {
                            queue.push_back((ToPlugin::File { request, outcome: FileOutcome::Missing }, Vec::new()));
                        }
                    }
                    FromPlugin::Write { request, name, beside } => {
                        if !self.plugin.files.write {
                            queue.push_back((ToPlugin::Written { request, outcome: WriteOutcome::Refused }, Vec::new()));
                        } else {
                            self.begin(request, Pending::Write)?;
                            let beside = beside.and_then(|f| self.files.get(&f)).map(|d| d.path.clone());
                            actions.push(Action::Write { request, name, bytes: payload.to_vec(), beside });
                        }
                    }
                    FromPlugin::Http { request, method, url, headers } => {
                        if !self.plugin.allows_url(&url) {
                            queue.push_back((ToPlugin::Http { request, outcome: HttpOutcome::Refused }, Vec::new()));
                        } else {
                            self.begin(request, Pending::Http)?;
                            actions.push(Action::Http { request, method, url, headers, body: payload.to_vec() });
                        }
                    }
                    FromPlugin::Picture { picture } => {
                        if !self.pictures.contains_key(&picture) && self.pictures.len() >= MAX_PICTURES {
                            return Err(Fault::Pictures);
                        }
                        self.pictures.insert(picture, payload.to_vec());
                        actions.push(Action::Picture(picture));
                    }
                    FromPlugin::Notify { text, level } => actions.push(Action::Notify { text, level }),
                    FromPlugin::Close => {
                        self.state = State::Closed;
                        actions.push(Action::Close);
                    }
                }
            }
            if self.state != State::Open {
                break;
            }
        }
        Ok(actions)
    }

    fn begin(&mut self, request: RequestId, pending: Pending) -> Result<(), Fault> {
        if self.requests.insert(request, pending).is_some() {
            return Err(Fault::Request(request));
        }
        Ok(())
    }
}

/// Whether `name` ends in `.ext`, the extension compared without regard to ASCII case.
fn has_extension(name: &str, ext: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(stem, e)| !stem.is_empty() && e.eq_ignore_ascii_case(ext))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_match_without_regard_to_case_and_need_a_stem() {
        assert!(has_extension("a.PNG", "png"));
        assert!(has_extension("a.b.png", "png"));
        assert!(!has_extension("a.jpg", "png"));
        assert!(!has_extension(".png", "png"));
        assert!(!has_extension("png", "png"));
    }
}
