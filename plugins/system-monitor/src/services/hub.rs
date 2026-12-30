//! Has the services read as long as somebody needs them: how they are at the interval of the settings, and what is written of
//! them often enough for whatever another program changes to be seen within ten seconds (SM-REQ-807).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{configs, states, Config, Configs, Key, Service, States};
use crate::diagnostics::{note, Event};
use crate::metrics::details::{about, About, Worker};
use crate::source::{Lack, Shown, Source};
use crate::startup::hub::{patient, PATIENCE};
use crate::startup::item::Awake;

/// With what one reading may take that is well within ten seconds.
const EVERY: Duration = Duration::from_secs(6);
/// What comes within this time is shown together.
const GATHER: Duration = Duration::from_millis(300);

/// One of the list, with what is known of it from elsewhere.
#[derive(Clone, Debug)]
pub struct Row {
    pub of: Arc<Service>,
    pub config: Shown<Arc<Config>>,
    /// Only of the one that is looked at closer.
    pub about: Shown<Arc<About>>,
}

/// All there is at one moment.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub rows: Vec<Row>,
    pub states: Shown<()>,
    pub configs: Shown<()>,
    /// Of how many an administrator would see more.
    pub refused: usize,
    pub clock: i64,
}

/// What somebody needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pace {
    pub interval: Duration,
    pub with_configs: bool,
}

pub struct Hub {
    states: Source<States>,
    configs: Source<Configs>,
    files: Worker<Vec<u16>, Arc<About>>,
    /// Which one is looked at closer.
    closer: Option<Key>,
    /// Those that came while somebody looked, and when: what was read of the name before is not theirs (SM-EDGE-806).
    came: HashMap<Key, Instant>,
    asked: Option<Instant>,
    asked_configs: Option<Instant>,
    pace: Option<Pace>,
    /// Since when there is something that was not told yet.
    new: Option<Instant>,
}

impl Hub {
    /// `wake` is called whenever there may be something new for [`Hub::tick`], on any thread.
    pub fn new(awake: Awake, wake: impl Fn() + Send + Sync + 'static) -> Hub {
        let wake = Arc::new(wake);
        let to = || {
            let wake = wake.clone();
            move || wake()
        };
        let patient = patient(awake, Instant::now() + PATIENCE);
        let (mut manager, mut other) = (None, None);
        Hub {
            states: Source::new(
                move |_| crate::metrics::read("services", "", || states(&mut manager)),
                to(),
            ),
            configs: Source::new(
                move |_| crate::metrics::read("service-configs", "", || configs(&mut other)),
                to(),
            ),
            files: Worker::new(
                move |path: &Vec<u16>| Arc::new(about(path, |volume| patient(volume))),
                || Arc::new(About::Unavailable(Lack::Unknown)),
                to(),
            ),
            closer: None,
            came: HashMap::new(),
            asked: None,
            asked_configs: None,
            pace: None,
            new: None,
        }
    }

    /// Nobody has looked for a while. What was read then is not shown as if it was of now.
    pub fn begin_again(&mut self, now: Instant) {
        self.states.begin_again(now);
        self.configs.begin_again(now);
        self.pace = None;
        self.came.clear();
        (self.asked, self.asked_configs) = (None, None);
    }

    /// Has all of it read at once.
    pub fn hurry(&mut self) {
        (self.asked, self.asked_configs) = (None, None);
    }

    /// Of this one the file is looked at too.
    pub fn look_closer(&mut self, key: Option<&Key>, now: Instant) {
        if self.closer.as_ref() != key {
            self.closer = key.cloned();
            self.want_file(now);
        }
    }

    fn want_file(&mut self, now: Instant) {
        let config = self
            .closer
            .as_ref()
            .and_then(|key| self.config(key, now).value());
        let path = config.and_then(|c| c.native().cloned());
        let is_due = |about: &Arc<About>| about.is_due();
        self.files.want(path, is_due, now);
    }

