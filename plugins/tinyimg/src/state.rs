//! What the panel stands for: the pictures and how far each is, the settings, and what the person and Tinify did to them.
//! Everything here is quick and is done under one lock; the work itself is [`crate::work`]'s.
//!
//! What a picture gets is decided when it is added ([`Job`]): a picture added for this computer is never uploaded because
//! the switch was flipped before its turn came.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

use ft_plugin_guest::core::protocol::{
    FromPlugin, HttpOutcome, Level as Loud, PictureId, RecordOutcome, RequestId, SaveOutcome,
};
use ft_plugin_guest::core::settings::Page;
use ft_plugin_guest::Remote;
use lang::{tr, trf, Spoken, Text};
use tinyimg_core::{size_text, Probe};

use crate::files::Known;
use crate::settings::{Job, Settings};
use crate::tinify::{self, Month};
use crate::typed::{self, Typed};
use crate::work::Fail;

/// Pictures in the list at most; the host draws up to 1,000.
pub const MAX_FILES: usize = 500;
/// A larger file is refused before it is read.
pub const MAX_FILE_BYTES: u64 = 64 << 20;
/// Pictures on their way to Tinify and back at the same time.
pub const MAX_ON_WAY: usize = 6;

pub struct State {
    pub remote: Remote,
    pub open: bool,
    /// The person looks at the settings in FinalTools, with the panel open or not.
    pub settings_open: bool,
    /// The settings have a page there, and none here.
    pub apart: bool,
    /// An import started in an earlier panel may still be waiting for Windows.
    pub opening: u64,
    pub files: Vec<Entry>,
    next_file: u32,
    next_request: u32,
    pub settings: Settings,
    pub typed: Typed,
    /// The key field is open. It closes once a usable key is in and the person goes on to anything else.
    pub key_editing: bool,
    pub key_draft: String,
    pub cloud_count: Option<Count>,
    pub look: Option<Look>,
    /// How many there were.
    looks: u32,
    /// The file dialog is open, and what the pictures were to get when it opened.
    pub choosing: Option<Order>,
    /// Pixels being worked on.
    pub pixels: u64,
    /// Files being written.
    pub writing: usize,
    /// The requests Tinify has not answered, also those whose picture was taken out of the list.
    asked: Vec<RequestId>,
    /// What Tinify sent, to be looked at.
    answers: VecDeque<(u32, Vec<u8>)>,
    /// The host keeps a record.
    pub keeps: bool,
    /// The key in the last record read from or acknowledged by the host.
    pub confirmed_key: String,
    /// What the host has, or was handed last.
    saved: Vec<u8>,
    saving: Option<RequestId>,
    /// Keep the last UI message so sending it and comparing the next one share a single tree.
    drawn: Option<FromPlugin>,
    /// The page of the settings that is shown.
    pub page: Option<Page>,
    pub dirty: bool,
}

pub struct Entry {
    pub id: u32,
    /// Where the picture was when it was added.
    pub path: PathBuf,
    /// Where the original is: there, or in the recycle bin once the result took its place.
    pub original: PathBuf,
    pub name: String,
    /// In bytes, as it was when it was added and then as it was read.
    pub size: u64,
    pub job: Job,
    /// The result is to take the original's place.
    pub replace: bool,
    /// What the person is to know of where the result is.
    pub note: Option<Spoken>,
    /// It was handed in again: there may be another picture under the old name.
    pub handed_in_again: bool,
    pub phase: Phase,
    /// The original as it was when it was read.
    pub read: Option<Known>,
    pub probe: Option<Probe>,
    /// Where Tinify has the result, so that a failed download needs no second upload.
    location: Option<String>,
    /// The file this plug-in wrote for it.
    pub written: Option<Known>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Queued,
    Working,
    Uploading(RequestId),
    QueuedDownload,
    Downloading(RequestId),
    Checking,
    /// The result is taking its place. Nothing stops that any more.
    Writing,
    /// Written, as large as this.
    Done {
        size: u64,
        width: u32,
        height: u32,
    },
    /// Nothing smaller came out.
    Small,
    Failed(Fail),
}

