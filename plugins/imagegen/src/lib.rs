//! AI pictures, the plug-in: type what to draw, and a service draws up to [`MAX_AT_ONCE`] pictures of it at the same
//! time: OpenAI's, on the person's ChatGPT subscription or with their own API key, or Google's Nano Banana with their
//! own Gemini key. Each picture is a request of its own, so one that fails leaves the others alone, and each is saved in
//! the Downloads folder as it comes, with its prompt written into the file.
//!
//! The panel is one path from the words to the pictures: the prompt and the button, the one setting that changes with
//! every picture (its shape), and the pictures in a gallery. Each press of the button is one more picture, whose tile is
//! there at once and is filled when it comes; pressing again needs no waiting. What is set once is behind a button, which opens by itself while something is missing. Looking at a
//! picture never touches what is being written; taking its prompt over is a button, and can be undone.
//!
//! The panel keeps the last pictures (prompt, settings, time, file name and a small copy); the pictures themselves are
//! files, and the plug-in cannot read back what it wrote. So one made since the panel opened can be gone on with from
//! here, as long as its bytes are still held ([`HELD_BUDGET`]); an older one is dropped on the panel.
//!
//! The parts that speak to the services, name the files and write the prompt into them are ported from ima2-gen; each
//! of those modules says so.

#![deny(unsafe_code)]

mod api;
mod base64;
pub mod canvas;
mod chatgpt;
mod name;
mod picture;
mod record;
#[allow(unsafe_code)]
mod shared;
mod side;

use std::cmp::Reverse;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use ft_plugin_guest::core::protocol::{
    FileId, FileOutcome, FromPlugin, Header, HttpOutcome, Level, Method, PictureId, RecordOutcome,
    RequestId, SaveOutcome, ToPlugin, WriteOutcome, MAX_WAIT,
};
use ft_plugin_guest::core::ui::{
    Event, Kind, ListRow, Node, Picture, RowButton, TextStyle, Tile, TileState, Tree, MAX_ID,
};
use ft_plugin_guest::{Host, Plugin};
use shown_pictures::Pictures;

use api::{
    Auth, Format, Lane, Params, Refusal, Settings, GEMINI_MODELS, MAX_PROMPT, MODELS, QUALITIES,
    RESOLUTIONS,
};
use chatgpt::{Device, Poll, Session};
use picture::Origin;
use record::{Record, MAX_ENTRIES};

/// Pictures being made at once: as many requests as the host carries at the same time.
pub const MAX_AT_ONCE: usize = 8;
/// Reference pictures sent with a prompt.
pub const MAX_REFERENCES: usize = 4;
/// One reference picture; as a data URL it stays under OpenAI's 20 MiB.
pub const MAX_REFERENCE_BYTES: u64 = 15_000_000;
/// All of them together: eight requests with them stay under what the host sends at once.
pub const MAX_REFERENCES_BYTES: usize = 20_000_000;
/// And for Gemini, whose whole request is 20 MB at most, with the pictures in base64.
pub const MAX_GEMINI_BYTES: usize = 14_000_000;
/// The bytes of the pictures made that are held to be gone on with; the oldest ones saved are let go past it.
pub const HELD_BUDGET: usize = 96 << 20;
/// Small pictures the panel may show at once, each with a number of its own: the gallery's and the references'.
const PICTURES: u32 = (MAX_ENTRIES + MAX_REFERENCES + MAX_AT_ONCE) as u32;
/// The number of the one shown large.
const LARGE: PictureId = PictureId(PICTURES);
/// At most one extra JPEG, for switching back to the previous picture.
const PREVIOUS_LIMIT: usize = 1 << 20;
/// Tiles side by side.
const COLUMNS: usize = 4;
/// Pictures made since the panel opened that are in sight without asking for all.
const IN_SIGHT: usize = 2 * COLUMNS;

const OLD_HOST: &str = "这个插件需要更新版的 FinalTools：现在的版本等不了生图那么久，也不能替插件保存密钥。更新后再打开。";

pub struct ImageGen {
    /// The host keeps records, and so waits as long as a request asks.
    host_ok: bool,
    /// What is saved now will be there next time.
    keeps: bool,
    /// There is a record this version cannot read, a newer one's maybe: it stays until the person has it replaced.
    foreign: bool,
    /// The host writes records in order. Only the latest acknowledgement still matters.
    saving: Option<RequestId>,
    /// Last record loaded or sent, including a write still waiting for acknowledgement.
    last_record: Vec<u8>,
    /// Something the record holds may have changed since it was last put together.
    changed: bool,
    /// A failed save was said already.
    save_warned: bool,
    next_request: u32,
    next_id: u32,
    lane: Lane,
    session: Option<Session>,
    sign_in: SignIn,
    /// The request for new tokens; the pictures that need them wait for it.
    renewing: Option<RequestId>,
    /// Requests whose answers no longer matter. The host carries them all the same, so each still has its place.
    strays: Vec<RequestId>,
    openai: KeySlot,
    gemini: KeySlot,
    prompt: String,
    settings: Settings,
    /// The prompt and settings another picture's took the place of, until something is typed.
    before: Option<(String, Settings)>,
    references: Vec<Reference>,
    jobs: Vec<Job>,
    /// The last one the record brought; those after it were made since.
    restored: u32,
    /// The one asked for last first.
    entries: Vec<Entry>,
    /// The picture or the job shown large.
    shown: Option<u32>,
    /// The next picture is shown when it comes: the person has not chosen one since they started it.
    follow: bool,
    /// The picture that is under [`LARGE`].
    large: Option<u32>,
    pictures: Pictures,
    /// Seconds the last picture took.
    took: Option<u64>,
    settings_open: bool,
    /// The whole gallery is shown.
    all: bool,
    /// 清空记录 was pressed once.
    clearing: bool,
    side: side::Side,
}

impl Default for ImageGen {
    fn default() -> Self {
        ImageGen {
            host_ok: false,
            keeps: false,
            foreign: false,
            saving: None,
            last_record: Vec::new(),
            changed: false,
            save_warned: false,
            next_request: 0,
            next_id: 0,
            lane: Lane::default(),
            session: None,
            sign_in: SignIn::Idle,
            renewing: None,
            strays: Vec::new(),
            openai: KeySlot::holding(Lane::Key, String::new()),
            gemini: KeySlot::holding(Lane::Gemini, String::new()),
            prompt: String::new(),
            settings: Settings::default(),
            before: None,
            references: Vec::new(),
            restored: 0,
            jobs: Vec::new(),
            entries: Vec::new(),
            shown: None,
            follow: false,
            large: None,
            pictures: Pictures::default(),
            took: None,
            settings_open: false,
            all: false,
            clearing: false,
            side: side::Side::default(),
        }
    }
}

/// A service's API key and the field it is typed in.
struct KeySlot {
    /// Whose key it is to be.
    lane: Lane,
    key: String,
    draft: String,
    editing: bool,
}

impl KeySlot {
    fn holding(lane: Lane, key: String) -> KeySlot {
        KeySlot {
            lane,
            editing: !key_for(lane, &key),
            key,
            draft: String::new(),
        }
    }

    /// The key there is can be sent to its service. One that is plainly the other's may be there from an older version.
    fn usable(&self) -> bool {
        key_for(self.lane, &self.key)
    }

    fn ready(&self) -> bool {
        self.usable() && !self.editing
    }

    /// Takes the key typed, if it can be one of its service's, and hides the field; true when it did.
    fn take(&mut self) -> bool {
        let key = self.draft.trim();
        if !self.editing || !key_for(self.lane, key) {
            return false;
        }
        *self = KeySlot::holding(self.lane, key.to_string());
        true
    }
}

/// How far signing in to ChatGPT is.
enum SignIn {
    Idle,
    /// A code is asked for.
    Asking(RequestId),
    /// The person is to type the code; OpenAI is asked again and again whether they did, for `waited` seconds so far,
    /// of which `paused` were the pauses between.
    Waiting {
        request: RequestId,
        device: Device,
        waited: u32,
        paused: u32,
    },
    /// The tokens are asked for.
    Finishing(RequestId),
    Failed(&'static str),
}

impl SignIn {
    fn request(&self) -> Option<RequestId> {
        match self {
            SignIn::Asking(r) | SignIn::Waiting { request: r, .. } | SignIn::Finishing(r) => {
                Some(*r)
            }
            SignIn::Idle | SignIn::Failed(_) => None,
        }
    }
}

/// A picture sent along with the prompt.
struct Reference {
    id: u32,
    name: String,
    icon: Option<Picture>,
    state: Loaded,
    /// What made it, when it is a picture of this plug-in's.
    origin: Option<Origin>,
}

enum Loaded {
    Reading(RequestId),
    Ready(Format, Rc<Vec<u8>>),
    Failed(String),
}

/// One picture being made, or that could not be.
struct Job {
    /// The picture's too, once it is made: it takes the job's place in the gallery.
    id: u32,
    started: Instant,
    prompt: String,
    params: Params,
    /// The [`api::Shape::ratio`] it was asked for in, which `params` has only as near as its service comes to it.
    shape: String,
    /// What it was started with, which its retries keep; of an account, the newest token.
    auth: Auth,
    /// Its token ran out and it waits for the new one; and it was sent again with one.
    renewal: bool,
    renewed: bool,
    references: Vec<(Format, Rc<Vec<u8>>)>,
    /// The request on its way; none once it failed.
    pending: Option<RequestId>,
    /// Retries after a per-minute limit so far, and their waits together in seconds.
    retries: u32,
    waited: u32,
    /// The wait before the retry on its way, in seconds.
    held: Option<u32>,
    failed: Option<(String, bool)>,
}

impl Job {
    fn busy(&self) -> bool {
        self.pending.is_some() || self.renewal
    }