    fn config(&self, key: &Key, now: Instant) -> Shown<&Arc<Config>> {
        let came = self.came.get(key);
        match self.configs.shown(now) {
            Shown::Value(all) => match all.get(key) {
                Some(config) if came.is_none_or(|came| self.configs.read_at() > *came) => {
                    Shown::Value(config)
                }
                _ => Shown::Reading,
            },
            other => other.map(|_| unreachable!("only a value is one")),
        }
    }

    /// Takes in what has come, and asks anew when that is due. Whether anything else is to be shown now.
    pub fn tick(&mut self, pace: Pace, now: Instant) -> bool {
        if self.pace.replace(pace) != Some(pace) {
            self.states.every(pace.interval, now);
        }
        let before: Option<Vec<Key>> = self.keys(now);
        let mut is_new = self.states.look(now);
        if is_new {
            if let (Some(before), Some(all)) = (before, self.keys(now)) {
                let before: std::collections::HashSet<_> = before.into_iter().collect();
                self.came.retain(|key, _| all.contains(key));
                let new = all.into_iter().filter(|key| !before.contains(key));
                self.came.extend(new.map(|key| (key, now)));
            }
            silent(&self.states, 30, now);
        }
        if self.configs.look(now) {
            is_new = true;
            silent(&self.configs, 31, now);
            let read = self.configs.read_at();
            self.came.retain(|_, came| *came >= read);
        }
        if is_new {
            self.want_file(now);
        }
        is_new |= self.files.look(now);
        let is_due = |asked: Option<Instant>, every| asked.is_none_or(|asked| now >= asked + every);
        if is_due(self.asked, pace.interval) {
            self.asked = Some(now);
            self.states.ask(now, pace.interval);
        }
        // One that came is read as soon as that can be done.
        let is_due = is_due(self.asked_configs, EVERY) || !self.came.is_empty();
        if pace.with_configs && is_due && !self.configs.is_asked() {
            self.asked_configs = Some(now);
            self.configs.ask(now, EVERY);
        }
        if is_new {
            self.new.get_or_insert(now);
        }
        let is_all = !self.states.is_asked() && !self.configs.is_asked();
        let is_time = |new: &mut Instant| is_all || now >= *new + GATHER;
        self.new.take_if(is_time).is_some()
    }

    fn keys(&self, now: Instant) -> Option<Vec<Key>> {
        let states = self.states.shown(now).value()?;
        Some(states.all.iter().map(|s| s.key.clone()).collect())
    }

    /// When [`Hub::tick`] has something to do although nothing wakes it.
    pub fn due(&self, now: Instant) -> Instant {
        let pace = self.pace;
        let next = |asked: Option<Instant>, every: Duration| asked.map_or(now, |at| at + every);
        let states = pace.map(|pace| next(self.asked, pace.interval));
        let configs = pace.filter(|pace| pace.with_configs);
        let configs = configs.map(|_| next(self.asked_configs, EVERY));
        let late = [self.states.changes_at(), self.configs.changes_at()];
        let all = late.into_iter().chain([
            states,
            configs,
            self.files.changes_at(now),
            self.new.map(|new| new + GATHER),
        ]);
        all.flatten().min().unwrap_or(now + EVERY)
    }

    pub fn states(&self, now: Instant) -> Shown<&States> {
        self.states.shown(now)
    }

    pub fn snapshot(&self, now: Instant) -> Snapshot {
        let shown = self.states.shown(now);
        let configs = self.configs.shown(now).map(|_| ());
        let row = |of: &Arc<Service>| {
            let config = self.config(&of.key, now).map(Arc::clone);
            let is_closer = self.closer.as_ref() == Some(&of.key);
            let native = config.as_ref().value().and_then(|c| c.native().cloned());
            let about = match native.filter(|_| is_closer) {
                Some(path) => self.files.shown(&path, now).map(Arc::clone),
                None => Shown::Unavailable(Lack::Unknown),
            };
            Row {
                of: of.clone(),
                config,
                about,
            }
        };
        let rows: Vec<Row> = shown
            .value()
            .map_or(Vec::new(), |states| states.all.iter().map(row).collect());
        let is_refused = |row: &&Row| matches!(&row.config, Shown::Value(c) if c.is_refused());
        Snapshot {
            refused: rows.iter().filter(is_refused).count(),
            rows,
            states: shown.map(|_| ()),
            configs,
            clock: shown.value().map_or_else(crate::time::now, |s| s.clock),
        }
    }
}