impl Phase {
    pub fn finished(&self) -> bool {
        matches!(self, Phase::Done { .. } | Phase::Small | Phase::Failed(_))
    }
}

/// What Tinify counted this month.
pub struct Count {
    pub key: String,
    pub times: u32,
    /// By Tinify's clock.
    month: Option<Month>,
    /// The requests from this one on were sent after this count was heard.
    after: RequestId,
}

/// The picture shown before and after.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub file: u32,
    /// No other has it.
    number: u32,
    pub stage: Stage,
}

impl Look {
    /// The pictures are sent under two numbers in turn, so that the one before is never shown for the new one.
    pub fn picture(&self) -> PictureId {
        PictureId(self.number % 2)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Wanted,
    Making,
    Shown,
    Failed,
}

/// A piece of work for a thread.
#[derive(Debug)]
pub enum Task {
    Look {
        look: Look,
        before: PathBuf,
        after: PathBuf,
    },
    Check {
        file: u32,
        body: Vec<u8>,
        original: Probe,
        size: u64,
    },
    Make {
        file: u32,
        job: Job,
    },
}

/// What is to be done with pictures, by the settings there were when the person handed them in.
#[derive(Clone)]
pub struct Order {
    pub opening: u64,
    pub job: Job,
    pub replace: bool,
}

impl Order {
    /// The pictures go to the same place under both, and so do the results.
    fn leads_where(&self, other: &Order) -> bool {
        let key = |order: &Order| match &order.job {
            Job::Cloud(key) => Some(key.clone()),
            Job::Local(_) => None,
        };
        key(self) == key(other) && self.replace == other.replace
    }
}

/// A picture as it is handed in.
pub struct Found {
    /// None for a path that is not Unicode.
    pub path: Option<PathBuf>,
    pub name: String,
    pub size: u64,
}

impl State {
    pub fn new(remote: Remote) -> State {
        State {
            remote,
            open: false,
            settings_open: false,
            apart: false,
            opening: 0,
            files: Vec::new(),
            next_file: 1,
            next_request: 0,
            settings: Settings::default(),
            typed: Typed::default(),
            key_editing: true,
            key_draft: String::new(),
            cloud_count: None,
            look: None,
            looks: 0,
            choosing: None,
            pixels: 0,
            writing: 0,
            asked: Vec::new(),
            answers: VecDeque::new(),
            keeps: false,
            confirmed_key: String::new(),
            saved: Vec::new(),
            saving: None,
            drawn: None,
            page: None,
            dirty: false,
        }
    }

    pub fn opened(&mut self, record: Option<RecordOutcome>, bytes: &[u8]) {
        self.closed();
        self.open = true;
        if !self.settings_open {
            self.read(record, bytes);
        }
        self.key_editing = self.settings.key.is_empty();
    }

    /// The person opens the settings. With a panel open they are known, and newer than the record may be.
    pub fn settings_opened(&mut self, record: Option<RecordOutcome>, bytes: &[u8]) {
        if !self.open && !self.settings_open {
            self.read(record, bytes);
        }
        self.settings_open = true;
    }

    pub fn settings_closed(&mut self) {
        self.settings_open = false;
        if !self.open {
            self.closed();
        }
    }

    fn read(&mut self, record: Option<RecordOutcome>, bytes: &[u8]) {
        self.keeps = !matches!(record, None | Some(RecordOutcome::Failed));
        if let Some(RecordOutcome::Data { .. }) = record {
            self.settings = Settings::decode(bytes);
            self.confirmed_key.clone_from(&self.settings.key);
            self.saved = bytes.to_vec();
        }
    }