    /// Whether the service `lane` pays takes so much of reference pictures.
    fn fits(&self, lane: Lane) -> bool {
        let bytes: usize = self.references.iter().map(|(_, b)| b.len()).sum();
        lane != Lane::Gemini || bytes <= MAX_GEMINI_BYTES
    }
}

/// A picture made.
struct Entry {
    id: u32,
    origin: Origin,
    file: Option<String>,
    /// One JPEG shared with Pictures, also when used as a reference.
    thumb: Option<Arc<[u8]>>,
    icon: Option<PictureId>,
    /// The file's bytes, while they are held.
    bytes: Option<Rc<Vec<u8>>>,
    /// Shared with Pictures for the current large picture, kept for one more turn.
    preview: Option<Arc<[u8]>>,
    writing: Option<RequestId>,
    /// The number the host gave the file, this time the panel is open.
    written: Option<FileId>,
    note: Option<&'static str>,
}

impl Entry {
    /// Made and paid for, and in no file yet.
    fn unsaved(&self) -> bool {
        self.file.is_none() && self.bytes.is_some()
    }
}

/// A key goes into an HTTP header, so it is printable ASCII without spaces, or it is nothing.
fn key_ok(key: &str) -> bool {
    (8..=512).contains(&key.len()) && key.bytes().all(|b| (0x21..0x7f).contains(&b))
}

/// A key that is plainly the other service's, which it must not be sent to.
fn other_service(lane: Lane, key: &str) -> bool {
    match lane {
        Lane::Gemini => key.starts_with("sk-"),
        Lane::Account | Lane::Key => key.starts_with("AIza"),
    }
}

fn key_for(lane: Lane, key: &str) -> bool {
    key_ok(key) && !other_service(lane, key)
}

impl Plugin for ImageGen {
    fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
        match message {
            ToPlugin::Open { record, .. } => self.on_open(record, payload, host),
            // Comes when a panel opens anew and when the box changes, so an empty one is the person's doing too.
            ToPlugin::Input { text } => self.write_prompt(&text),
            ToPlugin::Event { event } => self.on_event(event, host),
            ToPlugin::File { request, outcome } => self.on_file(request, outcome, payload),
            ToPlugin::Http { request, outcome } => self.on_http(request, outcome, payload, host),
            ToPlugin::Written { request, outcome } => self.on_written(request, outcome, host),
            ToPlugin::Saved { request, outcome } => self.on_saved(request, outcome, host),
            ToPlugin::Close => {
                self.side.stay();
                for e in &mut self.entries {
                    e.preview = None;
                }
                host.close();
                return;
            }
            // For a plug-in whose manifest has `app`, `account` or `settings`.
            ToPlugin::App { .. }
            | ToPlugin::Tool { .. }
            | ToPlugin::Account { .. }
            | ToPlugin::Pass { .. }
            | ToPlugin::SettingsOpen { .. }
            | ToPlugin::Set { .. }
            | ToPlugin::SettingsClose { .. } => return,
        }
        self.hand_over(host);
        self.save(host);
        let tree = self.tree();
        self.pictures.show(host, tree);
    }

    fn theme(&mut self, _: bool, host: &mut Host) {
        self.hand_over(host);
    }
}

impl ImageGen {
    fn request(&mut self) -> RequestId {
        let r = RequestId(self.next_request);
        self.next_request = self.next_request.wrapping_add(1);
        r
    }

