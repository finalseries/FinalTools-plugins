//! One plug-in from `Open` to `Close`: the sandbox's policy around the engine. The session owns the instance, the
//! last tree, the files the person dropped (numbered for the plug-in, with their paths kept here), the pictures the
//! plug-in sent and its open requests. Every message to the plug-in goes through [`Session::send`]'s loop: the frame
//! in, the frames out, each checked, each turned into an [`Action`] for the program or answered on the spot when the
//! manifest does not allow it (`refused`) or the thing asked for is not there (`missing`). Each such answer is one
//! more call into the plug-in inside the same loop, so the loop is bounded: so many answers per program call, so
//! many bytes out of the plug-in per program call, so many bytes of pictures kept ([`crate::Limits`]); past any of
//! these the plug-in is stopped. A fault stops the session for good; the program drops it and the panel.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::time::Duration;

use ft_plugin_core::manifest::{self, Plugin};
use ft_plugin_core::protocol::{self, FileId, FileOutcome, FromPlugin, Header, HttpOutcome, Level, Method, PictureId, RecordOutcome, RequestId, SaveOutcome, ToPlugin, WriteOutcome};
use ft_plugin_core::ui::{DroppedFile, Event, Kind, Tree};
use ft_plugin_core::{wire, API};

use crate::engine::{Engine, LoadError, Sandbox, Stop, Trap, Watch};
use crate::Limits;

/// Pictures a plug-in may have sent at once (their bytes together are bounded by [`crate::Limits::picture_bytes`]).
pub const MAX_PICTURES: usize = 64;

/// What the program has of the plug-in's record when it opens one ([`RecordOutcome`], with the bytes in it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Record {
    Data(Vec<u8>),
    Empty,
    Unreadable,
    Failed,
}

/// What the program does for the plug-in, in order. The program answers `Read`, `Write`, `Http` and `Save` through
/// [`Session::file_read`], [`Session::written`], [`Session::http`] and [`Session::saved`] with the request's number.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Draw this tree (also kept as [`Session::tree`]).
    Ui(Tree),
    /// Read the file at `path` and answer `request`.
    Read { request: RequestId, file: FileId, path: PathBuf },
    /// Write `bytes` as a file named `name` where the person agreed, next to `beside` when the setting says so.
    Write { request: RequestId, name: String, bytes: Vec<u8>, beside: Option<PathBuf> },
    /// Send this request through the system HTTP and answer `request`. `url` is the address as the plug-in wrote it
    /// and `target` is the same read by [`ft_plugin_core::url::parse`], the parser the system HTTP uses: its host passed
    /// the manifest's `net`, so the request goes to that host and no other. Redirects are not followed on their own
    /// (design.md, section 3). `wait` is how long the server has for its headers and for each part of the body, `after` how long the request is held before
    /// it is sent.
    Http { request: RequestId, method: Method, url: String, target: ft_plugin_core::url::Url, headers: Vec<Header>, body: Vec<u8>, wait: Duration, after: Duration },
    /// Keep `bytes` as the plug-in's record, or forget the record when there are none, and answer `request`.
    Save { request: RequestId, bytes: Vec<u8> },
    /// A picture arrived or changed ([`Session::picture`] has its bytes).
    Picture(PictureId),
    /// 打开所在文件夹: open the folder of the file at `path`, one this plug-in wrote, with the file selected
    /// (`SHOpenFolderAndSelectItems`); never the file itself. At most one per program call, and only in answer to an
    /// event.
    Reveal { path: PathBuf },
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
    /// The manifest handed to `open` does not pass [`manifest::check`] (the program checks it again before each load).
    Manifest(manifest::Refusal),
    /// The module could not be loaded. Never [`LoadError::Trap`]: a trap, the time limit or a stop while `ft_api`
    /// runs is [`Fault::Trap`], as it is in every later call.
    Load(LoadError),
    Trap(Trap),
    /// A frame the host could not read.
    Wire(wire::Error),
    /// A message that failed [`FromPlugin::check`].
    Message(protocol::Fault),
    /// A request number still open, used again.
    Request(RequestId),
    /// More than [`MAX_PICTURES`] pictures, or more bytes of them together than [`crate::Limits::picture_bytes`].
    Pictures,
    /// A `Reveal` of a number that is not a file this plug-in wrote, or one not in answer to an event (a person's
    /// action), or a second one in the same program call.
    Reveal(FileId),
    /// More answers of the session's own in one program call than [`crate::Limits::replies_per_message`].
    Replies,
    /// More bytes out of the plug-in in one program call than [`crate::Limits::bytes_per_message`].
    Bytes,
    /// The session had already stopped or closed.
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pending {
    Read,
    Write,
    Http,
    Save,
}

