//! TinyImg, the first official FinalTools plug-in. Drop pictures on the panel; each is read through the host,
//! compressed, and on 全部保存 written back beside the original as `<name>.min.<ext>`. Compression is local by
//! default (`tinyimg-core`, nothing leaves the computer); with 云端 on and the person's own key filled in, the
//! bytes go to the Tinify service instead (`https://api.tinify.com`, the one host the manifest lists), and the
//! panel says so.
//!
//! The plug-in never sees a path: files are the host's [`FileId`]s, and a write names a file the host places next
//! to the original. The host never overwrites, so neither can this plug-in; a `.min.` name is the only output.
//!
//! What a file gets is decided when it is dropped ([`Job`]): the mode, the quality, and whether it goes to Tinify
//! with which key. Changing a setting afterwards changes only what is dropped next, so a picture dropped for local
//! compression is never uploaded because the switch was flipped before its bytes arrived.
//!
//! The host allows 64 frames in one call and 1,000 rows in one list, and the sandbox has a memory limit, so files are
//! queued ([`State::Waiting`]) and requests go out a batch at a time ([`REQUESTS_PER_CALL`]) within a budget of
//! bytes held or in flight ([`HELD_BUDGET`]); the list stops at [`MAX_FILES`] and a file over [`MAX_FILE_BYTES`] is
//! refused before it is read.

#![forbid(unsafe_code)]

use ft_plugin_guest::core::protocol::{
    FileId, FileOutcome, FromPlugin, Header, HttpOutcome, Level, Method, RequestId, ToPlugin,
    WriteOutcome,
};
use ft_plugin_guest::core::ui::{Event, Kind, ListRow, Node, RowButton, TextStyle, Tree};
use ft_plugin_guest::{Host, Plugin};
use tinyimg_core::{size_text, Error, Format, Mode, Options, Outcome, Probe, Unsupported};

/// The host of the Tinify API, as the manifest lists it.
pub const TINIFY_HOST: &str = "api.tinify.com";
pub const TINIFY_SHRINK: &str = "https://api.tinify.com/shrink";
pub const TINIFY_TERMS: &str = "https://tinypng.com/terms";

/// Rows the list holds at most; the host draws up to 1,000.
pub const MAX_FILES: usize = 500;
/// One file at most, refused at the drop; the host's own payload limit is higher, the sandbox's memory is not.
pub const MAX_FILE_BYTES: u64 = 64 << 20;
/// Bytes held (compressed results waiting to be saved) or in flight (a file being read, a result being downloaded)
/// at the same time. With one file's compression at work on top of it, this stays under the sandbox's 512 MiB.
pub const HELD_BUDGET: u64 = 96 << 20;
/// Read and write requests sent in one call; the host stops a plug-in at 64 frames a call, and the interface tree
/// and a notice take two.
pub const REQUESTS_PER_CALL: usize = 60;

pub struct TinyImg {
    files: Vec<Entry>,
    next_request: u32,
    settings: Settings,
    /// The Tinify `Compression-Count` header of the last answer, with the key it counts for: compressions this
    /// month on that key. Shown only while that key is the one in the settings, and forgotten when it is replaced,
    /// so one key's use is never shown as another's.
    cloud_count: Option<(String, u32)>,
    /// Frames sent during the current call.
    frames: usize,
    /// [`HELD_BUDGET`], smaller in tests.
    budget: u64,
    /// The key field is open. It closes once a usable key is in and the person goes on (presses Enter, drops a
    /// file, clicks elsewhere); then the panel shows the key masked, and 更换密钥 forgets it and opens the field.
    key_editing: bool,
    /// What the key field holds while it is open.
    key_draft: String,
}

impl Default for TinyImg {
    fn default() -> Self {
        TinyImg {
            files: Vec::new(),
            next_request: 0,
            settings: Settings::default(),
            cloud_count: None,
            frames: 0,
            budget: HELD_BUDGET,
            key_editing: true,
            key_draft: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub mode: Mode,
    pub quality: u8,
    /// Send to Tinify instead of compressing here. Only effective with a key.
    pub cloud: bool,
    pub api_key: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            mode: Mode::Lossy,
            quality: tinyimg_core::DEFAULT_QUALITY,
            cloud: false,
            api_key: String::new(),
        }
    }
}

impl Settings {
    /// Cloud mode is on and a usable key is in.
    pub fn uses_cloud(&self) -> bool {
        self.cloud && key_ok(&self.api_key)
    }

    /// What a file dropped now gets.
    fn job(&self) -> Job {
        if self.uses_cloud() {
            Job {
                cloud: true,
                key: self.api_key.clone(),
                options: Options::default(),
            }
        } else {
            Job {
                cloud: false,
                key: String::new(),
                options: Options {
                    mode: self.mode,
                    quality: self.quality,
                },
            }
        }
    }
}

/// What one file gets, fixed when it is dropped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub cloud: bool,
    /// The key the upload and the download both use; empty when local.
    pub key: String,
    pub options: Options,
}

/// A key goes into an HTTP header, so it is printable ASCII without spaces, or it is nothing.
fn key_ok(key: &str) -> bool {
    !key.is_empty() && key.len() <= 256 && key.bytes().all(|b| (0x21..0x7f).contains(&b))
}

struct Entry {
    file: FileId,
    name: String,
    size: u64,
    job: Job,
    state: State,
    /// The request in flight for this entry, if any.
    pending: Option<RequestId>,
    /// The original's format and size, from its header, once its bytes have been seen.
    probe: Option<Probe>,
    /// Tinify's result address, kept so a failed download is tried again without a second upload.
    location: Option<String>,
    /// A write is wanted as soon as a request slot is free.
    save_wanted: bool,
    /// Why the last save did not happen, shown until the next one.
    note: Option<String>,
}

enum State {
    /// Queued: not yet read, for want of a request slot or of budget.
    Waiting,
    Reading,
    /// The bytes are with the host; the answer's bytes are budgeted from here on, so the download that follows
    /// never finds the budget spent by reads started meanwhile.
    Uploading,
    /// Queued: a retried download waiting for a request slot or for budget.
    WaitingDownload,
    Downloading,
    /// Compressed, waiting to be saved.
    Done {
        bytes: Vec<u8>,
        lossless: bool,
        cloud: bool,
    },
    AlreadySmall,
    /// The bytes stay here so a declined or failed write keeps the result.
    Saving {
        bytes: Vec<u8>,
        lossless: bool,
        cloud: bool,
    },
    /// `written` is the number the host gave the file it wrote, the one 打开所在文件夹 names.
    Saved {
        name: String,
        size: usize,
        written: FileId,
    },
    /// `retry` when trying again can help (a cloud failure); a bad file is not retried.
    Failed {
        why: String,
        retry: bool,
    },
}

impl Plugin for TinyImg {
    fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
        self.frames = 0;
        match message {
            ToPlugin::Open { .. } | ToPlugin::Saved { .. } => {}
            ToPlugin::Input { text } => {
                // A number typed after the keyword is the JPEG quality: `tinyimg 70`.
                if let Ok(q) = text.trim().parse::<u8>() {
                    if (1..=100).contains(&q) {
                        self.settings.quality = q;
                    }
                }
            }
            ToPlugin::Event { event } => self.on_event(event, host),
            ToPlugin::File { request, outcome } => self.on_file(request, outcome, payload, host),
            ToPlugin::Http { request, outcome } => self.on_http(request, outcome, payload, host),
            ToPlugin::Written { request, outcome } => self.on_written(request, outcome),
            ToPlugin::Close => {
                host.close();
                return;
            }
        }
        self.pump(host);
        host.ui(self.tree());
    }
}

impl TinyImg {
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    fn request(&mut self) -> RequestId {
        let r = RequestId(self.next_request);
        self.next_request = self.next_request.wrapping_add(1);
        r
    }

    fn entry_by_request(&mut self, request: RequestId) -> Option<&mut Entry> {
        self.files.iter_mut().find(|e| e.pending == Some(request))
    }

    /// Bytes held, in flight, or reserved for an answer on its way (an upload's result is at most the original).
    fn held(&self) -> u64 {
        self.files
            .iter()
            .map(|e| match &e.state {
                State::Reading | State::Uploading | State::Downloading => e.size,
                State::Done { bytes, .. } | State::Saving { bytes, .. } => bytes.len() as u64,
                _ => 0,
            })
            .sum()
    }

    fn send(&mut self, host: &mut Host, message: &FromPlugin, payload: &[u8]) {
        host.send(message, payload);
        self.frames += 1;
    }

    /// Queued reads, queued downloads and wanted writes, as many as the frame budget and the byte budget allow;
    /// the rest wait for the next message, and every answer is one.
    fn pump(&mut self, host: &mut Host) {
        for i in 0..self.files.len() {
            if self.frames >= REQUESTS_PER_CALL {
                return;
            }
            let queued = matches!(self.files[i].state, State::Waiting | State::WaitingDownload);
            if !queued
                || self.files[i].pending.is_some()
                || self.held() + self.files[i].size > self.budget
            {
                continue;
            }
            let request = self.request();
            self.files[i].pending = Some(request);
            if matches!(self.files[i].state, State::Waiting) {
                let file = self.files[i].file;
                self.files[i].state = State::Reading;
                self.send(host, &FromPlugin::Read { request, file }, &[]);
            } else {
                let Some(url) = self.files[i].location.clone() else {
                    self.files[i].pending = None;
                    self.files[i].state = State::Waiting;
                    continue;
                };
                let key = self.files[i].job.key.clone();
                self.files[i].state = State::Downloading;
                self.send(
                    host,
                    &FromPlugin::Http {
                        request,
                        method: Method::Get,
                        url,
                        headers: vec![authorization(&key)],
                        wait: None,
                        after: None,
                    },
                    &[],
                );
            }
        }
        for i in 0..self.files.len() {
            if self.frames >= REQUESTS_PER_CALL {
                return;
            }
            let entry = &self.files[i];
            if !entry.save_wanted
                || entry.pending.is_some()
                || !matches!(entry.state, State::Done { .. })
            {
                continue;
            }
            let request = self.request();
            let entry = &mut self.files[i];
            let State::Done {
                bytes,
                lossless,
                cloud,
            } = std::mem::replace(&mut entry.state, State::AlreadySmall)
            else {
                continue;
            };
            let name = output_name(
                &entry.name,
                tinyimg_core::sniff(&bytes).unwrap_or(Format::Png),
            );
            let beside = Some(entry.file);
            entry.save_wanted = false;
            entry.note = None;
            entry.pending = Some(request);
            host.send(
                &FromPlugin::Write {
                    request,
                    name,
                    beside,
                },
                &bytes,
            );
            self.frames += 1;
            self.files[i].state = State::Saving {
                bytes,
                lossless,
                cloud,
            };
        }
    }