    fn id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id
    }

    /// A number for a picture that no picture on the panel has. The host holds 64 of them, so numbers are used again.
    fn picture_number(&self) -> Option<PictureId> {
        let used = |n: u32| {
            let sent = Some(Picture::Sent {
                picture: PictureId(n),
            });
            self.entries.iter().any(|e| e.icon == Some(PictureId(n)))
                || self.references.iter().any(|r| r.icon == sent)
        };
        (0..PICTURES).find(|n| !used(*n)).map(PictureId)
    }

    fn put_picture(&mut self, thumb: Option<Arc<[u8]>>, host: &Host) -> Option<PictureId> {
        let (thumb, picture) = (thumb?, self.picture_number()?);
        self.pictures.put(host, picture, thumb);
        Some(picture)
    }

    fn on_open(&mut self, record: Option<RecordOutcome>, payload: &[u8], host: &mut Host) {
        self.side.stay();
        let Some(record) = record else { return };
        self.host_ok = true;
        self.keeps = record != RecordOutcome::Failed;
        match record {
            RecordOutcome::Data { .. } => {
                self.last_record = payload.to_vec();
                match Record::decode(payload) {
                    Some(r) => {
                        self.restore(r, host);
                        self.changed = false;
                    }
                    None => (self.keeps, self.foreign) = (false, true),
                }
            }
            RecordOutcome::Empty => {}
            RecordOutcome::Unreadable => host.notify(
                "上次留下的记录已损坏，重新开始；存好的图片不受影响",
                Level::Warning,
            ),
            RecordOutcome::Failed => host.notify(
                "这次读不到留下的记录，登录、密钥和新的记录这次也不会保存；重新打开面板再试",
                Level::Warning,
            ),
        }
        self.side = side::Side::new(host.data_dir());
    }

    fn restore(&mut self, r: Record, host: &mut Host) {
        self.lane = r.lane;
        self.session = r.session;
        self.openai = KeySlot::holding(Lane::Key, r.key);
        self.gemini = KeySlot::holding(Lane::Gemini, r.gemini_key);
        self.settings = r.settings;
        // The oldest first, so a newer one has the higher number.
        for e in r.entries.into_iter().rev() {
            let icon = self.put_picture(e.thumb.clone(), host);
            let id = self.id();
            self.entries.push(Entry {
                id,
                origin: e.origin,
                file: e.file,
                thumb: e.thumb,
                icon,
                bytes: None,
                preview: None,
                writing: None,
                written: None,
                note: None,
            });
        }
        self.entries.reverse();
        self.restored = self.next_id;
    }

    /// Saves when something changed: nothing is heard after `Close`, so it is not left for then.
    fn save(&mut self, host: &mut Host) {
        if !self.changed || !self.keeps {
            return;
        }
        self.changed = false;
        let record = self.record();
        // A first opening with nothing entered leaves nothing behind.
        if record == self.last_record
            || self.last_record.is_empty()
                && !self.save_warned
                && record == ImageGen::default().record()
        {
            return;
        }
        let request = self.request();
        host.save(request, &record);
        self.saving = Some(request);
        self.last_record = record;
    }

    fn on_saved(&mut self, request: RequestId, outcome: SaveOutcome, host: &mut Host) {
        if self.saving != Some(request) {
            return;
        }
        self.saving = None;
        if outcome == SaveOutcome::Saved {
            self.save_warned = false;
            return;
        }
        self.last_record.clear();
        if !self.save_warned {
            self.save_warned = true;
            host.notify(
                "记录没有保存成功：下次打开时可能要重新登录或填密钥，也看不到这次的记录",
                Level::Warning,
            );
        }
    }

    fn on_event(&mut self, event: Event, host: &mut Host) {
        if !self.host_ok {
            return;
        }
        // Going on to anything else closes the key field over a usable key, so the key is no longer on the panel.
        let about_key = match &event {
            Event::Changed { id, .. } | Event::Submitted { id, .. } => key_field(id).is_some(),
            Event::Clicked { id } => matches!(parts(id).0, "keep_key" | "forget_key"),
            _ => false,
        };
        if !about_key {
            self.take_keys();
        }
        if !matches!(&event, Event::Clicked { id } if id == "clear") {
            self.clearing = false;
        }
        match event {
            Event::Changed { id, value } => {
                if let Some(lane) = key_field(&id) {
                    self.slot(lane).draft = typed(&value);
                } else if id == "prompt" {
                    self.write_prompt(&value);
                }
            }
            Event::Submitted { id, value } => {
                if let Some(lane) = key_field(&id) {
                    let slot = self.slot(lane);
                    slot.draft = typed(&value);
                    let key = slot.draft.trim();
                    let why = if key.is_empty() {
                        None
                    } else if other_service(lane, key) {
                        Some(match lane {
                            Lane::Gemini => "这像是 OpenAI 的密钥；这里要填 Gemini 的，在 aistudio.google.com/apikey 建立",
                            _ => "这像是 Google 的密钥；这里要填 OpenAI 的，在 platform.openai.com 建立",
                        })
                    } else if !key_ok(key) {
                        Some("这不像 API 密钥：只能是英文字母、数字和符号，中间没有空格")
                    } else {
                        None
                    };
                    self.take_keys();
                    if let Some(why) = why {
                        host.notify(why, Level::Warning);
                    }
                } else if id == "prompt" {
                    self.write_prompt(&value);
                    self.generate(host);
                }
            }
            Event::Clicked { id } => self.on_button(&id, host),
            Event::Chosen { id, option } => self.on_chosen(&id, option),
            Event::TileClicked { tile, .. } => {
                if let Some(id) = self.order().into_iter().find(|id| id.to_string() == tile) {
                    self.follow = false;
                    self.show(id, host);
                }
            }
            Event::Dropped { files, .. } => {
                let mut left = 0;
                for f in files {
                    if self.references.len() >= MAX_REFERENCES {
                        left += 1;
                        continue;
                    }
                    let state = if f.size > MAX_REFERENCE_BYTES {
                        Loaded::Failed(TOO_LARGE.into())
                    } else {
                        let request = self.request();
                        host.send(
                            &FromPlugin::Read {
                                request,
                                file: f.file,
                            },
                            &[],
                        );
                        Loaded::Reading(request)
                    };
                    let id = self.id();
                    self.references.push(Reference {
                        id,
                        name: f.name,
                        icon: Some(Picture::File { file: f.file }),
                        state,
                        origin: None,
                    });
                }
                if left > 0 {
                    host.notify(
                        &format!("参考图最多 {MAX_REFERENCES} 张，有 {left} 张没有加入"),
                        Level::Warning,
                    );
                }
            }
            Event::RowButton { list, row, button } if list == "references" => {
                self.on_reference_button(&row, &button)
            }
            _ => {}
        }
    }

    fn write_prompt(&mut self, text: &str) {
        self.prompt = typed(text.trim_start());
        self.before = None;
    }

    /// The key of the service `lane` pays; OpenAI's for the subscription, which has none.
    fn slot(&mut self, lane: Lane) -> &mut KeySlot {
        match lane {
            Lane::Gemini => &mut self.gemini,
            Lane::Account | Lane::Key => &mut self.openai,
        }
    }

    fn take_keys(&mut self) {
        let taken = [self.openai.take(), self.gemini.take()];
        self.changed |= taken.contains(&true);
    }

    /// One of a few was chosen. The host has checked that the panel offers it.
    fn on_chosen(&mut self, id: &str, option: String) {
        match id {
            "lane" => {
                let lanes = [Lane::Account, Lane::Key, Lane::Gemini];
                if let Some(lane) = lanes.into_iter().find(|l| lane_id(*l) == option) {
                    if lane != self.lane {
                        self.stop_sign_in();
                    }
                    self.lane = lane;
                    // Its model and quality are likely the next thing to set.
                    self.settings_open = true;
                }
            }
            "shape" => {
                let mut shapes = api::shapes(self.lane).iter();
                if let Some(shape) = shapes.find(|s| shape_id(s) == option) {
                    self.settings.shape = shape.ratio.into();
                }
            }
            // One of the panel before, which had the other service's, is none of this one's.
            "model" if self.lane == Lane::Gemini => {
                if !GEMINI_MODELS.iter().any(|(id, _)| *id == option) {
                    return;
                }
                self.settings.gemini_model = option;
            }
            "model" => {
                if !MODELS.iter().any(|(id, _)| *id == option) {
                    return;
                }
                self.settings.model = option;
            }
            "quality" if self.lane == Lane::Account => self.settings.account_quality = option,
            "quality" => self.settings.quality = option,
            "resolution" => self.settings.resolution = option,
            _ => return,
        }
        self.changed = true;
    }

    /// A button does what it said when it was pressed, to what it was about then: the panel may have changed since, so its id
    /// names what that is (see [`parts`]).
    fn on_button(&mut self, id: &str, host: &mut Host) {
        let (what, lane, about) = parts(id);
        let lane = lane.unwrap_or(self.lane);
        match what {
            "generate" => return self.generate(host),
            "canvas" => return self.open_canvas(host),
            "settings" => {
                self.settings_open = !self.settings_open;
                return;
            }
            "all" => {
                self.all = !self.all;
                return;
            }
            "undo" => {
                let Some((prompt, settings)) = self.before.take() else {
                    return;
                };
                (self.prompt, self.settings) = (prompt, settings);
            }
            "sign_in" => self.start_sign_in(host),
            "cancel_sign_in" => self.stop_sign_in(),
            "sign_out" => self.sign_out(host),
            // The key there is stays, on the panel and in the record, until another is in.
            "change_key" => {
                let slot = self.slot(lane);
                slot.draft.clear();
                slot.editing = true;
            }
            "keep_key" => {
                let slot = self.slot(lane);
                *slot = KeySlot::holding(slot.lane, std::mem::take(&mut slot.key));
            }
            "forget_key" => {
                let slot = self.slot(lane);
                *slot = KeySlot::holding(slot.lane, String::new());
            }
            "clear" if self.clearing => {
                self.clearing = false;
                self.entries.retain(|e| {
                    if e.unsaved() || e.writing.is_some() {
                        return true;
                    }
                    if let Some(icon) = e.icon {
                        self.pictures.remove(icon);
                    }
                    false
                });
            }
            "clear" => self.clearing = true,
            "replace_record" if self.foreign => (self.keeps, self.foreign) = (true, false),
            "retry" | "retry_all" => return self.retry(&about, lane, host),
            // The rest is about one picture.
            _ => {
                if let [picture] = about[..] {
                    self.on_picture_button(picture, what, host);
                }
                return;
            }
        }
        self.changed = true;
    }

    fn on_picture_button(&mut self, id: u32, button: &str, host: &mut Host) {
        if let Some(i) = self.jobs.iter().position(|j| j.id == id && !j.busy()) {
            if button == "remove" {
                let next = self.beside(id);
                self.jobs.remove(i);
                self.go_on_from(id, next, host);
            }
            return;
        }
        let Some(i) = self.entries.iter().position(|e| e.id == id) else {
            return;
        };
        match button {
            "reuse" => {
                let origin = self.entries[i].origin.clone();
                self.reuse(&origin);
            }
            "go_on" => self.go_on(i, host),
            "reveal" => {
                if let Some(file) = self.entries[i].written {
                    host.reveal(file);
                }
            }
            "save" if self.entries[i].writing.is_none() => self.write(i, host),
            "remove" if self.entries[i].writing.is_none() => {
                self.remove_entry(i, host);
            }
            _ => {}
        }
    }

    fn remove_entry(&mut self, at: usize, host: &mut Host) {
        let id = self.entries[at].id;
        let next = self.beside(id);
        if let Some(icon) = self.entries.remove(at).icon {
            self.pictures.remove(icon);
        }
        self.changed = true;
        self.go_on_from(id, next, host);
    }

    /// The pictures and those being made as the gallery shows them: the one asked for last first.
    fn order(&self) -> Vec<u32> {
        let jobs = self.jobs.iter().map(|j| j.id);
        let mut order: Vec<u32> = jobs.chain(self.entries.iter().map(|e| e.id)).collect();
        order.sort_unstable_by_key(|id| Reverse(*id));
        order
    }

    /// What is shown when `id` goes: the one after it, or before it when it is the last.
    fn beside(&self, id: u32) -> Option<u32> {
        let order = self.order();
        let at = order.iter().position(|o| *o == id)?;
        let before = at.checked_sub(1).and_then(|i| order.get(i));
        order.get(at + 1).or(before).copied()
    }

    /// `gone` went: when it was the one shown, `next` is now.
    fn go_on_from(&mut self, gone: u32, next: Option<u32>, host: &mut Host) {
        match next {
            _ if self.shown != Some(gone) => {}
            Some(id) => self.show(id, host),
            None => self.shown = None,
        }
    }

    /// Shows picture or job `id` large; a picture whose bytes are held in more detail than its small copy has.
    fn show(&mut self, id: u32, host: &mut Host) {
        self.shown = Some(id);
        if self.large == Some(id) {
            return;
        }
        let Some(at) = self.entries.iter().position(|e| e.id == id) else {
            return;
        };
        let entry = &self.entries[at];
        let Some(bytes) = &entry.bytes else { return };
        let Some(large) = entry
            .preview
            .clone()
            .or_else(|| picture::small(bytes, picture::LARGE_SIDE).map(Arc::from))
        else {
            return;
        };
        // Only the picture being replaced can be worth keeping alongside the new one.
        for e in &mut self.entries {
            if Some(e.id) != self.large {
                e.preview = None;
            }
        }
        self.entries[at].preview = (large.len() <= PREVIOUS_LIMIT).then(|| large.clone());
        self.pictures.put(host, LARGE, large);
        self.large = Some(id);
    }

    /// The jobs that failed and may do better.
    fn again(&self) -> impl Iterator<Item = &Job> {
        self.jobs
            .iter()
            .filter(|j| matches!(j.failed, Some((_, true))))
    }

    /// Those of them there is room for now and that go to the service in use, the one last tried longest ago first, so that
    /// each has its turn. One at least, so that why it cannot be is said.
    fn next_again(&self) -> Vec<u32> {
        let room = MAX_AT_ONCE.saturating_sub(self.places_taken()).max(1);
        let mut again: Vec<&Job> = self.again().collect();
        if again.iter().any(|j| j.fits(self.lane)) {
            again.retain(|j| j.fits(self.lane));
        }
        again.sort_by_key(|j| j.started);
        let mut next: Vec<u32> = again.iter().map(|j| j.id).take(room).collect();
        // The button names them all.
        while retry_id("retry_all", self.lane, &next).len() > MAX_ID {
            next.pop();
        }
        next
    }

    /// So many failed, or with so much in reference pictures, that no more are taken beside them.
    fn too_many_failed(&self) -> bool {
        let failed = || self.jobs.iter().filter(|j| j.failed.is_some());
        let mut held: Vec<&Rc<Vec<u8>>> = Vec::new();
        for (_, bytes) in failed().flat_map(|j| j.references.iter()) {
            if !held.iter().any(|h| Rc::ptr_eq(h, bytes)) {
                held.push(bytes);
            }
        }
        let bytes: usize = held.iter().map(|b| b.len()).sum();
        failed().count() >= MAX_AT_ONCE || bytes > HELD_BUDGET
    }

    /// Makes these again, paid with `lane`: those of them that are still failed.
    fn retry(&mut self, ids: &[u32], lane: Lane, host: &mut Host) {
        let mut chosen: Vec<&Job> = self.again().filter(|j| ids.contains(&j.id)).collect();
        if chosen.is_empty() {
            return;
        }
        chosen.sort_by_key(|j| j.started);
        // What is too much for this service stays, and holds up none of the others.
        let ids: Vec<u32> = chosen
            .iter()
            .filter(|j| j.fits(lane))
            .map(|j| j.id)
            .collect();
        let too_much = ids.is_empty().then_some("它的参考图超过 14 MB，Gemini 收不了：换成 ChatGPT 或 OpenAI 再重试，或者换小一点的参考图重新生成");
        if let Some(why) = self.cannot_start(lane, ids.len(), 0).or(too_much) {
            host.notify(why, Level::Warning);
            return;
        }
        let Some(auth) = self.auth(lane) else { return };
        for id in ids {
            let Some(i) = self.jobs.iter().position(|j| j.id == id) else {
                continue;
            };
            let job = &mut self.jobs[i];
            (job.retries, job.waited, job.held, job.failed) = (0, 0, None, None);
            job.renewed = false;
            // The other way of paying has other models, and its own words for the shape.
            if job.auth.lane() != lane {
                let mut settings = self.settings.clone();
                settings.shape.clone_from(&job.shape);
                job.params = settings.params(lane);
            }
            job.auth = auth.clone();
            job.started = Instant::now();
            self.start(i, None, host);
        }
    }

    fn on_reference_button(&mut self, row: &str, button: &str) {
        let Some(i) = self.references.iter().position(|r| r.id.to_string() == row) else {
            return;
        };
        match button {
            "remove" => {
                if let Some(Picture::Sent { picture }) = self.references.remove(i).icon {
                    self.pictures.remove(picture);
                }
            }
            "first" => {
                let reference = self.references.remove(i);
                self.references.insert(0, reference);
            }
            "reuse" => {
                if let Some(origin) = self.references[i].origin.clone() {
                    self.reuse(&origin);
                }
            }
            _ => {}
        }
    }

    /// Takes over what a picture was made with. What was written before can be had back.
    fn reuse(&mut self, origin: &Origin) {
        let before = (self.prompt.clone(), self.settings.clone());
        self.prompt = typed(origin.prompt.trim());
        self.settings
            .take(&origin.model, &origin.size, &origin.quality);
        self.changed = true;
        // Whatever this press changed can be had back, an empty box too.
        if self.before.is_none() && (before.0 != self.prompt || before.1 != self.settings) {
            self.before = Some(before);
        }
    }

    /// A picture made becomes the first reference of the next, which is the one that is edited. The prompt that made it
    /// makes way for what is to change; anything else written stays.
    fn go_on(&mut self, i: usize, host: &mut Host) {
        let entry = &self.entries[i];
        let Some(bytes) = entry.bytes.clone() else {
            return;
        };
        let used_up = self.prompt.trim() == entry.origin.prompt.trim();
        if let Some(at) = self
            .references
            .iter()
            .position(|r| matches!(&r.state, Loaded::Ready(_, b) if Rc::ptr_eq(b, &bytes)))
        {
            let reference = self.references.remove(at);
            self.references.insert(0, reference);
            if used_up {
                self.write_prompt("");
            }
            return;
        }
        if self.references.len() >= MAX_REFERENCES {
            host.notify(
                &format!("参考图最多 {MAX_REFERENCES} 张，先移除一张"),
                Level::Warning,
            );
            return;
        }
        let (name, origin) = (
            entry.file.clone().unwrap_or_else(|| "刚生成的图".into()),
            entry.origin.clone(),
        );
        let thumb = entry.thumb.clone();
        let icon = self
            .put_picture(thumb, host)
            .map(|picture| Picture::Sent { picture });
        let state = self.loaded(bytes);
        let id = self.id();
        self.references.insert(
            0,
            Reference {
                id,
                name,
                icon,
                state,
                origin: Some(origin),
            },
        );
        if used_up {
            self.write_prompt("");
        }
    }

    /// The bytes of the reference pictures together.
    fn reference_bytes(&self) -> usize {
        self.references
            .iter()
            .map(|r| match &r.state {
                Loaded::Ready(_, b) => b.len(),
                _ => 0,
            })
            .sum()
    }

    /// A reference's bytes, admitted when they are a picture the services take and there is room for them.
    fn loaded(&self, bytes: Rc<Vec<u8>>) -> Loaded {
        let others = self.reference_bytes();
        match Format::of(&bytes) {
            None => Loaded::Failed("不是 PNG、JPG 或 WebP".into()),
            Some(_) if bytes.len() as u64 > MAX_REFERENCE_BYTES => Loaded::Failed(TOO_LARGE.into()),
            Some(_) if others + bytes.len() > MAX_REFERENCES_BYTES => Loaded::Failed(format!(
                "参考图合计不能超过 {} MB，先移除别的",
                MAX_REFERENCES_BYTES / 1_000_000
            )),
            Some(_) if !picture::complete(&bytes) => Loaded::Failed("参考图不完整或读不了".into()),
            Some(format) => Loaded::Ready(format, bytes),
        }
    }

    fn on_file(&mut self, request: RequestId, outcome: FileOutcome, payload: &[u8]) {
        let Some(i) = self
            .references
            .iter()
            .position(|r| matches!(r.state, Loaded::Reading(q) if q == request))
        else {
            return;
        };
        let state = match outcome {
            FileOutcome::Data { .. } => self.loaded(Rc::new(payload.to_vec())),
            FileOutcome::Refused => Loaded::Failed("插件没有读取文件的权限".into()),
            FileOutcome::Missing => Loaded::Failed("文件不见了".into()),
            FileOutcome::TooLarge { .. } => Loaded::Failed(TOO_LARGE.into()),
            FileOutcome::Failed => Loaded::Failed("读不了这个文件".into()),
        };
        let reference = &mut self.references[i];
        reference.origin = if matches!(state, Loaded::Ready(..)) {
            picture::origin(payload)
        } else {
            None
        };
        reference.state = state;
    }

    fn active(&self) -> usize {
        self.jobs.iter().filter(|j| j.busy()).count()
    }

    /// The host's places taken: by the pictures, by signing in, and by what no longer matters. The request for new
    /// tokens has the place of the pictures that wait for it.
    fn places_taken(&self) -> usize {
        self.active() + usize::from(self.sign_in.request().is_some()) + self.strays.len()
    }

    /// What a picture paid with `lane` is sent with, or none when it is not there yet.
    fn auth(&self, lane: Lane) -> Option<Auth> {
        match lane {
            Lane::Key => self
                .openai
                .ready()
                .then(|| Auth::Key(self.openai.key.clone())),
            Lane::Gemini => self
                .gemini
                .ready()
                .then(|| Auth::Gemini(self.gemini.key.clone())),
            Lane::Account => self.session.as_ref().map(|s| Auth::Account {
                access: s.access.clone(),
                account: s.account.clone(),
            }),
        }
    }

    /// Why `count` more pictures paid with `lane`, with this many bytes of reference pictures, cannot be started now.
    fn cannot_start(&self, lane: Lane, count: usize, references: usize) -> Option<&'static str> {
        let unsaved: usize = self
            .entries
            .iter()
            .filter(|e| e.unsaved() && e.writing.is_none())
            .filter_map(|e| e.bytes.as_ref())
            .map(|b| b.len())
            .sum();
        // Each picture on its way has a place in the list kept for it, that no picture still in no file has to leave.
        let places = MAX_ENTRIES
            - self
                .entries
                .iter()
                .filter(|e| e.unsaved())
                .count()
                .min(MAX_ENTRIES);
        let slot = match lane {
            Lane::Account => None,
            Lane::Key => Some(&self.openai),
            Lane::Gemini => Some(&self.gemini),
        };
        if lane == Lane::Account && self.session.is_none() {
            Some("先登录 ChatGPT，或改用 API 密钥")
        } else if slot.is_some_and(|s| !s.usable() && !s.key.is_empty()) {
            Some("存着的密钥是另一家的，不会送出去；先填入这一家的密钥")
        } else if slot.is_some_and(|s| !s.usable()) {
            Some(if lane == Lane::Gemini {
                "先填入你的 Gemini API 密钥"
            } else {
                "先填入你的 OpenAI API 密钥"
            })
        } else if slot.is_some_and(|s| s.editing) {
            Some("先填入新的密钥，或按「不换了」用原来的")
        } else if lane == Lane::Gemini && references > MAX_GEMINI_BYTES {
            Some("Gemini 一次最多收 14 MB 的参考图，先移除一张")
        } else if self.places_taken() + count > MAX_AT_ONCE {
            Some("同时最多生成 8 张，等前面的完成再继续")
        } else if unsaved > HELD_BUDGET / 2
            || self.active() + count > places
            || self.entries.len() + self.active() + count > MAX_ENTRIES + MAX_AT_ONCE
        {
            Some("有几张图还没存成文件，先保存或移除它们")
        } else {
            None
        }
    }

    /// Why nothing can be started now, as the panel is.
    fn blocker(&self) -> Option<&'static str> {
        let prompt = one_line(&self.prompt);
        let states = || self.references.iter().map(|r| &r.state);
        if prompt.is_empty() {
            Some("先写下想画什么")
        } else if prompt.chars().count() > MAX_PROMPT {
            Some("提示词太长，最多 32000 个字符")
        } else if states().any(|s| matches!(s, Loaded::Reading(_))) {
            Some("参考图还在读取，稍等一下")
        } else if states().any(|s| matches!(s, Loaded::Failed(_))) {
            Some("有参考图用不了，先移除它")
        } else if self.active() > 0 && self.too_many_failed() {
            // With none on their way a new start clears them.
            Some("没画成的太多了：先移除或重试几张，或等正在画的完成")
        } else {
            self.cannot_start(self.lane, 1, self.reference_bytes())
        }
    }

    /// One more picture of what is written, beside those on their way.
    fn generate(&mut self, host: &mut Host) {
        if let Some(why) = self.blocker() {
            host.notify(why, Level::Warning);
            return;
        }
        let prompt = one_line(&self.prompt);
        let Some(auth) = self.auth(self.lane) else {
            return;
        };
        // A new start: what failed before goes, and the reference pictures it held for a retry with it. While others are
        // on their way it stays, so that none of several presses is lost without a word.
        if self.active() == 0 {
            self.jobs.clear();
            self.follow = true;
        }
        self.all = false;
        let params = self.settings.params(self.lane);
        let references = self
            .references
            .iter()
            .filter_map(|r| {
                if let Loaded::Ready(format, bytes) = &r.state {
                    Some((*format, bytes.clone()))
                } else {
                    None
                }
            })
            .collect();
        let id = self.id();
        self.jobs.push(Job {
            id,
            started: Instant::now(),
            prompt,
            params,
            shape: self.settings.shape.clone(),
            auth,
            renewal: false,
            renewed: false,
            references,
            pending: None,
            retries: 0,
            waited: 0,
            held: None,
            failed: None,
        });
        self.start(self.jobs.len() - 1, None, host);
    }

    /// Sends the request of job `i`, after `held` seconds if any.
    fn start(&mut self, i: usize, held: Option<u32>, host: &mut Host) {
        let request = self.request();
        let job = &mut self.jobs[i];
        if let (Auth::Account { access, account }, Some(s)) = (&mut job.auth, &self.session) {
            if *account == s.account {
                access.clone_from(&s.access);
            }
        }
        let references: Vec<(Format, &[u8])> = job
            .references
            .iter()
            .map(|(f, b)| (*f, b.as_slice()))
            .collect();
        let more = api::More::default();
        let (url, body) =
            api::request(job.auth.lane(), &job.prompt, &job.params, &references, more);
        host.send(
            &FromPlugin::Http {
                request,
                method: Method::Post,
                url: url.into(),
                headers: api::headers(&job.auth),
                wait: Some(MAX_WAIT),
                after: held,
            },
            &body,
        );
        job.pending = Some(request);
        job.held = held;
    }

    fn on_http(
        &mut self,
        request: RequestId,
        outcome: HttpOutcome,
        payload: &[u8],
        host: &mut Host,
    ) {
        if let Some(i) = self.strays.iter().position(|r| *r == request) {
            self.strays.remove(i);
            return;
        }
        if self.sign_in.request() == Some(request) {
            self.on_sign_in(outcome, payload, host);
            return;
        }
        if self.renewing == Some(request) {
            self.on_renewed(outcome, payload, host);
            return;
        }
        let Some(i) = self.jobs.iter().position(|j| j.pending == Some(request)) else {
            return;
        };
        // Those that wait already, by which the retries are spread.
        let waiting = self.jobs.iter().filter(|j| j.held.is_some());
        let waiting = waiting.filter(|j| j.pending != Some(request)).count();
        let job = &mut self.jobs[i];
        (job.pending, job.held) = (None, None);
        let lane = job.auth.lane();
        let failed = match outcome {
            HttpOutcome::Response {
                status: 200,
                headers,
            } => match api::made(lane, payload, chatgpt::sent_at(&headers)) {
                Ok(made) => match Format::of(&made.bytes) {
                    Some(format) => {
                        let job = self.jobs.remove(i);
                        self.keep(job, format, made, host);
                        return;
                    }
                    None => (
                        format!("{} 送来的不是图片，这一张可能已经计费", lane.service()),
                        true,
                    ),
                },
                Err(why) => why,
            },
            // That a token ran out is learnt this way.
            HttpOutcome::Response { status: 401, .. } if lane == Lane::Account && !job.renewed => {
                self.renew(i, host);
                return;
            }
            HttpOutcome::Response { status, headers } => {
                match api::refusal(lane, status, &headers, payload) {
                    Refusal::Failed { why, again } => (why, again),
                    // Signed out meanwhile, or in with another account: nothing more is sent for the one before.
                    Refusal::Busy { .. }
                        if matches!(&job.auth, Auth::Account { account, .. }
                        if self.session.as_ref().is_none_or(|s| s.account != *account)) =>
                    {
                        ("ChatGPT 登录已经换过或退出，再重试一次".into(), true)
                    }
                    // Only a per-minute limit is tried again without asking: nothing was made, so nothing is paid twice.
                    Refusal::Busy { hint } => {
                        match api::delay(job.retries + 1, job.waited, hint, waiting, MAX_AT_ONCE) {
                            Some(wait) => {
                                job.retries += 1;
                                job.waited += wait;
                                self.start(i, Some(wait), host);
                                return;
                            }
                            None => (
                                format!(
                            "{} 的每分钟上限满了，自动等也等不到；过几分钟再重试，或一次少生成几张",
                            lane.service()
                        ),
                                true,
                            ),
                        }
                    }
                }
            }
            HttpOutcome::Refused => (format!("插件没有访问 {} 的权限", lane.service()), false),
            HttpOutcome::Unreachable => (
                format!(
                    "连不上 {}，或等了 5 分钟没有回应；这一张可能已经{}",
                    lane.service(),
                    if lane == Lane::Account {
                        "算进用量"
                    } else {
                        "计费"
                    }
                ),
                true,
            ),
            HttpOutcome::TooLarge => (format!("{} 的回应太大", lane.service()), true),
        };
        self.jobs[i].failed = Some(failed);
        self.after_failure(host);
    }

    /// When nothing came of all that was started, the last of it is shown, with its reason.
    fn after_failure(&mut self, host: &mut Host) {
        if !self.follow || self.active() > 0 {
            return;
        }
        if let Some(id) = self.jobs.iter().map(|j| j.id).max() {
            self.follow = false;
            self.show(id, host);
        }
    }

    /// Sends a request to OpenAI's sign-in, after `after` seconds if any.
    fn ask(
        &mut self,
        url: &str,
        headers: Vec<Header>,
        body: &[u8],
        after: Option<u32>,
        host: &mut Host,
    ) -> RequestId {
        let request = self.request();
        host.send(
            &FromPlugin::Http {
                request,
                method: Method::Post,
                url: url.into(),
                headers,
                wait: Some(if after.is_some() {
                    chatgpt::POLL_WAIT
                } else {
                    30
                }),
                after,
            },
            body,
        );
        request
    }

    fn start_sign_in(&mut self, host: &mut Host) {
        if self.session.is_some() || self.sign_in.request().is_some() {
            return;
        }
        if self.places_taken() >= MAX_AT_ONCE {
            host.notify("正在生成 8 张，等有一张完成再登录", Level::Warning);
            return;
        }
        let request = self.ask(
            chatgpt::USER_CODE,
            chatgpt::json_headers(),
            &chatgpt::ask_code(),
            None,
            host,
        );
        self.sign_in = SignIn::Asking(request);
    }

    fn stop_sign_in(&mut self) {
        self.strays.extend(self.sign_in.request());
        self.sign_in = SignIn::Idle;
    }

    fn sign_out(&mut self, host: &mut Host) {
        self.session = None;
        self.strays.extend(self.renewing.take());
        self.side.unlock();
        self.settle("已退出 ChatGPT，重新登录后再重试", host);
    }

    fn on_sign_in(&mut self, outcome: HttpOutcome, payload: &[u8], host: &mut Host) {
        let (status, now) = match outcome {
            HttpOutcome::Response { status, headers } => (Some(status), chatgpt::sent_at(&headers)),
            HttpOutcome::Unreachable => (None, None),
            HttpOutcome::Refused | HttpOutcome::TooLarge => (Some(0), None),
        };
        self.sign_in = match std::mem::replace(&mut self.sign_in, SignIn::Idle) {
            SignIn::Asking(_) => match (status, chatgpt::device(payload, now)) {
                (Some(200), Some(device)) => self.wait_for_code(device, 0, 0, host),
                (Some(404), _) => SignIn::Failed(
                    "OpenAI 没有给登录码：在 ChatGPT 的「设置 → 安全」里打开设备码登录，再试一次",
                ),
                (None, _) => SignIn::Failed("连不上 OpenAI，检查网络后再试"),
                _ => SignIn::Failed(
                    "OpenAI 没有给登录码，过一会儿再试；一直这样，可能是登录方式改了：等插件更新，或改用 API 密钥",
                ),
            },
            SignIn::Waiting {
                device,
                waited,
                paused,
                ..
            } => {
                match status.map_or(Poll::Pending, |s| chatgpt::poll(s, payload)) {
                    Poll::Pending => {
                        // By OpenAI's clock when it answered, though no less than the pauses, should that clock
                        // stand still; else the longest silence for each answer that did not come.
                        let waited = match (device.given, now) {
                            (Some(given), Some(now)) => {
                                let by_clock = now.saturating_sub(given);
                                (by_clock.min(u64::from(chatgpt::CODE_LIFE)) as u32).max(paused)
                            }
                            _ if status.is_none() => waited + chatgpt::POLL_WAIT,
                            _ => waited,
                        };
                        self.wait_for_code(device, waited, paused, host)
                    }
                    Poll::Granted(form) => SignIn::Finishing(self.ask(
                        chatgpt::TOKEN,
                        chatgpt::form_headers(),
                        &form,
                        None,
                        host,
                    )),
                    Poll::Refused => SignIn::Failed("OpenAI 没有接受这次登录，再试一次"),
                }
            }
            SignIn::Finishing(_) => {
                match status
                    .filter(|s| *s == 200)
                    .and_then(|_| chatgpt::session(payload, None))
                {
                    Some(session) => {
                        self.session = Some(session);
                        self.changed = true;
                        host.notify("已登录 ChatGPT", Level::Info);
                        SignIn::Idle
                    }
                    None => SignIn::Failed(
                        "登录没有完成，再试一次；一直这样，可能是登录方式改了：等插件更新，或改用 API 密钥",
                    ),
                }
            }
            other => other,
        };
    }

    /// Asks after the code once more, `waited` seconds after it was given (`paused` of them pauses), for as long as it
    /// is good.
    fn wait_for_code(
        &mut self,
        device: Device,
        waited: u32,
        paused: u32,
        host: &mut Host,
    ) -> SignIn {
        let (waited, paused) = (waited + device.interval, paused + device.interval);
        if waited > chatgpt::CODE_LIFE {
            return SignIn::Failed("登录码过期了，再试一次");
        }
        let request = self.ask(
            chatgpt::DEVICE_TOKEN,
            chatgpt::json_headers(),
            &chatgpt::ask_after(&device),
            Some(device.interval),
            host,
        );
        SignIn::Waiting {
            request,
            device,
            waited,
            paused,
        }
    }

    /// The token of job `i` was refused: new ones are asked for once for all the pictures, since the old ones are good
    /// for one renewal only; when another picture's refusal brought new ones already, those are used.
    fn renew(&mut self, i: usize, host: &mut Host) {
        self.jobs[i].renewal = true;
        let Auth::Account { access, account } = &self.jobs[i].auth else {
            return;
        };
        match &self.session {
            // Whatever token this one had, the one there is now is refused already.
            Some(s) if s.account == *account && self.renewing.is_some() => {}
            Some(s) if s.account == *account && s.access == *access => {
                // The canvas may have done it already.
                match self.side.before_renewal(s) {
                    side::Found::Newer(session) => {
                        self.session = session;
                        self.changed = true;
                        let why = "ChatGPT 登录已失效，重新登录后再重试";
                        return self.settle_one(i, why, host);
                    }
                    side::Found::Busy => {
                        let why = "节点画布正在续期 ChatGPT 登录，稍等再重试";
                        return self.settle_one(i, why, host);
                    }
                    side::Found::Same => {}
                }
                let body = chatgpt::ask_renewal(s);
                let request = self.ask(chatgpt::TOKEN, chatgpt::json_headers(), &body, None, host);
                self.renewing = Some(request);
            }
            _ => self.settle_one(i, "ChatGPT 登录已经换过或退出，再重试一次", host),
        }
    }

    fn on_renewed(&mut self, outcome: HttpOutcome, payload: &[u8], host: &mut Host) {
        self.renewing = None;
        let status = match outcome {
            HttpOutcome::Response { status, .. } => status,
            _ => 0,
        };
        let session = (status == 200)
            .then(|| chatgpt::session(payload, self.session.as_ref()))
            .flatten();
        let why = if session.is_some() {
            // Saved at once: the tokens before are used up.
            self.session = session;
            self.changed = true;
            "ChatGPT 登录已经换过或退出，再重试一次"
        } else if matches!(status, 400 | 401) {
            self.session = None;
            self.changed = true;
            host.notify("ChatGPT 登录已失效，请重新登录", Level::Warning);
            "ChatGPT 登录已失效，重新登录后再重试"
        } else {
            "ChatGPT 登录过期了，续期没有成功；检查网络后再重试"
        };
        self.side.renewed(&self.session, status);
        self.settle(why, host);
    }

    /// Every picture that waits for a new token goes on ([`ImageGen::settle_one`]).
    fn settle(&mut self, why: &str, host: &mut Host) {
        for i in 0..self.jobs.len() {
            if self.jobs[i].renewal {
                self.settle_one(i, why, host);
            }
        }
    }

    /// Job `i` waits no more: sent again when there is a newer token of its account, or failed with `why`.
    fn settle_one(&mut self, i: usize, why: &str, host: &mut Host) {
        let job = &mut self.jobs[i];
        job.renewal = false;
        let newer = match (&job.auth, &self.session) {
            (Auth::Account { access, account }, Some(s)) => {
                *account == s.account && *access != s.access
            }
            _ => false,
        };
        if newer {
            job.renewed = true;
            self.start(i, None, host);
        } else {
            job.failed = Some((why.into(), true));
            self.after_failure(host);
        }
    }

    /// A picture made: into the gallery in its job's place, and into a file.
    fn keep(&mut self, job: Job, format: Format, made: api::Made, host: &mut Host) {
        let origin = Origin {
            prompt: job.prompt,
            model: job.params.model,
            size: job.params.size,
            quality: job.params.quality,
            created: made.created,
        };
        self.took = Some(job.started.elapsed().as_secs());
        // WebP has neither: the services are not asked for it.
        let (thumb, bytes) = match format {
            Format::Webp => (None, made.bytes),
            Format::Png | Format::Jpeg => (
                picture::small(&made.bytes, picture::THUMB_SIDE).map(Arc::from),
                picture::with_origin(made.bytes, &origin),
            ),
        };
        let icon = self.put_picture(thumb.clone(), host);
        let id = job.id;
        let at = self
            .entries
            .iter()
            .position(|e| e.id < id)
            .unwrap_or(self.entries.len());
        self.entries.insert(
            at,
            Entry {
                id,
                origin,
                file: None,
                thumb,
                icon,
                bytes: Some(Rc::new(bytes)),
                preview: None,
                writing: None,
                written: None,
                note: None,
            },
        );
        if self.follow || self.shown == Some(id) {
            self.follow = false;
            self.show(id, host);
        }
        self.changed = true;
        self.write(at, host);
        self.let_go();
    }

    /// Lets go of the bytes of the oldest pictures that are in a file, down to [`HELD_BUDGET`].
    fn let_go(&mut self) {
        let mut held: usize = self
            .entries
            .iter()
            .filter_map(|e| e.bytes.as_ref())
            .map(|b| b.len())
            .sum();
        for e in self.entries.iter_mut().rev() {
            if held <= HELD_BUDGET {
                return;
            }
            if e.file.is_some() {
                held -= e.bytes.take().map_or(0, |b| b.len());
                e.preview = None;
            }
        }
    }

    fn write(&mut self, i: usize, host: &mut Host) {
        let request = self.request();
        let e = &mut self.entries[i];
        let Some(bytes) = &e.bytes else { return };
        let extension = Format::of(bytes).unwrap_or(Format::Png).extension();
        let name = name::file_name(
            &e.origin.model,
            picture::size(bytes),
            e.origin.created,
            &e.origin.prompt,
            extension,
        );
        host.send(
            &FromPlugin::Write {
                request,
                name,
                beside: None,
            },
            bytes,
        );
        e.writing = Some(request);
        e.note = None;
    }

    fn on_written(&mut self, request: RequestId, outcome: WriteOutcome, host: &mut Host) {
        let Some(e) = self.entries.iter_mut().find(|e| e.writing == Some(request)) else {
            return;
        };
        e.writing = None;
        e.note = match outcome {
            WriteOutcome::Written { file, name } => {
                (e.written, e.file) = (Some(file), Some(name));
                self.changed = true;
                None
            }
            WriteOutcome::Refused => Some("插件没有写入文件的权限"),
            WriteOutcome::Declined => Some("保存已取消"),
            WriteOutcome::TooLarge => Some("文件太大，保存不了"),
            WriteOutcome::Failed => Some("写入失败"),
        };
        // A late job may itself be the oldest. Only choose what to discard after the write.
        if self.entries.iter().filter(|e| e.writing.is_none()).count() > MAX_ENTRIES {
            if let Some(at) = self
                .entries
                .iter()
                .rposition(|e| !e.unsaved() && e.writing.is_none())
            {
                self.remove_entry(at, host);
            }
        }
        self.let_go();
    }

    fn tree(&self) -> Tree {
        if !self.host_ok {
            return column(vec![text("status", OLD_HOST, TextStyle::Body)]);
        }
        let mut children = Vec::new();
        if self.foreign {
            children.push(row(
                "foreign_row",
                vec![
                    text(
                        "foreign",
                        "读不懂已有的记录，可能是更新版的插件留下的。它原样留着，这次的登录、密钥和记录不会保存。",
                        TextStyle::Body,
                    ),
                    button("replace_record", "丢掉旧记录，重新开始"),
                ],
            ));
        }
        self.composer(&mut children);
        if self.settings_open || !self.lane_ready() {
            self.settings_part(&mut children);
        }
        self.references_part(&mut children);
        self.pictures_part(&mut children);
        // Last, since a drop anywhere on the panel is its.
        children.push(Node {
            id: "drop".into(),
            kind: Kind::DropZone {
                label: format!("要改图或照着画，把图片拖进面板（最多 {MAX_REFERENCES} 张）"),
                accept: ["png", "jpg", "jpeg", "webp"].map(String::from).to_vec(),
                multiple: true,
                slim: true,
            },
        });
        if self.jobs.is_empty() && self.entries.is_empty() {
            children.push(text(
                "hint",
                "图好了自动存进「下载」文件夹，提示词写在图片文件里。",
                TextStyle::Hint,
            ));
        }
        column(children)
    }

    /// The pictures can be paid with what is chosen.
    fn lane_ready(&self) -> bool {
        self.auth(self.lane).is_some()
    }

    /// What is set for every picture, and the button.
    fn composer(&self, children: &mut Vec<Node>) {
        let edits = !self.references.is_empty();
        let mut prompt = vec![field(
            "prompt",
            &self.prompt,
            if edits {
                "想怎么改？例如：换成晚上，其他不变"
            } else {
                "想画什么？例如：窗边打盹的橘猫，水彩"
            },
            false,
        )];
        if self.before.is_some() {
            prompt.push(button("undo", "撤销"));
        }
        prompt.push(button("generate", "生成"));
        children.push(row("prompt_row", prompt));
        let shapes: Vec<_> = api::shapes(self.lane)
            .iter()
            .map(|s| (shape_id(s), s.label))
            .collect();
        children.push(choice(
            "shape",
            "形状",
            shapes.iter().map(|(id, label)| (id.as_str(), *label)),
            &shape_id(self.settings.shape(self.lane)),
        ));
        // Nothing written yet is no reason to complain.
        let why = self
            .blocker()
            .filter(|_| !one_line(&self.prompt).is_empty());
        let line = why.map_or_else(|| self.cost(), String::from);
        let mut status = vec![text("status", &line, TextStyle::Hint)];
        // While something is missing they are open, and nothing would close them.
        if self.lane_ready() {
            status.push(button(
                "settings",
                if self.settings_open {
                    "收起设置"
                } else {
                    "模型和设置"
                },
            ));
        }
        status.push(button("canvas", "节点画布"));
        children.push(row("status_row", status));
    }

    /// What the next press on the button makes, and what it costs.
    fn cost(&self) -> String {
        let p = self.settings.params(self.lane);
        let quality = format!("质量{}", label(&QUALITIES, &p.quality));
        let (quality, paid) = match self.lane {
            Lane::Account => (quality, "算进订阅用量".to_string()),
            Lane::Key => (quality, "按 OpenAI 的价格计费".to_string()),
            Lane::Gemini => (
                p.quality.clone(),
                match api::price(&p) {
                    Some(each) => format!("每张约 US${each:.3}"),
                    None => "按 Google 的价格计费".to_string(),
                },
            ),
        };
        [api::model_name(&p.model), &quality, &paid].join(" · ")
    }

    /// What is set once: who draws, with which model, and what it is paid with.
    fn settings_part(&self, children: &mut Vec<Node>) {
        let lanes = [
            (lane_id(Lane::Account), "ChatGPT 订阅"),
            (lane_id(Lane::Key), "OpenAI 密钥"),
            (lane_id(Lane::Gemini), "Gemini 密钥"),
        ];
        children.push(choice("lane", "用", lanes, lane_id(self.lane)));
        match self.lane {
            Lane::Account => self.account_part(children),
            Lane::Key => children.push(self.key_part(&self.openai)),
            Lane::Gemini => children.push(self.key_part(&self.gemini)),
        }
        let s = &self.settings;
        match self.lane {
            Lane::Account => {}
            Lane::Key => children.push(choice("model", "模型", MODELS, &s.model)),
            Lane::Gemini => children.push(choice("model", "模型", GEMINI_MODELS, &s.gemini_model)),
        }
        children.push(match self.lane {
            Lane::Account => choice("quality", "质量", QUALITIES, &s.account_quality),
            Lane::Key => choice("quality", "质量", QUALITIES, &s.quality),
            Lane::Gemini => choice("resolution", "清晰度", RESOLUTIONS, &s.resolution),
        });
        let words = match self.lane {
            Lane::Account => "提示词和参考图会发给 ChatGPT，算进你的订阅用量，不用 API 密钥。",
            Lane::Key => "提示词和参考图会发给 OpenAI，每张按 OpenAI 的价格算在你的密钥上。",
            Lane::Gemini => "提示词和参考图会发给 Google，每张按 Google 的价格算在你的密钥上；Nano Banana 没有免费额度，密钥的项目要先开通付费。",
        };
        children.push(text("lane_hint", words, TextStyle::Hint));
    }

    fn key_part(&self, slot: &KeySlot) -> Node {
        let (id, new, first) = match self.lane {
            Lane::Gemini => (
                "gemini_key",
                "新的 Gemini API 密钥，填完按 Enter；填好之前原来的还在",
                "Gemini API 密钥（在 aistudio.google.com/apikey 建立），填完按 Enter；加密存在这台电脑",
            ),
            Lane::Account | Lane::Key => (
                "key",
                "新的 OpenAI API 密钥，填完按 Enter；填好之前原来的还在",
                "OpenAI API 密钥（在 platform.openai.com 建立），填完按 Enter；加密存在这台电脑",
            ),
        };
        let of = |what: &str| format!("{what}-{}", lane_id(slot.lane));
        let children = if slot.editing && slot.usable() {
            vec![
                field(id, &slot.draft, new, true),
                button(&of("keep_key"), "不换了"),
                button(&of("forget_key"), "删掉原来的"),
            ]
        } else if slot.editing {
            let mut children = vec![field(id, &slot.draft, first, true)];
            if !slot.key.is_empty() {
                children.push(button(&of("forget_key"), "删掉原来的"));
            }
            children
        } else {
            vec![
                text("key_hidden", "密钥：已填入（已隐藏）", TextStyle::Body),
                button(&of("change_key"), "更换密钥"),
            ]
        };
        row("key_row", children)
    }

    fn references_part(&self, children: &mut Vec<Node>) {
        if !self.references.is_empty() {
            let several = self.references.len() > 1;
            let rows = self.references.iter().enumerate();
            children.push(Node {
                id: "references".into(),
                kind: Kind::List {
                    rows: rows
                        .map(|(i, r)| r.row(several.then_some(i == 0)))
                        .collect(),
                },
            });
        }
    }

    /// The gallery, what goes on in it, and the one shown large.
    fn pictures_part(&self, children: &mut Vec<Node>) {
        let order = self.order();
        if order.is_empty() {
            return;
        }
        if self.active() > 0 {
            let took = self
                .took
                .map(|s| format!("上一张用了 {s} 秒"))
                .unwrap_or("每张可能要一两分钟".into());
            children.push(text(
                "progress",
                &format!("正在生成，{took}。收起窗口也会继续，按 × 或 Esc 关掉面板才会中断。"),
                TextStyle::Hint,
            ));
        }
        self.failures(children);
        // What was made since the panel opened, as far as two rows go, and whatever is on its way or failed.
        let job = |id: &u32| self.jobs.iter().any(|j| j.id == *id);
        let jobs = order.iter().rposition(job).map_or(0, |i| i + 1);
        let new = order.iter().filter(|id| **id > self.restored).count();
        let few = new
            .min(IN_SIGHT)
            .max(jobs)
            .max(1)
            .next_multiple_of(COLUMNS)
            .min(order.len());
        let visible = if self.all { order.len() } else { few };
        let tiles: Vec<Tile> = order[..visible]
            .iter()
            .filter_map(|id| self.tile(*id))
            .collect();
        let chosen = self
            .shown
            .map(|id| id.to_string())
            .filter(|id| tiles.iter().any(|t| t.id == *id));
        children.push(Node {
            id: "gallery".into(),
            kind: Kind::Gallery {
                tiles,
                columns: COLUMNS as u8,
                chosen: chosen.unwrap_or_default(),
            },
        });
        self.stage(children);
        let mut actions = Vec::new();
        if few < order.len() {
            let words = if self.all { "收起" } else { "看全部" };
            actions.push(button("all", words));
        }
        if !self.entries.is_empty() && (self.all || few == order.len()) {
            let words = if self.clearing {
                "再按一次，清空记录（不删图片文件）"
            } else {
                "清空记录"
            };
            actions.push(button("clear", words));
        }
        if !actions.is_empty() {
            children.push(row("actions", actions));
        }
    }

    /// One line for all that failed, unless the only one is shown with its reason.
    fn failures(&self, children: &mut Vec<Node>) {
        let failed: Vec<&Job> = self.jobs.iter().filter(|j| j.failed.is_some()).collect();
        let Some((why, _)) = failed.first().and_then(|j| j.failed.as_ref()) else {
            return;
        };
        if failed.len() == 1 && self.shown == Some(failed[0].id) {
            return;
        }
        let alike = failed
            .iter()
            .all(|j| j.failed.as_ref().is_some_and(|(w, _)| w == why));
        let words = if alike {
            format!("没画成：{why}")
        } else {
            "有几张没画成，原因各不相同：点开那一格看".into()
        };
        let mut line = vec![text("failures", &words, TextStyle::Body)];
        if let Some(job) = self
            .again()
            .find(|j| j.auth.lane() != self.lane)
            .or(self.again().next())
        {
            let words = retry_label(job.auth.lane(), self.lane);
            let next = self.next_again();
            let (all, now) = (self.again().count(), next.len());
            let words = match all {
                1 => words.into(),
                _ if now < all => format!("{words}：先画 {now} 张"),
                _ => format!("全部{words}"),
            };
            let id = retry_id("retry_all", self.lane, &next);
            line.push(button(&id, &words));
        }
        children.push(row("failures_row", line));
    }

    fn tile(&self, id: u32) -> Option<Tile> {
        let (picture, label, state) = if let Some(j) = self.jobs.iter().find(|j| j.id == id) {
            match (&j.failed, j.held) {
                (Some(_), _) => (None, "没画成".into(), TileState::Failed),
                (None, Some(s)) => (None, format!("太快了，等 {s} 秒"), TileState::Busy),
                (None, None) => (None, "正在生成…".into(), TileState::Busy),
            }
        } else {
            let e = self.entries.iter().find(|e| e.id == id)?;
            let picture = e.icon.map(|picture| Picture::Sent { picture });
            let label = short(&e.origin.prompt, 40);
            if e.unsaved() && e.writing.is_none() {
                (picture, format!("没存成 · {label}"), TileState::Ready)
            } else {
                (picture, label, TileState::Ready)
            }
        };
        Some(Tile {
            id: id.to_string(),
            picture,
            label,
            state,
        })
    }

    /// The picture or the job shown large, and what can be done with it.
    fn stage(&self, children: &mut Vec<Node>) {
        let Some(id) = self.shown else { return };
        if let Some(j) = self.jobs.iter().find(|j| j.id == id) {
            children.push(text("about", &j.about(), TextStyle::Body));
            let asked = format!("提示词：{}", short(&j.prompt, 160));
            children.push(text("asked", &asked, TextStyle::Hint));
            let buttons = j.buttons(self.lane, |lane| self.auth(lane).is_some());
            if !buttons.is_empty() {
                children.push(row("shown_actions", buttons));
            }
            return;
        }
        let Some(e) = self.entries.iter().find(|e| e.id == id) else {
            return;
        };
        // Before the picture, so they are in sight however little of it is.
        children.push(row("shown_actions", e.buttons()));
        let large = self.large == Some(id);
        if let Some(picture) = large.then_some(LARGE).or(e.icon) {
            children.push(Node {
                id: "shown".into(),
                kind: Kind::Picture {
                    picture: Picture::Sent { picture },
                    caption: short(&e.origin.prompt, 160),
                    large: true,
                    spots: Vec::new(),
                },
            });
        }
        children.push(text("about", &e.about(), TextStyle::Hint));
    }

    fn account_part(&self, children: &mut Vec<Node>) {
        let line = |words: &str, id: &str, label: &str| {
            row(
                "account_row",
                vec![text("account", words, TextStyle::Body), button(id, label)],
            )
        };
        if let Some(s) = &self.session {
            let plan = s.plan.as_deref().map(|p| format!("（{}）", short(p, 24)));
            children.push(line(
                &format!("ChatGPT：已登录{}", plan.unwrap_or_default()),
                "sign_out",
                "退出登录",
            ));
            return;
        }
        children.push(match &self.sign_in {
            SignIn::Idle => line("还没登录 ChatGPT", "sign_in", "登录 ChatGPT"),
            SignIn::Failed(why) => line(why, "sign_in", "登录 ChatGPT"),
            SignIn::Asking(_) => line("正在向 OpenAI 要登录码…", "cancel_sign_in", "取消"),
            SignIn::Finishing(_) => line("正在完成登录…", "cancel_sign_in", "取消"),
            SignIn::Waiting { .. } => line(
                "在浏览器打开下面的网址，登录后输入登录码，这里会自动继续。登录码只给你自己用，15 分钟内有效。",
                "cancel_sign_in",
                "取消",
            ),
        });
        // Text fields, since what is in one can be copied.
        if let SignIn::Waiting { device, .. } = &self.sign_in {
            children.push(row(
                "code_row",
                vec![
                    field("sign_in_page", chatgpt::PAGE, "", false),
                    field("sign_in_code", &device.code, "", false),
                ],
            ));
        }
    }
}