    /// Nothing is left for the next panel, and what is under way finds nothing to go on with. The numbers go on, so that
    /// a late answer is not taken for another's.
    pub fn closed(&mut self) {
        let old = std::mem::replace(self, State::new(self.remote.clone()));
        self.opening = old.opening + 1;
        (self.next_file, self.next_request) = (old.next_file, old.next_request);
        (self.looks, self.pixels, self.writing) = (old.looks, old.pixels, old.writing);
        if old.settings_open {
            // They are still looked at, and what was saved a moment ago is still to be heard of.
            (self.settings_open, self.apart) = (true, true);
            (self.settings, self.keeps) = (old.settings, old.keeps);
            (self.saved, self.saving) = (old.saved, old.saving);
            (self.confirmed_key, self.cloud_count) = (old.confirmed_key, old.cloud_count);
            self.page = old.page;
        }
    }

    pub fn draw(&mut self) {
        self.dirty = false;
        if !self.open {
            return;
        }
        let message = FromPlugin::Ui { tree: self.tree() };
        if self.drawn.as_ref() != Some(&message) {
            self.remote.send(&message, &[]);
            self.drawn = Some(message);
        }
    }

    pub fn warn(&self, text: &str) {
        self.remote.notify(text, Loud::Warning);
    }

    fn request(&mut self) -> RequestId {
        let request = RequestId(self.next_request);
        self.next_request = self.next_request.wrapping_add(1);
        request
    }

    pub fn entry(&mut self, id: u32) -> Option<&mut Entry> {
        self.files.iter_mut().find(|e| e.id == id)
    }

    pub fn job(&self) -> Job {
        self.settings.job(&self.typed)
    }

    /// Pictures handed in now go to Tinify.
    pub fn uploads(&self) -> bool {
        matches!(self.job(), Job::Cloud(_))
    }

    // The settings.

    pub fn type_in(&mut self, text: &str) {
        self.typed = typed::parse(text);
    }

    /// Going on to anything else closes the key field over a usable key, so that the key is no longer on the panel.
    pub fn leave_key_field(&mut self) {
        if tinify::key_ok(&self.settings.key) {
            self.key_editing = false;
            self.key_draft.clear();
        }
    }

    pub fn type_key(&mut self, value: String, submitted: bool) {
        let key = value.trim();
        let usable = tinify::key_ok(key);
        if !key.is_empty() && !usable {
            self.warn(tr!(
                "Tinify 密钥只能是英文字母、数字和符号",
                "A Tinify key has only letters, numbers, and symbols"
            ));
        }
        self.settings.key = if usable { key.into() } else { String::new() };
        self.key_draft = value;
        self.key_editing = true;
        if submitted {
            self.leave_key_field();
        }
    }

    pub fn change_key(&mut self) {
        self.settings.key.clear();
        self.key_draft.clear();
        self.key_editing = true;
    }

    /// Hands the settings to the host when they changed, but not each letter of a key. At once, though the one before may not be
    /// answered yet: the person can close them at any moment, and the host saves them in order.
    pub fn save(&mut self) {
        let typing = !self.apart && self.key_editing && !self.settings.key.is_empty();
        if !self.keeps || typing {
            return;
        }
        let record = self.settings.encode();
        if record != self.saved {
            let request = self.request();
            self.remote.save(request, &record);
            (self.saving, self.saved) = (Some(request), record);
        }
    }

    pub fn on_saved(&mut self, request: RequestId, outcome: SaveOutcome) {
        // What became of one before the last does not matter: the last has everything. It is not tried again until something changes.
        if self.saving.take_if(|r| *r == request).is_some() {
            if outcome == SaveOutcome::Saved {
                self.confirmed_key = Settings::decode(&self.saved).key;
            } else {
                self.warn(tr!(
                    "设置没有保存下来，下次打开要重新选",
                    "Your settings weren’t saved. You’ll need to choose them again next time"
                ));
            }
        }
    }

    // The pictures.