pub struct Session {
    plugin: Plugin,
    limits: Limits,
    sandbox: Box<dyn Sandbox>,
    tree: Option<Tree>,
    /// The files the person dropped, the only ones a `Read` or a `Write`'s `beside` may name.
    files: BTreeMap<FileId, Dropped>,
    /// The files this plug-in wrote, the only ones a `Reveal` may name. Numbered in the same series as `files`.
    written: BTreeMap<FileId, PathBuf>,
    next_file: u32,
    requests: HashMap<RequestId, Pending>,
    pictures: HashMap<PictureId, Vec<u8>>,
    picture_bytes: usize,
    /// Whether a `Save` goes to the program; otherwise the session answers it with `Failed`.
    saves: bool,
    /// The program's handle to end a running call from another thread ([`Session::stop_handle`]).
    stop: Stop,
    state: State,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum State {
    Open,
    Closed,
    Stopped(Fault),
}

impl Session {
    /// Checks `plugin`'s manifest again, loads `wasm` under it and sends `Open`; the actions are the plug-in's
    /// first tree.
    pub fn open(engine: &Engine, plugin: Plugin, wasm: &[u8], limits: Limits) -> Result<(Session, Vec<Action>), Fault> {
        Session::open_with(engine, plugin, wasm, limits, Stop::new())
    }

    /// [`Session::open`] under a [`Stop`] the program already holds, so that the load and `Open` can be ended from
    /// another thread too (the panel closed while the plug-in was still starting). `ft_api` and `Open` share one
    /// [`Limits::time_per_message`](crate::Limits::time_per_message); a stop or the time running out in either is
    /// [`Fault::Trap`] with [`Trap::Cancelled`] or [`Trap::Time`], as in any later call.
    pub fn open_with(engine: &Engine, plugin: Plugin, wasm: &[u8], limits: Limits, stop: Stop) -> Result<(Session, Vec<Action>), Fault> {
        Session::start(engine, plugin, wasm, limits, stop, None)
    }

    /// [`Session::open_with`] for a program that keeps records: `Open` hands the plug-in what is kept for it, and the
    /// plug-in may answer with [`Action::Save`]. Without this a `Save` is answered with `Failed`.
    pub fn open_with_record(engine: &Engine, plugin: Plugin, wasm: &[u8], limits: Limits, stop: Stop, record: Record) -> Result<(Session, Vec<Action>), Fault> {
        Session::start(engine, plugin, wasm, limits, stop, Some(record))
    }

    fn start(engine: &Engine, plugin: Plugin, wasm: &[u8], limits: Limits, stop: Stop, record: Option<Record>) -> Result<(Session, Vec<Action>), Fault> {
        let plugin = manifest::check(&plugin.to_manifest()).map_err(Fault::Manifest)?;
        let watch = Watch::new(&stop, &limits);
        let sandbox = engine.load(wasm, &limits, &watch).map_err(|e| match e {
            LoadError::Trap(trap) => Fault::Trap(trap),
            other => Fault::Load(other),
        })?;
        let mut session = Session {
            plugin,
            limits,
            sandbox,
            tree: None,
            files: BTreeMap::new(),
            written: BTreeMap::new(),
            next_file: 1,
            requests: HashMap::new(),
            pictures: HashMap::new(),
            picture_bytes: 0,
            // A record that could not be read just now is not written over: the plug-in never saw what is in it. One
            // that can never be opened again (`Unreadable`) is: the next save replaces it, as `RecordOutcome` says.
            saves: !matches!(record, None | Some(Record::Failed)),
            stop,
            state: State::Open,
        };
        let (record, bytes) = match record {
            Some(Record::Data(bytes)) => (Some(RecordOutcome::Data { size: bytes.len() as u64 }), bytes),
            Some(Record::Empty) => (Some(RecordOutcome::Empty), Vec::new()),
            Some(Record::Unreadable) => (Some(RecordOutcome::Unreadable), Vec::new()),
            Some(Record::Failed) => (Some(RecordOutcome::Failed), Vec::new()),
            None => (None, Vec::new()),
        };
        let actions = session.send_watched(ToPlugin::Open { api: API, record }, bytes, &watch)?;
        Ok((session, actions))
    }