const TOO_LARGE: &str = "太大了，一张参考图最多 15 MB";

impl Reference {
    /// `edited`, when there are several: whether it is the first, the one that is changed; the others are looked at for
    /// it.
    fn row(&self, edited: Option<bool>) -> ListRow {
        let (subtitle, right) = match &self.state {
            Loaded::Reading(_) => ("正在读取…".to_string(), String::new()),
            Loaded::Ready(_, bytes) => {
                let role = if edited == Some(true) {
                    "以这张为底来改"
                } else {
                    "参考图"
                };
                (
                    if self.origin.is_some() {
                        format!("{role}，里面有当时的提示词")
                    } else {
                        role.to_string()
                    },
                    size_text(bytes.len()),
                )
            }
            Loaded::Failed(why) => (format!("用不了：{why}"), String::new()),
        };
        let mut buttons = Vec::new();
        if edited == Some(false) {
            buttons.push(row_button("first", "以它为底"));
        }
        if self.origin.is_some() {
            buttons.push(row_button("reuse", "用它的提示词"));
        }
        buttons.push(row_button("remove", "移除"));
        ListRow {
            id: self.id.to_string(),
            icon: self.icon,
            title: short(&self.name, 120),
            subtitle,
            right,
            buttons,
        }
    }
}

/// What a button says that makes a picture again which `from` was to pay for, now paid with `to`: one that costs money
/// it did not before says so.
fn retry_label(from: Lane, to: Lane) -> &'static str {
    match to {
        _ if from == to => "重试",
        Lane::Account => "用 ChatGPT 订阅重试",
        Lane::Key => "用 OpenAI 密钥重试（按张收费）",
        Lane::Gemini => "用 Gemini 密钥重试（按张收费）",
    }
}

