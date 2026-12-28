//! Signing in with Google. The person does it in their own browser, where they mostly are signed in already, and only says
//! yes there; this program sees no password and no cookie. Google sends the browser back to an address of this computer that
//! is there for as long as that takes (OAuth 2 for desktop programs, with PKCE). What comes of it can read the person's lists
//! at YouTube, and nothing else.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::api::{Ask, Fetch, Wrong};
use crate::win;

const PAGE: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN: &str = "https://oauth2.googleapis.com/token";
const REVOKE: &str = "https://oauth2.googleapis.com/revoke";
const SCOPE: &str = "https://www.googleapis.com/auth/youtube.readonly";
/// As long as a person may take to find their password. After that the button is there again.
pub const PATIENCE: Duration = Duration::from_secs(5 * 60);
/// How often it looks whether it is to stop.
const LOOK: Duration = Duration::from_millis(50);
/// For the browser to say what it wants.
const SAID: Duration = Duration::from_secs(5);
/// What a browser says before what it sends, at most.
const HEAD: usize = 16 << 10;

/// As whom this program asks Google. It is in every copy of the program, so neither part is a secret, whatever its name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct App {
    pub id: String,
    pub secret: Option<String>,
}

impl App {
    /// The one this program was built with, if any.
    pub fn own() -> Option<App> {
        let said = |s: Option<&str>| s.map(str::trim).filter(|s| !s.is_empty()).map(String::from);
        Some(App {
            id: said(option_env!("ROON_GOOGLE_CLIENT_ID"))?,
            secret: said(option_env!("ROON_GOOGLE_CLIENT_SECRET")),
        })
    }

    fn form(&self, more: &[(&str, &str)]) -> String {
        let mut all = vec![("client_id", self.id.as_str())];
        all.extend(self.secret.iter().map(|s| ("client_secret", s.as_str())));
        all.extend(more);
        query(&all)
    }
}

/// What the person allowed. Whoever has it can read their lists. It is good only for the program it was given to.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Grant {
    pub app: App,
    pub refresh: String,
}

impl Grant {
    /// What opens the lists for the next while, and how long that is.
    pub fn access(&self, fetch: &Fetch) -> Result<(String, Duration), Wrong> {
        let how = [
            ("grant_type", "refresh_token"),
            ("refresh_token", self.refresh.as_str()),
        ];
        let told = match post(fetch, TOKEN, self.app.form(&how)) {
            Some((200, told)) => told,
            // Taken back by the person, or not used for half a year.
            Some((400, told)) if told["error"] == "invalid_grant" => return Err(Wrong::SignedOut),
            _ => return Err(Wrong::Silent),
        };
        let token = told["access_token"].as_str().ok_or(Wrong::Silent)?;
        let long = Duration::from_secs(told["expires_in"].as_u64().unwrap_or(0));
        Ok((token.into(), long))
    }

    /// Tells Google that it is over.
    pub fn revoke(&self, fetch: &Fetch) -> bool {
        let done = post(fetch, REVOKE, query(&[("token", &self.refresh)]));
        done.is_some_and(|(status, _)| status == 200)
    }
}

fn post(fetch: &Fetch, url: &str, form: String) -> Option<(u32, Value)> {
    let form_is = "application/x-www-form-urlencoded".to_string();
    let (status, body) = fetch(&Ask {
        url: url.into(),
        headers: vec![("Content-Type", form_is)],
        body: Some(form.into_bytes()),
    })?;
    Some((status, serde_json::from_slice(&body).unwrap_or_default()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failed {
    /// The person said no on Google's page.
    No,
    /// Google did not take what it gave the browser, or gave less than was asked for.
    Refused,
    Silent,
    Late,
    Stopped,
}

impl Failed {
    pub fn says(self) -> &'static str {
        match self {
            Failed::No => "你在 Google 的网页上没有同意，所以没有登录",
            Failed::Refused => "Google 没有接受这次登录，请再试一次",
            Failed::Silent => "连不上 Google，没有登录成功，请再试一次",
            Failed::Late => "等了五分钟没有登录，请再试一次",
            Failed::Stopped => "已取消登录",
        }
    }
}

/// One sign-in, from its page to its end.
pub struct Login {
    app: App,
    listener: TcpListener,
    back: String,
    /// Comes back with the answer, which is then one to this question.
    state: String,
    /// Only who asked knows it, so nobody else can use the answer.
    secret: String,
    /// Where the person says yes.
    pub page: String,
}

impl Login {
    /// None when this computer gives no port, or no random number.
    pub fn new(app: App) -> Option<Login> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
        listener.set_nonblocking(true).ok()?;
        let back = format!("http://127.0.0.1:{}", listener.local_addr().ok()?.port());
        let (state, secret) = (win::random()?, win::random()?);
        let sum = win::sha256_url(secret.as_bytes())?;
        let asks = [
            ("client_id", app.id.as_str()),
            ("redirect_uri", &back),
            ("response_type", "code"),
            ("scope", SCOPE),
            ("code_challenge", &sum),
            ("code_challenge_method", "S256"),
            ("state", &state),
        ];
        let page = format!("{PAGE}?{}", query(&asks));
        Some(Login {
            app,
            listener,
            back,
            state,
            secret,
            page,
        })
    }

    /// Waits for the browser to come back, and tells it how it went.
    pub fn finish(
        self,
        fetch: &Fetch,
        patience: Duration,
        stop: &Arc<AtomicBool>,
    ) -> Result<Grant, Failed> {
        let end = Instant::now() + patience;
        let (tx, came) = channel();
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err(Failed::Stopped);
            }
            // A browser opens connections it may never use: each is waited for on its own.
            if let Ok((stream, _)) = self.listener.accept() {
                let (tx, state) = (tx.clone(), self.state.clone());
                std::thread::spawn(move || hear(stream, &state, &tx));
                continue;
            }
            if let Ok((code, stream)) = came.recv_timeout(LOOK) {
                let grant = code.and_then(|code| self.exchange(fetch, &code));
                match &grant {
                    Ok(_) => tell(stream, 200, "已登录", "可以关掉这一页，回到 FinalTools。"),
                    Err(e) => tell(stream, 200, "没有登录", e.says()),
                }
                return grant;
            }
            if Instant::now() >= end {
                return Err(Failed::Late);
            }
        }
    }

    fn exchange(&self, fetch: &Fetch, code: &str) -> Result<Grant, Failed> {
        let how = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("code_verifier", &self.secret),
            ("redirect_uri", &self.back),
        ];
        let told = match post(fetch, TOKEN, self.app.form(&how)) {
            Some((200, told)) => told,
            Some((400..=499, _)) => return Err(Failed::Refused),
            _ => return Err(Failed::Silent),
        };
        let may = told["scope"].as_str().unwrap_or_default();
        let refresh = told["refresh_token"].as_str();
        match refresh.filter(|_| may.split(' ').any(|s| s == SCOPE)) {
            Some(refresh) => Ok(Grant {
                app: self.app.clone(),
                refresh: refresh.into(),
            }),
            None => Err(Failed::Refused),
        }
    }
}

