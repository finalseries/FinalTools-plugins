//! Signing in with a ChatGPT account: the device sign-in (a code the person types on OpenAI's page), the tokens it
//! gives, and their renewal. The sign-in of the Codex CLI is only read, and never renewed from here: a refresh token
//! is good for one use, so two programs with the same one sign each other out.
//!
//! Ported from ima2-gen (<https://github.com/lidge-ai/ima2-gen>, commit 37592256f03469cb8ee1065ebca2764ef20a125b):
//! `lib/chatgptLogin.ts` (the device sign-in), `lib/chatgptAuth.ts` (the account in the tokens) and
//! `lib/codexBackend/session.ts` (the renewal).
//! Copyright (c) 2026 Jun. MIT licence, see `LICENSE-ima2` beside this crate's `Cargo.toml`.

use ft_plugin_guest::core::protocol::{Header, MAX_HEADER};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{api, base64};

const CLIENT: &str = "app_EMoamEEZ73f0CkXaXp7hrann";
pub const USER_CODE: &str = "https://auth.openai.com/api/accounts/deviceauth/usercode";
pub const DEVICE_TOKEN: &str = "https://auth.openai.com/api/accounts/deviceauth/token";
pub const TOKEN: &str = "https://auth.openai.com/oauth/token";
const REDIRECT: &str = "https://auth.openai.com/deviceauth/callback";
/// Where the person types the code.
pub const PAGE: &str = "https://auth.openai.com/codex/device";
/// Seconds a code is good for.
pub const CODE_LIFE: u64 = 15 * 60;

/// A sign-in: what the requests carry, and what renews it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub access: String,
    pub refresh: String,
    pub account: String,
    /// The plan as OpenAI names it ("plus").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
}

impl Session {
    /// The plan as people know it.
    pub fn plan_name(&self) -> Option<String> {
        let mut all = self.plan.as_deref()?.chars().take(24);
        let first = all.next().map(|c| c.to_ascii_uppercase());
        Some(first.into_iter().chain(all).collect())
    }
}

/// A code on its way to be typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    id: String,
    pub code: String,
    /// Seconds between two askings whether it was typed.
    pub interval: u32,
}

/// What asking after a code came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Poll {
    /// Not typed yet, or OpenAI could not say.
    Pending,
    /// Typed: the body of the request for the tokens.
    Granted(Vec<u8>),
    Refused,
}

pub fn json_headers() -> Vec<Header> {
    content_type("application/json")
}

pub fn form_headers() -> Vec<Header> {
    content_type("application/x-www-form-urlencoded")
}

fn content_type(value: &str) -> Vec<Header> {
    vec![Header {
        name: "Content-Type".into(),
        value: value.into(),
    }]
}

pub fn ask_code() -> Vec<u8> {
    json!({ "client_id": CLIENT }).to_string().into_bytes()
}

/// When an answer was sent, in Unix seconds: its `Date` ("Tue, 22 Dec 2026 02:37:28 GMT"), the clock a sign-in
/// goes by.
pub fn sent_at(headers: &[Header]) -> Option<u64> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut parts = api::header(headers, "date")?
        .split_ascii_whitespace()
        .skip(1);
    let day: u64 = parts.next()?.parse().ok()?;
    let month = parts.next()?;
    let month = MONTHS.iter().position(|m| *m == month)? as u64;
    let year: u64 = parts.next()?.parse().ok()?;
    let mut time = parts.next()?.split(':').map(|n| n.parse::<u64>().ok());
    let (h, m, s) = (time.next()??, time.next()??, time.next()??);
    if !(1..=31).contains(&day) || !(1970..=9999).contains(&year) || h > 23 || m > 59 || s > 60 {
        return None;
    }
    // Days since March of the year 0, so the leap day is a year's last.
    let (year, from_march) = if month < 2 {
        (year - 1, month + 10)
    } else {
        (year, month - 2)
    };
    let days =
        365 * year + year / 4 - year / 100 + year / 400 + (153 * from_march + 2) / 5 + day - 1;
    Some((days - 719_468) * 86_400 + h * 3_600 + m * 60 + s)
}