impl Job {
    fn about(&self) -> String {
        match (&self.failed, self.held) {
            (Some((why, _)), _) => format!("没画成：{why}"),
            (None, Some(s)) => format!(
                "{} 说请求太快，等 {s} 秒自动再试（第 {} 次，最多 {} 次）",
                self.auth.lane().service(),
                self.retries,
                api::MAX_RETRIES
            ),
            (None, None) if self.renewal => "ChatGPT 登录过期了，正在续期…".into(),
            (None, None) => "正在生成…".into(),
        }
    }

    /// `lane` is what a retry is paid with now; `ready` says what else could pay.
    fn buttons(&self, lane: Lane, ready: impl Fn(Lane) -> bool) -> Vec<Node> {
        let Some((_, again)) = &self.failed else {
            return vec![];
        };
        let from = self.auth.lane();
        let mut buttons = Vec::new();
        if *again {
            let mut paid_with = vec![lane];
            // What the subscription was to pay for goes to a key only by a button that says it is charged.
            if from == Lane::Account && lane == Lane::Account {
                // This once: what the next pictures are paid with stays as it is.
                let keys = [Lane::Key, Lane::Gemini];
                paid_with.extend(keys.into_iter().filter(|key| ready(*key)));
            }
            for to in paid_with {
                let id = retry_id("retry", to, &[self.id]);
                buttons.push(button(&id, retry_label(from, to)));
            }
        }
        buttons.push(button(&format!("remove-{}", self.id), "移除"));
        buttons
    }
}

