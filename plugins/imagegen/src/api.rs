//! The services that draw, as this plug-in uses them: what can be set, the request body, the answer, and what an error
//! means. There are three ways to a picture ([`Lane`]). Two are OpenAI's Image API: the public one, paid with an API
//! key, and the one ChatGPT's own programs use, which counts towards the person's subscription. The second takes nearly
//! the same body and gives the same answer, but OpenAI does not document it, so it may change without notice. The third
//! is Google's Interactions API with the Nano Banana models (<https://ai.google.dev/gemini-api/docs/image-generation>).
//!
//! Ported from ima2-gen (<https://github.com/lidge-ai/ima2-gen>, commit 37592256f03469cb8ee1065ebca2764ef20a125b):
//! `lib/providers/adapters/openaiImagesApi.ts` (the body), `lib/imagesApiTransport.ts` (the answer, features OpenAI
//! turns on per organization), `lib/oauthRateLimit.ts` (which limits a short wait clears, and how long to wait),
//! `lib/refs.ts` (the format from the first bytes), `lib/codexBackend/` and `lib/oauthImages.ts` (the subscription's
//! address, headers and body), `lib/sizeNudge.ts` (the size said again in the prompt) and
//! `lib/providers/media/direct/google-image.ts` (Google's address, revision, body and answer).
//! Copyright (c) 2026 Jun. MIT licence, see `LICENSE-ima2` beside this crate's `Cargo.toml`.

use std::borrow::Cow;

use ft_plugin_guest::core::protocol::Header;
use lang::{tr, trf, Text};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::base64;
use lang::Spoken;

const GENERATIONS: &str = "https://api.openai.com/v1/images/generations";
const EDITS: &str = "https://api.openai.com/v1/images/edits";
const ACCOUNT_GENERATIONS: &str = "https://chatgpt.com/backend-api/codex/images/generations";
const ACCOUNT_EDITS: &str = "https://chatgpt.com/backend-api/codex/images/edits";
pub const INTERACTIONS: &str = "https://generativelanguage.googleapis.com/v1beta/interactions";
/// The shape of Google's request and answer this module knows.
const GOOGLE_REVISION: &str = "2026-05-20";

/// What the pictures are paid with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lane {
    /// The person's ChatGPT subscription.
    #[default]
    Account,
    /// An OpenAI API key.
    Key,
    /// A Google Gemini API key.
    Gemini,
}

impl Lane {
    /// Where a key is had.
    pub fn keys(self) -> &'static str {
        match self {
            Lane::Gemini => "https://aistudio.google.com/apikey",
            Lane::Account | Lane::Key => "https://platform.openai.com/api-keys",
        }
    }

    /// Who the pictures are asked of, as it is said here.
    pub fn service(self) -> &'static str {
        match self {
            Lane::Account => "ChatGPT",
            Lane::Key => "OpenAI",
            Lane::Gemini => "Gemini",
        }
    }
}

/// The one model the subscription draws with, whatever is asked for.
pub const ACCOUNT_MODEL: &str = "gpt-image-2";

#[derive(Clone, PartialEq, Eq)]
pub enum Auth {
    Key(String),
    Account { access: String, account: String },
    Gemini(String),
}

impl Auth {
    pub fn lane(&self) -> Lane {
        match self {
            Auth::Key(_) => Lane::Key,
            Auth::Account { .. } => Lane::Account,
            Auth::Gemini(_) => Lane::Gemini,
        }
    }
}

/// Said of what the subscription's undocumented side does when it no longer works as this plug-in knows it.
pub const MOVED: Text = Text::new(
    "OpenAI 改了订阅生图的接口。等插件更新，或改用 API 密钥",
    "OpenAI may have changed how subscriptions create images. Wait for an update to this extension, or use an API key.",
);

/// Characters in a prompt, by OpenAI's reference.
pub const MAX_PROMPT: usize = 32_000;

/// The models a key draws with, by the service's name and by what they are called here. The first is the default.
pub const MODELS: [(&str, Text); 2] = [
    ("gpt-image-2.6-flare", Text::new("快速", "Fast")),
    ("gpt-image-2.6-sunburst", Text::new("精细", "Detailed")),
];
pub const GEMINI_MODELS: [(&str, Text); 2] = [
    ("gemini-nano-banana-3", Text::same("Nano Banana 3")),
    ("gemini-3-pro-image", Text::same("Nano Banana Pro")),
];
pub const QUALITIES: [(&str, Text); 4] = [
    ("auto", Text::new("自动", "Auto")),
    ("low", Text::new("低", "Low")),
    ("medium", Text::new("中", "Medium")),
    ("high", Text::new("高", "High")),
];
/// Gemini's quality is how many pixels it draws.
pub const RESOLUTIONS: [(&str, Text); 3] = [
    ("1K", Text::same("1K")),
    ("2K", Text::same("2K")),
    ("4K", Text::same("4K")),
];

/// A picture's shape: Gemini's name for it, what it is called here, and the size OpenAI is asked for.
pub struct Shape {
    pub ratio: &'static str,
    pub label: Text,
    pub pixels: &'static str,
}

const fn shape(ratio: &'static str, label: Text, pixels: &'static str) -> Shape {
    Shape {
        ratio,
        label,
        pixels,
    }
}

/// Every shape. The last three are Gemini's alone; OpenAI gets the nearest one it has in their place.
const SHAPES: [Shape; 9] = [
    shape("auto", Text::new("自动", "Auto"), "auto"),
    shape("1:1", Text::new("方 1:1", "Square 1:1"), "1024x1024"),
    shape("3:2", Text::new("横 3:2", "Landscape 3:2"), "1536x1024"),
    shape("2:3", Text::new("竖 2:3", "Portrait 2:3"), "1024x1536"),
    shape("16:9", Text::new("宽 16:9", "Wide 16:9"), "2048x1152"),
    shape("9:16", Text::new("长 9:16", "Tall 9:16"), "1152x2048"),
    shape("4:3", Text::new("横 4:3", "Landscape 4:3"), "1536x1024"),
    shape("3:4", Text::new("竖 3:4", "Portrait 3:4"), "1024x1536"),
    shape(
        "21:9",
        Text::new("超宽 21:9", "Ultrawide 21:9"),
        "2048x1152",
    ),
];

pub fn shapes(lane: Lane) -> &'static [Shape] {
    match lane {
        Lane::Gemini => &SHAPES,
        Lane::Account | Lane::Key => &SHAPES[..6],
    }
}

/// US dollars for one picture, by Google's price list of December 2026; none where none is known.
pub fn price(params: &Params) -> Option<f64> {
    match (params.model.as_str(), params.quality.as_str()) {
        ("gemini-nano-banana-3", "1K") => Some(0.0336),
        ("gemini-nano-banana-3", "2K") => Some(0.0504),
        ("gemini-nano-banana-3", "4K") => Some(0.113),
        ("gemini-3-pro-image", "1K" | "2K") => Some(0.134),
        ("gemini-3-pro-image", "4K") => Some(0.24),
        _ => None,
    }
}

/// What the person set. Each service has its own model and quality, which stay when another is used for a while; the
/// shape is for all of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// A [`Shape::ratio`].
    pub shape: String,
    pub model: String,
    pub quality: String,
    /// The subscription's quality; its model is fixed.
    pub account_quality: String,
    pub gemini_model: String,
    pub resolution: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            shape: SHAPES[0].ratio.into(),
            model: MODELS[0].0.into(),
            quality: QUALITIES[0].0.into(),
            account_quality: QUALITIES[0].0.into(),
            gemini_model: GEMINI_MODELS[0].0.into(),
            resolution: RESOLUTIONS[0].0.into(),
        }
    }
}