    fn on_event(&mut self, event: Event, host: &mut Host) {
        // Going on to anything else closes the key field over a usable key, so the key is no longer on the panel.
        let stays_in_key_field = matches!(&event, Event::Changed { id, .. } if id == "key")
            || matches!(&event, Event::Clicked { id } if id == "change_key");
        if !stays_in_key_field && key_ok(&self.settings.api_key) {
            self.key_editing = false;
            self.key_draft.clear();
        }
        let submitted = matches!(event, Event::Submitted { .. });
        match event {
            Event::Dropped { files, .. } => {
                let mut skipped = 0usize;
                for f in files {
                    if self.files.iter().any(|e| e.file == f.file) {
                        continue;
                    }
                    if self.files.len() >= MAX_FILES {
                        skipped += 1;
                        continue;
                    }
                    let state = if f.size > MAX_FILE_BYTES {
                        State::Failed {
                            why: format!(
                                "文件太大（{}，上限 {}）",
                                size_text(f.size),
                                size_text(MAX_FILE_BYTES)
                            ),
                            retry: false,
                        }
                    } else if f.size == 0 {
                        State::Failed {
                            why: "空文件".into(),
                            retry: false,
                        }
                    } else {
                        State::Waiting
                    };
                    self.files.push(Entry {
                        file: f.file,
                        name: f.name,
                        size: f.size,
                        job: self.settings.job(),
                        state,
                        pending: None,
                        probe: None,
                        location: None,
                        save_wanted: false,
                        note: None,
                    });
                }
                if skipped > 0 {
                    host.notify(&format!("一次最多 {MAX_FILES} 个文件，有 {skipped} 个没有加入；保存或移除一些后再拖入"), Level::Warning);
                    self.frames += 1;
                }
            }
            Event::Clicked { id } => match id.as_str() {
                // Tinify decides the mode itself, so the switch is off while files would go to Tinify.
                "mode" if !self.settings.uses_cloud() => {
                    self.settings.mode = if self.settings.mode == Mode::Lossy {
                        Mode::Lossless
                    } else {
                        Mode::Lossy
                    }
                }
                "cloud" => self.settings.cloud = !self.settings.cloud,
                "change_key" => {
                    self.settings.api_key.clear();
                    self.cloud_count = None;
                    self.key_draft.clear();
                    self.key_editing = true;
                }
                "save_all" => {
                    for e in &mut self.files {
                        if matches!(e.state, State::Done { .. }) {
                            e.save_wanted = true;
                        }
                    }
                }
                "clear" => self.files.retain(|e| e.pending.is_some()),
                _ => {}
            },
            Event::Changed { id, value } | Event::Submitted { id, value } => match id.as_str() {
                "quality" => {
                    if let Ok(q) = value.trim().parse::<u8>() {
                        if (1..=100).contains(&q) {
                            self.settings.quality = q;
                        }
                    }
                }
                "key" => {
                    let key = value.trim().to_string();
                    if !key.is_empty() && !key_ok(&key) {
                        host.notify("Tinify 密钥只能是英文字母、数字和符号", Level::Warning);
                        self.frames += 1;
                    }
                    let key = if key_ok(&key) { key } else { String::new() };
                    if key != self.settings.api_key {
                        // Another key's count is not this one's.
                        self.cloud_count = None;
                    }
                    self.settings.api_key = key;
                    if submitted && key_ok(&self.settings.api_key) {
                        self.key_editing = false;
                        self.key_draft.clear();
                    } else {
                        self.key_editing = true;
                        self.key_draft = value;
                    }
                }
                _ => {}
            },
            Event::RowButton { row, button, .. } => {
                let Some(i) = self.files.iter().position(|e| e.file.0.to_string() == row) else {
                    return;
                };
                match button.as_str() {
                    "save" if matches!(self.files[i].state, State::Done { .. }) => {
                        self.files[i].save_wanted = true
                    }
                    "retry" => self.retry(i),
                    "reveal" => {
                        // The host shows the file it wrote, by the number it gave; never the original.
                        if let State::Saved { written, .. } = self.files[i].state {
                            host.reveal(written);
                            self.frames += 1;
                        }
                    }
                    "remove" if self.files[i].pending.is_none() => {
                        self.files.remove(i);
                    }
                    _ => {}
                }
            }
            Event::RowClicked { .. } => {}
        }
    }

    /// A failed file again, under the settings in force now, as its row's button says ([`Entry::retry_label`]):
    /// the download alone when Tinify's result address is known and the file would still go to Tinify with the same
    /// key (no second compression is counted); otherwise the whole way from the read, uploaded only if the settings
    /// now send files to Tinify, compressed here if they do not.
    fn retry(&mut self, i: usize) {
        if !matches!(self.files[i].state, State::Failed { retry: true, .. })
            || self.files[i].pending.is_some()
        {
            return;
        }
        let job = self.settings.job();
        let entry = &mut self.files[i];
        if entry.location.is_some() && job == entry.job {
            entry.state = State::WaitingDownload;
        } else {
            entry.job = job;
            entry.location = None;
            entry.state = State::Waiting;
        }
    }

    fn on_file(
        &mut self,
        request: RequestId,
        outcome: FileOutcome,
        payload: &[u8],
        host: &mut Host,
    ) {
        let next = self.request();
        let Some(i) = self.files.iter().position(|e| e.pending == Some(request)) else {
            return;
        };
        self.files[i].pending = None;
        if let FileOutcome::Data { size } = outcome {
            if size == payload.len() as u64 {
                // The size the drop reported is what the file was then; what was read is what counts, for the
                // limit, the budget, and the comparison with the result.
                let actual = payload.len() as u64;
                self.files[i].size = actual;
                let refusal = if actual > MAX_FILE_BYTES {
                    Some((
                        format!(
                            "文件太大（{}，上限 {}）",
                            size_text(actual),
                            size_text(MAX_FILE_BYTES)
                        ),
                        false,
                    ))
                } else if actual == 0 {
                    Some(("空文件".to_string(), false))
                } else if self.held() > self.budget {
                    Some((
                        "文件比拖入时大，内存预算不够：先保存或移除一些再重试".to_string(),
                        true,
                    ))
                } else {
                    None
                };
                if let Some((why, retry)) = refusal {
                    self.files[i].state = State::Failed { why, retry };
                    return;
                }
            }
        }
        let entry = &mut self.files[i];
        match outcome {
            FileOutcome::Data { size } if size == payload.len() as u64 => {}
            FileOutcome::Data { .. } => {
                entry.state = State::Failed {
                    why: "读到的字节数不对".into(),
                    retry: false,
                };
                return;
            }
            FileOutcome::Refused => {
                entry.state = State::Failed {
                    why: "插件没有读取文件的权限".into(),
                    retry: false,
                };
                return;
            }
            FileOutcome::Missing => {
                entry.state = State::Failed {
                    why: "文件不见了".into(),
                    retry: false,
                };
                return;
            }
            FileOutcome::TooLarge { size } => {
                entry.state = State::Failed {
                    why: format!("文件太大（{}）", size_text(size)),
                    retry: false,
                };
                return;
            }
            FileOutcome::Failed => {
                entry.state = State::Failed {
                    why: "读不了这个文件".into(),
                    retry: false,
                };
                return;
            }
        }
        // The header first: the format and the size limits are checked before an upload spends a compression.
        let probe = match tinyimg_core::probe(payload) {
            Ok(p) => p,
            Err(e) => {
                entry.state = State::Failed {
                    why: explain(&e),
                    retry: false,
                };
                return;
            }
        };
        entry.probe = Some(probe);
        if entry.job.cloud {
            let key = entry.job.key.clone();
            entry.pending = Some(next);
            entry.state = State::Uploading;
            entry.location = None;
            host.send(
                &FromPlugin::Http {
                    request: next,
                    method: Method::Post,
                    url: TINIFY_SHRINK.into(),
                    headers: vec![authorization(&key)],
                    wait: None,
                    after: None,
                },
                payload,
            );
            self.frames += 1;
            return;
        }
        entry.state = match tinyimg_core::compress(payload, &entry.job.options) {
            Ok(Outcome::Shrunk {
                bytes, lossless, ..
            }) => State::Done {
                bytes,
                lossless,
                cloud: false,
            },
            Ok(Outcome::AlreadySmall { .. }) => State::AlreadySmall,
            Err(e) => State::Failed {
                why: explain(&e),
                retry: false,
            },
        };
    }

    fn on_http(
        &mut self,
        request: RequestId,
        outcome: HttpOutcome,
        payload: &[u8],
        host: &mut Host,
    ) {
        let next = self.request();
        let Some(entry) = self.entry_by_request(request) else {
            return;
        };
        entry.pending = None;
        let (status, headers) = match outcome {
            HttpOutcome::Response { status, headers } => (status, headers),
            HttpOutcome::Refused => {
                entry.state = State::Failed {
                    why: "插件没有访问 api.tinify.com 的权限".into(),
                    retry: false,
                };
                return;
            }
            HttpOutcome::Unreachable => {
                entry.state = State::Failed {
                    why: "连不上 Tinify".into(),
                    retry: true,
                };
                return;
            }
            HttpOutcome::TooLarge => {
                entry.state = State::Failed {
                    why: "Tinify 的回应太大".into(),
                    retry: true,
                };
                return;
            }
        };
        let count =
            header(&headers, "Compression-Count").and_then(|v| v.trim().parse::<u32>().ok());
        let mut sent = false;
        let state = match &entry.state {
            State::Uploading => {
                if status == 201 {
                    match header(&headers, "Location") {
                        Some(location) if is_tinify_address(location) => {
                            entry.location = Some(location.to_string());
                            entry.pending = Some(next);
                            host.send(
                                &FromPlugin::Http {
                                    request: next,
                                    method: Method::Get,
                                    url: location.to_string(),
                                    headers: vec![authorization(&entry.job.key)],
                                    wait: None,
                                    after: None,
                                },
                                &[],
                            );
                            sent = true;
                            State::Downloading
                        }
                        _ => State::Failed {
                            why: "Tinify 没有给出下载地址".into(),
                            retry: true,
                        },
                    }
                } else {
                    State::Failed {
                        why: tinify_error(status, payload),
                        retry: status != 401 && status != 415,
                    }
                }
            }
            State::Downloading => {
                if status == 200 {
                    checked_result(payload, entry.probe, entry.size)
                } else {
                    if status == 404 {
                        // The address expired; the next try uploads again.
                        entry.location = None;
                    }
                    State::Failed {
                        why: tinify_error(status, payload),
                        retry: true,
                    }
                }
            }
            _ => return,
        };
        let key = entry.job.key.clone();
        entry.state = state;
        if let Some(n) = count {
            self.cloud_count = Some((key, n));
        }
        if sent {
            self.frames += 1;
        }
    }

    fn on_written(&mut self, request: RequestId, outcome: WriteOutcome) {
        let Some(entry) = self.entry_by_request(request) else {
            return;
        };
        entry.pending = None;
        let State::Saving {
            bytes,
            lossless,
            cloud,
        } = std::mem::replace(&mut entry.state, State::AlreadySmall)
        else {
            return;
        };
        let note = match outcome {
            WriteOutcome::Written { file, name } => {
                entry.state = State::Saved {
                    name,
                    size: bytes.len(),
                    written: file,
                };
                return;
            }
            WriteOutcome::Declined => "上次保存已取消",
            WriteOutcome::Refused => "插件没有写入文件的权限",
            WriteOutcome::TooLarge => "文件太大，无法保存",
            WriteOutcome::Failed => "写入失败",
        };
        // The result stays, so saving again costs nothing: no second upload, no second compression.
        entry.note = Some(note.into());
        entry.state = State::Done {
            bytes,
            lossless,
            cloud,
        };
    }

