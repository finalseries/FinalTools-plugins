//! What is started by itself and which services there are, each once: their pages read them for as long as they are looked at.
use gpui::SharedString;

use super::{file, product, public, Inventory};
use crate::metrics::outside::Outside;
use crate::performance::units;
use crate::processes::copy::{self, Names};
use crate::processes::Snapshot;
use crate::services::{self, Is, Start};
use crate::source::Shown;
use crate::startup::item::{Awake, Program, State};
use crate::startup::{hub, table};
use crate::words;

/// Of how many programs it is said what they use.
const MOST: usize = 40;

fn start(of: Start) -> SharedString {
    match of {
        Start::Automatic => words::START_AUTOMATIC,
        Start::Late => words::START_LATE,
        Start::Manual => words::START_MANUAL,
        Start::Disabled => words::START_DISABLED,
        Start::Odd(_) => words::SYS_OTHER,
    }
    .text()
}

/// Those that run or are to be started with Windows, and how many others there are.
fn services(names: &Names, info: &mut Inventory) {
    let Ok(all) = services::once() else { return };
    let mut others = 0;
    for (of, config) in all {
        let how = config.as_ref().and_then(|c| c.start.as_ref().ok().copied());
        let is_to_start = matches!(how, Some(Start::Automatic | Start::Late));
        if of.is == Is::Stopped && !is_to_start {
            others += 1;
            continue;
        }
        let state = crate::services::table::state(of.is).unwrap_or(words::SYS_OTHER);
        info.services.push(vec![
            product(crate::services::table::name_of(&of), names),
            product(&of.name, names),
            state.text(),
            how.map(start).unwrap_or_default(),
        ]);
    }
    info.services.sort_by_key(|row| row[0].to_lowercase());
    info.other_services = others;
}

fn startup(names: &Names, awake: &Awake, info: &mut Inventory) {
    for item in hub::once(awake) {
        let state = match item.state {
            State::On => words::STATE_ON,
            State::Off => words::STATE_OFF,
            State::Managed => words::STATE_MANAGED,
            State::Unsure => words::UNSURE,
            State::Unavailable(_) => words::UNAVAILABLE,
        };
        // Not the command itself: what is handed over in it may be a secret.
        let path = match &item.program {
            Program::Known { path, .. } => file(path, names),
            Program::Unsure => words::UNSURE.text(),
        };
        info.startup.push(vec![
            product(&item.name, names),
            state.text(),
            table::scope(item.key.origin).text(),
            path,
        ]);
    }
    info.startup.sort_by_key(|row| row[0].to_lowercase());
}

pub(super) fn read(names: &Names, awake: &Awake, info: &mut Inventory) {
    services(names, info);
    startup(names, awake, info);
}

/// The programs that use the most memory or do the most now: each with all of its processes.
pub(super) fn programs(of: &Snapshot, names: &copy::Names) -> Vec<Vec<SharedString>> {
    struct Sum {
        name: Outside,
        count: usize,
        memory: Option<u64>,
        busy: Option<f64>,
    }
    /// As far as it is known: of none it is not 0.
    fn add<T: std::ops::Add<Output = T>>(to: &mut Option<T>, more: Shown<T>) {
        if let Shown::Value(more) = more {
            *to = Some(match to.take() {
                Some(sum) => sum + more,
                None => more,
            });
        }
    }
    let or_lack = |text: Option<SharedString>| text.unwrap_or_else(|| words::UNAVAILABLE.text());
    let mut all: std::collections::HashMap<String, Sum> = Default::default();
    for entry in &of.all {
        let sum = all
            .entry(entry.of.name.shown().to_lowercase())
            .or_insert_with(|| Sum {
                name: entry.of.name.as_ref().clone(),
                count: 0,
                memory: None,
                busy: None,
            });
        sum.count += 1;
        add(&mut sum.memory, entry.private);
        add(&mut sum.busy, entry.of.processor);
    }
    let mut all: Vec<Sum> = all.into_values().collect();
    all.sort_by(|a, b| {
        b.memory
            .cmp(&a.memory)
            .then(a.name.shown().cmp(&b.name.shown()))
    });
    let busy = all.iter().skip(MOST).filter(|sum| sum.busy >= Some(0.01));
    all.iter()
        .take(MOST)
        .chain(busy)
        .map(|sum| {
            vec![
                public(&sum.name.shown(), names),
                sum.count.to_string().into(),
                or_lack(sum.busy.map(units::percent)),
                or_lack(sum.memory.map(|n| units::bytes(n as f64))),
            ]
        })
        .collect()
}