    /// What pictures handed in now get.
    pub fn order(&self) -> Order {
        Order {
            opening: self.opening,
            job: self.job(),
            replace: self.settings.replace,
        }
    }

    /// The file dialog is closed: what the pictures get, or `None` when none are to be added. The panel may have been told
    /// since to put them elsewhere, and then neither its word nor the one before is what the person surely wants.
    pub fn dialog_closed(&mut self, opening: u64, nothing: bool) -> Option<Order> {
        let asked = self.choosing.take_if(|o| o.opening == opening)?;
        if nothing {
            return None;
        }
        if !asked.leads_where(&self.order()) {
            self.warn(tr!(
                "没有添加：选择图片时改了上传或存放的设置，请再选一次",
                "Nothing was added because the settings changed while you were choosing. Choose the images again"
            ));
            return None;
        }
        Some(asked)
    }

    /// Adds pictures. One that is in the list already is done again, unless it is under way.
    pub fn add(&mut self, found: Vec<Found>, order: Order) {
        let Order { job, replace, .. } = order;
        let mut left_out = 0usize;
        let mut index = None;
        let mut scanned = 0;
        let batch = found.len();
        for (n, f) in found.into_iter().enumerate() {
            let path = f.path.unwrap_or_default();
            let len = self.files.len();
            // Small batches and repeats near the front are cheaper to scan. Pay for a
            // temporary index only after four lists' worth of comparisons, with work left.
            if index.is_none() && len >= 16 && scanned >= 4 * len && batch - n >= 8 {
                let mut paths = HashMap::with_capacity(MAX_FILES.min(len + (batch - n)));
                for (i, entry) in self.files.iter().enumerate() {
                    if !entry.path.as_os_str().is_empty() {
                        paths.insert(entry.path.clone(), i);
                    }
                }
                index = Some(paths);
            }
            let known = if path.as_os_str().is_empty() {
                None
            } else if let Some(paths) = &index {
                paths.get(&path).copied()
            } else {
                let position = self.files.iter().position(|e| e.path == path);
                scanned += position.map_or(len, |i| i + 1);
                position
            };
            if let Some(i) = known {
                let entry = &mut self.files[i];
                if entry.phase.finished() {
                    entry.size = f.size;
                    entry.handed_in_again = true;
                    if self.look.is_some_and(|l| l.file == entry.id) {
                        self.look = None;
                    }
                    entry.again(job.clone(), replace);
                }
                continue;
            }
            if len >= MAX_FILES {
                left_out += 1;
                continue;
            }
            let phase = if path.as_os_str().is_empty() {
                Phase::Failed(Fail::for_good(Text::new(
                    "路径里有无法识别的字符，改名后再试",
                    "The path has characters that can’t be read. Rename it and try again.",
                )))
            } else if f.size > MAX_FILE_BYTES {
                Phase::Failed(Fail::too_large(f.size))
            } else {
                Phase::Queued
            };
            if let Some(paths) = &mut index {
                if !path.as_os_str().is_empty() {
                    paths.insert(path.clone(), len);
                }
            }
            self.files.push(Entry {
                id: self.next_file,
                original: path.clone(),
                path,
                name: f.name,
                size: f.size,
                job: job.clone(),
                replace,
                note: None,
                handed_in_again: false,
                phase,
                read: None,
                probe: None,
                location: None,
                written: None,
            });
            self.next_file += 1;
        }
        if left_out > 0 {
            self.warn(&trf!(
                zh: ("一次最多 {MAX_FILES} 张，有 {left_out} 张没有加入；清空后再添加"),
                en: ("Couldn’t add {}. The limit is {MAX_FILES} at a time. Clear the list to add more", lang::count(left_out, "image", "images"))
            ));
        }
    }

    pub fn remove(&mut self, id: u32) {
        self.files
            .retain(|e| e.id != id || e.phase == Phase::Writing);
        if self.look.is_some_and(|l| l.file == id) {
            self.look = None;
        }
    }