type Came = (Result<String, Failed>, TcpStream);

/// Reads what one connection of the browser wants. What Google says goes to `tx`, with the connection to answer on.
fn hear(mut stream: TcpStream, state: &str, tx: &Sender<Came>) {
    let ready = stream
        .set_nonblocking(false)
        .and_then(|()| stream.set_read_timeout(Some(SAID)))
        .and_then(|()| stream.set_write_timeout(Some(SAID)));
    let Some(head) = ready.ok().and_then(|()| head(&mut stream)) else {
        return;
    };
    let mut parts = head.split(' ');
    let (method, target) = (parts.next(), parts.next().unwrap_or_default());
    let (path, asked) = target.split_once('?').unwrap_or((target, ""));
    if method != Some("GET") || path != "/" {
        return tell(stream, 404, "没有这一页", "");
    }
    let part = |name: &str| {
        let own = asked
            .split('&')
            .find_map(|p| p.strip_prefix(name)?.strip_prefix('='));
        own.and_then(plain)
    };
    if part("state").as_deref() != Some(state) {
        let text = "这不是刚才那次登录，请回到 FinalTools 再试一次。";
        return tell(stream, 400, "没有登录", text);
    }
    let said = match part("code") {
        Some(code) => Ok(code),
        None if part("error").as_deref() == Some("access_denied") => Err(Failed::No),
        None => Err(Failed::Refused),
    };
    let _ = tx.send((said, stream));
}

/// The first line of what the browser asks. All of it has come by then: one that is hung up on in the middle shows an error.
fn head(stream: &mut TcpStream) -> Option<String> {
    let (mut all, mut part) = (Vec::new(), [0; 2048]);
    while !all.windows(4).any(|w| w == b"\r\n\r\n") {
        let came = stream.read(&mut part).ok().filter(|n| *n > 0)?;
        all.extend_from_slice(&part[..came]);
        if all.len() > HEAD {
            return None;
        }
    }
    String::from_utf8_lossy(&all).lines().next().map(Into::into)
}

/// A page of this program's own words.
fn tell(mut stream: TcpStream, status: u16, title: &str, text: &str) {
    let page = format!(
        "<!DOCTYPE html><html lang=\"zh-CN\"><meta charset=\"utf-8\"><title>{title}</title>\
         <meta name=\"color-scheme\" content=\"light dark\"><body style=\"font:16px system-ui;\
         display:grid;place-content:center;height:90vh;text-align:center\"><h1>{title}</h1><p>{text}"
    );
    let head = format!(
        "HTTP/1.1 {status} \r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
        page.len()
    );
    let _ = stream.write_all((head + &page).as_bytes());
}

/// Names and what they are, as an address or a form has them.
pub fn query(pairs: &[(&str, &str)]) -> String {
    let one = |(name, value): &(&str, &str)| {
        let mut all = format!("{name}=");
        for b in value.bytes() {
            match b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                true => all.push(b as char),
                false => all += &format!("%{b:02X}"),
            }
        }
        all
    };
    pairs.iter().map(one).collect::<Vec<_>>().join("&")
}

/// What was written that way.
fn plain(text: &str) -> Option<String> {
    let (mut all, mut rest) = (Vec::new(), text.bytes());
    while let Some(b) = rest.next() {
        all.push(match b {
            b'%' => {
                let two = [rest.next()?, rest.next()?];
                u8::from_str_radix(std::str::from_utf8(&two).ok()?, 16).ok()?
            }
            b'+' => b' ',
            b => b,
        });
    }
    String::from_utf8(all).ok()
}