/// The code in a 200 answer to [`ask_code`].
pub fn device(body: &[u8]) -> Option<Device> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let code = some_text(&v["user_code"]).or_else(|| some_text(&v["usercode"]))?;
    // A number, or one in a string; anything else must not become asking without a pause.
    let interval = v["interval"]
        .as_f64()
        .or_else(|| v["interval"].as_str()?.trim().parse().ok())
        .filter(|s| s.is_finite() && *s > 0.0)
        .map_or(5, |s| s.ceil().clamp(1.0, 60.0) as u32);
    (code.len() <= 32 && code.bytes().all(|b| b.is_ascii_graphic())).then_some(Device {
        id: some_text(&v["device_auth_id"])?,
        code,
        interval,
    })
}

pub fn ask_after(device: &Device) -> Vec<u8> {
    json!({ "device_auth_id": device.id, "user_code": device.code })
        .to_string()
        .into_bytes()
}

/// 403 and 404 are how OpenAI says that the code was not typed yet.
pub fn poll(status: u16, body: &[u8]) -> Poll {
    match status {
        200 => granted(body).map_or(Poll::Refused, Poll::Granted),
        403 | 404 | 408 | 429 | 500..=599 => Poll::Pending,
        _ => Poll::Refused,
    }
}

fn granted(body: &[u8]) -> Option<Vec<u8>> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let form = [
        ("grant_type", "authorization_code"),
        ("client_id", CLIENT),
        ("code", v["authorization_code"].as_str()?),
        ("code_verifier", v["code_verifier"].as_str()?),
        ("redirect_uri", REDIRECT),
    ]
    .map(|(name, value)| format!("{name}={}", escaped(value)));
    Some(form.join("&").into_bytes())
}

/// Percent-encoded for a form.
fn escaped(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn ask_renewal(session: &Session) -> Vec<u8> {
    json!({
        "grant_type": "refresh_token",
        "refresh_token": session.refresh,
        "client_id": CLIENT,
    })
    .to_string()
    .into_bytes()
}

/// The tokens in a 200 answer; `before` is the session renewed, whose parts stay where the answer has none.
pub fn session(body: &[u8], before: Option<&Session>) -> Option<Session> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let access = some_text(&v["access_token"]).filter(|t| sendable(t))?;
    let tokens = [claims(v["id_token"].as_str()), claims(Some(&access))];
    let account = match before {
        Some(b) => b.account.clone(),
        None => tokens.iter().find_map(account).filter(|a| sendable(a))?,
    };
    Some(Session {
        refresh: some_text(&v["refresh_token"]).or_else(|| Some(before?.refresh.clone()))?,
        plan: tokens
            .iter()
            .find_map(|c| claim(c, "chatgpt_plan_type"))
            .or_else(|| before?.plan.clone()),
        access,
        account,
    })
}

/// The ChatGPT sign-in in Codex's `auth.json`, without what renews it: that is Codex's alone. None for a key.
pub fn of_codex(file: &[u8]) -> Option<Session> {
    let v: Value = serde_json::from_slice(file).ok()?;
    if v["auth_mode"]
        .as_str()
        .is_some_and(|mode| mode != "chatgpt")
    {
        return None;
    }
    let own = &v["tokens"];
    let access = some_text(&own["access_token"]).filter(|t| sendable(t))?;
    let tokens = [claims(own["id_token"].as_str()), claims(Some(&access))];
    Some(Session {
        refresh: String::new(),
        account: some_text(&own["account_id"])
            .or_else(|| tokens.iter().find_map(account))
            .filter(|a| sendable(a))?,
        plan: tokens.iter().find_map(|c| claim(c, "chatgpt_plan_type")),
        access,
    })
}

