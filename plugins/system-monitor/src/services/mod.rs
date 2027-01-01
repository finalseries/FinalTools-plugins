//! The services Windows knows of (08), without their page: what each is, and in which process it runs. Nothing here can
//! change one, or ask one for anything: [`sys`] has only the rights to list them and to read what is written of them, and
//! what does so for an administrator is a program of its own ([`crate::acts`])
//! (SM-REQ-834).

pub mod hub;
#[allow(unsafe_code)]
mod sys;
pub mod table;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::hosts::{Doubt, Host};
use crate::metrics::identity::{Identity, Sequence};
use crate::metrics::outside::{Outside, LONG, SHORT};
use crate::metrics::processes::identity;
use crate::metrics::sys::list::Raw;
use crate::source::Lack;
use crate::startup::item::{known, Program};
use crate::startup::{command, sys::caseless};
pub use sys::Raw as RawService;

/// The name as Windows compares two of them.
pub type Key = Arc<[u16]>;

pub fn key(name: &[u16]) -> Key {
    caseless(name)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Is {
    Running,
    Starting,
    Resuming,
    Pausing,
    Paused,
    Stopping,
    Stopped,
    /// None that Windows is known to have, and the number.
    Odd(u32),
}

impl Is {
    /// By the numbers of `SERVICE_STATUS_PROCESS`.
    pub fn of(number: u32) -> Is {
        match number {
            1 => Is::Stopped,
            2 => Is::Starting,
            3 => Is::Stopping,
            4 => Is::Running,
            5 => Is::Resuming,
            6 => Is::Pausing,
            7 => Is::Paused,
            other => Is::Odd(other),
        }
    }

    /// Only then Windows vouches for the number of its process.
    fn is_in_process(self) -> bool {
        matches!(self, Is::Running | Is::Resuming | Is::Pausing | Is::Paused)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Automatic,
    Late,
    Manual,
    Disabled,
    Odd(u32),
}

/// As it is at one moment.
#[derive(Clone, Debug)]
pub struct Service {
    pub key: Key,
    pub name: Arc<Outside>,
    pub display: Arc<Outside>,
    pub is: Is,
    pub kind: u32,
    pub host: Host,
    /// It can be told to stop.
    pub stops: bool,
}

#[derive(Clone, Debug)]
pub struct States {
    pub all: Vec<Arc<Service>>,
    /// Those that were not there yet when it began to be read.
    pub came: HashSet<Key>,
    /// When that was, in milliseconds since 1970.
    pub clock: i64,
}

/// What is written of it. Each by itself: Windows may refuse one and not another.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub start: Result<Start, Lack>,
    pub has_trigger: Result<bool, Lack>,
    pub description: Result<Outside, Lack>,
    pub command: Result<Outside, Lack>,
    pub program: Result<Program, Lack>,
    pub account: Result<Outside, Lack>,
}

impl Config {
    fn lacking(lack: Lack) -> Config {
        Config {
            start: Err(lack),
            has_trigger: Err(lack),
            description: Err(lack),
            command: Err(lack),
            program: Err(lack),
            account: Err(lack),
        }
    }

    /// An administrator would see more of it.
    pub fn is_refused(&self) -> bool {
        let lacks = [
            self.start.as_ref().err(),
            self.has_trigger.as_ref().err(),
            self.description.as_ref().err(),
        ];
        lacks.contains(&Some(&Lack::Administrator))
    }

    pub fn native(&self) -> Option<&Vec<u16>> {
        match &self.program {
            Ok(Program::Known { native, .. }) => native.as_ref(),
            _ => None,
        }
    }
}

type Running = Vec<(Raw, Sequence)>;

/// In which process it is. Windows says its number before and after the processes are looked at: only of one that was there
/// all the while it is certain that it is the one the service is in (SM-REQ-808).
fn host(
    before: Option<(Is, u32)>,
    after: (Is, u32),
    processes: Option<&HashMap<u32, (Identity, &Raw)>>,
    names: &mut HashMap<u32, Arc<Outside>>,
) -> Host {
    let (is, pid) = after;
    if is == Is::Stopped {
        return Host::NotRunning;
    }
    if pid == 0 {
        return Host::None;
    }
    let unsure = |doubt| Host::Unsure(pid, doubt);
    let is_steady = before.is_some_and(|(was, of)| of == pid && was.is_in_process());
    if !is_steady || !is.is_in_process() {
        return unsure(Doubt::Changing);
    }
    let Some(processes) = processes else {
        return unsure(Doubt::Unread);
    };
    match processes.get(&pid) {
        None => unsure(Doubt::Changing),
        Some((id, _)) if !id.is_known() => unsure(Doubt::Unread),
        Some((id, raw)) => {
            let name = names.entry(pid);
            let name = name.or_insert_with(|| Arc::new(Outside::new(&raw.name, LONG)));
            Host::Of(*id, name.clone())
        }
    }
}

fn together(
    before: Vec<RawService>,
    processes: Result<Running, Lack>,
    after: Vec<RawService>,
    clock: i64,
) -> States {
    let of = |s: &RawService| (Is::of(s.state), s.pid);
    let before: HashMap<&[u16], (Is, u32)> = before.iter().map(|s| (&*s.name, of(s))).collect();
    let processes = processes.ok();
    let processes: Option<HashMap<u32, (Identity, &Raw)>> = processes.as_ref().map(|all| {
        let each = all.iter();
        each.map(|(raw, n)| (raw.pid, (identity(raw, *n), raw)))
            .collect()
    });
    // Many are in one process.
    let mut names: HashMap<u32, Arc<Outside>> = HashMap::new();
    let service = |s: &RawService| {
        let was = before.get(&*s.name).copied();
        let host = host(was, of(s), processes.as_ref(), &mut names);
        Arc::new(Service {
            key: key(&s.name),
            name: Arc::new(Outside::new(&s.name, LONG)),
            display: Arc::new(Outside::new(&s.display, LONG)),
            is: Is::of(s.state),
            kind: s.kind,
            host,
            stops: s.stops,
        })
    };
    let new = after.iter().filter(|s| !before.contains_key(&*s.name));
    States {
        all: after.iter().map(service).collect(),
        came: new.map(|s| key(&s.name)).collect(),
        clock,
    }
}

fn states(manager: &mut Option<sys::Manager>) -> Result<States, Lack> {
    let manager = match manager {
        Some(manager) => manager,
        None => manager.insert(sys::Manager::open()?),
    };
    let before = list(manager)?;
    #[cfg(feature = "trial")]
    crate::trial::services::before_processes();
    let processes = crate::metrics::processes::now();
    let after = list(manager)?;
    Ok(together(before, processes, after, crate::time::now()))
}

fn list(manager: &sys::Manager) -> Result<Vec<RawService>, Lack> {
    let all = manager.list()?;
    #[cfg(feature = "trial")]
    let all = crate::trial::services::states(all);
    Ok(all)
}

/// Which services run in which process, by its number: only those of which that is certain (SM-REQ-810, 812).
#[derive(Clone, Debug, Default)]
pub struct Hosted(HashMap<u32, Arc<Vec<Arc<Service>>>>);

impl Hosted {
    pub fn new(states: &States) -> Hosted {
        let mut all: HashMap<u32, Vec<Arc<Service>>> = HashMap::new();
        for of in &states.all {
            if let Host::Of(id, _) = &of.host {
                all.entry(id.pid).or_default().push(of.clone());
            }
        }
        let each = all.into_iter().map(|(pid, mut of)| {
            of.sort_by_cached_key(|s| (table::name_of(s).shown().to_lowercase(), s.key.clone()));
            (pid, Arc::new(of))
        });
        Hosted(each.collect())
    }

    /// Never those of another that has or had its number (SM-REQ-813).
    pub fn of(&self, id: &Identity) -> Option<&Arc<Vec<Arc<Service>>>> {
        let all = self.0.get(&id.pid)?;
        let is_its = |of: &Arc<Service>| of.host.id().is_some_and(|host| host.is(id));
        all.first().is_some_and(is_its).then_some(all)
    }
}

/// Those that run and need it, as people know them: Windows does not stop one before these are.
pub fn needed_by(name: &[u16]) -> Vec<Outside> {
    let all = sys::Manager::open().map(|manager| manager.needed_by(name));
    let all = all.unwrap_or_default().into_iter();
    all.map(|name| Outside::new(&name, LONG)).collect()
}

/// In which process it is now, before the person is taken there (SM-REQ-815).
pub fn host_now(key: &Key) -> Host {
    let all = states(&mut None);
    let of = all
        .ok()
        .and_then(|all| all.all.into_iter().find(|s| s.key == *key));
    of.map_or(Host::Unsure(0, Doubt::Unread), |of| of.host.clone())
}

/// Those that run now. None when Windows does not say.
pub fn running() -> Option<HashSet<Key>> {
    let all = list(&sys::Manager::open().ok()?).ok()?;
    let all = all.iter().filter(|of| Is::of(of.state) == Is::Running);
    Some(all.map(|of| key(&of.name)).collect())
}

/// One of them, with how it is set where that is known.
pub type Known = (Arc<Service>, Option<Arc<Config>>);

/// All of them as they are now, each with how it is set. For whoever does not look at them for longer.
pub fn once() -> Result<Vec<Known>, Lack> {
    let mut manager = None;
    let all = states(&mut manager)?;
    let configs = configs(&mut manager)?;
    let with = |of: Arc<Service>| {
        let config = configs.get(&of.key).cloned();
        (of, config)
    };
    Ok(all.all.into_iter().map(with).collect())
}

/// What is written of each that is there now.
pub type Configs = HashMap<Key, Arc<Config>>;

fn configs(manager: &mut Option<sys::Manager>) -> Result<Configs, Lack> {
    let manager = match manager {
        Some(manager) => manager,
        None => manager.insert(sys::Manager::open()?),
    };
    let all = list(manager)?;
    let each = all.iter().filter_map(|s| {
        #[cfg(feature = "trial")]
        if let Some(config) = crate::trial::services::config(&s.name) {
            return Some((key(&s.name), Arc::new(config)));
        }
        let config = match manager.config(&s.name) {
            Ok(raw) => of_raw(raw),
            Err(None) => return None,
            Err(Some(lack)) => Config::lacking(lack),
        };
        Some((key(&s.name), Arc::new(config)))
    });
    Ok(each.collect())
}

pub(crate) fn of_raw(raw: sys::RawConfig) -> Config {
    let start = match (raw.start, raw.is_late) {
        (2, Ok(true)) => Ok(Start::Late),
        (2, Ok(false)) => Ok(Start::Automatic),
        (2, Err(lack)) => Err(lack),
        (3, _) => Ok(Start::Manual),
        (4, _) => Ok(Start::Disabled),
        (other, _) => Ok(Start::Odd(other)),
    };
    Config {
        start,
        has_trigger: raw.has_trigger,
        description: raw.description.map(|text| Outside::new(&text, SHORT)),
        // The names between `%` in it are put in by Windows before it says it.
        program: Ok(command::program(&raw.command).map_or(Program::Unsure, known)),
        command: Ok(Outside::new(&raw.command, LONG)),
        account: Ok(Outside::new(&raw.account, LONG)),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::source::Shown;

    fn raw(pid: u32, created: u64) -> (Raw, Sequence) {
        let raw = Raw {
            pid,
            created,
            name: "host.exe".encode_utf16().collect(),
            ..Raw::default()
        };
        (raw, Sequence::Known(u64::from(pid)))
    }

    pub fn service(name: &str, state: u32, pid: u32) -> RawService {
        RawService {
            name: name.encode_utf16().collect(),
            display: format!("The {name}").encode_utf16().collect(),
            kind: 0x10,
            state,
            pid,
            stops: state == 4,
        }
    }

    /// The same with another way to begin, or that cannot be stopped.
    pub fn other(of: hub::Row, start: Start, stops: bool) -> hub::Row {
        let mut config = Config::clone(of.config.as_ref().value().unwrap());
        config.start = Ok(start);
        let mut service = Service::clone(&of.of);
        service.stops = stops;
        hub::Row {
            of: Arc::new(service),
            config: Shown::Value(Arc::new(config)),
        }
    }

    /// One as the page has it, in that process or in none.
    pub fn row(name: &str, state: u32, of: Option<Identity>) -> hub::Row {
        let raw = service(name, state, 0);
        let mut states = together(vec![], Ok(vec![]), vec![raw], 0);
        let mut one = Arc::unwrap_or_clone(states.all.remove(0));
        if let Some(id) = of {
            let name = format!("{}.exe", id.pid);
            one.host = Host::Of(id, Arc::new(Outside::of(&name, LONG)));
        }
        let command = format!(r"C:\Apps\{name}.exe --secret");
        hub::Row {
            of: Arc::new(one),
            config: Shown::Value(Arc::new(config(2, Ok(false), &command))),
        }
    }

    pub fn hosted(rows: &[hub::Row]) -> Shown<Arc<Hosted>> {
        let states = States {
            all: rows.iter().map(|row| row.of.clone()).collect(),
            came: HashSet::new(),
            clock: 0,
        };
        Shown::Value(Arc::new(Hosted::new(&states)))
    }

    fn one(before: (u32, u32), after: (u32, u32), processes: Result<Running, Lack>) -> Host {
        let before = vec![service("a", before.0, before.1)];
        let after = vec![service("a", after.0, after.1)];
        let states = together(before, processes, after, 0);
        states.all[0].host.clone()
    }

    #[test]
    fn a_process_is_named_only_when_the_number_stayed_the_same() {
        let all = || Ok(vec![raw(7, 100), raw(8, 100)]);
        for state in 4..=7 {
            let host = one((state, 7), (4, 7), all());
            assert_eq!(host.id().map(|id| id.pid), Some(7), "{state}");
            assert_eq!(host.name().unwrap().shown(), "host.exe");
            let host = one((4, 7), (state, 7), all());
            assert_eq!(host.id().map(|id| id.pid), Some(7), "{state}");
        }
        for (before, after) in [
            ((4, 8), (4, 7)),
            ((2, 7), (4, 7)),
            ((4, 7), (3, 7)),
            ((9, 7), (4, 7)),
            ((4, 7), (9, 7)),
        ] {
            let host = one(before, after, all());
            assert!(matches!(host, Host::Unsure(7, Doubt::Changing)), "{host:?}");
        }
        // It has ended meanwhile.
        assert!(matches!(
            one((4, 9), (4, 9), all()),
            Host::Unsure(9, Doubt::Changing)
        ));
        for processes in [Err(Lack::Unknown), Ok(vec![raw(7, 0)])] {
            let host = one((4, 7), (4, 7), processes);
            assert!(matches!(host, Host::Unsure(7, Doubt::Unread)), "{host:?}");
        }
    }

    #[test]
    fn a_stopped_one_runs_nowhere_whatever_its_number_is() {
        let all = || Ok(vec![raw(7, 100)]);
        for pid in [0, 7] {
            assert!(matches!(one((4, 7), (1, pid), all()), Host::NotRunning));
        }
        for state in [2, 3, 4, 5, 6, 7, 12] {
            assert!(matches!(one((4, 7), (state, 0), all()), Host::None));
        }
    }

    #[test]
    fn a_new_one_is_not_named_the_first_time() {
        let states = together(vec![], Ok(vec![raw(7, 100)]), vec![service("a", 4, 7)], 0);
        let host = &states.all[0].host;
        assert!(matches!(host, Host::Unsure(7, Doubt::Changing)));
    }

    fn config(start: u32, is_late: Result<bool, Lack>, command: &str) -> Config {
        of_raw(sys::RawConfig {
            start,
            is_late,
            has_trigger: Ok(false),
            description: Ok("d".repeat(1025).encode_utf16().collect()),
            command: command.encode_utf16().collect(),
            account: Vec::new(),
        })
    }

    #[test]
    fn how_it_is_started_is_what_windows_says() {
        let start = |number, late| config(number, late, "").start;
        assert_eq!(start(2, Ok(false)), Ok(Start::Automatic));
        assert_eq!(start(2, Ok(true)), Ok(Start::Late));
        assert_eq!(start(2, Err(Lack::Denied)), Err(Lack::Denied));
        assert_eq!(start(3, Ok(true)), Ok(Start::Manual));
        assert_eq!(start(4, Err(Lack::Denied)), Ok(Start::Disabled));
        assert_eq!(start(1, Ok(false)), Ok(Start::Odd(1)));
    }

    #[test]
    fn the_file_is_shown_only_when_it_is_certain() {
        let of = config(3, Ok(false), r#""C:\A b\c.exe" -k "x y""#);
        let Ok(Program::Known { path, .. }) = &of.program else {
            panic!("{:?}", of.program);
        };
        assert_eq!(path.shown(), r"C:\A b\c.exe");
        let of = config(3, Ok(false), r"C:\A b\c.exe -k");
        assert_eq!(of.program, Ok(Program::Unsure));
        let description = of.description.unwrap();
        assert_eq!(description.kept().len(), 1024);
        assert!(description.is_cut());
    }
}
