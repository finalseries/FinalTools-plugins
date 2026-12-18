//! TinyImg, the first official FinalTools plug-in. Drop pictures on the panel; each is read through the host,
//! compressed, and on 全部保存 written back beside the original as `<name>.min.<ext>`. Compression is local by
//! default (`tinyimg-core`, nothing leaves the computer); with 云端 on and the person's own key filled in, the
//! bytes go to the Tinify service instead (`https://api.tinify.com`, the one host the manifest lists), and the
//! panel says so.
//!
//! The plug-in never sees a path: files are the host's [`FileId`]s, and a write names a file the host places next
//! to the original. The host never overwrites, so neither can this plug-in; a `.min.` name is the only output.

#![forbid(unsafe_code)]

use ft_plugin_guest::core::protocol::{FileId, FileOutcome, FromPlugin, Header, HttpOutcome, Level, Method, RequestId, ToPlugin, WriteOutcome};
use ft_plugin_guest::core::ui::{Event, Kind, ListRow, Node, RowButton, TextStyle, Tree};
use ft_plugin_guest::{Host, Plugin};
use tinyimg_core::{size_text, Effort, Error, Format, Mode, Options, Outcome, Unsupported};

/// The host of the Tinify API, as the manifest lists it.
pub const TINIFY_HOST: &str = "api.tinify.com";
pub const TINIFY_SHRINK: &str = "https://api.tinify.com/shrink";
pub const TINIFY_TERMS: &str = "https://tinypng.com/terms";

#[derive(Default)]
pub struct TinyImg {
    files: Vec<Entry>,
    next_request: u32,
    settings: Settings,
    /// The Tinify `Compression-Count` header of the last answer: compressions this month on the key.
    cloud_count: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub mode: Mode,
    pub quality: u8,
    pub effort: Effort,
    /// Send to Tinify instead of compressing here. Only effective with a key.
    pub cloud: bool,
    pub api_key: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { mode: Mode::Lossy, quality: tinyimg_core::DEFAULT_QUALITY, effort: Effort::Normal, cloud: false, api_key: String::new() }
    }
}

impl Settings {
    fn options(&self) -> Options {
        Options { mode: self.mode, quality: self.quality, effort: self.effort }
    }

    /// Cloud mode is on and a usable key is in.
    pub fn uses_cloud(&self) -> bool {
        self.cloud && key_ok(&self.api_key)
    }
}

/// A key goes into an HTTP header, so it is printable ASCII without spaces, or it is nothing.
fn key_ok(key: &str) -> bool {
    !key.is_empty() && key.len() <= 256 && key.bytes().all(|b| (0x21..0x7f).contains(&b))
}

struct Entry {
    file: FileId,
    name: String,
    size: u64,
    state: State,
    /// The request in flight for this entry, if any.
    pending: Option<RequestId>,
}

enum State {
    Reading,
    Uploading,
    Downloading,
    /// Compressed, waiting to be saved.
    Done { bytes: Vec<u8>, lossless: bool, cloud: bool },
    AlreadySmall,
    Saving { size: usize },
    Saved { name: String, size: usize },
    Failed(String),
}