impl Entry {
    fn buttons(&self) -> Vec<Node> {
        let button = |what: &str, label: &str| button(&format!("{what}-{}", self.id), label);
        let mut buttons = Vec::new();
        if self.bytes.is_some() {
            buttons.push(button("go_on", "继续改这张"));
        }
        buttons.push(button("reuse", "用它的提示词"));
        if self.writing.is_none() {
            if self.unsaved() {
                buttons.push(button("save", "保存"));
            } else if self.written.is_some() {
                buttons.push(button("reveal", "打开所在文件夹"));
            }
            buttons.push(button("remove", "移除记录"));
        }
        buttons
    }

    /// What made it, where it is, and when.
    fn about(&self) -> String {
        let o = &self.origin;
        let file = match (&self.file, self.note) {
            (Some(name), _) => name.clone(),
            (None, Some(note)) => format!("没有存成文件：{note}"),
            (None, None) if self.writing.is_some() => "正在保存…".into(),
            (None, None) => "没有存成文件".into(),
        };
        let mut parts = vec![api::model_name(&o.model).to_string()];
        if o.size != "auto" && !o.size.is_empty() {
            parts.push(o.size.replace('x', "×"));
        }
        if RESOLUTIONS.iter().any(|(r, _)| *r == o.quality) {
            parts.push(o.quality.clone());
        } else if QUALITIES[1..].iter().any(|(q, _)| *q == o.quality) {
            parts.push(format!("质量{}", label(&QUALITIES, &o.quality)));
        }
        parts.push(file);
        // The time is the service's, in UTC, and says so.
        parts.extend(o.created.map(|t| {
            let (_, m, d) = name::date(t);
            format!("{m}/{d} {:02}:{:02} UTC", t / 3_600 % 24, t / 60 % 60)
        }));
        if self.bytes.is_none() {
            parts.push("想继续改，把文件拖进来".into());
        }
        short(&parts.join(" · "), 400)
    }
}