fn silent<T: Send + 'static>(of: &Source<T>, number: u32, now: Instant) {
    if matches!(of.shown(now), Shown::Unavailable(Lack::NoAnswer)) {
        note(Event::SourceSilent(number));
    }
}

#[cfg(feature = "trial")]
mod counters {
    use crate::metrics::Counters;

    impl Counters for super::States {
        fn counters(&mut self) -> Vec<&mut u64> {
            Vec::new()
        }
    }

    impl Counters for super::Configs {
        fn counters(&mut self) -> Vec<&mut u64> {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{of_raw, sys, together};
    use super::*;
    use crate::startup::item::tests::awake;

    const PACE: Pace = Pace {
        interval: Duration::from_secs(1),
        with_configs: true,
    };

    fn states(names: &[&str]) -> States {
        let all: Vec<_> = names
            .iter()
            .map(|n| super::super::tests::service(n, 1, 0))
            .collect();
        together(all.clone(), Ok(vec![]), all, 0)
    }

    fn configs(names: &[&str], description: &str) -> Configs {
        let config = of_raw(sys::RawConfig {
            start: 3,
            is_late: Ok(false),
            has_trigger: Ok(false),
            description: Ok(description.encode_utf16().collect()),
            command: vec![],
            account: vec![],
        });
        let config = Arc::new(config);
        let name = |n: &&str| super::super::key(&n.encode_utf16().collect::<Vec<u16>>());
        names.iter().map(|n| (name(n), config.clone())).collect()
    }

    fn description(hub: &Hub, name: &str, now: Instant) -> Option<String> {
        let all = hub.snapshot(now).rows;
        let row = all.iter().find(|r| r.of.name.shown() == name)?;
        let config = row.config.as_ref().value()?;
        Some(config.description.as_ref().unwrap().shown())
    }

    /// What was read of a service before it was deleted is not that of another one with its name (SM-EDGE-806).
    #[test]
    fn one_that_was_made_anew_has_nothing_of_the_old_one() {
        let mut hub = Hub::new(awake(), || ());
        // Nothing of this computer.
        (hub.asked, hub.asked_configs) = (Some(Instant::now()), Some(Instant::now()));
        let start = Instant::now();
        let at = |n: u64| start + Duration::from_millis(n * 100);
        let gap = Duration::from_secs(30);
        let give = |hub: &mut Hub, names: &[&str], n: u64| {
            let before = hub.keys(at(n));
            hub.states.give(Ok(states(names)), at(n), gap);
            let _ = before;
        };
        give(&mut hub, &["a", "b"], 0);
        hub.configs
            .give(Ok(configs(&["a", "b"], "old")), at(0), gap);
        assert_eq!(description(&hub, "a", at(1)).as_deref(), Some("old"));
        hub.came.insert(super::super::key(&[97]), at(5));
        assert_eq!(description(&hub, "a", at(6)), None, "it is read anew");
        assert_eq!(description(&hub, "b", at(6)).as_deref(), Some("old"));
        hub.configs
            .give(Ok(configs(&["a", "b"], "new")), at(7), gap);
        assert_eq!(description(&hub, "a", at(8)).as_deref(), Some("new"));
    }

    #[test]
    fn it_is_read_from_windows() {
        let mut hub = Hub::new(awake(), || ());
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let now = Instant::now();
            assert!(now < until);
            hub.tick(PACE, now);
            let snapshot = hub.snapshot(now);
            let is_all = !snapshot.rows.is_empty()
                && snapshot.rows.iter().all(|r| r.config != Shown::Reading);
            if is_all {
                let named = snapshot.rows.iter().filter(|r| r.of.host.id().is_some());
                assert!(named.count() > 20);
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