impl Plugin for TinyImg {
    fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
        match message {
            ToPlugin::Open { .. } => {}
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

    fn on_event(&mut self, event: Event, host: &mut Host) {
        match event {
            Event::Dropped { files, .. } => {
                for f in files {
                    if self.files.iter().any(|e| e.file == f.file) {
                        continue;
                    }
                    let request = self.request();
                    host.send(&FromPlugin::Read { request, file: f.file }, &[]);
                    self.files.push(Entry { file: f.file, name: f.name, size: f.size, state: State::Reading, pending: Some(request) });
                }
            }
            Event::Clicked { id } => match id.as_str() {
                "mode" => self.settings.mode = if self.settings.mode == Mode::Lossy { Mode::Lossless } else { Mode::Lossy },
                "effort" => self.settings.effort = if self.settings.effort == Effort::Normal { Effort::Smallest } else { Effort::Normal },
                "cloud" => self.settings.cloud = !self.settings.cloud,
                "save_all" => {
                    for i in 0..self.files.len() {
                        self.save(i, host);
                    }
                }
                "clear" => self.files.clear(),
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
                    }
                    self.settings.api_key = key;
                }
                _ => {}
            },
            Event::RowButton { row, button, .. } => {
                let Some(i) = self.files.iter().position(|e| e.file.0.to_string() == row) else { return };
                match button.as_str() {
                    "save" => self.save(i, host),
                    "remove" => {
                        self.files.remove(i);
                    }
                    _ => {}
                }
            }
            Event::RowClicked { .. } => {}
        }
    }

    fn on_file(&mut self, request: RequestId, outcome: FileOutcome, payload: &[u8], host: &mut Host) {
        let cloud = self.settings.uses_cloud();
        let options = self.settings.options();
        let key = self.settings.api_key.clone();
        let next = self.request();
        let Some(entry) = self.entry_by_request(request) else { return };
        entry.pending = None;
        match outcome {
            FileOutcome::Data { size } if size == payload.len() as u64 => {}
            FileOutcome::Data { .. } => {
                entry.state = State::Failed("读到的字节数不对".into());
                return;
            }
            FileOutcome::Refused => {
                entry.state = State::Failed("插件没有读取文件的权限".into());
                return;
            }
            FileOutcome::Missing => {
                entry.state = State::Failed("文件不见了".into());
                return;
            }
            FileOutcome::TooLarge { size } => {
                entry.state = State::Failed(format!("文件太大（{}）", size_text(size)));
                return;
            }
            FileOutcome::Failed => {
                entry.state = State::Failed("读不了这个文件".into());
                return;
            }
        }
        if tinyimg_core::sniff(payload).is_none() {
            entry.state = State::Failed("不是 PNG、JPG 或 WebP".into());
            return;
        }
        if cloud {
            entry.pending = Some(next);
            entry.state = State::Uploading;
            host.send(&FromPlugin::Http { request: next, method: Method::Post, url: TINIFY_SHRINK.into(), headers: vec![authorization(&key)] }, payload);
            return;
        }
        entry.state = match tinyimg_core::compress(payload, &options) {
            Ok(Outcome::Shrunk { bytes, lossless, .. }) => State::Done { bytes, lossless, cloud: false },
            Ok(Outcome::AlreadySmall { .. }) => State::AlreadySmall,
            Err(e) => State::Failed(explain(&e)),
        };
    }

    fn on_http(&mut self, request: RequestId, outcome: HttpOutcome, payload: &[u8], host: &mut Host) {
        let key = self.settings.api_key.clone();
        let next = self.request();
        let Some(entry) = self.entry_by_request(request) else { return };
        entry.pending = None;
        let (status, headers) = match outcome {
            HttpOutcome::Response { status, headers } => (status, headers),
            HttpOutcome::Refused => {
                entry.state = State::Failed("插件没有访问 api.tinify.com 的权限".into());
                return;
            }
            HttpOutcome::Unreachable => {
                entry.state = State::Failed("连不上 Tinify".into());
                return;
            }
            HttpOutcome::TooLarge => {
                entry.state = State::Failed("Tinify 的回应太大".into());
                return;
            }
        };
        let count = header(&headers, "Compression-Count").and_then(|v| v.trim().parse::<u32>().ok());
        let state = match &entry.state {
            State::Uploading => {
                if status == 201 {
                    match header(&headers, "Location") {
                        Some(location) if location.starts_with("https://api.tinify.com/") => {
                            entry.pending = Some(next);
                            host.send(&FromPlugin::Http { request: next, method: Method::Get, url: location.to_string(), headers: vec![authorization(&key)] }, &[]);
                            State::Downloading
                        }
                        _ => State::Failed("Tinify 没有给出下载地址".into()),
                    }
                } else {
                    State::Failed(tinify_error(status, payload))
                }
            }
            State::Downloading => {
                if status == 200 && !payload.is_empty() {
                    if (payload.len() as u64) < entry.size {
                        State::Done { bytes: payload.to_vec(), lossless: false, cloud: true }
                    } else {
                        State::AlreadySmall
                    }
                } else {
                    State::Failed(tinify_error(status, payload))
                }
            }
            _ => return,
        };
        entry.state = state;
        if count.is_some() {
            self.cloud_count = count;
        }
    }

    fn on_written(&mut self, request: RequestId, outcome: WriteOutcome) {
        let Some(entry) = self.entry_by_request(request) else { return };
        entry.pending = None;
        let State::Saving { size } = entry.state else { return };
        entry.state = match outcome {
            WriteOutcome::Written { name } => State::Saved { name, size },
            WriteOutcome::Refused => State::Failed("插件没有写入文件的权限".into()),
            WriteOutcome::Declined => State::Failed("已取消保存".into()),
            WriteOutcome::TooLarge => State::Failed("文件太大，无法保存".into()),
            WriteOutcome::Failed => State::Failed("写入失败".into()),
        };
    }

    /// Write entry `i`'s compressed bytes beside its original, if it has any waiting.
    fn save(&mut self, i: usize, host: &mut Host) {
        let request = self.request();
        let entry = &mut self.files[i];
        if !matches!(entry.state, State::Done { .. }) || entry.pending.is_some() {
            return;
        }
        let State::Done { bytes, .. } = std::mem::replace(&mut entry.state, State::AlreadySmall) else { return };
        let name = output_name(&entry.name, tinyimg_core::sniff(&bytes).unwrap_or(Format::Png));
        entry.state = State::Saving { size: bytes.len() };
        entry.pending = Some(request);
        host.send(&FromPlugin::Write { request, name, beside: Some(entry.file) }, &bytes);
    }

    fn tree(&self) -> Tree {
        let s = &self.settings;
        let status = if s.cloud {
            if key_ok(&s.api_key) {
                format!("图片会上传到 Tinify 的服务器，最多保留 48 小时。条款：{TINIFY_TERMS}")
            } else {
                format!("填入你自己的 Tinify API 密钥后，图片会上传到 Tinify 的服务器，最多保留 48 小时；没有密钥时在本机压缩。条款：{TINIFY_TERMS}")
            }
        } else {
            "在本机压缩，不联网。".to_string()
        };
        let mut children = vec![
            text("title", "TinyImg", TextStyle::Title),
            text("status", &status, TextStyle::Hint),
            Node { id: "drop".into(), kind: Kind::DropZone { label: "把 PNG、JPG、WebP 图片拖到这里".into(), accept: vec!["png".into(), "jpg".into(), "jpeg".into(), "webp".into()], multiple: true } },
            Node {
                id: "options".into(),
                kind: Kind::Row {
                    children: vec![
                        button("mode", if s.mode == Mode::Lossy { "模式：有损" } else { "模式：无损" }, true),
                        button("effort", if s.effort == Effort::Normal { "体积：标准" } else { "体积：最小（慢）" }, true),
                        Node { id: "quality".into(), kind: Kind::TextField { value: s.quality.to_string(), placeholder: "JPEG 质量 1–100".into() } },
                        button("cloud", if s.cloud { "云端：Tinify" } else { "云端：关" }, true),
                    ],
                },
            },
        ];
        if s.cloud {
            let mut row = vec![Node { id: "key".into(), kind: Kind::TextField { value: s.api_key.clone(), placeholder: "Tinify API 密钥（在 tinify.com 申请，免费额度每月 500 次）".into() } }];
            if let Some(n) = self.cloud_count {
                row.push(text("count", &format!("本月已用 {n} 次"), TextStyle::Hint));
            }
            children.push(Node { id: "cloud_row".into(), kind: Kind::Row { children: row } });
        }
        if !self.files.is_empty() {
            let rows = self.files.iter().map(|e| e.row()).collect();
            children.push(Node { id: "files".into(), kind: Kind::List { rows } });
            let any_done = self.files.iter().any(|e| matches!(e.state, State::Done { .. }));
            children.push(Node { id: "actions".into(), kind: Kind::Row { children: vec![button("save_all", "全部保存", any_done), button("clear", "清空", true)] } });
        }
        children.push(text("hint", "保存为同一文件夹里的 <名>.min.<扩展名>，不覆盖原文件。", TextStyle::Hint));
        Tree { root: Node { id: "root".into(), kind: Kind::Column { children } } }
    }
}

