//! What the plug-in asks of yohaneowo.com (that repository's docs/send.md): the person's sends, a new one, where the parts of
//! its files that are missing go, and those parts.

use std::fs::File;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::net::{Body, Failed, Line};

pub const HOME: &str = "https://yohaneowo.com";

pub struct Site {
    home: String,
    line: Line,
}

/// Why the site did not do it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum No {
    Unreachable,
    /// The pass is not good, or not any more.
    Pass,
    /// It is not there, or not any more.
    Gone,
    TooBig,
    /// Every place is taken by files that are being sent.
    Full,
    /// This person's for today, or this send's tries, are used up.
    TooMany,
    /// Too fast.
    Slow,
    /// The day's writes are used up, until midnight UTC.
    Today,
    /// Not now.
    Busy,
    /// Anything else.
    Broken,
    /// It was called off.
    Stopped,
    /// The file on this computer is not what it was.
    File,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub sends: Vec<Sent>,
    pub used: u64,
    pub limits: Limits,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    pub id: String,
    pub title: String,
    pub state: String,
    pub bytes: u64,
    pub expires_at: String,
    pub downloads: u32,
    pub max_downloads: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    pub bytes: u64,
    pub days: u32,
    pub max_days: u32,
    pub files: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            bytes: 2_000_000_000,
            days: 3,
            max_days: 7,
            files: 500,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct New {
    pub title: String,
    pub days: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_downloads: Option<u32>,
    pub files: Vec<NewFile>,
}

#[derive(Clone, Debug, Serialize)]
pub struct NewFile {
    pub name: String,
    pub bytes: u64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Created {
    pub id: String,
    pub path: String,
    /// The titles of the person's own that went to make room.
    #[serde(default)]
    pub removed: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Parts {
    /// This file is all there.
    pub done: bool,
    /// So are all the others.
    pub ready: bool,
    #[serde(default)]
    pub parts: Vec<Part>,
}

/// Where a part of a file goes. No `Debug`: the address is what allows it.
#[derive(Clone, Deserialize)]
pub struct Part {
    pub from: u64,
    pub bytes: u64,
    pub url: String,
}

impl std::fmt::Debug for Part {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Part({}+{})", self.from, self.bytes)
    }
}

/// As many as the site names at a time: fewer are all that is missing.
pub const AT_ONCE: usize = 32;

/// An id is a part of an address.
fn is_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

impl Site {
    pub fn at(home: impl Into<String>) -> Site {
        Site {
            home: home.into(),
            line: Line::default(),
        }
    }

    pub fn link(&self, path: &str) -> String {
        format!("{}{path}", self.home)
    }

    fn ask(&self, verb: &str, path: &str, pass: &str, body: Body) -> Result<Vec<u8>, No> {
        let url = format!("{}/api/send{path}", self.home);
        let (status, body) = self.line.ask(verb, &url, Some(pass), body).map_err(lost)?;
        if status == 200 {
            return Ok(body);
        }
        #[derive(Deserialize)]
        struct Said {
            error: String,
        }
        let said = serde_json::from_slice(&body).map_or(String::new(), |s: Said| s.error);
        Err(match (said.as_str(), status) {
            ("unauthorized", _) => No::Pass,
            // Only in the site's own words: a page that is not there is something else.
            ("notFound" | "gone", _) => No::Gone,
            ("tooBig", _) => No::TooBig,
            ("full", _) => No::Full,
            ("tooMany", _) => No::TooMany,
            ("tooManyRequests", _) | (_, 429) => No::Slow,
            ("busy", _) => No::Busy,
            _ => No::Broken,
        })
    }

    fn read<T: for<'a> Deserialize<'a>>(body: Vec<u8>) -> Result<T, No> {
        serde_json::from_slice(&body).map_err(|_| No::Broken)
    }

    pub fn list(&self, pass: &str) -> Result<Listed, No> {
        self.ask("GET", "", pass, Body::None).and_then(Site::read)
    }

    pub fn create(&self, pass: &str, new: &New) -> Result<Created, No> {
        let body = serde_json::to_vec(new).map_err(|_| No::Broken)?;
        let made: Created = Site::read(self.ask("POST", "", pass, Body::Json(body))?)?;
        let path = made.path.bytes().all(|b| b.is_ascii_graphic()) && made.path.starts_with('/');
        (is_id(&made.id) && path).then_some(made).ok_or(No::Broken)
    }

    /// Where the parts of file `n` go that are missing, [`AT_ONCE`] at most.
    pub fn parts(&self, pass: &str, id: &str, n: usize) -> Result<Parts, No> {
        let body = Body::Json(json!({ "file": n }).to_string().into_bytes());
        Site::read(self.ask("POST", &format!("/{id}/parts"), pass, body)?)
    }

    /// Kept for `days` from now on; when it is over then.
    pub fn keep(&self, pass: &str, id: &str, days: u32) -> Result<String, No> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Until {
            expires_at: String,
        }
        let body = Body::Json(json!({ "days": days }).to_string().into_bytes());
        let until: Until = Site::read(self.ask("PATCH", &format!("/{id}"), pass, body)?)?;
        Ok(until.expires_at)
    }

    pub fn remove(&self, pass: &str, id: &str) -> Result<(), No> {
        self.ask("DELETE", &format!("/{id}"), pass, Body::None)?;
        Ok(())
    }

    /// Puts a part where it goes. No pass goes there: the address is all it takes.
    pub fn put(&self, part: &Part, file: &File, went: &dyn Fn(u64) -> bool) -> Result<(), No> {
        let body = Body::Part {
            file,
            from: part.from,
            bytes: part.bytes,
            went,
        };
        let (status, said) = self.line.ask("PUT", &part.url, None, body).map_err(lost)?;
        match status {
            200 => Ok(()),
            429 if String::from_utf8_lossy(&said).contains("today") => Err(No::Today),
            429 => Err(No::Slow),
            507 => Err(No::Busy),
            _ => Err(No::Broken),
        }
    }
}

fn lost(failed: Failed) -> No {
    match failed {
        Failed::Unreachable => No::Unreachable,
        Failed::Stopped => No::Stopped,
        Failed::File => No::File,
    }
}