    /// A handle the program keeps on its interface thread while this session runs on the plug-in's: using it ends the
    /// call that is running at the end of its current fuel slice with [`Trap::Cancelled`] (and so stops the session),
    /// and every later call. The way to close a panel whose plug-in is busy.
    pub fn stop_handle(&self) -> Stop {
        self.stop.clone()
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

    /// The bytes of every picture kept, together.
    pub fn picture_bytes(&self) -> usize {
        self.picture_bytes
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

    /// Closes request `request` if it is open and of this kind. An answer that comes twice, or late, leaves a request
    /// of another kind that has its number by now as it is.
    fn answered(&mut self, request: RequestId, kind: Pending) -> bool {
        let open = self.requests.get(&request) == Some(&kind);
        if open {
            self.requests.remove(&request);
        }
        open
    }

    /// The program's answer to a `Read`: `bytes` with `Data`, nothing otherwise. An answer to a request that is not
    /// open is ignored.
    pub fn file_read(&mut self, request: RequestId, outcome: FileOutcome, bytes: Vec<u8>) -> Result<Vec<Action>, Fault> {
        if !self.answered(request, Pending::Read) {
            return Ok(Vec::new());
        }
        let (outcome, bytes) = match outcome {
            FileOutcome::Data { size } if bytes.len() > self.payload_limit() => (FileOutcome::TooLarge { size }, Vec::new()),
            FileOutcome::Data { .. } => (FileOutcome::Data { size: bytes.len() as u64 }, bytes),
            other => (other, Vec::new()),
        };
        self.send(ToPlugin::File { request, outcome }, bytes)
    }

    /// The program's answer to a `Write`: `Ok(path)` with the file as written (its name is the path's last part;
    /// the plug-in is told the name and a number it may `Reveal` the file by), or the outcome that says why not (an
    /// `Err` of `Written` is told as `Failed`: only the session gives a written file its number).
    pub fn written(&mut self, request: RequestId, outcome: Result<PathBuf, WriteOutcome>) -> Result<Vec<Action>, Fault> {
        if !self.answered(request, Pending::Write) {
            return Ok(Vec::new());
        }
        let outcome = match outcome {
            Ok(path) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let file = FileId(self.next_file);
                self.next_file += 1;
                self.written.insert(file, path);
                WriteOutcome::Written { file, name }
            }
            Err(WriteOutcome::Written { .. }) => WriteOutcome::Failed,
            Err(other) => other,
        };
        self.send(ToPlugin::Written { request, outcome }, Vec::new())
    }

    /// The program's answer to an `Http`: `body` with `Response`, nothing otherwise.
    pub fn http(&mut self, request: RequestId, outcome: HttpOutcome, body: Vec<u8>) -> Result<Vec<Action>, Fault> {
        if !self.answered(request, Pending::Http) {
            return Ok(Vec::new());
        }
        let (outcome, body) = match outcome {
            HttpOutcome::Response { .. } if body.len() > self.payload_limit() => (HttpOutcome::TooLarge, Vec::new()),
            HttpOutcome::Response { status, headers } => (HttpOutcome::Response { status, headers }, body),
            other => (other, Vec::new()),
        };
        self.send(ToPlugin::Http { request, outcome }, body)
    }

    /// The program's answer to a `Save`.
    pub fn saved(&mut self, request: RequestId, outcome: SaveOutcome) -> Result<Vec<Action>, Fault> {
        if !self.answered(request, Pending::Save) {
            return Ok(Vec::new());
        }
        self.send(ToPlugin::Saved { request, outcome }, Vec::new())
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
        // One time limit for the whole program call, the session's own answers included.
        let watch = Watch::new(&self.stop, &self.limits);
        self.send_watched(message, payload, &watch)
    }

    fn send_watched(&mut self, message: ToPlugin, payload: Vec<u8>, watch: &Watch) -> Result<Vec<Action>, Fault> {
        if self.state != State::Open {
            return Err(Fault::Stopped);
        }
        match self.run(message, payload, watch) {
            Ok(actions) => Ok(actions),
            Err(fault) => {
                self.state = State::Stopped(fault.clone());
                Err(fault)
            }
        }
    }

    fn run(&mut self, message: ToPlugin, payload: Vec<u8>, watch: &Watch) -> Result<Vec<Action>, Fault> {
        let closing = matches!(message, ToPlugin::Close);
        // A `Reveal` opens a window on the person's screen: only in answer to something the person did (an event),
        // and once per program call.
        let mut reveals_left = usize::from(matches!(message, ToPlugin::Event { .. }));
        let mut queue = std::collections::VecDeque::new();
        queue.push_back((message, payload));
        let mut actions = Vec::new();
        let mut replies = 0usize;
        let mut bytes = 0usize;
        let (reply_limit, byte_limit) = (self.limits.replies_per_message, self.limits.bytes_per_message);
        while let Some((message, payload)) = queue.pop_front() {
            let frame = wire::to_plugin(&message, &payload);
            let frames = self.sandbox.handle(&frame, watch).map_err(Fault::Trap)?;
            bytes = bytes.saturating_add(frames.iter().map(Vec::len).sum());
            if bytes > byte_limit {
                return Err(Fault::Bytes);
            }
            for frame in frames {
                let (reply, payload) = wire::from_plugin(&frame).map_err(Fault::Wire)?;
                reply.check(payload.len()).map_err(Fault::Message)?;
                if self.state != State::Open {
                    break;
                }
                // While closing, only the plug-in's own `Close` counts; nothing else is drawn, asked or kept.
                if closing {
                    if let FromPlugin::Close = reply {
                        self.state = State::Closed;
                        actions.push(Action::Close);
                    }
                    continue;
                }
                let mut answer = |queue: &mut std::collections::VecDeque<(ToPlugin, Vec<u8>)>, m: ToPlugin| -> Result<(), Fault> {
                    replies += 1;
                    if replies > reply_limit {
                        return Err(Fault::Replies);
                    }
                    queue.push_back((m, Vec::new()));
                    Ok(())
                };
                match reply {
                    FromPlugin::Ui { tree } => {
                        self.tree = Some(tree.clone());
                        actions.push(Action::Ui(tree));
                    }
                    FromPlugin::Read { request, file } => {
                        if !self.plugin.files.read {
                            answer(&mut queue, ToPlugin::File { request, outcome: FileOutcome::Refused })?;
                        } else if let Some(path) = self.files.get(&file).map(|d| d.path.clone()) {
                            self.begin(request, Pending::Read)?;
                            actions.push(Action::Read { request, file, path });
                        } else {
                            answer(&mut queue, ToPlugin::File { request, outcome: FileOutcome::Missing })?;
                        }
                    }
                    FromPlugin::Write { request, name, beside } => {
                        if !self.plugin.files.write {
                            answer(&mut queue, ToPlugin::Written { request, outcome: WriteOutcome::Refused })?;
                        } else {
                            self.begin(request, Pending::Write)?;
                            let beside = beside.and_then(|f| self.files.get(&f)).map(|d| d.path.clone());
                            actions.push(Action::Write { request, name, bytes: payload.to_vec(), beside });
                        }
                    }
                    FromPlugin::Http { request, method, url, headers, wait, after } => match manifest::plugin_url(&url).filter(|u| self.plugin.net.contains(&u.host)) {
                        Some(target) => {
                            self.begin(request, Pending::Http)?;
                            let wait = Duration::from_secs(u64::from(wait.unwrap_or(protocol::DEFAULT_WAIT)));
                            let after = Duration::from_secs(u64::from(after.unwrap_or(0)));
                            actions.push(Action::Http { request, method, url, target, headers, body: payload.to_vec(), wait, after });
                        }
                        None => answer(&mut queue, ToPlugin::Http { request, outcome: HttpOutcome::Refused })?,
                    },
                    FromPlugin::Save { request } => {
                        if !self.saves {
                            answer(&mut queue, ToPlugin::Saved { request, outcome: SaveOutcome::Failed })?;
                        } else if payload.len() > protocol::MAX_RECORD {
                            answer(&mut queue, ToPlugin::Saved { request, outcome: SaveOutcome::TooLarge })?;
                        } else {
                            self.begin(request, Pending::Save)?;
                            actions.push(Action::Save { request, bytes: payload.to_vec() });
                        }
                    }
                    FromPlugin::Picture { picture } => {
                        let before = self.pictures.get(&picture).map_or(0, Vec::len);
                        let after = self.picture_bytes - before + payload.len();
                        if (!self.pictures.contains_key(&picture) && self.pictures.len() >= MAX_PICTURES) || after > self.limits.picture_bytes {
                            return Err(Fault::Pictures);
                        }
                        self.picture_bytes = after;
                        self.pictures.insert(picture, payload.to_vec());
                        actions.push(Action::Picture(picture));
                    }
                    FromPlugin::Reveal { file } => {
                        let path = self.written.get(&file).filter(|_| reveals_left > 0).ok_or(Fault::Reveal(file))?;
                        reveals_left -= 1;
                        actions.push(Action::Reveal { path: path.clone() });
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