impl Entry {
    fn row(&self) -> ListRow {
        let original = size_text(self.size);
        let after = |n: usize| {
            let saved = 100.0 - n as f64 * 100.0 / (self.size.max(1)) as f64;
            format!("{original} → {}（−{saved:.0}%）", size_text(n as u64))
        };
        let (subtitle, right, save) = match &self.state {
            State::Reading => ("正在读取…".to_string(), original.clone(), false),
            State::Uploading => ("正在上传到 Tinify…".to_string(), original.clone(), false),
            State::Downloading => ("正在从 Tinify 下载…".to_string(), original.clone(), false),
            State::Done { bytes, lossless, cloud } => {
                let how = match (cloud, lossless) {
                    (true, _) => "Tinify 已压缩",
                    (false, true) => "已无损压缩",
                    (false, false) => "已压缩",
                };
                (format!("{how}，未保存"), after(bytes.len()), true)
            }
            State::AlreadySmall => ("已经够小，不用压缩".to_string(), original.clone(), false),
            State::Saving { size } => ("正在保存…".to_string(), after(*size), false),
            State::Saved { name, size } => (format!("已保存为 {name}"), after(*size), false),
            State::Failed(why) => (format!("失败：{why}"), original.clone(), false),
        };
        let mut buttons = Vec::new();
        if save {
            buttons.push(RowButton { id: "save".into(), label: "保存".into() });
        }
        buttons.push(RowButton { id: "remove".into(), label: "移除".into() });
        ListRow { id: self.file.0.to_string(), icon: None, title: self.name.clone(), subtitle, right, buttons }
    }
}

