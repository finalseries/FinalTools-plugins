//! For the services: a file of these names has it happen as long as it is there.
//!
//!   services-NAME, service-configs-NAME    as for all sources
//!   service-waits      their numbers were read, and who has these is not looked at yet; it is noted in services.txt
//!   service-states     lines of the name of a service, a state and the number of a process, which are what Windows says then
//!   services.json      more services, that are made up: see [`Made`]

use serde::Deserialize;

use super::{text, wait_there};
use crate::metrics::outside::Outside;
use crate::services::{Config, RawService, Start};
use crate::source::Lack;
use crate::startup::item::Program;

/// After what there is.
#[derive(Deserialize)]
struct Made {
    /// So many of the same, with their number behind the name.
    #[serde(default = "one")]
    count: usize,
    name: String,
    display: String,
    #[serde(default)]
    description: String,
    /// Instead of the text of the description, for what is no text.
    #[serde(default)]
    units: Vec<u16>,
    state: u32,
    #[serde(default)]
    pid: u32,
    #[serde(default)]
    stops: bool,
    #[serde(default)]
    command: String,
    #[serde(default)]
    account: String,
}

fn one() -> usize {
    1
}

fn made() -> Vec<Made> {
    let made = text("services.json").unwrap_or_default();
    serde_json::from_str(&made).unwrap_or_default()
}

pub fn before_processes() {
    wait_there("service-waits", "services.txt");
}

pub fn states(mut all: Vec<RawService>) -> Vec<RawService> {
    let units = |text: &str| text.encode_utf16().collect::<Vec<u16>>();
    for of in made() {
        for n in 0..of.count {
            let name = |text: &str| match of.count {
                1 => units(text),
                _ => units(&format!("{text}{n}")),
            };
            all.push(RawService {
                name: name(&of.name),
                display: name(&of.display),
                kind: 0x10,
                state: of.state,
                pid: of.pid,
                stops: of.stops,
            });
        }
    }
    for line in text("service-states").unwrap_or_default().lines() {
        // There may be spaces in a name.
        let last = |of: &str| {
            let (rest, last) = of.trim_end().rsplit_once(char::is_whitespace)?;
            Some((rest.trim_end().to_owned(), last.to_owned()))
        };
        let Some((rest, pid)) = last(line) else {
            continue;
        };
        let Some((name, state)) = last(&rest) else {
            continue;
        };
        let name = units(&name);
        for of in all.iter_mut().filter(|of| of.name == name) {
            of.state = state.parse().unwrap_or(of.state);
            of.pid = pid.parse().unwrap_or(of.pid);
        }
    }
    all
}

/// Of one that is made up.
pub fn config(name: &[u16]) -> Option<Config> {
    let name = String::from_utf16_lossy(name);
    let all = made();
    let of = all.iter().find(|of| match of.count {
        1 => of.name == name,
        // As they are numbered, and no other way.
        _ => name.strip_prefix(&of.name).is_some_and(|n| {
            let is_one = |at: usize| at < of.count && at.to_string() == n;
            n.parse().is_ok_and(is_one)
        }),
    })?;
    let description = match of.units.is_empty() {
        true => of.description.encode_utf16().collect(),
        false => of.units.clone(),
    };
    let command: Vec<u16> = of.command.encode_utf16().collect();
    let program = crate::startup::command::program(&command);
    Some(Config {
        start: Ok::<_, Lack>(Start::Manual),
        has_trigger: Ok(false),
        description: Ok(Outside::new(&description, 1024)),
        program: Ok(program.map_or(Program::Unsure, crate::startup::item::known)),
        command: Ok(Outside::new(&command, 32_767)),
        account: Ok(Outside::of(&of.account, 32_767)),
    })
}