    fn tree(&self) -> Tree {
        let s = &self.settings;
        let mut status = if s.cloud {
            if key_ok(&s.api_key) {
                format!("图片会上传到 Tinify 的服务器，最多保留 48 小时。条款：{TINIFY_TERMS}")
            } else {
                format!("填入你自己的 Tinify API 密钥后，图片会上传到 Tinify 的服务器，最多保留 48 小时；没有密钥时在本机压缩。条款：{TINIFY_TERMS}")
            }
        } else {
            "在本机压缩，不联网。".to_string()
        };
        // Files dropped while files went to Tinify keep going there; the panel does not say "no network" over them.
        let still_cloud = self
            .files
            .iter()
            .filter(|e| {
                e.job.cloud
                    && matches!(
                        e.state,
                        State::Waiting
                            | State::Reading
                            | State::Uploading
                            | State::WaitingDownload
                            | State::Downloading
                    )
            })
            .count();
        if still_cloud > 0 && !s.uses_cloud() {
            status = format!("新拖入的图片在本机压缩、不联网；之前在云端模式拖入的 {still_cloud} 个文件仍在上传到 Tinify 或从 Tinify 下载。");
        }
        let waiting = self
            .files
            .iter()
            .filter(|e| matches!(e.state, State::Waiting | State::WaitingDownload))
            .count();
        let in_flight = self.files.iter().any(|e| e.pending.is_some());
        if waiting > 0 && !in_flight {
            status.push_str(&format!(
                " 内存已满，{waiting} 个文件排队中：先保存或移除一些，剩下的才会继续。"
            ));
        }
        // Mode and quality are Tinify's while files go there; without a usable key they are this computer's again.
        let tinify = s.uses_cloud();
        let mut options = vec![button(
            "mode",
            if tinify {
                "模式：有损（Tinify）"
            } else if s.mode == Mode::Lossy {
                "模式：有损"
            } else {
                "模式：无损"
            },
            !tinify,
        )];
        if tinify {
            options.push(text(
                "quality_note",
                "质量：由 Tinify 决定",
                TextStyle::Hint,
            ));
        } else {
            options.push(Node {
                id: "quality".into(),
                kind: Kind::TextField {
                    value: s.quality.to_string(),
                    placeholder: "JPEG 质量 1–100".into(),
                    masked: false,
                },
            });
        }
        options.push(button(
            "cloud",
            if s.cloud {
                "云端：Tinify"
            } else {
                "云端：关"
            },
            true,
        ));
        let mut children = vec![
            text("title", "TinyImg", TextStyle::Title),
            text("status", &status, TextStyle::Hint),
            Node {
                id: "drop".into(),
                kind: Kind::DropZone {
                    label: "把 PNG、JPG、WebP 图片拖到这里".into(),
                    accept: vec!["png".into(), "jpg".into(), "jpeg".into(), "webp".into()],
                    multiple: true,
                },
            },
            Node {
                id: "options".into(),
                kind: Kind::Row { children: options },
            },
        ];
        if s.cloud {
            let mut row = if self.key_editing || !key_ok(&s.api_key) {
                vec![Node { id: "key".into(), kind: Kind::TextField { value: self.key_draft.clone(), placeholder: "Tinify API 密钥（在 tinify.com 申请，免费额度每月 500 次），填完按 Enter".into(), masked: true } }]
            } else {
                vec![
                    text("key_masked", masked(&s.api_key), TextStyle::Body),
                    button("change_key", "更换密钥", true),
                ]
            };
            if let Some((key, n)) = &self.cloud_count {
                if *key == s.api_key {
                    row.push(text("count", &format!("本月已用 {n} 次"), TextStyle::Hint));
                }
            }
            children.push(Node {
                id: "cloud_row".into(),
                kind: Kind::Row { children: row },
            });
        }
        if !self.files.is_empty() {
            let rows = self.files.iter().map(|e| e.row(s)).collect();
            children.push(Node {
                id: "files".into(),
                kind: Kind::List { rows },
            });
            let any_done = self
                .files
                .iter()
                .any(|e| matches!(e.state, State::Done { .. }) && !e.save_wanted);
            children.push(Node {
                id: "actions".into(),
                kind: Kind::Row {
                    children: vec![
                        button("save_all", "全部保存", any_done),
                        button("clear", "清空", true),
                    ],
                },
            });
        }
        children.push(text("hint", &format!("保存为同一文件夹里的 <名>.min.<扩展名>，不覆盖原文件。单个文件至多 {}，一次至多 {MAX_FILES} 个。", size_text(MAX_FILE_BYTES)), TextStyle::Hint));
        Tree {
            root: Node {
                id: "root".into(),
                kind: Kind::Column { children },
            },
        }
    }
}

/// What Tinify sent back, admitted only when it is a whole picture of the original's format and size and smaller
/// than the original; anything else is a failure worth trying again, never a file written as the result.
fn checked_result(payload: &[u8], probe: Option<Probe>, original_size: u64) -> State {
    if payload.is_empty() {
        return State::Failed {
            why: "Tinify 回传了空内容".into(),
            retry: true,
        };
    }
    // A lenient decoder fills in what a cut-off file lacks; the file's own structure says whether it is whole.
    if tinyimg_core::check_complete(payload).is_err() {
        return State::Failed {
            why: "Tinify 回传的文件不完整或无法解码".into(),
            retry: true,
        };
    }
    let decoded = match tinyimg_core::decode(payload) {
        Ok(d) => d,
        Err(_) => {
            return State::Failed {
                why: "Tinify 回传的文件不完整或无法解码".into(),
                retry: true,
            }
        }
    };
    let same = probe.is_some_and(|p| {
        p.format == decoded.format
            && p.width == decoded.image.width
            && p.height == decoded.image.height
    });
    if !same {
        return State::Failed {
            why: "Tinify 回传的图片格式或尺寸与原图不符".into(),
            retry: true,
        };
    }
    if (payload.len() as u64) < original_size {
        State::Done {
            bytes: payload.to_vec(),
            lossless: false,
            cloud: true,
        }
    } else {
        State::AlreadySmall
    }
}

impl Entry {
    /// What the retry button will do under `settings`, said on the button.
    fn retry_label(&self, settings: &Settings) -> &'static str {
        let job = settings.job();
        if self.location.is_some() && job == self.job {
            "重新从 Tinify 下载"
        } else if job.cloud {
            "重新上传到云端"
        } else {
            "在本机重做"
        }
    }

    fn row(&self, settings: &Settings) -> ListRow {
        let original = size_text(self.size);
        let after = |n: usize| {
            let saved = 100.0 - n as f64 * 100.0 / (self.size.max(1)) as f64;
            format!("{original} → {}（−{saved:.0}%）", size_text(n as u64))
        };
        let note = self
            .note
            .as_ref()
            .map(|n| format!("（{n}）"))
            .unwrap_or_default();
        let (subtitle, right, save, retry) = match &self.state {
            State::Waiting => ("排队中…".to_string(), original.clone(), false, false),
            State::Reading => ("正在读取…".to_string(), original.clone(), false, false),
            State::Uploading => (
                "正在上传到 Tinify…".to_string(),
                original.clone(),
                false,
                false,
            ),
            State::WaitingDownload => (
                "排队等待从 Tinify 下载…".to_string(),
                original.clone(),
                false,
                false,
            ),
            State::Downloading => (
                "正在从 Tinify 下载…".to_string(),
                original.clone(),
                false,
                false,
            ),
            State::Done {
                bytes,
                lossless,
                cloud,
            } => {
                let how = match (cloud, lossless) {
                    (true, _) => "Tinify 已压缩",
                    (false, true) => "已无损压缩",
                    (false, false) => "已压缩",
                };
                let waiting = if self.save_wanted {
                    "，等待保存"
                } else {
                    "，未保存"
                };
                (
                    format!("{how}{waiting}{note}"),
                    after(bytes.len()),
                    !self.save_wanted,
                    false,
                )
            }
            State::AlreadySmall => (
                "已经够小，不用压缩".to_string(),
                original.clone(),
                false,
                false,
            ),
            State::Saving { bytes, .. } => {
                ("正在保存…".to_string(), after(bytes.len()), false, false)
            }
            State::Saved { name, size, .. } => {
                (format!("已保存为 {name}"), after(*size), false, false)
            }
            State::Failed { why, retry } => {
                (format!("失败：{why}"), original.clone(), false, *retry)
            }
        };
        let mut buttons = Vec::new();
        if save {
            buttons.push(RowButton {
                id: "save".into(),
                label: "保存".into(),
            });
        }
        if retry {
            buttons.push(RowButton {
                id: "retry".into(),
                label: self.retry_label(settings).into(),
            });
        }
        if matches!(self.state, State::Saved { .. }) {
            buttons.push(RowButton {
                id: "reveal".into(),
                label: "打开所在文件夹".into(),
            });
        }
        if self.pending.is_none() {
            buttons.push(RowButton {
                id: "remove".into(),
                label: "移除".into(),
            });
        }
        ListRow {
            id: self.file.0.to_string(),
            icon: None,
            title: self.name.clone(),
            subtitle,
            right,
            buttons,
        }
    }
}

/// The key as the panel shows it once entered: that there is one, none of its characters (a short key's last four
/// would be all of it).
fn masked(_key: &str) -> &'static str {
    "密钥：已填入（已隐藏）"
}

/// Whether Tinify's `Location` is an address the host lets this plug-in ask for, by the host's own rules
/// (`https`, no port, no fragment, printable ASCII, a lower-case host), on `api.tinify.com`. An address the host
/// would refuse is a failed upload here, not a request that makes the host stop the plug-in.
fn is_tinify_address(location: &str) -> bool {
    ft_plugin_guest::core::manifest::plugin_url(location)
        .is_some_and(|u| u.host == "api.tinify.com")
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

fn button(id: &str, label: &str, enabled: bool) -> Node {
    Node {
        id: id.into(),
        kind: Kind::Button {
            label: label.into(),
            enabled,
        },
    }
}

/// The person's words for a compression error.
fn explain(e: &Error) -> String {
    match e {
        Error::Unrecognised => "不是 PNG、JPG 或 WebP".into(),
        Error::Unsupported(Unsupported::Animated) => "暂不支持动图（动画 PNG、动画 WebP）".into(),
        Error::Unsupported(Unsupported::SixteenBitLossless) => "16 位 PNG 只能有损压缩".into(),
        Error::Unsupported(Unsupported::ColourMetadata) => {
            "ICC 色彩描述档不是 RGB 或灰阶（如 CMYK），重新编码会变色，不处理".into()
        }
        Error::TooLarge { width, height } => format!(
            "图片太大（{width}×{height}，上限 {} 万像素、单边 {}）",
            tinyimg_core::MAX_PIXELS / 10_000,
            tinyimg_core::MAX_SIDE
        ),
        Error::Decode(_) => "文件已损坏或不完整".into(),
        Error::Encode(_) => "编码失败".into(),
    }
}

/// What Tinify's status means, in the person's words; the body's `message` when it has one.
fn tinify_error(status: u16, body: &[u8]) -> String {
    let detail = std::str::from_utf8(body)
        .ok()
        .and_then(json_message)
        .map(|m| format!("（{m}）"))
        .unwrap_or_default();
    match status {
        400 => format!("Tinify 不接受这个文件{detail}"),
        401 => "Tinify API 密钥无效".into(),
        404 => "Tinify 的下载地址已过期".into(),
        415 => "Tinify 不支持这种图片".into(),
        429 => "Tinify 本月额度已用完，或请求太快".into(),
        500..=599 => "Tinify 暂时出错，请稍后再试".into(),
        _ => format!("Tinify 回应 {status}{detail}"),
    }
}

/// The `message` string of Tinify's error JSON, without a JSON library: the text between the quotes after
/// `"message":`, with no escapes resolved beyond `\"`.
fn json_message(text: &str) -> Option<String> {
    let rest = text.split_once("\"message\"")?.1;
    let rest = rest
        .trim_start()
        .strip_prefix(':')?
        .trim_start()
        .strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return (!out.is_empty()).then_some(out),
            '\\' => {
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            }
            c if c.is_control() => {}
            c => out.push(c),
        }
        if out.chars().count() > 120 {
            break;
        }
    }
    (!out.is_empty()).then_some(out)
}