/// The service whose key a field takes.
fn key_field(id: &str) -> Option<Lane> {
    match id {
        "key" => Some(Lane::Key),
        "gemini_key" => Some(Lane::Gemini),
        _ => None,
    }
}

/// What a button's id says: what it does, what is paid with or whose key it is, and the pictures it is about.
fn parts(id: &str) -> (&str, Option<Lane>, Vec<u32>) {
    let (what, rest) = id.split_once('-').unwrap_or((id, ""));
    let lanes = [Lane::Account, Lane::Key, Lane::Gemini];
    let lane = |part: &str| lanes.into_iter().find(|l| lane_id(*l) == part);
    let about = rest.split('-').filter_map(|p| p.parse().ok()).collect();
    (what, rest.split('-').find_map(lane), about)
}

/// The id of a button that makes the pictures `about` again, paid with `lane`.
fn retry_id(what: &str, lane: Lane, about: &[u32]) -> String {
    let about = about.iter().map(|id| format!("-{id}"));
    format!("{what}-{}{}", lane_id(lane), about.collect::<String>())
}

fn lane_id(lane: Lane) -> &'static str {
    match lane {
        Lane::Account => "account",
        Lane::Key => "openai",
        Lane::Gemini => "gemini",
    }
}

/// "16x9": an id has no colon.
fn shape_id(shape: &api::Shape) -> String {
    shape.ratio.replace(':', "x")
}