fn some_text(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(String::from)
}

/// Fit for a header after "Bearer ": the host stops a plug-in that sends one it does not take.
fn sendable(s: &str) -> bool {
    s.len() <= MAX_HEADER - 7 && s.bytes().all(|b| b.is_ascii_graphic())
}

/// What a token says of itself. Its signature is not looked at: this is read for the account's number and the plan's
/// name, and OpenAI checks the token.
fn claims(token: Option<&str>) -> Value {
    token
        .and_then(|t| base64::decode_url(t.split('.').nth(1)?))
        .and_then(|json| serde_json::from_slice(&json).ok())
        .unwrap_or(Value::Null)
}

/// A claim by its own name, or among OpenAI's.
fn claim(claims: &Value, name: &str) -> Option<String> {
    some_text(&claims[name]).or_else(|| some_text(&claims["https://api.openai.com/auth"][name]))
}

fn account(claims: &Value) -> Option<String> {
    claim(claims, "chatgpt_account_id").or_else(|| some_text(&claims["organizations"][0]["id"]))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A token as OpenAI makes them, with these claims.
    pub fn token(claims: &Value) -> String {
        let mut middle = String::new();
        base64::encode_into(claims.to_string().as_bytes(), &mut middle);
        let middle = middle.replace('+', "-").replace('/', "_");
        format!("e30.{}.c2ln", middle.trim_end_matches('='))
    }

    pub fn tokens(account: &str, access: &str, refresh: &str) -> Vec<u8> {
        let id = token(&json!({
            "email": "someone@example.com",
            "https://api.openai.com/auth": {
                "chatgpt_account_id": account,
                "chatgpt_plan_type": "plus",
            },
        }));
        json!({ "id_token": id, "access_token": access, "refresh_token": refresh })
            .to_string()
            .into_bytes()
    }

    #[test]
    fn a_code_is_read_with_its_pause() {
        let read = |interval: Value| {
            let body =
                json!({"device_auth_id": "d", "user_code": "ABCD-1234", "interval": interval});
            device(body.to_string().as_bytes()).unwrap().interval
        };
        for (interval, seconds) in [
            (json!("5"), 5),
            (json!(2.5), 3),
            (json!(0), 5),
            (json!(-1), 5),
            (json!("soon"), 5),
            (Value::Null, 5),
            (json!(9_999), 60),
        ] {
            assert_eq!(read(interval.clone()), seconds, "{interval}");
        }
        for bad in [
            json!({"user_code": "A"}),
            json!({"device_auth_id": "d"}),
            json!({"device_auth_id": "d", "user_code": "two\nlines"}),
            json!({"device_auth_id": "d", "user_code": "A".repeat(33)}),
        ] {
            assert_eq!(device(bad.to_string().as_bytes()), None, "{bad}");
        }
        assert_eq!(device(b"<html>"), None);
    }

    #[test]
    fn the_time_of_an_answer_is_read() {
        let at = |date: &str| {
            sent_at(&[Header {
                name: "Date".into(),
                value: date.into(),
            }])
        };
        for (date, seconds) in [
            ("Thu, 01 Jan 1970 00:00:00 GMT", 0),
            ("Tue, 29 Feb 2000 23:59:59 GMT", 951_868_799),
            ("Wed, 01 Mar 2000 00:00:00 GMT", 951_868_800),
            ("Tue, 22 Dec 2026 00:00:10 GMT", 1_797_897_610),
        ] {
            assert_eq!(at(date), Some(seconds), "{date}");
        }
        for bad in [
            "",
            "Tue, 22 Dec 2026",
            "Tue, 22 anF 2026 00:00:00 GMT",
            "Tue, 22 Dec 1 00:00:00 GMT",
            "Tue, 0 Dec 2026 00:00:00 GMT",
            "Tue, 22 Dec 2026 24:00:00 GMT",
        ] {
            assert_eq!(at(bad), None, "{bad}");
        }
        assert_eq!(sent_at(&[]), None);
    }

    #[test]
    fn a_code_not_typed_yet_is_waited_for() {
        for status in [403, 404, 429, 503] {
            assert_eq!(poll(status, b"{}"), Poll::Pending, "{status}");
        }
        for (status, body) in [(400, "{}"), (200, "{}"), (200, "x")] {
            assert_eq!(
                poll(status, body.as_bytes()),
                Poll::Refused,
                "{status} {body}"
            );
        }
        let Poll::Granted(form) = poll(
            200,
            br#"{"authorization_code":"a+b/c&d","code_verifier":"v~1"}"#,
        ) else {
            panic!()
        };
        assert_eq!(
            String::from_utf8(form).unwrap(),
            "grant_type=authorization_code&client_id=app_EMoamEEZ73f0CkXaXp7hrann&code=a%2Bb%2Fc%26d\
             &code_verifier=v~1&redirect_uri=https%3A%2F%2Fauth.openai.com%2Fdeviceauth%2Fcallback"
        );
    }

    #[test]
    fn codex_s_file_is_read_but_not_what_renews_it() {
        let auth = "https://api.openai.com/auth";
        let id = token(
            &json!({ auth: {"chatgpt_plan_type": "plus", "chatgpt_account_id": "in-token"} }),
        );
        let file = |mode: Value, account: Value| {
            let own = json!({"id_token": id, "access_token": "a", "refresh_token": "r", "account_id": account});
            json!({"auth_mode": mode, "OPENAI_API_KEY": "sk-1", "tokens": own}).to_string()
        };
        let read = |file: String| of_codex(file.as_bytes());
        let session = read(file(json!("chatgpt"), json!("acc"))).unwrap();
        assert_eq!((&*session.access, &*session.account), ("a", "acc"));
        assert_eq!(
            (&*session.refresh, session.plan.as_deref()),
            ("", Some("plus"))
        );
        // As older ones wrote it.
        assert_eq!(
            read(file(Value::Null, Value::Null)).unwrap().account,
            "in-token"
        );
        assert_eq!(read(file(json!("apikey"), json!("acc"))), None);
        assert_eq!(
            read(json!({"auth_mode": "chatgpt", "tokens": null}).to_string()),
            None
        );
        assert_eq!(read("nothing".into()), None);
    }

    #[test]
    fn a_session_is_read_and_renewed() {
        let first = session(&tokens("acc-1", "at-1", "rt-1"), None).unwrap();
        assert_eq!(
            first,
            Session {
                access: "at-1".into(),
                refresh: "rt-1".into(),
                account: "acc-1".into(),
                plan: Some("plus".into()),
            }
        );
        // A renewal may leave out what did not change.
        let renewed = session(br#"{"access_token":"at-2"}"#, Some(&first)).unwrap();
        assert_eq!(
            renewed,
            Session {
                access: "at-2".into(),
                ..first.clone()
            }
        );
        let renewed = session(&tokens("other", "at-3", "rt-3"), Some(&first)).unwrap();
        assert_eq!(
            (renewed.refresh.as_str(), renewed.account.as_str()),
            ("rt-3", "acc-1")
        );
        for claims in [
            json!({"chatgpt_account_id": "acc-2"}),
            json!({"organizations": [{"id": "acc-2"}]}),
        ] {
            let body = json!({"access_token": token(&claims), "refresh_token": "r"});
            let s = session(body.to_string().as_bytes(), None).unwrap();
            assert_eq!(s.account, "acc-2");
        }
        for bad in [
            tokens("acc", "", "rt"),
            tokens("acc", "at", ""),
            tokens("", "at", "rt"),
            tokens("acc", "a t", "rt"),
            tokens("acc", &"a".repeat(MAX_HEADER), "rt"),
            b"{}".to_vec(),
        ] {
            assert_eq!(session(&bad, None), None);
        }
    }
}