fn header<'a>(headers: &'a [Header], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
}

/// Tinify's HTTP Basic credentials: the user name `api`, the key as the password.
pub fn authorization(key: &str) -> Header {
    Header {
        name: "Authorization".into(),
        value: format!("Basic {}", base64(format!("api:{key}").as_bytes())),
    }
}

/// Standard base64 with padding.
pub fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, &b)| acc | (u32::from(b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// `<stem>.min.<ext>` from the original's name, in the form the host accepts for a write: letters and digits of
/// any script, spaces inside, `.`, `_`, `-`, `(`, `)`; anything else becomes `_`; 128 characters at most. The
/// extension is the original's when it has one (so `.jpeg` stays `.jpeg`), else the format's.
pub fn output_name(original: &str, format: Format) -> String {
    let (stem, ext) = match original.rsplit_once('.') {
        Some((stem, ext))
            if !stem.is_empty()
                && !ext.is_empty()
                && ext.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            (stem, ext.to_string())
        }
        _ => (original, format.extension().to_string()),
    };
    let clean = |s: &str| -> String {
        s.chars()
            .map(|c| {
                if c.is_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-' | '(' | ')') {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    };
    let mut stem: String = clean(stem)
        .trim_matches(|c| c == ' ' || c == '.')
        .to_string();
    if stem.is_empty() {
        stem = "image".into();
    }
    let tail = format!(".min.{ext}");
    let room = ft_plugin_guest::core::protocol::MAX_WRITE_NAME
        .saturating_sub(tail.chars().count())
        .max(1);
    if stem.chars().count() > room {
        stem = stem
            .chars()
            .take(room)
            .collect::<String>()
            .trim_end_matches([' ', '.'])
            .to_string();
    }
    let name = format!("{stem}{tail}");
    if ft_plugin_guest::core::protocol::is_write_name(&name) {
        name
    } else {
        format!("image{tail}")
    }
}

ft_plugin_guest::plugin!(TinyImg);

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use ft_plugin_guest::core::ui::DroppedFile;
    use ft_plugin_guest::{deliver, sent};

    fn ui(out: &[(FromPlugin, Vec<u8>)]) -> &Tree {
        match &out.last().unwrap().0 {
            FromPlugin::Ui { tree } => tree,
            other => panic!("{other:?}"),
        }
    }

    fn rows(tree: &Tree) -> &[ListRow] {
        match &tree.find("files").unwrap().kind {
            Kind::List { rows } => rows,
            _ => panic!(),
        }
    }

    fn reads(out: &[(FromPlugin, Vec<u8>)]) -> Vec<RequestId> {
        out.iter()
            .filter_map(|(m, _)| {
                if let FromPlugin::Read { request, .. } = m {
                    Some(*request)
                } else {
                    None
                }
            })
            .collect()
    }

    fn writes(out: &[(FromPlugin, Vec<u8>)]) -> Vec<RequestId> {
        out.iter()
            .filter_map(|(m, _)| {
                if let FromPlugin::Write { request, .. } = m {
                    Some(*request)
                } else {
                    None
                }
            })
            .collect()
    }

    fn https(out: &[(FromPlugin, Vec<u8>)]) -> Vec<(RequestId, Method, String, Vec<Header>)> {
        out.iter()
            .filter_map(|(m, _)| {
                if let FromPlugin::Http {
                    request,
                    method,
                    url,
                    headers,
                    ..
                } = m
                {
                    Some((*request, *method, url.clone(), headers.clone()))
                } else {
                    None
                }
            })
            .collect()
    }

    /// A gradient PNG written at the fastest level, so the plug-in has something to shrink.
    fn big_png() -> Vec<u8> {
        let (w, h) = (96u32, 64u32);
        let mut rgba = Vec::new();
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&[
                    (x * 255 / w) as u8,
                    (y * 255 / h) as u8,
                    ((x + y) % 256) as u8,
                    255,
                ]);
            }
        }
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.set_compression(png::Compression::Fastest);
        e.write_header().unwrap().write_image_data(&rgba).unwrap();
        out
    }

    /// A plain RGBA PNG of `w` x `h`.
    fn png_of_size(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header()
            .unwrap()
            .write_image_data(&vec![90u8; (w * h * 4) as usize])
            .unwrap();
        out
    }

    /// CRC-32 as PNG uses it.
    fn crc(data: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for &b in data {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg());
            }
        }
        !c
    }

    fn drop_bytes(bytes: Vec<u8>) {
        std::mem::drop(bytes);
    }

    /// What a server would send back for `big_png`: the same picture, smaller.
    fn small_png() -> Vec<u8> {
        match tinyimg_core::compress(&big_png(), &Options::default()).unwrap() {
            Outcome::Shrunk { bytes, .. } => bytes,
            other => panic!("{other:?}"),
        }
    }

    fn drop(plugin: &mut TinyImg, files: Vec<(u32, &str, u64)>) -> Vec<(FromPlugin, Vec<u8>)> {
        let files = files
            .into_iter()
            .map(|(id, name, size)| DroppedFile {
                file: FileId(id),
                name: name.into(),
                size,
            })
            .collect();
        deliver(
            plugin,
            ToPlugin::Event {
                event: Event::Dropped {
                    id: "drop".into(),
                    files,
                },
            },
            &[],
        );
        sent()
    }

    fn click(plugin: &mut TinyImg, id: &str) -> Vec<(FromPlugin, Vec<u8>)> {
        deliver(
            plugin,
            ToPlugin::Event {
                event: Event::Clicked { id: id.into() },
            },
            &[],
        );
        sent()
    }

    fn row_button(plugin: &mut TinyImg, row: u32, button: &str) -> Vec<(FromPlugin, Vec<u8>)> {
        deliver(
            plugin,
            ToPlugin::Event {
                event: Event::RowButton {
                    list: "files".into(),
                    row: row.to_string(),
                    button: button.into(),
                },
            },
            &[],
        );
        sent()
    }

    /// The key typed into the open field.
    fn cloud_on_key(plugin: &mut TinyImg, key: &str) {
        deliver(
            plugin,
            ToPlugin::Event {
                event: Event::Changed {
                    id: "key".into(),
                    value: key.into(),
                },
            },
            &[],
        );
        sent();
    }

    fn cloud_on(plugin: &mut TinyImg, key: &str) {
        deliver(
            plugin,
            ToPlugin::Event {
                event: Event::Clicked { id: "cloud".into() },
            },
            &[],
        );
        deliver(
            plugin,
            ToPlugin::Event {
                event: Event::Changed {
                    id: "key".into(),
                    value: key.into(),
                },
            },
            &[],
        );
        sent();
    }

    #[test]
    fn the_panel_opens_with_a_drop_zone_and_local_mode() {
        let mut p = TinyImg::default();
        deliver(
            &mut p,
            ToPlugin::Open {
                api: 1,
                record: None,
            },
            &[],
        );
        let out = sent();
        let tree = ui(&out);
        assert_eq!(tree.check(), Ok(()));
        assert!(tree.find("drop").is_some());
        assert!(tree.find("files").is_none());
        assert!(
            tree.find("key").is_none(),
            "no key field until cloud mode is on"
        );
        let Kind::Text { text, .. } = &tree.find("status").unwrap().kind else {
            panic!()
        };
        assert!(text.contains("不联网"));
    }

    #[test]
    fn a_dropped_picture_is_read_compressed_and_saved_beside_the_original() {
        let mut p = TinyImg::default();
        let out = drop(&mut p, vec![(1, "照片 (1).png", 24_000)]);
        assert_eq!(
            out[0].0,
            FromPlugin::Read {
                request: RequestId(0),
                file: FileId(1)
            }
        );
        assert_eq!(rows(ui(&out))[0].subtitle, "正在读取…");
        let input = big_png();
        deliver(
            &mut p,
            ToPlugin::File {
                request: RequestId(0),
                outcome: FileOutcome::Data {
                    size: input.len() as u64,
                },
            },
            &input,
        );
        let out = sent();
        let row = &rows(ui(&out))[0];
        assert_eq!(row.subtitle, "已压缩，未保存", "{row:?}");
        assert!(row.right.contains("→"), "{}", row.right);
        assert_eq!(
            row.buttons
                .iter()
                .map(|b| b.id.as_str())
                .collect::<Vec<_>>(),
            ["save", "remove"]
        );
        let Kind::Button { enabled, .. } = ui(&out).find("save_all").unwrap().kind else {
            panic!()
        };
        assert!(enabled);
        let out = click(&mut p, "save_all");
        let FromPlugin::Write {
            request,
            name,
            beside,
        } = &out[0].0
        else {
            panic!("{:?}", out[0].0)
        };
        assert_eq!(name, "照片 (1).min.png");
        assert_eq!(*beside, Some(FileId(1)));
        assert!(
            out[0].1.len() < input.len(),
            "the payload is the compressed picture"
        );
        assert_eq!(tinyimg_core::sniff(&out[0].1), Some(Format::Png));
        assert_eq!(rows(ui(&out))[0].subtitle, "正在保存…");
        assert!(
            rows(ui(&out))[0].buttons.is_empty(),
            "nothing to press while the write is out"
        );
        deliver(
            &mut p,
            ToPlugin::Written {
                request: *request,
                outcome: WriteOutcome::Written {
                    file: FileId(1001),
                    name: "照片 (1).min.png".into(),
                },
            },
            &[],
        );
        let out = sent();
        assert_eq!(rows(ui(&out))[0].subtitle, "已保存为 照片 (1).min.png");
        let ids: Vec<&str> = rows(ui(&out))[0]
            .buttons
            .iter()
            .map(|b| b.id.as_str())
            .collect();
        assert_eq!(
            ids,
            ["reveal", "remove"],
            "nothing left to save; the folder can be opened"
        );
        assert_eq!(rows(ui(&out))[0].buttons[0].label, "打开所在文件夹");
        // 打开所在文件夹 names the file the host wrote, by the number `Written` gave, not the original.
        let out = row_button(&mut p, 1, "reveal");
        assert_eq!(out[0].0, FromPlugin::Reveal { file: FileId(1001) });
        assert!(out[0].0.check(0).is_ok());
    }

    #[test]
    fn read_failures_and_bad_files_are_told_on_the_row() {
        let mut p = TinyImg::default();
        drop(
            &mut p,
            vec![(1, "a.png", 10), (2, "b.png", 10), (3, "c.png", 10)],
        );
        deliver(
            &mut p,
            ToPlugin::File {
                request: RequestId(0),
                outcome: FileOutcome::Refused,
            },
            &[],
        );
        deliver(
            &mut p,
            ToPlugin::File {
                request: RequestId(1),
                outcome: FileOutcome::Data { size: 5 },
            },
            b"hello",
        );
        deliver(
            &mut p,
            ToPlugin::File {
                request: RequestId(2),
                outcome: FileOutcome::TooLarge { size: 3 << 30 },
            },
            &[],
        );
        let out = sent();
        let r = rows(ui(&out));
        assert_eq!(r[0].subtitle, "失败：插件没有读取文件的权限");
        assert_eq!(r[1].subtitle, "失败：不是 PNG、JPG 或 WebP");
        assert_eq!(
            r[2].subtitle,
            format!("失败：文件太大（{}）", size_text(3 << 30))
        );
        assert!(
            r.iter().all(|r| !r.buttons.iter().any(|b| b.id == "retry")),
            "a bad file is not retried"
        );
        let out = row_button(&mut p, 2, "remove");
        assert_eq!(rows(ui(&out)).len(), 2);
        let out = click(&mut p, "clear");
        assert!(ui(&out).find("files").is_none());
    }

    #[test]
    fn settings_toggle_and_the_typed_number_is_the_quality() {
        let mut p = TinyImg::default();
        deliver(
            &mut p,
            ToPlugin::Event {
                event: Event::Clicked { id: "mode".into() },
            },
            &[],
        );
        deliver(
            &mut p,
            ToPlugin::Event {
                event: Event::Changed {
                    id: "quality".into(),
                    value: " 65 ".into(),
                },
            },
            &[],
        );
        deliver(&mut p, ToPlugin::Input { text: "abc".into() }, &[]);
        assert_eq!(p.settings().mode, Mode::Lossless);
        assert_eq!(p.settings().quality, 65);
        deliver(&mut p, ToPlugin::Input { text: "90".into() }, &[]);
        assert_eq!(p.settings().quality, 90);
        deliver(
            &mut p,
            ToPlugin::Event {
                event: Event::Changed {
                    id: "quality".into(),
                    value: "0".into(),
                },
            },
            &[],
        );
        deliver(
            &mut p,
            ToPlugin::Event {
                event: Event::Changed {
                    id: "quality".into(),
                    value: "101".into(),
                },
            },
            &[],
        );
        assert_eq!(p.settings().quality, 90, "out of range is ignored");
        let out = sent();
        let Kind::Button { label, .. } = &ui(&out).find("mode").unwrap().kind else {
            panic!()
        };
        assert_eq!(label, "模式：无损");
        assert_eq!(ui(&out).check(), Ok(()));
    }

    #[test]
    fn cloud_mode_uploads_with_the_persons_key_then_downloads_and_checks_the_result() {
        let mut p = TinyImg::default();
        deliver(
            &mut p,
            ToPlugin::Event {
                event: Event::Clicked { id: "cloud".into() },
            },
            &[],
        );
        let out = sent();
        assert!(ui(&out).find("key").is_some());
        let Kind::Text { text, .. } = &ui(&out).find("status").unwrap().kind else {
            panic!()
        };
        assert!(
            text.contains("上传到 Tinify")
                && text.contains("48 小时")
                && text.contains(TINIFY_TERMS),
            "{text}"
        );
        deliver(
            &mut p,
            ToPlugin::Event {
                event: Event::Changed {
                    id: "key".into(),
                    value: "abc123XYZ".into(),
                },
            },
            &[],
        );
        sent();
        let input = big_png();
        drop(&mut p, vec![(7, "pic.png", input.len() as u64)]);
        deliver(
            &mut p,
            ToPlugin::File {
                request: RequestId(0),
                outcome: FileOutcome::Data {
                    size: input.len() as u64,
                },
            },
            &input,
        );
        let out = sent();
        let FromPlugin::Http {
            request,
            method,
            url,
            headers,
            ..
        } = &out[0].0
        else {
            panic!("{:?}", out[0].0)
        };
        assert_eq!((*method, url.as_str()), (Method::Post, TINIFY_SHRINK));
        assert_eq!(
            headers,
            &vec![Header {
                name: "Authorization".into(),
                value: "Basic YXBpOmFiYzEyM1hZWg==".into()
            }]
        );
        assert_eq!(out[0].1, input, "the picture is the request body");
        assert!(out[0].0.check(out[0].1.len()).is_ok());
        assert_eq!(rows(ui(&out))[0].subtitle, "正在上传到 Tinify…");
        let upload = *request;
        let answer = HttpOutcome::Response {
            status: 201,
            headers: vec![
                Header {
                    name: "location".into(),
                    value: "https://api.tinify.com/output/abc".into(),
                },
                Header {
                    name: "Compression-Count".into(),
                    value: "12".into(),
                },
            ],
        };
        deliver(
            &mut p,
            ToPlugin::Http {
                request: upload,
                outcome: answer,
            },
            br#"{"input":{"size":1000}}"#,
        );
        let out = sent();
        let FromPlugin::Http {
            request,
            method,
            url,
            headers,
            ..
        } = &out[0].0
        else {
            panic!("{:?}", out[0].0)
        };
        assert_eq!(
            (*method, url.as_str()),
            (Method::Get, "https://api.tinify.com/output/abc")
        );
        assert_eq!(
            headers[0].value, "Basic YXBpOmFiYzEyM1hZWg==",
            "the download uses the same key as the upload"
        );
        assert!(out[0].1.is_empty());
        let download = *request;
        assert_eq!(rows(ui(&out))[0].subtitle, "正在从 Tinify 下载…");
        let Kind::Text { text, .. } = &ui(&out).find("count").unwrap().kind else {
            panic!()
        };
        assert_eq!(text, "本月已用 12 次");
        // Regression: a truncated body with a JPEG signature used to be taken as the result.
        let truncated = vec![0xFFu8, 0xD8, 0xFF, 0xE0, 1, 2, 3];
        deliver(
            &mut p,
            ToPlugin::Http {
                request: download,
                outcome: HttpOutcome::Response {
                    status: 200,
                    headers: vec![],
                },
            },
            &truncated,
        );
        let out = sent();
        assert_eq!(
            rows(ui(&out))[0].subtitle,
            "失败：Tinify 回传的文件不完整或无法解码"
        );
        assert!(rows(ui(&out))[0].buttons.iter().any(|b| b.id == "retry"));
        // Retrying downloads again from the address Tinify gave; nothing is uploaded a second time.
        let out = row_button(&mut p, 7, "retry");
        let h = https(&out);
        assert_eq!(h.len(), 1);
        assert_eq!(
            (h[0].1, h[0].2.as_str()),
            (Method::Get, "https://api.tinify.com/output/abc")
        );
        // A whole picture of another size is refused too.
        let mut other = Vec::new();
        let mut e = png::Encoder::new(&mut other, 10, 10);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header()
            .unwrap()
            .write_image_data(&[7u8; 400])
            .unwrap();
        deliver(
            &mut p,
            ToPlugin::Http {
                request: h[0].0,
                outcome: HttpOutcome::Response {
                    status: 200,
                    headers: vec![],
                },
            },
            &other,
        );
        let out = sent();
        assert_eq!(
            rows(ui(&out))[0].subtitle,
            "失败：Tinify 回传的图片格式或尺寸与原图不符"
        );
        // The real thing: the same picture, smaller.
        let out = row_button(&mut p, 7, "retry");
        let small = small_png();
        deliver(
            &mut p,
            ToPlugin::Http {
                request: https(&out)[0].0,
                outcome: HttpOutcome::Response {
                    status: 200,
                    headers: vec![],
                },
            },
            &small,
        );
        let out = sent();
        assert_eq!(rows(ui(&out))[0].subtitle, "Tinify 已压缩，未保存");
        let out = row_button(&mut p, 7, "save");
        let FromPlugin::Write { name, .. } = &out[0].0 else {
            panic!()
        };
        assert_eq!(name, "pic.min.png");
        assert_eq!(out[0].1, small);
        // A result as large as the original is not a result.
        let r = reads(&drop(&mut p, vec![(8, "same.png", small.len() as u64)]));
        deliver(
            &mut p,
            ToPlugin::File {
                request: r[0],
                outcome: FileOutcome::Data {
                    size: small.len() as u64,
                },
            },
            &small,
        );
        let up = https(&sent())[0].0;
        deliver(
            &mut p,
            ToPlugin::Http {
                request: up,
                outcome: HttpOutcome::Response {
                    status: 201,
                    headers: vec![Header {
                        name: "Location".into(),
                        value: "https://api.tinify.com/output/x".into(),
                    }],
                },
            },
            &[],
        );
        let down = https(&sent())[0].0;
        deliver(
            &mut p,
            ToPlugin::Http {
                request: down,
                outcome: HttpOutcome::Response {
                    status: 200,
                    headers: vec![],
                },
            },
            &small,
        );
        let out = sent();
        assert_eq!(rows(ui(&out))[1].subtitle, "已经够小，不用压缩");
    }

    #[test]
    fn tinify_s_refusals_are_explained_and_retried_where_it_helps() {
        let mut p = TinyImg::default();
        cloud_on(&mut p, "k");
        drop(
            &mut p,
            vec![
                (1, "a.png", 10),
                (2, "b.png", 10),
                (3, "c.png", 10),
                (4, "d.png", 10),
            ],
        );
        let input = big_png();
        for r in 0..4 {
            deliver(
                &mut p,
                ToPlugin::File {
                    request: RequestId(r),
                    outcome: FileOutcome::Data {
                        size: input.len() as u64,
                    },
                },
                &input,
            );
        }
        let out = sent();
        let uploads: Vec<RequestId> = https(&out).iter().map(|h| h.0).collect();
        assert_eq!(uploads.len(), 4);
        deliver(
            &mut p,
            ToPlugin::Http {
                request: uploads[0],
                outcome: HttpOutcome::Response {
                    status: 401,
                    headers: vec![],
                },
            },
            br#"{"error":"Unauthorized","message":"Credentials are invalid."}"#,
        );
        deliver(
            &mut p,
            ToPlugin::Http {
                request: uploads[1],
                outcome: HttpOutcome::Response {
                    status: 429,
                    headers: vec![],
                },
            },
            &[],
        );
        deliver(
            &mut p,
            ToPlugin::Http {
                request: uploads[2],
                outcome: HttpOutcome::Unreachable,
            },
            &[],
        );
        deliver(
            &mut p,
            ToPlugin::Http {
                request: uploads[3],
                outcome: HttpOutcome::Response {
                    status: 201,
                    headers: vec![Header {
                        name: "Location".into(),
                        value: "https://api.tinify.com/output/d".into(),
                    }],
                },
            },
            &[],
        );
        let down = https(&sent())[0].0;
        deliver(
            &mut p,
            ToPlugin::Http {
                request: down,
                outcome: HttpOutcome::Response {
                    status: 404,
                    headers: vec![],
                },
            },
            &[],
        );
        let out = sent();
        let r = rows(ui(&out));
        assert_eq!(r[0].subtitle, "失败：Tinify API 密钥无效");
        assert!(
            !r[0].buttons.iter().any(|b| b.id == "retry"),
            "a bad key is not retried on its own"
        );
        assert_eq!(r[1].subtitle, "失败：Tinify 本月额度已用完，或请求太快");
        assert_eq!(r[2].subtitle, "失败：连不上 Tinify");
        assert_eq!(r[3].subtitle, "失败：Tinify 的下载地址已过期");
        assert!(r[1..]
            .iter()
            .all(|r| r.buttons.iter().any(|b| b.id == "retry")));
        // An expired address means the whole way again: a read, then an upload.
        let out = row_button(&mut p, 4, "retry");
        let r = reads(&out);
        assert_eq!(r.len(), 1);
        deliver(
            &mut p,
            ToPlugin::File {
                request: r[0],
                outcome: FileOutcome::Data {
                    size: input.len() as u64,
                },
            },
            &input,
        );
        assert_eq!(https(&sent())[0].1, Method::Post);
        assert_eq!(
            tinify_error(
                400,
                br#"{"error":"BadRequest","message":"Image is too \"big\"."}"#
            ),
            "Tinify 不接受这个文件（Image is too \"big\".）"
        );
        assert_eq!(tinify_error(503, b"oops"), "Tinify 暂时出错，请稍后再试");
    }

    /// Regression: the mode in force when the bytes arrived was used, so a switch flipped in between uploaded a
    /// picture dropped for local compression.
    #[test]
    fn what_a_file_gets_is_fixed_when_it_is_dropped() {
        let mut p = TinyImg::default();
        drop(&mut p, vec![(1, "local.png", 10)]);
        cloud_on(&mut p, "key-one");
        drop(&mut p, vec![(2, "cloud.png", 10)]);
        deliver(
            &mut p,
            ToPlugin::Event {
                event: Event::Changed {
                    id: "key".into(),
                    value: "key-two".into(),
                },
            },
            &[],
        );
        deliver(
            &mut p,
            ToPlugin::Event {
                event: Event::Clicked { id: "cloud".into() },
            },
            &[],
        );
        sent();
        assert!(!p.settings().cloud);
        let input = big_png();
        deliver(
            &mut p,
            ToPlugin::File {
                request: RequestId(0),
                outcome: FileOutcome::Data {
                    size: input.len() as u64,
                },
            },
            &input,
        );
        let out = sent();
        assert!(
            https(&out).is_empty(),
            "dropped for local compression, compressed locally"
        );
        assert_eq!(rows(ui(&out))[0].subtitle, "已压缩，未保存");
        deliver(
            &mut p,
            ToPlugin::File {
                request: RequestId(1),
                outcome: FileOutcome::Data {
                    size: input.len() as u64,
                },
            },
            &input,
        );
        let out = sent();
        let h = https(&out);
        assert_eq!(
            h.len(),
            1,
            "dropped for the cloud, uploaded although the switch is off now"
        );
        assert_eq!(
            h[0].3[0],
            authorization("key-one"),
            "with the key of that moment"
        );
        assert_eq!(rows(ui(&out))[1].subtitle, "正在上传到 Tinify…");
    }

    /// Regression: with 无损 shown, a file could still go to Tinify, which compresses lossily.
    #[test]
    fn cloud_mode_disables_the_options_tinify_does_not_take() {
        let mut p = TinyImg::default();
        click(&mut p, "mode");
        assert_eq!(p.settings().mode, Mode::Lossless);
        // Cloud on but no key yet: files are compressed here, so the options are this computer's and stay on.
        let out = click(&mut p, "cloud");
        let Kind::Button { enabled, label } = &ui(&out).find("mode").unwrap().kind else {
            panic!()
        };
        assert!(enabled);
        assert_eq!(label, "模式：无损");
        cloud_on_key(&mut p, "k1");
        let out = click(&mut p, "nothing");
        let Kind::Button { enabled, label } = &ui(&out).find("mode").unwrap().kind else {
            panic!()
        };
        assert!(!enabled);
        assert_eq!(label, "模式：有损（Tinify）");
        assert!(
            ui(&out).find("quality").is_none(),
            "no quality field: Tinify decides"
        );
        click(&mut p, "mode");
        assert_eq!(p.settings().mode, Mode::Lossless, "the click does nothing");
        // A file dropped now goes to Tinify with Tinify's defaults, not as lossless.
        drop(&mut p, vec![(1, "a.png", 10)]);
        assert!(p.files[0].job.cloud);
        assert_eq!(p.files[0].job.options, Options::default());
        let out = click(&mut p, "cloud");
        let Kind::Button { enabled, .. } = &ui(&out).find("mode").unwrap().kind else {
            panic!()
        };
        assert!(enabled);
        assert!(ui(&out).find("quality").is_some());
        assert_eq!(ui(&out).check(), Ok(()));
    }

    #[test]
    fn the_key_is_masked_once_entered_and_can_be_replaced() {
        let mut p = TinyImg::default();
        let out = click(&mut p, "cloud");
        assert!(ui(&out).find("key").is_some());
        let Kind::TextField { masked, .. } = &ui(&out).find("quality").unwrap().kind else {
            panic!()
        };
        assert!(!*masked, "the quality is not a secret");
        deliver(
            &mut p,
            ToPlugin::Event {
                event: Event::Changed {
                    id: "key".into(),
                    value: "secret-key-1234".into(),
                },
            },
            &[],
        );
        let out = sent();
        let Kind::TextField { value, masked, .. } = &ui(&out).find("key").unwrap().kind else {
            panic!()
        };
        assert_eq!(
            value, "secret-key-1234",
            "the field echoes what is being typed"
        );
        assert!(*masked, "the host draws the key field as a password field");
        deliver(
            &mut p,
            ToPlugin::Event {
                event: Event::Submitted {
                    id: "key".into(),
                    value: "secret-key-1234".into(),
                },
            },
            &[],
        );
        let out = sent();
        assert!(ui(&out).find("key").is_none(), "the field is closed");
        let Kind::Text { text, .. } = &ui(&out).find("key_masked").unwrap().kind else {
            panic!()
        };
        assert_eq!(text, "密钥：已填入（已隐藏）");
        assert!(
            !format!("{:?}", ui(&out)).contains("secret-key"),
            "the key is nowhere in the tree"
        );
        assert!(p.settings().uses_cloud());
        // Without Enter, going on to anything else closes the field too.
        let out = click(&mut p, "change_key");
        assert!(!p.settings().uses_cloud(), "更换密钥 forgets the old key");
        let Kind::TextField { value, .. } = &ui(&out).find("key").unwrap().kind else {
            panic!()
        };
        assert!(value.is_empty());
        deliver(
            &mut p,
            ToPlugin::Event {
                event: Event::Changed {
                    id: "key".into(),
                    value: "other-5678".into(),
                },
            },
            &[],
        );
        let out = drop(&mut p, vec![(1, "a.png", 10)]);
        assert!(ui(&out).find("key").is_none());
        assert!(!format!("{:?}", ui(&out)).contains("other-5678"));
        assert_eq!(p.files[0].job.key, "other-5678");
    }

    /// Regression: a key of four characters or fewer was shown whole once entered, as its "last four".
    #[test]
    fn a_short_key_is_hidden_too() {
        for key in ["Zq", "Zq7x", "Zq7xW"] {
            let mut p = TinyImg::default();
            click(&mut p, "cloud");
            deliver(
                &mut p,
                ToPlugin::Event {
                    event: Event::Submitted {
                        id: "key".into(),
                        value: key.into(),
                    },
                },
                &[],
            );
            let out = sent();
            let Kind::Text { text, .. } = &ui(&out).find("key_masked").unwrap().kind else {
                panic!()
            };
            assert!(!text.contains(key), "{text}");
            assert!(
                !format!("{:?}", ui(&out)).contains(key),
                "{key} is nowhere in the tree"
            );
        }
    }

    /// Regression: `https://api.tinify.com/result#foo` passed the prefix check and went out as a GET the host
    /// refuses, which stops the plug-in. Only an address by the host's rules on api.tinify.com is followed.
    #[test]
    fn a_location_the_host_would_refuse_is_a_failed_upload() {
        let input = big_png();
        for bad in [
            "https://api.tinify.com/result#foo",
            "http://api.tinify.com/output/a",
            "https://api.tinify.com:443/output/a",
            "https://API.tinify.com/output/a",
            "https://api.tinify.com.example.com/output/a",
            "https://user@api.tinify.com/output/a",
            "https://api.tinify.com/out put",
            "/output/a",
        ] {
            let mut p = TinyImg::default();
            cloud_on(&mut p, "k");
            let out = drop(&mut p, vec![(1, "a.png", input.len() as u64)]);
            let out = data(&mut p, reads(&out)[0], &input);
            let out = answer(&mut p, https(&out)[0].0, 201, location(bad), &[]);
            assert!(https(&out).is_empty(), "{bad}: nothing sent");
            assert_eq!(
                rows(ui(&out))[0].subtitle,
                "失败：Tinify 没有给出下载地址",
                "{bad}"
            );
        }
        for good in [
            "https://api.tinify.com/output/a",
            "https://api.tinify.com/output/a?x=1",
        ] {
            let mut p = TinyImg::default();
            cloud_on(&mut p, "k");
            let out = drop(&mut p, vec![(1, "a.png", input.len() as u64)]);
            let out = data(&mut p, reads(&out)[0], &input);
            let out = answer(&mut p, https(&out)[0].0, 201, location(good), &[]);
            assert_eq!(
                https(&out)
                    .iter()
                    .map(|h| (h.1, h.2.as_str()))
                    .collect::<Vec<_>>(),
                [(Method::Get, good)]
            );
        }
    }

    /// A two-frame 64×32 APNG: the plain PNG with `acTL` after `IHDR` and an `fcTL` before each frame's data.
    fn apng() -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, 64, 32);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.set_animated(2, 0).unwrap();
        let mut w = e.write_header().unwrap();
        w.write_image_data(&[255u8; 64 * 32 * 4]).unwrap();
        w.write_image_data(&[0u8; 64 * 32 * 4]).unwrap();
        w.finish().unwrap();
        out
    }

    /// Regression: a two-frame APNG was uploaded and the still PNG of the same size that came back was kept. An
    /// animation is refused once read, before it is compressed here or uploaded, in either mode.
    #[test]
    fn an_animation_is_refused_once_read_in_either_mode() {
        let apng = apng();
        assert!(apng.windows(4).any(|w| w == b"acTL"));
        for cloud in [false, true] {
            let mut p = TinyImg::default();
            if cloud {
                cloud_on(&mut p, "k");
            }
            let out = drop(&mut p, vec![(1, "moving.png", apng.len() as u64)]);
            let out = data(&mut p, reads(&out)[0], &apng);
            assert!(https(&out).is_empty(), "cloud {cloud}: not uploaded");
            assert_eq!(
                rows(ui(&out))[0].subtitle,
                "失败：暂不支持动图（动画 PNG、动画 WebP）",
                "cloud {cloud}"
            );
            assert!(
                rows(ui(&out))[0].buttons.iter().all(|b| b.id != "retry"),
                "nothing to try again"
            );
        }
    }

    /// Regression: a download queued for budget, with nothing in flight, was not counted in the panel's
    /// "排队中".
    #[test]
    fn a_queued_download_counts_as_waiting() {
        let input = big_png();
        let size = input.len() as u64;
        let mut p = TinyImg {
            budget: size * 3 / 2,
            ..TinyImg::default()
        };
        cloud_on(&mut p, "k");
        let out = drop(&mut p, vec![(1, "a.png", size)]);
        let out = data(&mut p, reads(&out)[0], &input);
        let out = answer(
            &mut p,
            https(&out)[0].0,
            201,
            location("https://api.tinify.com/output/a"),
            &[],
        );
        let out = answer(&mut p, https(&out)[0].0, 503, vec![], &[]);
        assert_eq!(retry_label(&out, 0), "重新从 Tinify 下载");
        // Something else holds the budget now, done and unsaved; the retried download has to wait for it.
        let job = p.files[0].job.clone();
        p.files.push(Entry {
            file: FileId(2),
            name: "b.png".into(),
            size,
            job,
            state: State::Done {
                bytes: vec![0; size as usize],
                lossless: false,
                cloud: false,
            },
            pending: None,
            probe: None,
            location: None,
            save_wanted: false,
            note: None,
        });
        let out = row_button(&mut p, 1, "retry");
        assert!(https(&out).is_empty());
        assert_eq!(rows(ui(&out))[0].subtitle, "排队等待从 Tinify 下载…");
        let Kind::Text { text, .. } = &ui(&out).find("status").unwrap().kind else {
            panic!()
        };
        assert!(text.contains("1 个文件排队中"), "{text}");
    }

    /// Regression: 64 drops sent 64 reads plus the tree in one call, past the host's frame limit.
    #[test]
    fn requests_go_out_in_batches_under_the_hosts_frame_limit() {
        let mut p = TinyImg::default();
        let out = drop(&mut p, (1..=70).map(|i| (i, "a.png", 10)).collect());
        assert_eq!(reads(&out).len(), REQUESTS_PER_CALL);
        assert!(out.len() <= 64, "{} frames", out.len());
        assert_eq!(
            rows(ui(&out))
                .iter()
                .filter(|r| r.subtitle == "排队中…")
                .count(),
            10
        );
        let input = big_png();
        let mut ids = reads(&out);
        deliver(
            &mut p,
            ToPlugin::File {
                request: ids[0],
                outcome: FileOutcome::Data {
                    size: input.len() as u64,
                },
            },
            &input,
        );
        let out = sent();
        assert_eq!(reads(&out).len(), 10, "the rest go out on the next message");
        ids.extend(reads(&out));
        for id in &ids[1..] {
            deliver(
                &mut p,
                ToPlugin::File {
                    request: *id,
                    outcome: FileOutcome::Data {
                        size: input.len() as u64,
                    },
                },
                &input,
            );
        }
        sent();
        let out = click(&mut p, "save_all");
        assert_eq!(writes(&out).len(), REQUESTS_PER_CALL);
        assert!(out.len() <= 64, "{} frames", out.len());
        assert_eq!(
            rows(ui(&out))
                .iter()
                .filter(|r| r.subtitle == "已压缩，等待保存")
                .count(),
            10
        );
        let w = writes(&out);
        deliver(
            &mut p,
            ToPlugin::Written {
                request: w[0],
                outcome: WriteOutcome::Written {
                    file: FileId(1001),
                    name: "a.min.png".into(),
                },
            },
            &[],
        );
        let out = sent();
        assert_eq!(writes(&out).len(), 10);
        assert!(out.iter().all(|(m, p)| m.check(p.len()).is_ok()));
    }

    /// Regression: 1,001 rows was more than the host draws.
    #[test]
    fn the_list_stops_at_its_limit_and_says_so() {
        let mut p = TinyImg::default();
        let out = drop(
            &mut p,
            (1..=MAX_FILES as u32 + 3)
                .map(|i| (i, "a.png", 10))
                .collect(),
        );
        assert_eq!(rows(ui(&out)).len(), MAX_FILES);
        assert!(out.iter().any(|(m, _)| matches!(m, FromPlugin::Notify { text, level: Level::Warning } if text.contains("3 个没有加入"))));
        assert_eq!(ui(&out).check(), Ok(()));
        assert!(out.len() <= 64);
    }

    /// Regression: no budget on the bytes held or in flight.
    #[test]
    fn files_over_the_size_limit_are_refused_and_the_rest_keep_to_the_budget() {
        let mut p = TinyImg::default();
        let out = drop(
            &mut p,
            vec![
                (1, "huge.png", MAX_FILE_BYTES + 1),
                (2, "a.png", 40 << 20),
                (3, "b.png", 40 << 20),
                (4, "c.png", 40 << 20),
                (5, "empty.png", 0),
            ],
        );
        let r = rows(ui(&out));
        assert_eq!(
            r[0].subtitle,
            format!(
                "失败：文件太大（{}，上限 {}）",
                size_text(MAX_FILE_BYTES + 1),
                size_text(MAX_FILE_BYTES)
            )
        );
        assert_eq!(r[4].subtitle, "失败：空文件");
        assert_eq!(
            reads(&out).len(),
            2,
            "two of 40 MB fit the budget, the third waits"
        );
        assert_eq!(r[3].subtitle, "排队中…");
        let reads_out = reads(&out);
        deliver(
            &mut p,
            ToPlugin::File {
                request: reads_out[0],
                outcome: FileOutcome::Failed,
            },
            &[],
        );
        let out = sent();
        assert_eq!(reads(&out).len(), 1, "room again, the third is read");
        assert_eq!(rows(ui(&out))[3].subtitle, "正在读取…");
    }

    #[test]
    fn results_held_count_against_the_budget_and_the_panel_says_when_it_is_full() {
        let mut p = TinyImg {
            budget: 10 << 10,
            ..TinyImg::default()
        };
        let input = big_png();
        let out = drop(&mut p, vec![(1, "a.png", 8 << 10), (2, "b.png", 8 << 10)]);
        let r = reads(&out);
        assert_eq!(
            r.len(),
            1,
            "8 + 8 KB is over a 10 KB budget: the second waits"
        );
        deliver(
            &mut p,
            ToPlugin::File {
                request: r[0],
                outcome: FileOutcome::Data {
                    size: input.len() as u64,
                },
            },
            &input,
        );
        let out = sent();
        let State::Done { bytes, .. } = &p.files[0].state else {
            panic!()
        };
        assert!(
            bytes.len() as u64 + (8 << 10) > 10 << 10,
            "the result held keeps the second out"
        );
        assert!(reads(&out).is_empty());
        let Kind::Text { text, .. } = &ui(&out).find("status").unwrap().kind else {
            panic!()
        };
        assert!(text.contains("内存已满，1 个文件排队中"), "{text}");
        // Saving the first frees its bytes once the write is answered; then the second is read.
        let out = row_button(&mut p, 1, "save");
        deliver(
            &mut p,
            ToPlugin::Written {
                request: writes(&out)[0],
                outcome: WriteOutcome::Written {
                    file: FileId(1001),
                    name: "a.min.png".into(),
                },
            },
            &[],
        );
        let out = sent();
        assert_eq!(reads(&out).len(), 1);
        let Kind::Text { text, .. } = &ui(&out).find("status").unwrap().kind else {
            panic!()
        };
        assert!(!text.contains("内存已满"), "{text}");
    }

    /// Regression: a declined or failed write lost the result, and in cloud mode cost another upload.
    #[test]
    fn a_declined_write_keeps_the_result_for_another_try() {
        let mut p = TinyImg::default();
        drop(&mut p, vec![(1, "a.png", 10)]);
        let input = big_png();
        deliver(
            &mut p,
            ToPlugin::File {
                request: RequestId(0),
                outcome: FileOutcome::Data {
                    size: input.len() as u64,
                },
            },
            &input,
        );
        sent();
        let out = row_button(&mut p, 1, "save");
        let w = writes(&out);
        let first = out[0].1.clone();
        deliver(
            &mut p,
            ToPlugin::Written {
                request: w[0],
                outcome: WriteOutcome::Declined,
            },
            &[],
        );
        let out = sent();
        let row = &rows(ui(&out))[0];
        assert_eq!(row.subtitle, "已压缩，未保存（上次保存已取消）");
        assert!(row.buttons.iter().any(|b| b.id == "save"));
        let out = row_button(&mut p, 1, "save");
        assert_eq!(
            out[0].1, first,
            "the same bytes, nothing recomputed or re-fetched"
        );
        assert!(https(&out).is_empty() && reads(&out).is_empty());
        deliver(
            &mut p,
            ToPlugin::Written {
                request: writes(&out)[0],
                outcome: WriteOutcome::Failed,
            },
            &[],
        );
        let out = sent();
        assert_eq!(rows(ui(&out))[0].subtitle, "已压缩，未保存（写入失败）");
    }

    fn data(plugin: &mut TinyImg, request: RequestId, bytes: &[u8]) -> Vec<(FromPlugin, Vec<u8>)> {
        deliver(
            plugin,
            ToPlugin::File {
                request,
                outcome: FileOutcome::Data {
                    size: bytes.len() as u64,
                },
            },
            bytes,
        );
        sent()
    }

    fn answer(
        plugin: &mut TinyImg,
        request: RequestId,
        status: u16,
        headers: Vec<Header>,
        body: &[u8],
    ) -> Vec<(FromPlugin, Vec<u8>)> {
        deliver(
            plugin,
            ToPlugin::Http {
                request,
                outcome: HttpOutcome::Response { status, headers },
            },
            body,
        );
        sent()
    }

    fn location(url: &str) -> Vec<Header> {
        vec![Header {
            name: "Location".into(),
            value: url.into(),
        }]
    }

    fn retry_label(out: &[(FromPlugin, Vec<u8>)], row: usize) -> String {
        rows(ui(out))[row]
            .buttons
            .iter()
            .find(|b| b.id == "retry")
            .map(|b| b.label.clone())
            .unwrap_or_default()
    }

    /// Regression: an upload reserved nothing for its answer, so the next file was read during the upload and the
    /// download then came on top of it; a retried download did not look at the budget at all.
    #[test]
    fn an_upload_reserves_its_download_and_a_retried_download_waits_for_budget() {
        let input = big_png();
        let size = input.len() as u64;
        // Room for one file and a half: the second may not start while the first's answer is on its way.
        let mut p = TinyImg {
            budget: size * 3 / 2,
            ..TinyImg::default()
        };
        cloud_on(&mut p, "k");
        let out = drop(&mut p, vec![(1, "a.png", size), (2, "b.png", size)]);
        let r = reads(&out);
        assert_eq!(r.len(), 1);
        let out = data(&mut p, r[0], &input);
        assert_eq!(https(&out).len(), 1, "the upload");
        assert!(
            reads(&out).is_empty(),
            "the upload's answer is budgeted: the second file waits"
        );
        let out = answer(
            &mut p,
            https(&out)[0].0,
            201,
            location("https://api.tinify.com/output/a"),
            &[],
        );
        assert!(
            reads(&out).is_empty(),
            "nor does it start beside the download"
        );
        let get = https(&out)[0].0;
        // The download fails; its budget is free again and the second file is read.
        let out = answer(&mut p, get, 503, vec![], &[]);
        let r2 = reads(&out);
        assert_eq!(r2.len(), 1);
        assert_eq!(retry_label(&out, 0), "重新从 Tinify 下载");
        // Retrying the download while the second file holds the budget queues it instead of sending it.
        let out = row_button(&mut p, 1, "retry");
        assert!(https(&out).is_empty());
        assert_eq!(rows(ui(&out))[0].subtitle, "排队等待从 Tinify 下载…");
        // The second file's read ends in an upload, which keeps its reservation: still no room.
        let out = data(&mut p, r2[0], &input);
        let up2 = https(&out);
        assert_eq!(up2.len(), 1);
        assert_eq!(up2[0].1, Method::Post);
        let out = answer(&mut p, up2[0].0, 401, vec![], &[]);
        // The second failed for good; now the queued download goes out, from the address Tinify gave, no upload.
        let h = https(&out);
        assert_eq!(h.len(), 1);
        assert_eq!(
            (h[0].1, h[0].2.as_str()),
            (Method::Get, "https://api.tinify.com/output/a")
        );
        assert!(p.held() <= p.budget);
    }

    /// Regression: the size the drop reported was trusted, for the limit, the budget and the comparison: a file
    /// reported as 10,000 bytes and read as 137 had a 6,244-byte answer saved as "38% smaller".
    #[test]
    fn the_bytes_read_are_what_counts_not_the_size_reported_at_the_drop() {
        let input = big_png();
        let small = small_png();
        let mut p = TinyImg::default();
        cloud_on(&mut p, "k");
        // Reported larger than the answer, read smaller than it.
        let out = drop(&mut p, vec![(1, "a.png", small.len() as u64 * 4)]);
        let tiny = png_of_size(4, 4);
        assert!(tiny.len() < small.len());
        let out = data(&mut p, reads(&out)[0], &tiny);
        let out = answer(
            &mut p,
            https(&out)[0].0,
            201,
            location("https://api.tinify.com/output/a"),
            &[],
        );
        // Tinify answers with a picture of the same size and format, larger than what was read.
        let mut bigger = png_of_size(4, 4);
        // Pad it with an ancillary chunk so it is larger than the original that was read.
        let pad = {
            let mut c = 100u32.to_be_bytes().to_vec();
            c.extend_from_slice(b"teXt");
            c.extend(std::iter::repeat_n(b'x', 100));
            let crc = crc(&c[4..]);
            c.extend_from_slice(&crc.to_be_bytes());
            c
        };
        bigger.splice(33..33, pad);
        assert!(bigger.len() > tiny.len() && (bigger.len() as u64) < small.len() as u64 * 4);
        let out = answer(&mut p, https(&out)[0].0, 200, vec![], &bigger);
        let row = &rows(ui(&out))[0];
        assert_eq!(
            row.subtitle, "已经够小，不用压缩",
            "compared with the bytes read, not the size reported"
        );
        assert_eq!(row.right, size_text(tiny.len() as u64));
        assert!(writes(&click(&mut p, "save_all")).is_empty());
        // Reported small, read over the limit: refused once read.
        let mut p = TinyImg::default();
        let out = drop(&mut p, vec![(1, "a.png", 10)]);
        let huge = vec![0u8; MAX_FILE_BYTES as usize + 1];
        let out = data(&mut p, reads(&out)[0], &huge);
        assert_eq!(
            rows(ui(&out))[0].subtitle,
            format!(
                "失败：文件太大（{}，上限 {}）",
                size_text(MAX_FILE_BYTES + 1),
                size_text(MAX_FILE_BYTES)
            )
        );
        drop_bytes(huge);
        // Reported small, read larger than the budget leaves: refused, and may be tried again later.
        let mut p = TinyImg {
            budget: input.len() as u64 / 2,
            ..TinyImg::default()
        };
        let out = drop(&mut p, vec![(1, "a.png", 10)]);
        let out = data(&mut p, reads(&out)[0], &input);
        assert_eq!(
            rows(ui(&out))[0].subtitle,
            "失败：文件比拖入时大，内存预算不够：先保存或移除一些再重试"
        );
        assert!(p.held() <= p.budget);
    }

    /// Regression: the lenient JPEG decoder took the first 310,000 of photo.jpg's 647,603 bytes as a picture, and
    /// the cut-off file was written as the result.
    #[test]
    fn a_cut_off_answer_from_tinify_is_a_failure_not_a_result() {
        let photo = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/photo.jpg"),
        )
        .unwrap();
        let mut p = TinyImg::default();
        cloud_on(&mut p, "k");
        let out = drop(&mut p, vec![(1, "photo.jpg", photo.len() as u64 + 1000)]);
        // Read with a comment segment added, so the whole photo would be a smaller answer.
        let mut input = photo.clone();
        let mut com = vec![0xFF, 0xFE, 0x03, 0xEA];
        com.extend(std::iter::repeat_n(b'x', 1000));
        input.splice(2..2, com);
        let out = data(&mut p, reads(&out)[0], &input);
        let out = answer(
            &mut p,
            https(&out)[0].0,
            201,
            location("https://api.tinify.com/output/p"),
            &[],
        );
        let out = answer(&mut p, https(&out)[0].0, 200, vec![], &photo[..310_000]);
        assert_eq!(
            rows(ui(&out))[0].subtitle,
            "失败：Tinify 回传的文件不完整或无法解码"
        );
        assert!(
            writes(&click(&mut p, "save_all")).is_empty(),
            "nothing to save"
        );
        // Regression: the same bytes with `FF D9` put after them passed, and 310,002 bytes with 400 grey rows were
        // written.
        let out = row_button(&mut p, 1, "retry");
        let mut closed = photo[..310_000].to_vec();
        closed.extend_from_slice(&[0xFF, 0xD9]);
        let out = answer(&mut p, https(&out)[0].0, 200, vec![], &closed);
        assert_eq!(
            rows(ui(&out))[0].subtitle,
            "失败：Tinify 回传的文件不完整或无法解码"
        );
        assert!(
            writes(&click(&mut p, "save_all")).is_empty(),
            "nothing to save"
        );
        let out = row_button(&mut p, 1, "retry");
        let out = answer(&mut p, https(&out)[0].0, 200, vec![], &photo);
        assert_eq!(
            rows(ui(&out))[0].subtitle,
            "Tinify 已压缩，未保存",
            "the whole file is taken"
        );
    }

    /// Regression: after a failed upload with cloud mode then switched off, the panel said "no network" and the
    /// plain 重试 read and uploaded the file again.
    #[test]
    fn a_retry_follows_the_settings_of_now_and_says_what_it_will_do() {
        let input = big_png();
        let mut p = TinyImg::default();
        cloud_on(&mut p, "k");
        let out = drop(&mut p, vec![(1, "a.png", input.len() as u64)]);
        let out = data(&mut p, reads(&out)[0], &input);
        let out = answer(&mut p, https(&out)[0].0, 503, vec![], &[]);
        assert_eq!(retry_label(&out, 0), "重新上传到云端");
        let out = click(&mut p, "cloud");
        let Kind::Text { text, .. } = &ui(&out).find("status").unwrap().kind else {
            panic!()
        };
        assert!(text.contains("不联网"), "{text}");
        assert_eq!(retry_label(&out, 0), "在本机重做");
        let out = row_button(&mut p, 1, "retry");
        let out = data(&mut p, reads(&out)[0], &input);
        assert!(
            https(&out).is_empty(),
            "nothing goes to Tinify while the panel says no network"
        );
        assert_eq!(rows(ui(&out))[0].subtitle, "已压缩，未保存");
        // A file dropped for the cloud and still on its way when cloud mode is switched off is said to be.
        cloud_on_key(&mut p, "k");
        let mut p2 = TinyImg::default();
        cloud_on(&mut p2, "k");
        drop(&mut p2, vec![(1, "b.png", input.len() as u64)]);
        let out = click(&mut p2, "cloud");
        let Kind::Text { text, .. } = &ui(&out).find("status").unwrap().kind else {
            panic!()
        };
        assert!(text.contains("仍在上传到 Tinify"), "{text}");
    }

    #[test]
    fn a_new_key_does_not_show_the_old_key_s_count() {
        let input = big_png();
        let mut p = TinyImg::default();
        cloud_on(&mut p, "key-one");
        let out = drop(
            &mut p,
            vec![
                (1, "a.png", input.len() as u64),
                (2, "b.png", input.len() as u64),
            ],
        );
        let r = reads(&out);
        let out = data(&mut p, r[0], &input);
        let count = |n: &str| {
            vec![Header {
                name: "Compression-Count".into(),
                value: n.into(),
            }]
        };
        let out = answer(&mut p, https(&out)[0].0, 429, count("500"), &[]);
        let Kind::Text { text, .. } = &ui(&out).find("count").unwrap().kind else {
            panic!()
        };
        assert_eq!(text, "本月已用 500 次");
        let out = click(&mut p, "change_key");
        assert!(
            ui(&out).find("count").is_none(),
            "the old key's count goes with it"
        );
        cloud_on_key(&mut p, "key-two");
        // The second file was dropped under the old key; its answer counts for the old key, not the new one.
        let out = data(&mut p, r[1], &input);
        assert_eq!(https(&out)[0].3[0], authorization("key-one"));
        let out = answer(&mut p, https(&out)[0].0, 429, count("501"), &[]);
        assert!(ui(&out).find("count").is_none());
    }

    #[test]
    fn a_key_the_header_cannot_carry_falls_back_to_local_compression() {
        let mut p = TinyImg::default();
        deliver(
            &mut p,
            ToPlugin::Event {
                event: Event::Clicked { id: "cloud".into() },
            },
            &[],
        );
        deliver(
            &mut p,
            ToPlugin::Event {
                event: Event::Changed {
                    id: "key".into(),
                    value: "密钥".into(),
                },
            },
            &[],
        );
        let out = sent();
        assert!(out.iter().any(|(m, _)| matches!(
            m,
            FromPlugin::Notify {
                level: Level::Warning,
                ..
            }
        )));
        assert!(!p.settings().uses_cloud());
        drop(&mut p, vec![(1, "a.png", 10)]);
        let input = big_png();
        deliver(
            &mut p,
            ToPlugin::File {
                request: RequestId(0),
                outcome: FileOutcome::Data {
                    size: input.len() as u64,
                },
            },
            &input,
        );
        let out = sent();
        assert!(!out
            .iter()
            .any(|(m, _)| matches!(m, FromPlugin::Http { .. })));
        assert_eq!(rows(ui(&out))[0].subtitle, "已压缩，未保存");
    }

    #[test]
    fn output_names_keep_the_extension_and_pass_the_hosts_check() {
        assert_eq!(output_name("photo.JPG", Format::Jpeg), "photo.min.JPG");
        assert_eq!(output_name("photo.jpeg", Format::Jpeg), "photo.min.jpeg");
        assert_eq!(
            output_name("截图 2026-12-19 (2).png", Format::Png),
            "截图 2026-12-19 (2).min.png"
        );
        assert_eq!(output_name("noext", Format::WebP), "noext.min.webp");
        assert_eq!(output_name(".hidden.png", Format::Png), "hidden.min.png");
        assert_eq!(output_name("a#b&c!.png", Format::Png), "a_b_c_.min.png");
        assert_eq!(output_name("...", Format::Png), "image.min.png");
        let long = format!("{}.png", "x".repeat(200));
        let out = output_name(&long, Format::Png);
        assert!(out.ends_with(".min.png") && out.chars().count() <= 128);
        for name in [
            "photo.JPG",
            "截图 2026-12-19 (2).png",
            "a#b&c!.png",
            "...",
            &long,
            "tab\there.png",
            "sl/ash.png",
        ] {
            assert!(
                ft_plugin_guest::core::protocol::is_write_name(&output_name(name, Format::Png)),
                "{name:?}"
            );
        }
    }

    #[test]
    fn base64_is_the_standard_one() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"api:abc123XYZ"), "YXBpOmFiYzEyM1hZWg==");
        assert_eq!(
            json_message(r#"{"error":"X","message":"hi there"}"#).as_deref(),
            Some("hi there")
        );
        assert_eq!(json_message("not json"), None);
    }

    #[test]
    fn close_closes() {
        let mut p = TinyImg::default();
        deliver(&mut p, ToPlugin::Close, &[]);
        assert_eq!(sent().last().unwrap().0, FromPlugin::Close);
    }
}