fn text(id: &str, text: &str, style: TextStyle) -> Node {
    Node { id: id.into(), kind: Kind::Text { text: text.into(), style } }
}

fn button(id: &str, label: &str, enabled: bool) -> Node {
    Node { id: id.into(), kind: Kind::Button { label: label.into(), enabled } }
}

/// The person's words for a compression error.
fn explain(e: &Error) -> String {
    match e {
        Error::Unrecognised => "不是 PNG、JPG 或 WebP".into(),
        Error::Unsupported(Unsupported::Animated) => "不支持动画图片".into(),
        Error::Unsupported(Unsupported::SixteenBitLossless) => "16 位 PNG 只能有损压缩".into(),
        Error::TooLarge { width, height } => format!("图片太大（{width}×{height}，上限 {} 万像素）", tinyimg_core::MAX_PIXELS / 10_000),
        Error::Decode(_) => "文件已损坏或不完整".into(),
        Error::Encode(_) => "编码失败".into(),
    }
}

/// What Tinify's status means, in the person's words; the body's `message` when it has one.
fn tinify_error(status: u16, body: &[u8]) -> String {
    let detail = std::str::from_utf8(body).ok().and_then(json_message).map(|m| format!("（{m}）")).unwrap_or_default();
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
    let rest = rest.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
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
    headers.iter().find(|h| h.name.eq_ignore_ascii_case(name)).map(|h| h.value.as_str())
}