impl Settings {
    /// The shape a picture made with `lane` gets.
    pub fn shape(&self, lane: Lane) -> &'static Shape {
        let wanted = SHAPES
            .iter()
            .find(|s| s.ratio == self.shape)
            .unwrap_or(&SHAPES[0]);
        let offered = shapes(lane);
        offered
            .iter()
            .find(|s| s.ratio == wanted.ratio)
            .or_else(|| offered.iter().find(|s| s.pixels == wanted.pixels))
            .unwrap_or(&SHAPES[0])
    }

    /// What a picture made with `lane` is asked for with, in the service's own words.
    pub fn params(&self, lane: Lane) -> Params {
        let shape = self.shape(lane);
        let (model, size, quality) = match lane {
            Lane::Account => (ACCOUNT_MODEL, shape.pixels, self.account_quality.as_str()),
            Lane::Key => (self.model.as_str(), shape.pixels, self.quality.as_str()),
            Lane::Gemini => (
                self.gemini_model.as_str(),
                shape.ratio,
                self.resolution.as_str(),
            ),
        };
        Params {
            model: model.into(),
            size: size.into(),
            quality: quality.into(),
        }
    }

    /// Takes over what a picture was made with, each part only when it is still one that is offered.
    pub fn take(&mut self, model: &str, size: &str, quality: &str) {
        if let Some(shape) = SHAPES.iter().find(|s| s.ratio == size || s.pixels == size) {
            self.shape = shape.ratio.into();
        }
        let openai = if model == ACCOUNT_MODEL {
            &mut self.account_quality
        } else {
            &mut self.quality
        };
        for (now, wanted, offered) in [
            (&mut self.model, model, &MODELS[..]),
            (&mut self.gemini_model, model, &GEMINI_MODELS[..]),
            (openai, quality, &QUALITIES[..]),
            (&mut self.resolution, quality, &RESOLUTIONS[..]),
        ] {
            if offered.iter().any(|(v, _)| *v == wanted) {
                *now = wanted.into();
            }
        }
    }
}

/// What one picture is asked for with, as its service names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Params {
    pub model: String,
    pub size: String,
    /// Of a Gemini picture, its resolution.
    pub quality: String,
}

impl Params {
    /// Whether the model takes what is in [`More`].
    pub fn can(&self) -> bool {
        self.model != GEMINI_MODELS[1].0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    Webp,
}

impl Format {
    pub fn of(bytes: &[u8]) -> Option<Format> {
        if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
            Some(Format::Png)
        } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            Some(Format::Jpeg)
        } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
            Some(Format::Webp)
        } else {
            None
        }
    }

    fn mime(self) -> &'static str {
        match self {
            Format::Png => "image/png",
            Format::Jpeg => "image/jpeg",
            Format::Webp => "image/webp",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg => "jpg",
            Format::Webp => "webp",
        }
    }
}

/// What a picture can be asked for with besides. Only what [`Params::can`] is taken.
#[derive(Clone, Copy, Debug, Default)]
pub struct More<'a> {
    /// Nothing behind it.
    pub clear: bool,
    /// As large as the first reference picture, with what is to be changed of that. See [`crate::canvas::paint::Sent`].
    pub mask: Option<(Format, &'a [u8])>,
}

/// The subscription's side has no field for a mask, and says nothing when it gets one: Codex's own `ImageEditRequest` has none. So
/// it is shown where the change goes. That picture is the last one, so that the person's own keep their numbers.
const COVERED: &str = "\n\nThe last image is only a guide: it is the first image with one area covered in flat magenta. Make the \
     change in that area of the first image and nowhere else. If only a thing is named above, it takes the place of what is in \
     that area now and fits inside it. Everything outside the area stays exactly as it is in the first image. No magenta is left \
     in the result.";

/// The address and the JSON body for one picture. OpenAI's is `generations` without reference pictures and `edits` with
/// them, each as a data URL; the first is the one edited.
pub fn request(
    lane: Lane,
    prompt: &str,
    params: &Params,
    references: &[(Format, &[u8])],
    more: More,
) -> (&'static str, Vec<u8>) {
    let (mut fields, generations, edits) = match lane {
        Lane::Key => (
            json!({
                "model": params.model,
                "prompt": prompt,
                "size": params.size,
                "quality": params.quality,
                "output_format": "png",
            }),
            GENERATIONS,
            EDITS,
        ),
        // Only what is known to be taken there; what is "auto" is left out.
        Lane::Account => {
            let told = more.mask.map(|_| format!("{prompt}{COVERED}"));
            let prompt = sized(told.as_deref().unwrap_or(prompt), &params.size);
            let mut fields = json!({"model": ACCOUNT_MODEL, "prompt": prompt});
            for (name, value) in [("size", &params.size), ("quality", &params.quality)] {
                if value != "auto" {
                    fields[name] = json!(value);
                }
            }
            if references.is_empty() {
                fields["n"] = json!(1);
            }
            (fields, ACCOUNT_GENERATIONS, ACCOUNT_EDITS)
        }
        Lane::Gemini => return (INTERACTIONS, interaction(prompt, params, references, more)),
    };
    if more.clear {
        fields["background"] = json!("transparent");
        fields["output_format"] = json!("png");
    }
    let mut body = fields.to_string();
    if references.is_empty() {
        return (generations, body.into_bytes());
    }
    // The pictures are appended by hand, so each is encoded once, straight into the body.
    let (mask, covered) = match lane {
        Lane::Account => (None, more.mask),
        _ => (more.mask, None),
    };
    let pictures = references.iter().copied().chain(covered);
    let all = pictures.clone().chain(mask);
    body.reserve(all.map(|(_, b)| b.len() / 3 * 4 + 64).sum());
    body.pop();
    let picture = |body: &mut String, (format, bytes): (Format, &[u8])| {
        body.push_str("{\"image_url\":\"data:");
        body.push_str(format.mime());
        body.push_str(";base64,");
        base64::encode_into(bytes, body);
        body.push_str("\"}");
    };
    if let Some(mask) = mask {
        body.push_str(",\"mask\":");
        picture(&mut body, mask);
    }
    body.push_str(",\"images\":[");
    for (i, reference) in pictures.enumerate() {
        if i > 0 {
            body.push(',');
        }
        picture(&mut body, reference);
    }
    body.push_str("]}");
    (edits, body.into_bytes())
}

/// Google's body: the reference pictures, the first of which is the one edited, then the prompt.
fn interaction(
    prompt: &str,
    params: &Params,
    references: &[(Format, &[u8])],
    more: More,
) -> Vec<u8> {
    // A large picture as a PNG is some 30 MB. The others are PNGs, which lose nothing when they are gone on with.
    let format = if params.quality == "4K" && !more.clear {
        Format::Jpeg
    } else {
        Format::Png
    };
    let mut wanted =
        json!({"type": "image", "mime_type": format.mime(), "image_size": params.quality});
    // Left out, the shape is the first picture's, or a square.
    if params.size != "auto" {
        wanted["aspect_ratio"] = json!(params.size);
    }
    if more.clear {
        wanted["background"] = json!("transparent");
    }
    // Google keeps the exchange for weeks unless it is told not to.
    let fields = json!({"model": params.model, "response_format": wanted, "store": false});
    let mut body = fields.to_string();
    let mask = more.mask;
    let all = references.iter().copied().chain(mask);
    body.reserve(all.map(|(_, b)| b.len() / 3 * 4 + 160).sum());
    body.pop();
    body.push_str(",\"input\":[");
    // What is painted over comes after the picture it is of, and both say what they are.
    let first = references.len().min(1);
    let first = references[..first].iter().map(|r| (*r, "base_image"));
    let others = references.iter().skip(1).map(|r| (*r, ""));
    for ((format, bytes), is) in first.chain(mask.map(|m| (m, "mask"))).chain(others) {
        body.push_str("{\"type\":\"image\",\"mime_type\":\"");
        body.push_str(format.mime());
        body.push_str("\",\"data\":\"");
        base64::encode_into(bytes, &mut body);
        body.push('"');
        if mask.is_some() && !is.is_empty() {
            let note = json!([{"type": "image_metadata", "reference_type": is}]);
            body.push_str(&format!(",\"annotations\":{note}"));
        }
        body.push_str("},");
    }
    body.push_str(&json!({"type": "text", "text": prompt}).to_string());
    body.push_str("]}");
    body.into_bytes()
}