/// What the panel calls a value; the value itself when it is no longer offered.
fn label<'a>(offered: &[(&str, &'a str)], value: &'a str) -> &'a str {
    offered
        .iter()
        .find(|(v, _)| *v == value)
        .map_or(value, |(_, l)| l)
}

/// What a text field may hold: no line break or other control character, and no longer than the host allows. A prompt
/// too long for OpenAI is still one here, and is refused when it is to be sent.
fn typed(s: &str) -> String {
    typed_chars(s).collect()
}

fn typed_chars(s: &str) -> impl Iterator<Item = char> + '_ {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(2 * MAX_PROMPT)
}

/// Text for one line of the panel.
fn one_line(s: &str) -> String {
    typed(s).trim().to_string()
}

fn short(s: &str, chars: usize) -> String {
    let mut text = typed_chars(s).skip_while(|c| c.is_whitespace());
    let mut line = String::with_capacity(s.len().min(chars.saturating_mul(4)));
    line.extend(text.by_ref().take(chars));
    // Spaces at the cut belong to the line only if more text follows.
    if text.any(|c| !c.is_whitespace()) {
        line.push('…');
    } else {
        line.truncate(line.trim_end().len());
    }
    line
}

fn size_text(bytes: usize) -> String {
    if bytes < 1_000_000 {
        format!("{} KB", bytes.div_ceil(1_000))
    } else {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0)
    }
}

fn column(children: Vec<Node>) -> Tree {
    Tree {
        root: Node {
            id: "root".into(),
            kind: Kind::Column { children },
        },
    }
}

fn row(id: &str, children: Vec<Node>) -> Node {
    Node {
        id: id.into(),
        kind: Kind::Row { children },
    }
}

/// One of `offered`, each an id and what it is called.
fn choice<'a>(
    id: &str,
    label: &str,
    offered: impl IntoIterator<Item = (&'a str, &'a str)>,
    chosen: &str,
) -> Node {
    let offered = offered.into_iter();
    Node {
        id: id.into(),
        kind: Kind::Choice {
            label: label.into(),
            options: offered.map(|(id, label)| row_button(id, label)).collect(),
            chosen: chosen.into(),
            enabled: true,
            arrows: false,
        },
    }
}

fn text(id: &str, text: &str, style: TextStyle) -> Node {
    Node {
        id: id.into(),
        kind: Kind::Text {
            text: text.into(),
            style,
        },
    }
}

fn button(id: &str, label: &str) -> Node {
    Node {
        id: id.into(),
        kind: Kind::Button {
            label: label.into(),
            enabled: true,
            strong: false,
        },
    }
}

fn field(id: &str, value: &str, placeholder: &str, masked: bool) -> Node {
    Node {
        id: id.into(),
        kind: Kind::TextField {
            value: value.into(),
            placeholder: placeholder.into(),
            masked,
        },
    }
}

fn row_button(id: &str, label: &str) -> RowButton {
    RowButton {
        id: id.into(),
        label: label.into(),
    }
}

#[cfg(test)]
mod tests;