/// Tinify's HTTP Basic credentials: the user name `api`, the key as the password.
pub fn authorization(key: &str) -> Header {
    Header { name: "Authorization".into(), value: format!("Basic {}", base64(format!("api:{key}").as_bytes())) }
}

/// Standard base64 with padding.
pub fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |acc, (i, &b)| acc | (u32::from(b) << (16 - 8 * i)));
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
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() && ext.chars().all(|c| c.is_ascii_alphanumeric()) => (stem, ext.to_string()),
        _ => (original, format.extension().to_string()),
    };
    let clean = |s: &str| -> String { s.chars().map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-' | '(' | ')') { c } else { '_' }).collect() };
    let mut stem: String = clean(stem).trim_matches(|c| c == ' ' || c == '.').to_string();
    if stem.is_empty() {
        stem = "image".into();
    }
    let tail = format!(".min.{ext}");
    let room = ft_plugin_guest::core::protocol::MAX_WRITE_NAME.saturating_sub(tail.chars().count()).max(1);
    if stem.chars().count() > room {
        stem = stem.chars().take(room).collect::<String>().trim_end_matches([' ', '.']).to_string();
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

    /// A gradient PNG written at the fastest level, so the plug-in has something to shrink.
    fn big_png() -> Vec<u8> {
        let (w, h) = (96u32, 64u32);
        let mut rgba = Vec::new();
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&[(x * 255 / w) as u8, (y * 255 / h) as u8, ((x + y) % 256) as u8, 255]);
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

    fn drop(plugin: &mut TinyImg, files: Vec<(u32, &str, u64)>) -> Vec<(FromPlugin, Vec<u8>)> {
        let files = files.into_iter().map(|(id, name, size)| DroppedFile { file: FileId(id), name: name.into(), size }).collect();
        deliver(plugin, ToPlugin::Event { event: Event::Dropped { id: "drop".into(), files } }, &[]);
        sent()
    }

    #[test]
    fn the_panel_opens_with_a_drop_zone_and_local_mode() {
        let mut p = TinyImg::default();
        deliver(&mut p, ToPlugin::Open { api: 1 }, &[]);
        let out = sent();
        let tree = ui(&out);
        assert_eq!(tree.check(), Ok(()));
        assert!(tree.find("drop").is_some());
        assert!(tree.find("files").is_none());
        assert!(tree.find("key").is_none(), "no key field until cloud mode is on");
        let Kind::Text { text, .. } = &tree.find("status").unwrap().kind else { panic!() };
        assert!(text.contains("不联网"));
    }

    #[test]
    fn a_dropped_picture_is_read_compressed_and_saved_beside_the_original() {
        let mut p = TinyImg::default();
        let out = drop(&mut p, vec![(1, "照片 (1).png", 24_000)]);
        assert_eq!(out[0].0, FromPlugin::Read { request: RequestId(0), file: FileId(1) });
        assert_eq!(rows(ui(&out))[0].subtitle, "正在读取…");
        let input = big_png();
        deliver(&mut p, ToPlugin::File { request: RequestId(0), outcome: FileOutcome::Data { size: input.len() as u64 } }, &input);
        let out = sent();
        let row = &rows(ui(&out))[0];
        assert_eq!(row.subtitle, "已压缩，未保存", "{row:?}");
        assert!(row.right.contains("→"), "{}", row.right);
        assert_eq!(row.buttons.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), ["save", "remove"]);
        let Kind::Button { enabled, .. } = ui(&out).find("save_all").unwrap().kind else { panic!() };
        assert!(enabled);
        deliver(&mut p, ToPlugin::Event { event: Event::Clicked { id: "save_all".into() } }, &[]);
        let out = sent();
        let FromPlugin::Write { request, name, beside } = &out[0].0 else { panic!("{:?}", out[0].0) };
        assert_eq!(name, "照片 (1).min.png");
        assert_eq!(*beside, Some(FileId(1)));
        assert!(out[0].1.len() < input.len(), "the payload is the compressed picture");
        assert_eq!(tinyimg_core::sniff(&out[0].1), Some(Format::Png));
        assert_eq!(rows(ui(&out))[0].subtitle, "正在保存…");
        deliver(&mut p, ToPlugin::Written { request: *request, outcome: WriteOutcome::Written { name: "照片 (1).min.png".into() } }, &[]);
        let out = sent();
        assert_eq!(rows(ui(&out))[0].subtitle, "已保存为 照片 (1).min.png");
        assert_eq!(rows(ui(&out))[0].buttons.len(), 1, "nothing left to save");
    }

    #[test]
    fn read_failures_and_bad_files_are_told_on_the_row() {
        let mut p = TinyImg::default();
        drop(&mut p, vec![(1, "a.png", 10), (2, "b.png", 10), (3, "c.png", 10)]);
        deliver(&mut p, ToPlugin::File { request: RequestId(0), outcome: FileOutcome::Refused }, &[]);
        deliver(&mut p, ToPlugin::File { request: RequestId(1), outcome: FileOutcome::Data { size: 5 } }, b"hello");
        deliver(&mut p, ToPlugin::File { request: RequestId(2), outcome: FileOutcome::TooLarge { size: 3 << 30 } }, &[]);
        let out = sent();
        let r = rows(ui(&out));
        assert_eq!(r[0].subtitle, "失败：插件没有读取文件的权限");
        assert_eq!(r[1].subtitle, "失败：不是 PNG、JPG 或 WebP");
        assert_eq!(r[2].subtitle, format!("失败：文件太大（{}）", size_text(3 << 30)));
        deliver(&mut p, ToPlugin::Event { event: Event::RowButton { list: "files".into(), row: "2".into(), button: "remove".into() } }, &[]);
        let out = sent();
        assert_eq!(rows(ui(&out)).len(), 2);
        deliver(&mut p, ToPlugin::Event { event: Event::Clicked { id: "clear".into() } }, &[]);
        let out = sent();
        assert!(ui(&out).find("files").is_none());
    }

    #[test]
    fn settings_toggle_and_the_typed_number_is_the_quality() {
        let mut p = TinyImg::default();
        deliver(&mut p, ToPlugin::Event { event: Event::Clicked { id: "mode".into() } }, &[]);
        deliver(&mut p, ToPlugin::Event { event: Event::Clicked { id: "effort".into() } }, &[]);
        deliver(&mut p, ToPlugin::Event { event: Event::Changed { id: "quality".into(), value: " 65 ".into() } }, &[]);
        deliver(&mut p, ToPlugin::Input { text: "abc".into() }, &[]);
        assert_eq!(p.settings().mode, Mode::Lossless);
        assert_eq!(p.settings().effort, Effort::Smallest);
        assert_eq!(p.settings().quality, 65);
        deliver(&mut p, ToPlugin::Input { text: "90".into() }, &[]);
        assert_eq!(p.settings().quality, 90);
        deliver(&mut p, ToPlugin::Event { event: Event::Changed { id: "quality".into(), value: "0".into() } }, &[]);
        deliver(&mut p, ToPlugin::Event { event: Event::Changed { id: "quality".into(), value: "101".into() } }, &[]);
        assert_eq!(p.settings().quality, 90, "out of range is ignored");
        let out = sent();
        let Kind::Button { label, .. } = &ui(&out).find("mode").unwrap().kind else { panic!() };
        assert_eq!(label, "模式：无损");
        assert_eq!(ui(&out).check(), Ok(()));
    }

    #[test]
    fn cloud_mode_uploads_with_the_persons_key_then_downloads_the_result() {
        let mut p = TinyImg::default();
        deliver(&mut p, ToPlugin::Event { event: Event::Clicked { id: "cloud".into() } }, &[]);
        let out = sent();
        assert!(ui(&out).find("key").is_some());
        let Kind::Text { text, .. } = &ui(&out).find("status").unwrap().kind else { panic!() };
        assert!(text.contains("上传到 Tinify") && text.contains("48 小时") && text.contains(TINIFY_TERMS), "{text}");
        deliver(&mut p, ToPlugin::Event { event: Event::Changed { id: "key".into(), value: "abc123XYZ".into() } }, &[]);
        sent();
        drop(&mut p, vec![(7, "pic.jpg", 1000)]);
        let input = big_png();
        deliver(&mut p, ToPlugin::File { request: RequestId(0), outcome: FileOutcome::Data { size: input.len() as u64 } }, &input);
        let out = sent();
        let FromPlugin::Http { request, method, url, headers } = &out[0].0 else { panic!("{:?}", out[0].0) };
        assert_eq!((*method, url.as_str()), (Method::Post, TINIFY_SHRINK));
        assert_eq!(headers, &vec![Header { name: "Authorization".into(), value: "Basic YXBpOmFiYzEyM1hZWg==".into() }]);
        assert_eq!(out[0].1, input, "the picture is the request body");
        assert!(out[0].0.check(out[0].1.len()).is_ok());
        assert_eq!(rows(ui(&out))[0].subtitle, "正在上传到 Tinify…");
        let upload = *request;
        let answer = HttpOutcome::Response { status: 201, headers: vec![Header { name: "location".into(), value: "https://api.tinify.com/output/abc".into() }, Header { name: "Compression-Count".into(), value: "12".into() }] };
        deliver(&mut p, ToPlugin::Http { request: upload, outcome: answer }, br#"{"input":{"size":1000}}"#);
        let out = sent();
        let FromPlugin::Http { request, method, url, .. } = &out[0].0 else { panic!("{:?}", out[0].0) };
        assert_eq!((*method, url.as_str()), (Method::Get, "https://api.tinify.com/output/abc"));
        assert!(out[0].1.is_empty());
        let download = *request;
        assert_eq!(rows(ui(&out))[0].subtitle, "正在从 Tinify 下载…");
        let Kind::Text { text, .. } = &ui(&out).find("count").unwrap().kind else { panic!() };
        assert_eq!(text, "本月已用 12 次");
        let small = vec![0xFFu8, 0xD8, 0xFF, 0xE0, 1, 2, 3];
        deliver(&mut p, ToPlugin::Http { request: download, outcome: HttpOutcome::Response { status: 200, headers: vec![] } }, &small);
        let out = sent();
        assert_eq!(rows(ui(&out))[0].subtitle, "Tinify 已压缩，未保存");
        deliver(&mut p, ToPlugin::Event { event: Event::RowButton { list: "files".into(), row: "7".into(), button: "save".into() } }, &[]);
        let out = sent();
        let FromPlugin::Write { name, .. } = &out[0].0 else { panic!() };
        assert_eq!(name, "pic.min.jpg");
        assert_eq!(out[0].1, small);
    }

    #[test]
    fn tinify_s_refusals_are_explained() {
        let mut p = TinyImg::default();
        deliver(&mut p, ToPlugin::Event { event: Event::Clicked { id: "cloud".into() } }, &[]);
        deliver(&mut p, ToPlugin::Event { event: Event::Changed { id: "key".into(), value: "k".into() } }, &[]);
        drop(&mut p, vec![(1, "a.png", 10), (2, "b.png", 10), (3, "c.png", 10)]);
        let input = big_png();
        for r in 0..3 {
            deliver(&mut p, ToPlugin::File { request: RequestId(r), outcome: FileOutcome::Data { size: input.len() as u64 } }, &input);
        }
        let out = sent();
        let uploads: Vec<RequestId> = out.iter().filter_map(|(m, _)| if let FromPlugin::Http { request, .. } = m { Some(*request) } else { None }).collect();
        assert_eq!(uploads.len(), 3);
        deliver(&mut p, ToPlugin::Http { request: uploads[0], outcome: HttpOutcome::Response { status: 401, headers: vec![] } }, br#"{"error":"Unauthorized","message":"Credentials are invalid."}"#);
        deliver(&mut p, ToPlugin::Http { request: uploads[1], outcome: HttpOutcome::Response { status: 429, headers: vec![] } }, &[]);
        deliver(&mut p, ToPlugin::Http { request: uploads[2], outcome: HttpOutcome::Unreachable }, &[]);
        let out = sent();
        let r = rows(ui(&out));
        assert_eq!(r[0].subtitle, "失败：Tinify API 密钥无效");
        assert_eq!(r[1].subtitle, "失败：Tinify 本月额度已用完，或请求太快");
        assert_eq!(r[2].subtitle, "失败：连不上 Tinify");
        assert_eq!(tinify_error(400, br#"{"error":"BadRequest","message":"Image is too \"big\"."}"#), "Tinify 不接受这个文件（Image is too \"big\".）");
        assert_eq!(tinify_error(503, b"oops"), "Tinify 暂时出错，请稍后再试");
    }

    #[test]
    fn a_key_the_header_cannot_carry_falls_back_to_local_compression() {
        let mut p = TinyImg::default();
        deliver(&mut p, ToPlugin::Event { event: Event::Clicked { id: "cloud".into() } }, &[]);
        deliver(&mut p, ToPlugin::Event { event: Event::Changed { id: "key".into(), value: "密钥".into() } }, &[]);
        let out = sent();
        assert!(out.iter().any(|(m, _)| matches!(m, FromPlugin::Notify { level: Level::Warning, .. })));
        assert!(!p.settings().uses_cloud());
        drop(&mut p, vec![(1, "a.png", 10)]);
        let input = big_png();
        deliver(&mut p, ToPlugin::File { request: RequestId(0), outcome: FileOutcome::Data { size: input.len() as u64 } }, &input);
        let out = sent();
        assert!(!out.iter().any(|(m, _)| matches!(m, FromPlugin::Http { .. })));
        assert_eq!(rows(ui(&out))[0].subtitle, "已压缩，未保存");
    }

    #[test]
    fn output_names_keep_the_extension_and_pass_the_hosts_check() {
        assert_eq!(output_name("photo.JPG", Format::Jpeg), "photo.min.JPG");
        assert_eq!(output_name("photo.jpeg", Format::Jpeg), "photo.min.jpeg");
        assert_eq!(output_name("截图 2026-12-19 (2).png", Format::Png), "截图 2026-12-19 (2).min.png");
        assert_eq!(output_name("noext", Format::WebP), "noext.min.webp");
        assert_eq!(output_name(".hidden.png", Format::Png), "hidden.min.png");
        assert_eq!(output_name("a#b&c!.png", Format::Png), "a_b_c_.min.png");
        assert_eq!(output_name("...", Format::Png), "image.min.png");
        let long = format!("{}.png", "x".repeat(200));
        let out = output_name(&long, Format::Png);
        assert!(out.ends_with(".min.png") && out.chars().count() <= 128);
        for name in ["photo.JPG", "截图 2026-12-19 (2).png", "a#b&c!.png", "...", &long, "tab\there.png", "sl/ash.png"] {
            assert!(ft_plugin_guest::core::protocol::is_write_name(&output_name(name, Format::Png)), "{name:?}");
        }
    }

    #[test]
    fn base64_is_the_standard_one() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"api:abc123XYZ"), "YXBpOmFiYzEyM1hZWg==");
        assert_eq!(json_message(r#"{"error":"X","message":"hi there"}"#).as_deref(), Some("hi there"));
        assert_eq!(json_message("not json"), None);
    }

    #[test]
    fn close_closes() {
        let mut p = TinyImg::default();
        deliver(&mut p, ToPlugin::Close, &[]);
        assert_eq!(sent().last().unwrap().0, FromPlugin::Close);
    }
}