/// The prompt with the size said again: the subscription's side takes the field as a hint, and turns a tall picture on
/// its side often enough to matter.
fn sized(prompt: &str, size: &str) -> String {
    let number = |s: &str| s.parse::<u32>().ok();
    let Some((w, h)) = size
        .split_once('x')
        .and_then(|(w, h)| Some((number(w)?, number(h)?)))
    else {
        return prompt.into();
    };
    let (shape, others) = match w.cmp(&h) {
        std::cmp::Ordering::Equal => ("square", "portrait or landscape"),
        std::cmp::Ordering::Less => ("a tall vertical portrait", "square or landscape"),
        std::cmp::Ordering::Greater => ("a wide horizontal landscape", "square or portrait"),
    };
    let sized = format!("{prompt}\n\nIMPORTANT: the output image MUST be {shape}, {w}x{h} pixels. Do not produce a {others} image.");
    if sized.chars().count() > MAX_PROMPT {
        prompt.into()
    } else {
        sized
    }
}

pub fn headers(auth: &Auth) -> Vec<Header> {
    let header = |name: &str, value: String| Header {
        name: name.into(),
        value,
    };
    let kind = header("Content-Type", "application/json".into());
    match auth {
        Auth::Key(key) => vec![kind, header("Authorization", format!("Bearer {key}"))],
        Auth::Account { access, account } => vec![
            kind,
            header("Authorization", format!("Bearer {access}")),
            header("chatgpt-account-id", account.clone()),
        ],
        Auth::Gemini(key) => vec![
            kind,
            header("x-goog-api-key", key.clone()),
            header("Api-Revision", GOOGLE_REVISION.into()),
        ],
    }
}

/// One picture a service sent.
#[derive(Debug, PartialEq, Eq)]
pub struct Made {
    pub bytes: Vec<u8>,
    /// Unix seconds, by the service's clock.
    pub created: Option<u64>,
}

#[derive(Deserialize)]
struct Answer<'a> {
    #[serde(default)]
    created: Option<u64>,
    #[serde(borrow, default)]
    data: Vec<Datum<'a>>,
}

#[derive(Deserialize)]
struct Datum<'a> {
    #[serde(borrow, default)]
    b64_json: Cow<'a, str>,
}

/// The picture of a 200 answer, which was sent at `sent`; or why there is none, and whether to ask again.
pub fn made(lane: Lane, body: &[u8], sent: Option<u64>) -> Result<Made, (Spoken, bool)> {
    match lane {
        Lane::Gemini => drawn(body, sent),
        Lane::Key => {
            first(body).ok_or_else(|| (Text::new(
                "OpenAI 的回应里没有图片，这一张可能已经计费",
                "OpenAI’s reply had no image, though you may still be charged for it."
            ).into(), true))
        }
        Lane::Account => first(body).ok_or_else(|| {
            (
                Spoken::of(|| trf!(
                    "ChatGPT 的回应里没有图片，这一张可能已经算进用量：可能是 {MOVED}",
                    "ChatGPT’s reply had no image, though it may still count toward your usage. {MOVED}"
                )),
                true,
            )
        }),
    }
}

/// The picture of Google's answer: the last one, since what comes before it are the model's drafts.
fn drawn(body: &[u8], sent: Option<u64>) -> Result<Made, (Spoken, bool)> {
    let answer: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let steps = answer["steps"].as_array().map_or(&[][..], Vec::as_slice);
    let blocks = || {
        steps
            .iter()
            .filter(|s| s["type"] == "model_output")
            .filter_map(|s| s["content"].as_array())
            .flatten()
            .rev()
    };
    let errors = answer["errors"].as_array().into_iter().flatten();
    let mut codes = errors
        .chain([&answer["error"]])
        .filter_map(|e| e["code"].as_str());
    if codes.any(blocked) {
        return Err((BLOCKED.into(), false));
    }
    // Never an earlier one when the last cannot be read, nor one of an answer that failed: a draft is not what was asked for.
    let last = blocks().find(|b| b["type"] == "image");
    if let Some(last) = last.filter(|_| answer["status"] != "failed") {
        return match last["data"].as_str().and_then(base64::decode) {
            Some(bytes) => Ok(Made {
                bytes,
                created: sent,
            }),
            None => Err((
                Text::new(
                    "Gemini 送来的图片读不出来，这一张可能已经计费",
                    "Couldn’t read the image from Gemini, though you may still be charged for it.",
                )
                .into(),
                true,
            )),
        };
    }
    let words = blocks()
        .filter(|b| b["type"] == "text")
        .find_map(|b| b["text"].as_str())
        .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|t| !t.is_empty());
    Err(match words {
        // The model's own words, not the service's: why it did not draw.
        Some(words) => {
            let short: String = words.chars().take(120).collect();
            (
                Spoken::of(|| {
                    trf!(
                        "Gemini 没有画，只回了一句：「{short}」",
                        "Gemini didn’t create an image and only replied “{short}”"
                    )
                }),
                true,
            )
        }
        None => (
            Text::new(
                "Gemini 的回应里没有图片；把想画的说得更清楚，再试一次",
                "Gemini’s reply had no image. Describe what you want more clearly, then try again.",
            )
            .into(),
            true,
        ),
    })
}

const BLOCKED: Text = Text::new(
    "被 Google 的内容审查拦下，改一改提示词或参考图",
    "Google’s content filter blocked this. Change the prompt or the reference images.",
);

/// Google's codes for a prompt or a picture it does not draw.
fn blocked(code: &str) -> bool {
    [
        "safety",
        "image_safety",
        "prohibited_content",
        "image_prohibited_content",
        "recitation",
        "image_recitation",
        "blocklist",
        "spii",
        "content_blocked",
    ]
    .contains(&code)
}

