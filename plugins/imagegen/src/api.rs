//! OpenAI's Image API as this plug-in uses it: the request body, the answer, and what an error means.
//!
//! Ported from ima2-gen (<https://github.com/lidge-ai/ima2-gen>, commit 37592256f03469cb8ee1065ebca2764ef20a125b):
//! `lib/providers/adapters/openaiImagesApi.ts` (the body), `lib/imagesApiTransport.ts` (the answer, features OpenAI
//! turns on per organization), `lib/oauthRateLimit.ts` (which limits a short wait clears, and how long to wait) and
//! `lib/refs.ts` (the format from the first bytes).
//! Copyright (c) 2026 Jun. MIT licence, see `LICENSE-ima2` beside this crate's `Cargo.toml`.

use std::borrow::Cow;

use ft_plugin_guest::core::protocol::Header;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::base64;

const GENERATIONS: &str = "https://api.openai.com/v1/images/generations";
const EDITS: &str = "https://api.openai.com/v1/images/edits";

/// Characters in a prompt, by OpenAI's reference.
pub const MAX_PROMPT: usize = 32_000;

/// The models offered, by OpenAI's name and by what the panel calls them. The first is the default.
pub const MODELS: [(&str, &str); 2] = [
    ("gpt-image-2.6-flare", "快速"),
    ("gpt-image-2.6-sunburst", "精细"),
];
pub const SIZES: [(&str, &str); 6] = [
    ("auto", "自动"),
    ("1024x1024", "方形 1024×1024"),
    ("1536x1024", "横 1536×1024"),
    ("1024x1536", "竖 1024×1536"),
    ("2048x1152", "宽屏 2048×1152"),
    ("1152x2048", "手机 1152×2048"),
];
pub const QUALITIES: [(&str, &str); 4] = [
    ("auto", "自动"),
    ("low", "低"),
    ("medium", "中"),
    ("high", "高"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Params {
    pub model: String,
    pub size: String,
    pub quality: String,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            model: MODELS[0].0.into(),
            size: SIZES[0].0.into(),
            quality: QUALITIES[0].0.into(),
        }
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

/// The address and the JSON body for one picture: `generations` without reference pictures, `edits` with them (each
/// as a data URL; the first is the one edited).
pub fn request(
    prompt: &str,
    params: &Params,
    references: &[(Format, &[u8])],
) -> (&'static str, Vec<u8>) {
    let fields = json!({
        "model": params.model,
        "prompt": prompt,
        "size": params.size,
        "quality": params.quality,
        "output_format": "png",
    });
    let mut body = fields.to_string();
    if references.is_empty() {
        return (GENERATIONS, body.into_bytes());
    }
    // The pictures are appended by hand, so each is encoded once, straight into the body.
    body.reserve(references.iter().map(|(_, b)| b.len() / 3 * 4 + 64).sum());
    body.pop();
    body.push_str(",\"images\":[");
    for (i, (format, bytes)) in references.iter().enumerate() {
        if i > 0 {
            body.push(',');
        }
        body.push_str("{\"image_url\":\"data:");
        body.push_str(format.mime());
        body.push_str(";base64,");
        base64::encode_into(bytes, &mut body);
        body.push_str("\"}");
    }
    body.push_str("]}");
    (EDITS, body.into_bytes())
}

pub fn headers(key: &str) -> Vec<Header> {
    vec![
        Header {
            name: "Content-Type".into(),
            value: "application/json".into(),
        },
        Header {
            name: "Authorization".into(),
            value: format!("Bearer {key}"),
        },
    ]
}

/// One picture OpenAI sent.
#[derive(Debug, PartialEq, Eq)]
pub struct Made {
    pub bytes: Vec<u8>,
    /// Unix seconds, OpenAI's clock: the sandbox has none.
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

/// The first picture of a 200 answer, or none: not the JSON it should be, no picture in it, or not base64.
pub fn made(body: &[u8]) -> Option<Made> {
    let answer: Answer = serde_json::from_slice(body).ok()?;
    let picture = answer.data.iter().find(|d| !d.b64_json.is_empty())?;
    Some(Made {
        bytes: base64::decode(&picture.b64_json)?,
        created: answer.created,
    })
}

/// What a refused request comes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A per-minute limit: the same request, sent again after the wait OpenAI named (in milliseconds) or one of ours.
    /// Nothing was made and nothing is charged.
    Busy { hint: Option<u64> },
    /// `again` when the same request may do better later or with another key.
    Failed { why: String, again: bool },
}

#[derive(Default)]
struct Upstream {
    message: String,
    code: String,
    kind: String,
    param: String,
}

fn upstream(body: &[u8]) -> Upstream {
    let value: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let field = |name: &str| {
        value["error"][name]
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    Upstream {
        message: field("message"),
        code: field("code"),
        kind: field("type"),
        param: field("param"),
    }
}

/// What a status other than 200 means, in the person's words. OpenAI's own prose is read but never shown: it can hold
/// part of the key.
pub fn refusal(status: u16, headers: &[Header], body: &[u8]) -> Refusal {
    let e = upstream(body);
    let failed = |why: String, again: bool| Refusal::Failed { why, again };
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
                "OpenAI 账户的额度或用量上限已用完，到 OpenAI 后台查看".into(),
                true,
            ),
            _ => failed("OpenAI 说请求太多，过一会儿再重试".into(), true),
        };
    }
    if matches!(
        e.code.as_str(),
        "moderation_blocked" | "content_policy_violation"
    ) {
        return failed(
            "被 OpenAI 的内容审查拦下，改一改提示词或参考图".into(),
            false,
        );
    }
    if status == 404 || e.code == "model_not_found" || gated(status, &e) {
        return failed(
            "这个密钥用不了选的模型：组织可能还没验证或没开通，可以换一个模型".into(),
            false,
        );
    }
    match status {
        401 => failed("OpenAI 说这个密钥无效，更换密钥后再重试".into(), true),
        403 => failed(
            "OpenAI 拒绝了这个密钥：权限不够，或所在地区不支持".into(),
            true,
        ),
        500..=599 => failed("OpenAI 暂时出错，稍后再重试".into(), true),
        _ => {
            let name = [&e.param, &e.code, &e.kind]
                .into_iter()
                .find(|s| plain_name(s));
            failed(
                format!(
                    "OpenAI 不接受这个请求（{status}{}）",
                    name.map(|n| format!("，{n}")).unwrap_or_default()
                ),
                false,
            )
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
const SPENT: [&str; 21] = [
    "usage limit",
    "usage cap",
    "quota",
    "billing limit",
    "billing hard limit",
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

/// "Please try again in 7.5s", "in 820ms", "in 2 seconds", "in 1m30s", "in 1 minute and 30 seconds".
fn retry_hint(message: &str) -> Named {
    let text = message.to_ascii_lowercase();
    match text.split_once("try again in") {
        None => Named::Nothing,
        Some((_, rest)) => span(rest).map_or(Named::Unclear, Named::Wait),
    }
}

/// The numbers with units `text` starts with, together in milliseconds; none when there is none or one is not known.
fn span(text: &str) -> Option<u64> {
    let mut rest = text.trim_start();
    let mut total = None;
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
        let sum = total.unwrap_or(0) + milliseconds(number, unit)?;
        total = Some(sum);
        let next = after.trim_start_matches([' ', ',']);
        let next = next.strip_prefix("and ").unwrap_or(next).trim_start();
        if !next.starts_with(|c: char| c.is_ascii_digit()) {
            return total;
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
/// over the backoff of ours and is never cut short: one longer than the time left ends the retries. The sandbox has
/// no randomness, so the pictures of one batch are spread by their place in it (`place` of `of`) instead: later only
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
            made(br#"{"created":7,"data":[{"b64_json":"YWJj"}],"usage":{}}"#),
            Some(Made {
                bytes: b"abc".to_vec(),
                created: Some(7)
            })
        );
        assert_eq!(
            made(br#"{"data":[{"b64_json":"YWJj\/w=="}]}"#)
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
            assert_eq!(made(bad), None);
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
            Refusal::Failed { why, again } => (why, again),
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