    /// A result that is being written stays in the list, where the person sees what became of it.
    pub fn clear(&mut self) {
        self.files.retain(|e| e.phase == Phase::Writing);
        self.answers.clear();
        self.look = None;
    }

    /// A failed picture again under the settings of now, as its button says ([`Entry::retry_label`]).
    pub fn retry(&mut self, id: u32) {
        let (job, replace) = (self.job(), self.settings.replace);
        let Some(entry) = self.entry(id) else { return };
        if !matches!(&entry.phase, Phase::Failed(f) if f.retry) {
            return;
        }
        if entry.location.is_some() && entry.job == job {
            // The download alone: no second compression is counted.
            entry.phase = Phase::QueuedDownload;
            entry.replace = replace;
        } else {
            entry.again(job, replace);
        }
    }

    /// The finished pictures that were made under other settings than those of now.
    pub fn outdated(&self) -> usize {
        let (job, replace) = (self.job(), self.settings.replace);
        let outdated = |e: &&Entry| e.outdated(&job, replace);
        self.files.iter().filter(outdated).count()
    }

    pub fn redo(&mut self) {
        let (job, replace) = (self.job(), self.settings.replace);
        let outdated = |e: &&mut Entry| e.outdated(&job, replace);
        for entry in self.files.iter_mut().filter(outdated) {
            entry.again(job.clone(), replace);
        }
        self.look = None;
    }

    /// Shows picture `id` before and after, or no longer.
    pub fn toggle_look(&mut self, id: u32) {
        let done = |e: &mut Entry| matches!(e.phase, Phase::Done { .. });
        if !self.entry(id).is_some_and(done) {
            return;
        }
        if self.look.take_if(|l| l.file == id).is_some() {
            return;
        }
        self.looks += 1;
        self.look = Some(Look {
            file: id,
            number: self.looks,
            stage: Stage::Wanted,
        });
    }

    /// The files written that are in the list.
    pub fn results(&self) -> impl Iterator<Item = &Path> {
        let done = self
            .files
            .iter()
            .filter(|e| matches!(e.phase, Phase::Done { .. }));
        done.filter_map(|e| Some(e.written.as_ref()?.path.as_path()))
    }

    // The work.

    fn on_way(&self) -> usize {
        let here = |e: &&Entry| {
            matches!(e.job, Job::Cloud(_)) && matches!(e.phase, Phase::Working | Phase::Checking)
        };
        self.asked.len() + self.files.iter().filter(here).count()
    }

    /// Downloads that were waiting to be tried again.
    pub fn pump(&mut self) {
        while self.on_way() < MAX_ON_WAY {
            let waiting = |e: &Entry| e.phase == Phase::QueuedDownload;
            let Some(i) = self.files.iter().position(waiting) else {
                return;
            };
            let request = self.request();
            let entry = &mut self.files[i];
            let (Some(at), Job::Cloud(key)) = (&entry.location, &entry.job) else {
                entry.phase = Phase::Queued;
                continue;
            };
            let message = tinify::download(request, at, key);
            entry.phase = Phase::Downloading(request);
            self.asked.push(request);
            self.remote.send(&message, &[]);
        }
    }

    /// The next piece of work: what the person looks at, then what came back, then the pictures in their order.
    pub fn next(&mut self) -> Option<Task> {
        if let Some(mut look) = self.look.filter(|l| l.stage == Stage::Wanted) {
            look.stage = Stage::Making;
            self.look = Some(look);
            if let Some(Entry {
                original,
                written: Some(written),
                ..
            }) = self.entry(look.file)
            {
                return Some(Task::Look {
                    look,
                    before: original.clone(),
                    after: written.path.clone(),
                });
            }
        }
        while let Some((file, body)) = self.answers.pop_front() {
            if let Some(Entry {
                probe: Some(original),
                size,
                ..
            }) = self.entry(file)
            {
                return Some(Task::Check {
                    file,
                    body,
                    original: *original,
                    size: *size,
                });
            }
        }
        let room = self.on_way() < MAX_ON_WAY;
        let ready =
            |e: &&mut Entry| e.phase == Phase::Queued && (room || matches!(e.job, Job::Local(_)));
        let entry = self.files.iter_mut().find(ready)?;
        entry.phase = Phase::Working;
        Some(Task::Make {
            file: entry.id,
            job: entry.job.clone(),
        })
    }