/// The first picture of OpenAI's answer, or none: not the JSON it should be, no picture in it, or not base64.
fn first(body: &[u8]) -> Option<Made> {
    let answer: Answer = serde_json::from_slice(body).ok()?;
    let picture = answer.data.iter().find(|d| !d.b64_json.is_empty())?;
    Some(Made {
        bytes: base64::decode(&picture.b64_json)?,
        created: answer.created,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A per-minute limit: the same request, sent again after the wait OpenAI named (in milliseconds) or one of ours.
    /// Nothing was made and nothing is charged.
    Busy { hint: Option<u64> },
    /// `again` when the same request may do better later or with another key.
    Failed { why: Spoken, again: bool },
}

#[derive(Default)]
struct Upstream {
    message: String,
    code: String,
    status: String,
    kind: String,
    param: String,
    /// Seconds until a used up subscription is good again.
    resets: Option<u64>,
}

/// The error in a body: under `error`, or on the subscription's side also under `detail`, there maybe as a text alone.
fn upstream(body: &[u8]) -> Upstream {
    let value: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let value = value.get(0).unwrap_or(&value);
    let error = [&value["error"], &value["detail"]]
        .into_iter()
        .find(|v| !v.is_null())
        .unwrap_or(&Value::Null);
    let field = |name: &str| error[name].as_str().unwrap_or_default().to_string();
    Upstream {
        message: error
            .as_str()
            .map_or_else(|| field("message"), String::from),
        code: field("code"),
        status: field("status"),
        kind: field("type"),
        param: field("param"),
        resets: error["resets_in_seconds"].as_u64(),
    }
}

/// "约 3 小时后恢复", which is a sentence of its own in English.
fn resets(seconds: u64) -> String {
    match seconds {
        0..3_600 => trf!(
            zh: ("约 {} 分钟后恢复", seconds.div_ceil(60).max(1)),
            en: ("It resets in about {}.", lang::count(seconds.div_ceil(60).max(1), "minute", "minutes"))
        ),
        3_600..172_800 => trf!(
            zh: ("约 {} 小时后恢复", seconds.div_ceil(3_600)),
            en: ("It resets in about {}.", lang::count(seconds.div_ceil(3_600), "hour", "hours"))
        ),
        _ => trf!(
            zh: ("约 {} 天后恢复", seconds.div_ceil(86_400)),
            en: ("It resets in about {}.", lang::count(seconds.div_ceil(86_400), "day", "days"))
        ),
    }
}

/// What Google's status other than 200 means. Its `code` says it; before the request reaches the models, an older form
/// may come, with a number there and the word in `status`.
fn google_refusal(status: u16, headers: &[Header], body: &[u8]) -> Refusal {
    let e = upstream(body);
    let code = if e.code.is_empty() {
        &e.status
    } else {
        &e.code
    }
    .to_ascii_lowercase();
    let text = e.message.to_ascii_lowercase();
    let failed = |why: Spoken, again: bool| Refusal::Failed { why, again };
    const UNPAID: Text = Text::new(
        "这个密钥的 Google 项目还没开通付费，而 Nano Banana 没有免费额度：到 aistudio.google.com 开通结算后再重试",
        "Nano Banana has no free tier, and billing isn’t set up for your key’s Google project. Set it up at aistudio.google.com, then try again.",
    );
    if blocked(&code) {
        return failed(BLOCKED.into(), false);
    }
    if status == 401 || (status == 400 && text.contains("api key")) {
        return failed(
            Text::new(
                "Gemini 说这个密钥无效；刚建立的密钥要等一分钟左右才能用，不然就更换密钥",
                "Gemini says this key isn’t valid. A new key takes about a minute to work. If it still doesn’t, use another key."
            ).into(),
            true,
        );
    }
    match (status, code.as_str()) {
        (400, "failed_precondition") => failed(UNPAID.into(), true),
        (402, _) => failed(
            Text::new(
                "Gemini 账户预付的余额用完了，到 aistudio.google.com 充值后再重试",
                "You’ve used up your prepaid Gemini credits. Add more at aistudio.google.com, then try again."
            ).into(),
            true,
        ),
        (403, _) => failed(Text::new(
            "Gemini 拒绝了这个密钥：权限不够，或所在地区不支持",
            "Gemini refused this key. It may not have permission, or your region may not be supported."
        ).into(), true),
        (404, _) => failed(Text::new(
            "这个密钥用不了选的模型，换一个模型再生成",
            "This key can’t use the chosen model. Choose another model, then try again."
        ).into(), false),
        // Without billing the limit is nought, which no wait clears.
        (429, _) if text.contains("limit: 0") => failed(UNPAID.into(), true),
        (429, "quota_exceeded") => failed(
            Text::new(
                "Gemini 今天的额度用完了，明天再试，或到 aistudio.google.com 提高额度",
                "You’ve reached today’s Gemini limit. Try again tomorrow, or raise the limit at aistudio.google.com."
            ).into(),
            true,
        ),
        (429, _) => {
            let named = match retry_hint(&e.message) {
                Named::Wait(ms) => Some(ms),
                Named::Nothing | Named::Unclear => None,
            };
            let hint = named.max(retry_after(headers));
            // Google writes of a quota for its per-minute limits too, so its code goes before the words.
            let passing = matches!(code.as_str(), "rate_limit_exceeded" | "too_many_requests");
            if passing || limit(&e, headers, hint) == Limit::Passing {
                Refusal::Busy { hint }
            } else {
                failed(Text::new(
                    "Gemini 说请求太多或额度用完了，过一会儿再重试",
                    "Gemini says there were too many requests or your limit was reached. Try again later."
                ).into(), true)
            }
        }
        (504, _) => failed(
            Text::new(
                "Gemini 画得太久，自己停了；换小一点的清晰度，或再试一次",
                "Gemini took too long and stopped. Choose a lower resolution, or try again."
            ).into(),
            true,
        ),
        (500..=599, _) => failed(Text::new(
            "Gemini 暂时出错或太忙，稍后再重试",
            "Gemini is busy or having a problem. Try again later."
        ).into(), true),
        _ => {
            let name = Some(&*code).filter(|c| plain_name(c));
            failed(Spoken::of(|| trf!(
                "Gemini 不接受这个请求（{}）",
                "Gemini didn’t accept this request ({}).",
                called(status, name)
            )), false)
        }
    }
}

/// A status, and what the service calls it.
fn called(status: u16, name: Option<&str>) -> String {
    match name {
        Some(name) => trf!("{status}，{name}", "{status}, {name}"),
        None => status.to_string(),
    }
}

/// What a status other than 200 means, in the person's words. The service's own prose is read but never shown: it can
/// hold part of the key.
pub fn refusal(lane: Lane, status: u16, headers: &[Header], body: &[u8]) -> Refusal {
    if lane == Lane::Gemini {
        return google_refusal(status, headers, body);
    }
    let e = upstream(body);
    let failed = |why: Spoken, again: bool| Refusal::Failed { why, again };
    if status == 429 {
        let (named, header) = (retry_hint(&e.message), retry_after(headers));
        // Both are waited out. With no wait but one that is not understood, a guess of ours could be far too short.
        let (hint, unclear) = match named {
            Named::Wait(ms) => (header.max(Some(ms)), false),
            Named::Nothing => (header, false),
            Named::Unclear => (header, header.is_none()),
        };
        return match limit(&e, headers, hint) {
            Limit::Passing if !unclear => Refusal::Busy { hint },
            Limit::Spent => failed(
                match lane {
                    Lane::Key | Lane::Gemini => {
                        Text::new(
                            "OpenAI 账户的额度或用量上限已用完，到 OpenAI 后台查看",
                            "You’ve used up your OpenAI credits or reached your usage limit. Check your account at OpenAI."
                        ).into()
                    }
                    Lane::Account => Spoken::of(|| trf!(
                        "ChatGPT 订阅的用量到上限了，{}",
                        "You’ve reached your ChatGPT usage limit. {}",
                        e.resets.map_or(tr!("过几小时再重试", "Try again in a few hours.").into(), resets)
                    )),
                },
                true,
            ),
            _ => failed(Text::new(
                "OpenAI 说请求太多，过一会儿再重试",
                "OpenAI says there were too many requests. Try again later."
            ).into(), true),
        };
    }
    if matches!(
        e.code.as_str(),
        "moderation_blocked" | "content_policy_violation"
    ) {
        return failed(
            Text::new(
                "被 OpenAI 的内容审查拦下，改一改提示词或参考图",
                "OpenAI’s content filter blocked this. Change the prompt or the reference images.",
            )
            .into(),
            false,
        );
    }
    if status == 404 || e.code == "model_not_found" || gated(status, &e) {
        return match lane {
            Lane::Key | Lane::Gemini => failed(
                Text::new(
                    "这个密钥用不了选的模型：组织可能还没验证或没开通，可以换一个模型",
                    "This key can’t use the chosen model. Your organization may not be verified or have access yet. You can choose another model."
                ).into(),
                false,
            ),
            Lane::Account => failed(
                Spoken::of(|| trf!(
                    "ChatGPT 不让这个账号生图：订阅方案可能不含，或 {MOVED}",
                    "ChatGPT doesn’t let this account create images. Your plan may not include it. {MOVED}"
                )),
                true,
            ),
        };
    }
    match status {
        401 => failed(
            match lane {
                Lane::Key | Lane::Gemini => Text::new(
                    "OpenAI 说这个密钥无效，更换密钥后再重试",
                    "OpenAI says this key isn’t valid. Use another key, then try again."
                ),
                Lane::Account => Text::new(
                    "ChatGPT 不认这次登录，退出后重新登录再重试",
                    "ChatGPT didn’t accept this sign-in. Sign out, sign in again, then try again."
                ),
            }
            .into(),
            true,
        ),
        403 => failed(
            match lane {
                Lane::Key | Lane::Gemini => Text::new(
                    "OpenAI 拒绝了这个密钥：权限不够，或所在地区不支持",
                    "OpenAI refused this key. It may not have permission, or your region may not be supported."
                ),
                Lane::Account => Text::new(
                    "ChatGPT 拒绝了这个账号：订阅方案可能不含生图，或所在地区不支持",
                    "ChatGPT refused this account. Your plan may not include creating images, or your region may not be supported."
                ),
            }
            .into(),
            true,
        ),
        500..=599 => failed(Text::new(
            "OpenAI 暂时出错，稍后再重试",
            "OpenAI is having a problem. Try again later."
        ).into(), true),
        _ => {
            let name = [&e.param, &e.code, &e.kind]
                .into_iter()
                .find(|s| plain_name(s));
            let what = || called(status, name.map(|n| &**n));
            match lane {
                Lane::Key | Lane::Gemini => {
                    failed(Spoken::of(|| trf!(
                        "OpenAI 不接受这个请求（{}）",
                        "OpenAI didn’t accept this request ({}).",
                        what()
                    )), false)
                }
                // With a key it goes another way, which this says nothing about.
                Lane::Account => failed(
                    Spoken::of(|| trf!(
                        "ChatGPT 不接受这个请求（{}）：可能是 {MOVED}",
                        "ChatGPT didn’t accept this request ({}). {MOVED}",
                        what()
                    )),
                    true,
                ),
            }
        }
    }
}

/// A field name or code as OpenAI writes them; anything else is not shown.
fn plain_name(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'[' | b']' | b'-'))
}

