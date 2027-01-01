//! For the connections: a file of these names has it happen as long as it is there.
//!
//!   links-tcp4-NAME, links-tcp6-NAME, links-udp4-NAME, links-udp6-NAME    as for all sources
//!   links.json     more of them, that are made up: see [`Made`]
//!   flows.json     how fast they are, as if the service had said it: see [`Went`]
//!   go-waits       it was chosen to go to a process, and nothing was looked at yet; it is noted in links.txt

use std::net::IpAddr;
use std::time::Duration;

use serde::Deserialize;

use super::{text, wait_there};
use crate::flows::here::Here;
use crate::flows::speed::Now;
use crate::flows::{Event, Flow, Sums, Tally};
use crate::links::{End, Kind, Raw};

#[derive(Deserialize)]
struct Made {
    /// So many of the same but for the port here, which counts up.
    #[serde(default = "one")]
    count: u16,
    #[serde(default)]
    udp: bool,
    local: (IpAddr, u32, u16),
    remote: Option<(IpAddr, u32, u16)>,
    state: Option<u32>,
    #[serde(default)]
    owner: u32,
    #[serde(default)]
    created: i64,
    /// Nothing but these, of the same protocol and the same kind of address.
    #[serde(default)]
    only: bool,
}

fn one() -> u16 {
    1
}

pub fn made_up(kind: Kind, mut all: Vec<Raw>) -> Vec<Raw> {
    let made = text("links.json").unwrap_or_default();
    let made: Vec<Made> = serde_json::from_str(&made).unwrap_or_default();
    let is_four = matches!(kind, Kind::Tcp4 | Kind::Udp4);
    let is_its = |of: &&Made| of.udp != kind.is_tcp() && of.local.0.is_ipv4() == is_four;
    if made.iter().filter(is_its).any(|of| of.only) {
        all.clear();
    }
    let end = |(address, zone, port): (IpAddr, u32, u16)| End {
        address,
        zone,
        port,
    };
    for of in made.iter().filter(is_its) {
        all.extend((0..of.count).map(|n| {
            let mut local = end(of.local);
            local.port = local.port.wrapping_add(n);
            Raw {
                local,
                remote: of.remote.map(end),
                state: of.state,
                owner: of.owner,
                created: of.created,
            }
        }));
    }
    all
}

/// What went between two ends within a second.
#[derive(Deserialize)]
struct Went {
    #[serde(default)]
    udp: bool,
    owner: u32,
    local: (IpAddr, u16),
    remote: (IpAddr, u16),
    #[serde(default)]
    received: u64,
    #[serde(default)]
    sent: u64,
}

/// None when nobody says it.
pub fn speeds() -> Option<Now> {
    let all: Vec<Went> = serde_json::from_str(&text("flows.json")?).ok()?;
    let mut now = Now {
        tally: Tally::default(),
        over: Duration::from_secs(1),
        // As if it had just been heard.
        at: crate::heat::sys::ticks(),
        is_short: false,
    };
    let end = |(address, port)| End {
        address,
        zone: 0,
        port,
    };
    for of in all {
        let event = Event {
            flow: Flow {
                is_udp: of.udp,
                owner: of.owner,
                local: end(of.local),
                remote: end(of.remote),
            },
            sums: Sums {
                received: of.received,
                sent: of.sent,
            },
        };
        now.tally.add(event, &Here::default());
    }
    Some(now)
}

pub fn before_going() {
    wait_there("go-waits", "links.txt");
}