    /// What reading the picture showed, and whether to go on with it. A result there is was made from what was read then:
    /// one of another picture does not take its place, unless the person hands that one in.
    pub fn seen(&mut self, id: u32, read: Known, size: u64, probe: Probe) -> bool {
        let Some(entry) = self.entry(id) else {
            return false;
        };
        let other = entry
            .read
            .as_ref()
            .is_some_and(|before| !before.same(&read));
        if other && entry.written.is_some() {
            entry.location = None;
            let why = Text::new(
                "原图已经改过，保留了之前的结果；要压缩现在的，请重新添加",
                "The original has changed, so the earlier result was kept. To compress the new version, add it again."
            );
            entry.fail(Fail::for_good(why));
            return false;
        }
        (entry.read, entry.size, entry.probe) = (Some(read), size, Some(probe));
        true
    }

    /// Sends the picture up, unless it was taken out of the list meanwhile.
    pub fn upload(&mut self, id: u32, key: &str, bytes: &[u8]) {
        let request = self.request();
        if let Some(entry) = self.entry(id) {
            entry.phase = Phase::Uploading(request);
            entry.location = None;
            self.asked.push(request);
            self.remote.send(&tinify::upload(request, key), bytes);
        }
    }

    pub fn on_http(&mut self, request: RequestId, outcome: HttpOutcome, body: &[u8]) {
        self.asked.retain(|r| *r != request);
        let next = self.request();
        let waits = |e: &&mut Entry| matches!(e.phase, Phase::Uploading(r) | Phase::Downloading(r) if r == request);
        let Some(entry) = self.files.iter_mut().find(waits) else {
            return;
        };
        let up = matches!(entry.phase, Phase::Uploading(_));
        let (status, headers) = match outcome {
            HttpOutcome::Response { status, headers } => (status, headers),
            HttpOutcome::TooLarge => {
                return entry.fail(Fail::again(Text::new(
                    "Tinify 的回应太大",
                    "The response from Tinify is too large.",
                )))
            }
            HttpOutcome::Unreachable | HttpOutcome::Refused => {
                return entry.fail(Fail::again(Text::new(
                    "连不上 Tinify",
                    "Couldn’t connect to Tinify.",
                )))
            }
        };
        let Job::Cloud(key) = entry.job.clone() else {
            return;
        };
        match (up, status) {
            (true, 201) => match tinify::location(&headers) {
                Some(at) => {
                    entry.location = Some(at.into());
                    entry.phase = Phase::Downloading(next);
                    self.asked.push(next);
                    self.remote.send(&tinify::download(next, at, &key), &[]);
                }
                None => entry.fail(Fail::again(Text::new(
                    "Tinify 没有给出下载地址",
                    "Tinify didn’t provide a download address.",
                ))),
            },
            (false, 200) => {
                entry.phase = Phase::Checking;
                self.answers.push_back((entry.id, body.to_vec()));
            }
            _ => {
                if status == 404 {
                    // The address expired; the next try uploads again.
                    entry.location = None;
                }
                entry.fail(Fail {
                    why: tinify::refusal(status, body),
                    retry: !(up && status == 415),
                });
            }
        }
        if let Some(times) = tinify::count(&headers) {
            self.counted(key, times, tinify::month(&headers), request, next);
        }
    }