/// A model OpenAI turns on per organization or project, refused as such.
fn gated(status: u16, e: &Upstream) -> bool {
    let text = e.message.to_ascii_lowercase();
    e.param == "model"
        && (status == 403
            || status == 400
                && [
                    "not enabled",
                    "not available",
                    "access",
                    "preview",
                    "not supported for this",
                ]
                .iter()
                .any(|w| text.contains(w)))
}

#[derive(Debug, PartialEq, Eq)]
enum Limit {
    Passing,
    Spent,
    Unknown,
}

/// Wording of the caps no short wait clears. Looked for first, so mixed wording is never tried again.
const SPENT: [&str; 22] = [
    "5 hour",
    "5-hour",
    "usage limit",
    "usage cap",
    "quota",
    "billing limit",
    "hard limit",
    "spending",
    "spend limit",
    "insufficient credit",
    "credit exhausted",
    "credits exhausted",
    "credit depleted",
    "credits depleted",
    "credit balance",
    "credits balance",
    "out of credits",
    "plan limit",
    "monthly",
    "weekly",
    "daily",
    "per day",
];
const PASSING: [&str; 6] = [
    "rate limit",
    "slow down",
    " per min",
    "per minute",
    "try again in",
    "too many requests",
];

fn limit(e: &Upstream, headers: &[Header], hint: Option<u64>) -> Limit {
    let text = format!("{} {} {}", e.message, e.code, e.kind)
        .to_ascii_lowercase()
        .replace('_', " ");
    if SPENT.iter().any(|w| text.contains(w)) {
        return Limit::Spent;
    }
    if header(headers, "x-should-retry").is_some_and(|v| v.trim().eq_ignore_ascii_case("false")) {
        return Limit::Unknown;
    }
    // Without words, a wait that fits one retry is a per-minute limit; a longer one points at a cap not named.
    if PASSING.iter().any(|w| text.contains(w)) || hint.is_some_and(|ms| ms <= MAX_DELAY) {
        return Limit::Passing;
    }
    Limit::Unknown
}

pub fn header<'a>(headers: &'a [Header], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
}

/// `Retry-After-Ms`, or `Retry-After` in seconds, in milliseconds.
fn retry_after(headers: &[Header]) -> Option<u64> {
    let number =
        |name: &str, unit: f64| header(headers, name).and_then(|v| milliseconds(v.trim(), unit));
    number("retry-after-ms", 1.0).or_else(|| number("retry-after", 1_000.0))
}

fn milliseconds(number: &str, unit: f64) -> Option<u64> {
    let n: f64 = number.parse().ok()?;
    (n.is_finite() && n >= 0.0).then(|| (n * unit).ceil().min(86_400_000.0) as u64)
}

/// The wait a message names.
#[derive(Debug, PartialEq, Eq)]
enum Named {
    Nothing,
    /// In milliseconds.
    Wait(u64),
    /// One is named, in words not understood.
    Unclear,
}

/// "Please try again in 7.5s", "in 820ms", "in 2 seconds", "in 1m30s", "in 1 minute and 30 seconds"; Google's "Please
/// retry in 12.3s."
fn retry_hint(message: &str) -> Named {
    let text = message.to_ascii_lowercase();
    let after = |words: &str| text.split_once(words);
    match after("try again in").or_else(|| after("retry in")) {
        None => Named::Nothing,
        Some((_, rest)) => span(rest).map_or(Named::Unclear, Named::Wait),
    }
}

/// The numbers with units `text` starts with, together in milliseconds; none when there is none or one is not known.
fn span(text: &str) -> Option<u64> {
    let mut rest = text.trim_start();
    let mut total = 0_u64;
    loop {
        let end = rest
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(rest.len());
        let (number, after) = rest.split_at(end);
        let after = after.trim_start();
        let end = after
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(after.len());
        let (unit, after) = after.split_at(end);
        let unit = match unit {
            "ms" | "millisecond" | "milliseconds" => 1.0,
            "s" | "sec" | "secs" | "second" | "seconds" => 1_000.0,
            "m" | "min" | "mins" | "minute" | "minutes" => 60_000.0,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3_600_000.0,
            "d" | "day" | "days" => 86_400_000.0,
            _ => return None,
        };
        total += milliseconds(number, unit)?;
        let next = after.trim_start_matches([' ', ',']);
        let next = next.strip_prefix("and ").unwrap_or(next).trim_start();
        if !next.starts_with(|c: char| c.is_ascii_digit()) {
            return Some(total);
        }
        rest = next;
    }
}

/// Retries of one picture after a per-minute limit.
pub const MAX_RETRIES: u32 = 5;
const BASE_DELAY: u64 = 8_000;
/// The longest wait of our own, and the longest one that is taken for a per-minute limit's when nothing else says so.
const MAX_DELAY: u64 = 45_000;
/// All the waits of one picture together, in seconds.
const MAX_TOTAL_DELAY: u32 = 120;

