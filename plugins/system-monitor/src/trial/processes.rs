//! Processes that are made up: as long as there is a file `processes.json`, those in it are all that run, and no process of
//! this computer is shown or asked. It is for pictures that show nobody's programs (`tests/store.rs`). Nothing can be ended.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;

use super::{now, text};
use crate::metrics::cards::Had;
use crate::metrics::details::{program, About, Details, Integrity};
use crate::metrics::identity::{Identity, Sequence};
use crate::metrics::outside::{Outside, SHORT};
use crate::metrics::program::{Claims, Icon, Kind};
use crate::metrics::sys::card::Engine;
use crate::metrics::sys::list::{processor_count, Raw};
use crate::source::Shown;

#[derive(Deserialize)]
struct Made {
    /// The later ones are to have the larger numbers, as they are what tells who was there first.
    pid: u32,
    #[serde(default)]
    parent: u32,
    path: String,
    #[serde(default)]
    title: String,
    description: String,
    company: String,
    /// Of all processors, on average.
    share: f64,
    /// In MB, and in MB a second.
    memory: f64,
    moved: f64,
    /// In MB a second.
    #[serde(default)]
    network: f64,
    /// Of each card: the share, and in MB its own memory and what is shared.
    #[serde(default)]
    cards: Vec<[f64; 3]>,
    /// The path of a PNG that is its icon.
    #[serde(default)]
    icon: Option<String>,
}

/// They stay as they are for as long as the program runs.
fn all() -> Option<&'static Vec<Made>> {
    static ALL: OnceLock<Option<Vec<Made>>> = OnceLock::new();
    let read = || {
        let all = serde_json::from_str(&text("processes.json")?);
        Some(all.expect("processes.json is not as it should be"))
    };
    ALL.get_or_init(read).as_ref()
}

/// In 100 ns since 1601: each an hour and more before this program, a second after the one before.
fn created(pid: u32) -> u64 {
    static FIRST: OnceLock<u64> = OnceLock::new();
    let first = FIRST.get_or_init(|| (now() as u64 + 11_644_473_600_000_000) * 10 - 90_000_000_000);
    first + u64::from(pid) * 1_000_000
}

fn of(id: &Identity) -> Option<&'static Made> {
    all()?.iter().find(|p| p.pid == id.pid)
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

pub fn list() -> Option<Vec<Raw>> {
    let seconds = (now() % (1 << 40)) as f64 / 1e6;
    let raw = |p: &Made| {
        // What it comes to when it goes up and down by a third.
        let slow = 0.4 + f64::from(p.pid % 7) * 0.1;
        let sum = seconds + 0.3 / slow * (1. - (slow * seconds + f64::from(p.pid)).cos());
        Raw {
            pid: p.pid,
            parent: p.parent,
            created: created(p.pid),
            time: (sum * p.share * f64::from(processor_count()) * 1e7) as u64,
            private: (p.memory * 1048576.) as u64,
            moved: (sum * p.moved * 1048576.) as u64,
            threads: 12,
            session: 1,
            name: units(p.path.rsplit('\\').next().unwrap()),
        }
    };
    Some(all()?.iter().map(raw).collect())
}

pub fn sequences() -> Option<HashMap<u32, u64>> {
    Some(all()?.iter().map(|p| (p.pid, p.pid.into())).collect())
}

pub fn titles() -> Option<HashMap<u32, Outside>> {
    let titled = all()?.iter().filter(|p| !p.title.is_empty());
    Some(
        titled
            .map(|p| (p.pid, Outside::of(&p.title, SHORT)))
            .collect(),
    )
}

fn id(of: &Made) -> Identity {
    Identity {
        pid: of.pid,
        created: Some(created(of.pid)),
        sequence: Sequence::Known(of.pid.into()),
    }
}

/// `n`: which card.
pub fn on_card(n: usize) -> HashMap<Identity, Had> {
    let had = |p: &Made| {
        let [share, dedicated, shared] = p.cards.get(n).copied().unwrap_or_default();
        let bytes = |megabytes: f64| Shown::Value((megabytes * 1048576.) as u64);
        let had = Had {
            usage: Shown::Value((share, Engine::Draw)),
            dedicated: bytes(dedicated),
            shared: bytes(shared),
        };
        (id(p), had)
    };
    all().into_iter().flatten().map(had).collect()
}

pub fn traffic() -> Option<HashMap<Identity, Shown<f64>>> {
    let rate = |p: &Made| (id(p), Shown::Value(p.network * 1048576.));
    Some(all()?.iter().map(rate).collect())
}

pub fn details(id: &Identity) -> Option<Details> {
    let of = of(id)?;
    let path = Outside::of(&of.path, SHORT);
    Some(Details {
        native: Some(units(&of.path)),
        program: Some(program(&path)),
        command: Shown::Value(Outside::of(&format!("\"{}\"", of.path), SHORT)),
        path: Shown::Value(path),
        account: Shown::Value(Outside::of("DESKTOP\\user", SHORT)),
        integrity: Shown::Value(Integrity::Medium),
        critical: Shown::Value(false),
    })
}

/// What the file at that path says.
pub fn about(path: &[u16]) -> Option<About> {
    // What is started when the person signs in is known by the name of its device in the place of the drive.
    let is = |p: &&Made| path == units(&p.path);
    let is_below = |p: &&Made| {
        let rest = p.path.get(2..).filter(|rest| rest.starts_with('\\'));
        rest.is_some_and(|rest| path.ends_with(&units(rest)))
    };
    let is_device = path.starts_with(&units("\\Device\\"));
    let all = all()?;
    let below = || all.iter().filter(|_| is_device).find(is_below);
    let of = all.iter().find(is).or_else(below)?;
    let said = |text: &str| Shown::Value(Outside::of(text, SHORT));
    Some(About::Said(Claims {
        description: said(&of.description),
        company: said(&of.company),
        version: said("1.0"),
        icon: Shown::Value(of.icon.as_ref().map(|path| Icon {
            side: 64,
            kind: Kind::Png(std::fs::read(path).expect("no such icon")),
        })),
    }))
}