    /// Answers overtake each other: a lower count is news only from a later month, or when it was asked for after the one
    /// there is.
    fn counted(
        &mut self,
        key: String,
        times: u32,
        month: Option<Month>,
        request: RequestId,
        after: RequestId,
    ) {
        let old = |c: &Count| match (month, c.month) {
            _ if c.key != key => false,
            (Some(new), Some(there)) if new != there => new < there,
            _ => request.0 < c.after.0 && times <= c.times,
        };
        if key == self.settings.key && !self.cloud_count.as_ref().is_some_and(old) {
            self.cloud_count = Some(Count {
                key,
                times,
                month,
                after,
            });
        }
    }

    pub fn fail(&mut self, id: u32, fail: Fail) {
        if let Some(entry) = self.entry(id) {
            entry.fail(fail);
        }
    }

    /// The result of `look` is there; `None` when it could not be made.
    pub fn looked(&mut self, look: Look, png: Option<Vec<u8>>) {
        // Another may have been asked for meanwhile, or this one again.
        let Some(now) = self.look.as_mut().filter(|now| **now == look) else {
            return;
        };
        now.stage = match png {
            Some(png) => {
                let picture = look.picture();
                let message = ft_plugin_guest::core::protocol::FromPlugin::Picture { picture };
                self.remote.send(&message, &png);
                Stage::Shown
            }
            None => Stage::Failed,
        };
    }
}

impl Entry {
    fn fail(&mut self, fail: Fail) {
        self.phase = Phase::Failed(fail);
    }

    /// The original is not the one that was read any more: what Tinify has of it is of no use.
    pub fn changed(&mut self, why: impl Into<Spoken>) {
        self.location = None;
        self.fail(Fail::again(why));
    }

    /// The whole way again; the file written before is replaced by the new one.
    fn again(&mut self, job: Job, replace: bool) {
        self.job = job;
        self.replace = replace;
        self.note = None;
        self.location = None;
        self.phase = Phase::Queued;
    }

    /// A result that took its original's place stays there: only the person brings an original back.
    fn outdated(&self, job: &Job, replace: bool) -> bool {
        let done = matches!(self.phase, Phase::Done { .. });
        let elsewhere = done && replace && !self.replace && !self.replaced();
        self.phase.finished()
            && (self.job != *job || elsewhere)
            && !self.path.as_os_str().is_empty()
    }

    /// The result is where the original was.
    pub fn replaced(&self) -> bool {
        self.original != self.path
    }

    /// What the button on a failed picture does under the settings of now.
    pub fn retry_label(&self, job: &Job) -> &'static str {
        match (job, &self.job) {
            _ if self.location.is_some() && self.job == *job => {
                tr!("重新从 Tinify 下载", "Download from Tinify Again")
            }
            (Job::Cloud(_), _) => tr!("重新上传到 Tinify", "Upload to Tinify Again"),
            (Job::Local(_), Job::Cloud(_)) => tr!("改在本机压缩", "Compress on This PC"),
            (Job::Local(_), Job::Local(_)) => tr!("重试", "Try Again"),
        }
    }

    /// The limit in bytes that the result, `size` bytes long, does not keep.
    pub fn over(&self, size: u64) -> Option<u64> {
        match &self.job {
            Job::Local(options) => options.max_bytes.filter(|max| size > *max),
            Job::Cloud(_) => None,
        }
    }
}

impl Fail {
    /// Worth trying again.
    pub fn again(why: impl Into<Spoken>) -> Fail {
        Fail {
            why: why.into(),
            retry: true,
        }
    }

    /// The file itself is the reason.
    pub fn for_good(why: impl Into<Spoken>) -> Fail {
        Fail {
            why: why.into(),
            retry: false,
        }
    }

    pub fn too_large(size: u64) -> Fail {
        let (size, limit) = (size_text(size), size_text(MAX_FILE_BYTES));
        Fail::for_good(Spoken::of(|| {
            trf!(
                "文件太大（{size}，上限 {limit}）",
                "The file is too large ({size}; the limit is {limit})."
            )
        }))
    }
}