/// How long to wait before retry number `attempt` (from 1), in whole seconds as the host counts them, or none once
/// the picture's retries or its waiting time (`waited`, in seconds) are used up. A real hint (a second or more) wins
/// over the backoff of ours and is never cut short: one longer than the time left ends the retries. The pictures
/// that wait at the same time are spread (`place` of `of`): later only
/// than a hint, around our own backoff.
pub fn delay(attempt: u32, waited: u32, hint: Option<u64>, place: usize, of: usize) -> Option<u32> {
    if attempt > MAX_RETRIES {
        return None;
    }
    let left = MAX_TOTAL_DELAY.saturating_sub(waited);
    let spread = place as f64 / of.max(1) as f64;
    let seconds = |ms: f64| (ms / 1_000.0).ceil() as u32;
    match hint {
        Some(ms) if ms >= 1_000 => (seconds(ms as f64) <= left)
            .then(|| seconds(ms as f64 * (1.0 + 0.2 * spread)).min(left)),
        _ => {
            let backoff = (BASE_DELAY * u64::from(attempt.max(1))) as f64 * (0.8 + 0.4 * spread);
            Some(seconds(backoff.min(MAX_DELAY as f64))).filter(|wait| *wait <= left)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refusal(status: u16, headers: &[Header], body: &[u8]) -> Refusal {
        super::refusal(Lane::Key, status, headers, body)
    }

    fn request(prompt: &str, p: &Params, r: &[(Format, &[u8])]) -> (&'static str, Vec<u8>) {
        super::request(Lane::Key, prompt, p, r, More::default())
    }

    fn gemini(size: &str, quality: &str) -> Params {
        Params {
            model: GEMINI_MODELS[0].0.into(),
            size: size.into(),
            quality: quality.into(),
        }
    }

    #[test]
    fn gemini_is_asked_for_one_picture_and_keeps_nothing() {
        let ask = |p: &Params, r: &[(Format, &[u8])]| {
            let (url, body) = super::request(Lane::Gemini, "一只\"猫\"", p, r, More::default());
            assert_eq!(url, INTERACTIONS);
            serde_json::from_slice::<Value>(&body).unwrap()
        };
        assert_eq!(
            ask(&gemini("auto", "1K"), &[]),
            json!({
                "model": "gemini-nano-banana-3",
                "input": [{"type": "text", "text": "一只\"猫\""}],
                "response_format": {"type": "image", "mime_type": "image/png", "image_size": "1K"},
                "store": false,
            })
        );
        let body = ask(
            &gemini("16:9", "4K"),
            &[(Format::Webp, b"abc"), (Format::Jpeg, b"de")],
        );
        assert_eq!(
            body["response_format"],
            json!({"type": "image", "mime_type": "image/jpeg", "image_size": "4K", "aspect_ratio": "16:9"})
        );
        assert_eq!(
            body["input"],
            json!([
                {"type": "image", "mime_type": "image/webp", "data": "YWJj"},
                {"type": "image", "mime_type": "image/jpeg", "data": "ZGU="},
                {"type": "text", "text": "一只\"猫\""},
            ])
        );
        let sent = headers(&Auth::Gemini("AIza-x".into()));
        assert_eq!(header(&sent, "x-goog-api-key"), Some("AIza-x"));
        assert_eq!(header(&sent, "authorization"), None);
    }

    #[test]
    fn what_is_painted_and_a_clear_background_are_asked_for_in_each_service_s_way() {
        let more = More {
            clear: true,
            mask: Some((Format::Png, b"abc")),
        };
        let two: [(Format, &[u8]); 2] = [(Format::Png, b"de"), (Format::Jpeg, b"de")];
        let ask = |lane, p: &Params| {
            let (_, body) = super::request(lane, "猫", p, &two, more);
            serde_json::from_slice::<Value>(&body).unwrap()
        };
        for lane in [Lane::Key, Lane::Account] {
            let body = ask(lane, &Settings::default().params(lane));
            assert_eq!(body["background"], "transparent");
            assert_eq!(body["output_format"], "png");
            let mask = "data:image/png;base64,YWJj";
            let pictures = body["images"].as_array().unwrap();
            let told = body["prompt"].as_str().unwrap().contains("magenta");
            if lane == Lane::Key {
                assert_eq!(body["mask"]["image_url"], mask);
                assert_eq!((pictures.len(), told), (2, false));
            } else {
                assert!(body["mask"].is_null(), "it is not looked at there");
                assert_eq!((pictures.len(), told), (3, true));
                assert_eq!(pictures[2]["image_url"], mask);
            }
        }
        let p = gemini("auto", "4K");
        assert!(p.can());
        let body = ask(Lane::Gemini, &p);
        let format = &body["response_format"];
        assert_eq!(format["background"], "transparent");
        assert_eq!(format["mime_type"], "image/png", "a JPEG has no background");
        let is = |n: usize| body["input"][n]["annotations"][0]["reference_type"].as_str();
        assert_eq!(
            [is(0), is(1), is(2)],
            [Some("base_image"), Some("mask"), None]
        );
        assert_eq!(body["input"][3]["type"], "text");
    }

    #[test]
    fn gemini_s_last_picture_is_taken_or_its_reason_said() {
        let made = |body: Value| super::made(Lane::Gemini, body.to_string().as_bytes(), Some(9));
        let image = |data: &str| json!({"type": "image", "mime_type": "image/png", "data": data});
        let answer = json!({"status": "completed", "created": "2025-12-04T15:01:45Z", "steps": [
            {"type": "thought", "signature": "x", "summary": [image("ZGU=")]},
            {"type": "model_output", "content": [image("ZGU="), {"type": "text", "text": "猫"}, image("YWJj")]},
            {"type": "model_output", "content": [{"type": "text", "text": "好了"}]},
        ]});
        assert_eq!(
            made(answer),
            Ok(Made {
                bytes: b"abc".to_vec(),
                created: Some(9)
            })
        );
        let words = json!({"steps": [{"type": "model_output", "content": [{"type": "text", "text": "I can't\ndraw that."}]}]});
        let (why, again) = made(words).unwrap_err();
        assert!(why.contains("「I can't draw that.」") && again, "{why}");
        let unsafe_one =
            json!({"status": "failed", "errors": [{"code": "image_safety", "message": "x"}]});
        assert_eq!(made(unsafe_one), Err((BLOCKED.into(), false)));
        let said_second =
            json!({"status": "failed", "errors": [{"code": "internal"}, {"code": "image_safety"}]});
        assert_eq!(made(said_second), Err((BLOCKED.into(), false)));
        let drafts = json!([{"type": "model_output", "content": [image("ZGU=")]}]);
        let after_a_draft =
            json!({"status": "failed", "errors": [{"code": "image_safety"}], "steps": drafts});
        assert_eq!(made(after_a_draft), Err((BLOCKED.into(), false)));
        let failed = made(json!({"status": "failed", "steps": drafts})).unwrap_err();
        assert!(failed.0.contains("没有图片") && failed.1);
        for empty in [json!({}), json!([])] {
            assert!(made(empty).unwrap_err().0.contains("没有图片"));
        }
        for last in [image("?"), json!({"type": "image"})] {
            let draft_first =
                json!({"steps": [{"type": "model_output", "content": [image("ZGU="), last]}]});
            let (why, again) = made(draft_first).unwrap_err();
            assert!(
                why.contains("读不出来") && again,
                "never the draft before it: {why}"
            );
        }
    }

    #[test]
    fn gemini_s_refusals_say_what_to_do() {
        for (body, expected) in [
            (
                r#"[{"error":{"code":400,"message":"API key not valid."}}]"#,
                "密钥无效",
            ),
            (
                r#"[{"error":{"code":400,"status":"FAILED_PRECONDITION"}}]"#,
                "开通付费",
            ),
        ] {
            let result = super::refusal(Lane::Gemini, 400, &[], body.as_bytes());
            assert!(
                matches!(result, Refusal::Failed { why, again: true } if why.contains(expected))
            );
        }
        let ask = |status: u16, code: &str, message: &str| {
            let body = json!({"error": {"code": code, "message": message}}).to_string();
            super::refusal(Lane::Gemini, status, &[], body.as_bytes())
        };
        for (status, code, message, said, again) in [
            (400, "failed_precondition", "", "开通付费", true),
            (
                400,
                "invalid_request",
                "API key not valid. Please pass a valid API key.",
                "密钥无效",
                true,
            ),
            (
                400,
                "parameter_unknown",
                "sk-1",
                "400，parameter_unknown",
                false,
            ),
            (400, "safety", "", "审查", false),
            (401, "authentication", "AIza-1", "一分钟", true),
            (402, "payment_required", "", "余额", true),
            (403, "permission_denied", "", "地区", true),
            (404, "model_not_found", "", "模型", false),
            (
                429,
                "quota_exceeded",
                "Please retry in 9s.",
                "今天的额度",
                true,
            ),
            (
                429,
                "rate_limit_exceeded",
                "Quota exceeded, limit: 0",
                "开通付费",
                true,
            ),
            (500, "api_error", "", "稍后", true),
            (504, "deadline_exceeded", "", "太久", true),
        ] {
            let Refusal::Failed { why, again: a } = ask(status, code, message) else {
                panic!("{code}")
            };
            assert!(why.contains(said) && a == again, "{code}: {why}");
            assert!(!why.contains("AIza") && !why.contains("sk-"), "{why}");
        }
        assert_eq!(
            ask(
                429,
                "rate_limit_exceeded",
                "You exceeded your current quota. Please retry in 12.3s."
            ),
            Refusal::Busy { hint: Some(12_300) }
        );
        assert_eq!(
            ask(429, "too_many_requests", ""),
            Refusal::Busy { hint: None }
        );
        // The older form, from before the request reaches the models.
        let body = br#"{"error":{"code":429,"status":"RESOURCE_EXHAUSTED","message":"Quota exceeded for requests per day"}}"#;
        assert!(matches!(
            super::refusal(Lane::Gemini, 429, &[], body),
            Refusal::Failed { again: true, .. }
        ));
    }

    #[test]
    fn a_shape_is_one_the_service_has_and_comes_back_when_it_does() {
        let mut s = Settings {
            shape: "4:3".into(),
            ..Settings::default()
        };
        assert_eq!(s.params(Lane::Gemini).size, "4:3");
        assert_eq!(s.params(Lane::Key).size, "1536x1024");
        assert_eq!(s.shape(Lane::Account).ratio, "3:2");
        for lane in [Lane::Account, Lane::Key, Lane::Gemini] {
            for shape in shapes(lane) {
                s.shape = shape.ratio.into();
                assert_eq!(s.shape(lane).ratio, shape.ratio);
                let p = s.params(lane);
                let mut back = Settings::default();
                back.take(&p.model, &p.size, &p.quality);
                assert_eq!(back.shape, shape.ratio, "read back from a picture");
            }
        }
        // The subscription's quality and the key's are each their own.
        let mut each = Settings::default();
        each.take(ACCOUNT_MODEL, "", "high");
        each.take(MODELS[0].0, "", "low");
        assert_eq!(
            [Lane::Account, Lane::Key].map(|lane| each.params(lane).quality),
            ["high", "low"]
        );
        // A picture's settings go to its own service; the other's stay.
        s.take(GEMINI_MODELS[1].0, "gone", "2K");
        assert_eq!(
            (s.gemini_model.as_str(), s.resolution.as_str()),
            (GEMINI_MODELS[1].0, "2K")
        );
        assert_eq!(
            (s.model.as_str(), s.quality.as_str()),
            (MODELS[0].0, "auto")
        );
        for (model, _) in GEMINI_MODELS {
            for (resolution, _) in RESOLUTIONS {
                let p = Params {
                    model: model.into(),
                    size: "auto".into(),
                    quality: resolution.into(),
                };
                assert!(price(&p).is_some(), "{p:?}");
            }
        }
    }

    #[test]
    fn a_subscription_is_asked_in_its_own_way() {
        let p = |size: &str, quality: &str| Params {
            model: MODELS[0].0.into(),
            size: size.into(),
            quality: quality.into(),
        };
        let ask = |p: &Params, r: &[(Format, &[u8])]| {
            let (url, body) = super::request(Lane::Account, "一只猫", p, r, More::default());
            (url, serde_json::from_slice::<Value>(&body).unwrap())
        };
        assert_eq!(
            ask(&p("auto", "auto"), &[]),
            (
                ACCOUNT_GENERATIONS,
                json!({"model": "gpt-image-2", "prompt": "一只猫", "n": 1})
            )
        );
        let (url, body) = ask(&p("1024x1536", "high"), &[(Format::Png, b"abc")]);
        assert_eq!(url, ACCOUNT_EDITS);
        assert_eq!(
            (&body["size"], &body["quality"], &body["images"]),
            (
                &json!("1024x1536"),
                &json!("high"),
                &json!([{"image_url": "data:image/png;base64,YWJj"}])
            )
        );
        let prompt = body["prompt"].as_str().unwrap();
        assert!(
            prompt.starts_with("一只猫\n") && prompt.contains("portrait, 1024x1536"),
            "{prompt}"
        );
        for (size, shape) in [("1024x1024", "square, "), ("1536x1024", "landscape, ")] {
            assert!(sized("x", size).contains(shape));
        }
        let full = "长".repeat(MAX_PROMPT);
        assert_eq!(sized(&full, "1024x1024"), full);
    }

    #[test]
    fn a_subscription_used_up_says_until_when() {
        let why = |status: u16, body: &str| match super::refusal(
            Lane::Account,
            status,
            &[],
            body.as_bytes(),
        ) {
            Refusal::Failed { why, .. } => why.to_string(),
            busy => format!("{busy:?}"),
        };
        for (left, said) in [
            (",\"resets_in_seconds\":90", "2 分钟"),
            (",\"resets_in_seconds\":7201", "3 小时"),
            (",\"resets_in_seconds\":400000", "5 天"),
            ("", "过几小时"),
        ] {
            let body = format!(
                "{{\"error\":{{\"type\":\"usage_limit_reached\",\"message\":\"The usage limit has been reached\"{left}}}}}"
            );
            let why = why(429, &body);
            assert!(why.contains("订阅") && why.contains(said), "{why}");
        }
        assert!(why(403, "<html>").contains("ChatGPT"));
        assert!(why(404, r#"{"detail":"Not Found"}"#).contains("ChatGPT"));
        assert_eq!(
            super::refusal(
                Lane::Account,
                429,
                &[],
                r#"{"detail":"Rate limit reached. Please try again in 7.5s"}"#.as_bytes()
            ),
            Refusal::Busy { hint: Some(7_500) }
        );
    }

    fn error(message: &str, code: &str, kind: &str, param: &str) -> Vec<u8> {
        json!({"error": {"message": message, "code": code, "type": kind, "param": param}})
            .to_string()
            .into_bytes()
    }

    fn h(name: &str, value: &str) -> Vec<Header> {
        vec![Header {
            name: name.into(),
            value: value.into(),
        }]
    }

    #[test]
    fn a_prompt_alone_is_a_generation_and_pictures_make_it_an_edit() {
        let p = Params {
            model: "m".into(),
            size: "1024x1536".into(),
            quality: "low".into(),
        };
        let (url, body) = request("一只\"猫\"", &p, &[]);
        assert_eq!(url, "https://api.openai.com/v1/images/generations");
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            v,
            json!({"model": "m", "prompt": "一只\"猫\"", "size": "1024x1536", "quality": "low", "output_format": "png"})
        );
        let (url, body) = request("x", &p, &[(Format::Png, b"abc"), (Format::Jpeg, b"de")]);
        assert_eq!(url, "https://api.openai.com/v1/images/edits");
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            v["images"],
            json!([{"image_url": "data:image/png;base64,YWJj"}, {"image_url": "data:image/jpeg;base64,ZGU="}])
        );
        assert_eq!(v["prompt"], "x");
    }

    #[test]
    fn the_first_picture_of_an_answer_is_taken() {
        assert_eq!(
            first(br#"{"created":7,"data":[{"b64_json":"YWJj"}],"usage":{}}"#),
            Some(Made {
                bytes: b"abc".to_vec(),
                created: Some(7)
            })
        );
        assert_eq!(
            first(br#"{"data":[{"b64_json":"YWJj\/w=="}]}"#)
                .unwrap()
                .created,
            None,
            "escapes and a missing time are read"
        );
        for bad in [
            &br#"{"data":[]}"#[..],
            br#"{"data":[{}]}"#,
            br#"{"data":[{"b64_json":"?"}]}"#,
            b"<html>",
            b"",
        ] {
            assert_eq!(first(bad), None);
        }
    }

    #[test]
    fn the_format_is_told_from_the_first_bytes() {
        assert_eq!(Format::of(b"\x89PNG\r\n"), Some(Format::Png));
        assert_eq!(Format::of(&[0xff, 0xd8, 0xff, 0xe0]), Some(Format::Jpeg));
        assert_eq!(Format::of(b"RIFF\0\0\0\0WEBPVP8 "), Some(Format::Webp));
        assert_eq!(Format::of(b"RIFF\0\0\0\0WAVE"), None);
        assert_eq!(Format::of(b""), None);
    }

    #[test]
    fn a_per_minute_limit_is_waited_out_and_a_spent_account_is_not() {
        let e = error(
            "Rate limit reached for images per min: Limit 5, Used 5. Please try again in 12.5s.",
            "rate_limit_exceeded",
            "requests",
            "",
        );
        assert_eq!(refusal(429, &[], &e), Refusal::Busy { hint: Some(12_500) });
        assert_eq!(
            refusal(
                429,
                &h("Retry-After", "3"),
                &error("Slow down", "slow_down", "", "")
            ),
            Refusal::Busy { hint: Some(3_000) }
        );
        assert_eq!(
            refusal(429, &h("retry-after-ms", "820"), b""),
            Refusal::Busy { hint: Some(820) },
            "no words, a short wait"
        );
        // Two waits named: the longer one.
        let nine = error("Rate limit reached. Please try again in 9s", "", "", "");
        for (after, hint) in [("60", 60_000), ("2", 9_000)] {
            assert_eq!(
                refusal(429, &h("Retry-After", after), &nine),
                Refusal::Busy { hint: Some(hint) }
            );
        }
        // One not understood: the header's, or the person's to say.
        let vague = error(
            "Rate limit reached. Please try again in a while",
            "",
            "",
            "",
        );
        assert_eq!(
            refusal(429, &h("Retry-After", "7"), &vague),
            Refusal::Busy { hint: Some(7_000) }
        );
        assert!(matches!(
            refusal(429, &[], &vague),
            Refusal::Failed { again: true, .. }
        ));
        assert_eq!(
            refusal(
                429,
                &[],
                &error("Rate limit reached", "rate_limit_exceeded", "", "")
            ),
            Refusal::Busy { hint: None }
        );
        for spent in [
            error(
                "You exceeded your current quota, please check your plan and billing details.",
                "insufficient_quota",
                "insufficient_quota",
                "",
            ),
            error("", "credit_balance_exhausted", "", ""),
            error("", "project_spend_limit_exceeded", "", ""),
            error("", "organization_usage_limit_exceeded", "", ""),
            error(
                "Rate limit reached on images per day. Please try again in 9s",
                "rate_limit_exceeded",
                "",
                "",
            ),
        ] {
            let Refusal::Failed { why, .. } = refusal(429, &h("Retry-After", "1"), &spent) else {
                panic!("{}", String::from_utf8_lossy(&spent))
            };
            assert!(why.contains("额度"), "{why}");
        }
        for unknown in [
            refusal(429, &h("Retry-After", "3600"), b""),
            refusal(429, &[], b""),
            refusal(
                429,
                &h("x-should-retry", "false"),
                &error("Rate limit reached", "", "", ""),
            ),
        ] {
            assert!(
                matches!(unknown, Refusal::Failed { again: true, .. }),
                "{unknown:?}"
            );
        }
    }

    #[test]
    fn a_refusal_says_what_to_do_and_never_repeats_openai_s_prose() {
        let said = |status, body: Vec<u8>| match refusal(status, &[], &body) {
            Refusal::Failed { why, again } => (why.to_string(), again),
            r => panic!("{r:?}"),
        };
        let (why, again) = said(
            401,
            error(
                "Incorrect API key provided: sk-abc***xyz.",
                "invalid_api_key",
                "invalid_request_error",
                "",
            ),
        );
        assert!(why.contains("密钥无效") && again && !why.contains("sk-"));
        assert!(said(404, error("", "model_not_found", "", ""))
            .0
            .contains("模型"));
        assert!(said(
            400,
            error(
                "This model is not available to your project",
                "",
                "invalid_request_error",
                "model"
            )
        )
        .0
        .contains("模型"));
        assert!(!said(400, error("", "moderation_blocked", "", "")).1);
        assert!(said(503, b"<html>".to_vec()).1);
        assert_eq!(
            said(
                400,
                error(
                    "Invalid size sk-1",
                    "invalid_value",
                    "invalid_request_error",
                    "size"
                )
            ),
            ("OpenAI 不接受这个请求（400，size）".into(), false)
        );
        assert_eq!(
            said(418, error("", "<b>", "", "")).0,
            "OpenAI 不接受这个请求（418）"
        );
    }

    #[test]
    fn every_refusal_is_in_english_too() {
        let codes = [
            "",
            "insufficient_quota",
            "moderation_blocked",
            "billing_hard_limit_reached",
            "invalid_image_format",
            "model_not_found",
            "safety",
            "image_safety",
            "FAILED_PRECONDITION",
            "usage_limit_reached",
            "org_not_verified",
        ];
        lang::with(lang::Lang::En, || {
            for lane in [Lane::Account, Lane::Key, Lane::Gemini] {
                for status in [400, 401, 402, 403, 404, 413, 422, 429, 500, 503, 504] {
                    for code in codes {
                        let error = json!({"code": code, "message": "x", "type": code});
                        let body = json!({ "error": error }).to_string();
                        if let Refusal::Failed { why, .. } =
                            super::refusal(lane, status, &[], body.as_bytes())
                        {
                            assert!(!lang::has_chinese(&why), "{why}");
                            assert!(why.ends_with('.'), "{why}");
                        }
                    }
                }
                let (why, _) = made(lane, b"{}", None).unwrap_err();
                assert!(!lang::has_chinese(&why) && why.ends_with('.'), "{why}");
            }
            let [minute, hours, days] = [60, 7_300, 400_000].map(resets);
            assert_eq!(minute, "It resets in about 1 minute.");
            for said in [&hours, &days] {
                assert!(!lang::has_chinese(said), "{said}");
            }
            assert!(hours.contains(" hours"), "{hours}");
            assert!(days.contains(" days"), "{days}");
        });
    }

    #[test]
    fn waits_follow_the_hint_spread_a_batch_and_end() {
        assert_eq!(delay(1, 0, Some(10_000), 0, 8), Some(10));
        assert_eq!(
            delay(1, 0, Some(10_000), 4, 8),
            Some(11),
            "later than the hint, never sooner"
        );
        assert_eq!(
            delay(1, 0, Some(500), 0, 8),
            Some(7),
            "a hint under a second is not a real one"
        );
        assert_eq!(delay(2, 0, None, 4, 8), Some(16));
        assert_eq!(
            delay(1, 0, Some(60_000), 0, 1),
            Some(60),
            "a minute asked for is a minute waited"
        );
        assert_eq!(
            delay(1, 0, Some(115_000), 7, 8),
            Some(120),
            "spread no further than the time there is"
        );
        assert_eq!(
            delay(1, 0, Some(121_000), 0, 1),
            None,
            "longer than there is: not tried early instead"
        );
        assert_eq!(
            delay(4, 100, Some(30_000), 0, 1),
            None,
            "the waits together have an end"
        );
        // What the host waits is what is counted, to the second.
        let mut waited = 0;
        for (n, hint) in [(1, 40_100), (2, 40_100), (3, 38_000)] {
            waited += delay(n, waited, Some(hint), 0, 1).unwrap();
        }
        assert_eq!((waited, delay(4, waited, Some(1_000), 0, 1)), (120, None));
        assert_eq!(delay(MAX_RETRIES + 1, 0, None, 0, 1), None);
    }

    #[test]
    fn a_hint_is_read_with_all_its_parts() {
        for (hint, ms) in [
            ("820ms.", 820),
            ("2 seconds", 2_000),
            ("7.5s. Visit the site", 7_500),
            ("1m30s", 90_000),
            ("6m0s.", 360_000),
            ("1 minute and 30 seconds", 90_000),
            ("1 minute, 5 seconds.", 65_000),
            ("1h2m3.5s", 3_723_500),
        ] {
            assert_eq!(
                retry_hint(&format!("Please try again in {hint}")),
                Named::Wait(ms),
                "{hint}"
            );
        }
        for hint in ["..s", "", "a moment", "1m30", "2 fortnights", "1m 3 weeks"] {
            assert_eq!(
                retry_hint(&format!("try again in {hint}")),
                Named::Unclear,
                "{hint}"
            );
        }
        assert_eq!(retry_hint("later"), Named::Nothing);
    }
}
