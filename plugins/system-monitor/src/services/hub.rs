//! Has the services read as long as somebody needs them: how they are at the interval of the settings, and what is written of
//! them often enough for whatever another program changes to be seen within ten seconds (SM-REQ-807).

use std::collections::{HashMap, HashSet};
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
    /// That of the one that is looked at closer.
    file: Option<Vec<u16>>,
    /// Those that came while somebody looked, and when: what was read of the name before is not theirs (SM-EDGE-806).
    came: HashMap<Key, Instant>,
    /// Those there were when that could last be read, however often it could not since.
    last: Option<HashSet<Key>>,
    /// They could not be read since then: any of them may be another of the same name by now.
    is_broken: bool,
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
            file: None,
            came: HashMap::new(),
            last: None,
            is_broken: false,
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
        (self.asked, self.asked_configs) = (None, None);
        // Any of them may be another of the same name by now.
        self.is_broken = true;
    }

    /// One of them was changed just now: it is not waited for.
    pub fn hurry(&mut self) {
        self.asked = None;
    }

    /// What the file says of itself that is looked at closer, which is read although all else may rest. The services are not
    /// asked anything for it.
    pub fn look_at(&mut self, file: Option<&Vec<u16>>, now: Instant) -> Shown<Arc<About>> {
        self.file = file.cloned();
        self.files.look(now);
        let is_due = |about: &Arc<About>| about.is_due();
        self.files.want(self.file.clone(), is_due, now);
        match &self.file {
            Some(file) => self.files.shown(file, now).map(Arc::clone),
            None => Shown::Unavailable(Lack::Unknown),
        }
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
        let mut is_new = self.states.look(now);
        if is_new {
            self.compare(now);
            silent(&self.states, 30, now);
        }
        if self.configs.look(now) {
            is_new = true;
            silent(&self.configs, 31, now);
            let read = self.configs.read_at();
            self.came.retain(|_, came| *came >= read);
        }
        let is_due = |asked: Option<Instant>, every| asked.is_none_or(|asked| now >= asked + every);
        if is_due(self.asked, pace.interval) {
            self.asked = Some(now);
            self.states.ask(now, pace.interval);
        }
        // One that came is read as soon as that can be done. Nothing is before it is known which there are: it might be of
        // one that is gone by then.
        let is_due = is_due(self.asked_configs, EVERY) || !self.came.is_empty();
        let is_due = is_due && matches!(self.states.shown(now), Shown::Value(_));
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

    /// Notes which of them were not there the last time. When they could not be read since, that is not known of any.
    fn compare(&mut self, now: Instant) {
        let states = match self.states.shown(now) {
            Shown::Value(states) => states,
            Shown::Unavailable(_) => return self.is_broken = true,
            Shown::Reading => return,
        };
        let all: HashSet<Key> = states.all.iter().map(|s| s.key.clone()).collect();
        self.came.retain(|key, _| all.contains(key));
        let is_broken = std::mem::take(&mut self.is_broken);
        let last = self.last.as_ref();
        let is_new = |key: &&Key| {
            // Of the first ones it is not known either: what is written of them may have been read before.
            let is_other = last.is_none_or(|last| !last.contains(*key));
            is_broken || is_other || states.came.contains(*key)
        };
        let new: Vec<Key> = all.iter().filter(is_new).cloned().collect();
        self.came.extend(new.into_iter().map(|key| (key, now)));
        self.last = Some(all);
    }

    /// When [`Hub::tick`] has something to do although nothing wakes it.
    pub fn due(&self, now: Instant) -> Instant {
        let pace = self.pace;
        let next = |asked: Option<Instant>, every: Duration| asked.map_or(now, |at| at + every);
        let states = pace.map(|pace| next(self.asked, pace.interval));
        // While that question is on its way nothing is asked, however long it takes: its answer wakes whoever waits.
        let is_known = matches!(self.states.shown(now), Shown::Value(_));
        let configs = pace.filter(|p| p.with_configs && is_known && !self.configs.is_asked());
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
            let of = of.clone();
            Row { of, config }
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
        let give = |hub: &mut Hub, names: Result<&[&str], Lack>, n: u64| {
            hub.states.give(names.map(states), at(n), gap);
            hub.compare(at(n));
        };
        give(&mut hub, Ok(&["a", "b"]), 0);
        hub.configs
            .give(Ok(configs(&["a", "b"], "old")), at(1), gap);
        assert_eq!(description(&hub, "a", at(2)).as_deref(), Some("old"));
        // It went, and then there is one of that name again.
        give(&mut hub, Ok(&["b"]), 3);
        give(&mut hub, Ok(&["a", "b"]), 5);
        assert_eq!(description(&hub, "a", at(6)), None, "it is read anew");
        assert_eq!(description(&hub, "b", at(6)).as_deref(), Some("old"));
        hub.configs
            .give(Ok(configs(&["a", "b"], "new")), at(7), gap);
        assert_eq!(description(&hub, "a", at(8)).as_deref(), Some("new"));
        // It may all have been while nothing could be read.
        give(&mut hub, Err(Lack::Unknown), 8);
        give(&mut hub, Ok(&["a", "b"]), 9);
        assert_eq!(description(&hub, "a", at(9)), None);
        assert_eq!(description(&hub, "b", at(9)), None);
        hub.configs
            .give(Ok(configs(&["a", "b"], "newer")), at(10), gap);
        assert_eq!(description(&hub, "b", at(11)).as_deref(), Some("newer"));
        // Also when nobody looked meanwhile.
        give(&mut hub, Ok(&["b"]), 12);
        hub.begin_again(at(13));
        give(&mut hub, Ok(&["a", "b"]), 14);
        assert_eq!(description(&hub, "a", at(15)), None);
        // One may have gone and another come within that time, so that it seems to have been there all along.
        hub.configs
            .give(Ok(configs(&["a", "b"], "newest")), at(16), gap);
        assert_eq!(description(&hub, "b", at(17)).as_deref(), Some("newest"));
        hub.begin_again(at(18));
        give(&mut hub, Ok(&["a", "b"]), 19);
        assert_eq!(description(&hub, "b", at(20)), None);
    }

    /// The settings of one that was deleted came first, and those that are there only after them.
    #[test]
    fn what_was_read_before_it_was_known_which_there_are_is_not_theirs() {
        let mut hub = Hub::new(awake(), || ());
        let start = Instant::now();
        let at = |n: u64| start + Duration::from_millis(n * 100);
        let gap = Duration::from_secs(30);
        hub.configs.give(Ok(configs(&["a"], "old")), at(0), gap);
        hub.states.give(Ok(states(&["a"])), at(1), gap);
        hub.compare(at(2));
        assert_eq!(description(&hub, "a", at(3)), None);
        hub.configs.give(Ok(configs(&["a"], "new")), at(4), gap);
        assert_eq!(description(&hub, "a", at(5)).as_deref(), Some("new"));
    }

    /// Nor are they asked for before that, and nobody is woken for them again and again.
    #[test]
    fn the_settings_are_asked_for_once_it_is_known_which_there_are() {
        let mut hub = Hub::new(awake(), || ());
        let now = Instant::now();
        hub.states.hang(now);
        hub.tick(PACE, now);
        assert!(!hub.configs.is_asked());
        assert!(hub.due(now) > now);
        let gap = Duration::from_secs(30);
        hub.states.give(Ok(states(&["a"])), now, gap);
        hub.compare(now);
        hub.tick(PACE, now);
        assert!(hub.configs.is_asked());
    }

    /// What was written of them may have been read while they could not be.
    #[test]
    fn what_was_read_before_the_first_of_them_could_be_is_not_theirs() {
        let mut hub = Hub::new(awake(), || ());
        let start = Instant::now();
        let at = |n: u64| start + Duration::from_millis(n * 100);
        let gap = Duration::from_secs(30);
        hub.states.give(Err(Lack::Unknown), at(0), gap);
        hub.compare(at(0));
        hub.configs.give(Ok(configs(&["a"], "old")), at(1), gap);
        hub.states.give(Ok(states(&["a"])), at(2), gap);
        hub.compare(at(2));
        assert_eq!(description(&hub, "a", at(3)), None);
        hub.configs.give(Ok(configs(&["a"], "new")), at(4), gap);
        assert_eq!(description(&hub, "a", at(5)).as_deref(), Some("new"));
    }

    /// It was there the last time and is there now, but not when they were first asked for this time.
    #[test]
    fn one_that_was_made_anew_within_one_reading_has_nothing_of_the_old_one() {
        let mut hub = Hub::new(awake(), || ());
        let start = Instant::now();
        let at = |n: u64| start + Duration::from_millis(n * 100);
        let gap = Duration::from_secs(30);
        hub.states.give(Ok(states(&["a", "b"])), at(0), gap);
        hub.compare(at(0));
        hub.configs
            .give(Ok(configs(&["a", "b"], "old")), at(1), gap);
        let service = |n: &str| super::super::tests::service(n, 1, 0);
        let (before, after) = (vec![service("b")], vec![service("a"), service("b")]);
        let states = together(before, Ok(vec![]), after, 0);
        hub.states.give(Ok(states), at(2), gap);
        hub.compare(at(2));
        assert_eq!(description(&hub, "a", at(3)), None);
        assert_eq!(description(&hub, "b", at(3)).as_deref(), Some("old"));
    }

    /// Whoever waits for something to do is not woken again and again because of a question that is not answered yet.
    #[test]
    fn nothing_is_due_while_it_is_asked() {
        let mut hub = Hub::new(awake(), || ());
        let start = Instant::now();
        let gap = Duration::from_secs(60);
        hub.pace = Some(PACE);
        hub.states.give(Ok(states(&["a"])), start, gap);
        hub.configs.give(Ok(configs(&["a"], "")), start, gap);
        hub.asked_configs = Some(start);
        let now = start + EVERY + Duration::from_secs(1);
        hub.asked = Some(now);
        assert!(hub.due(now) <= now);
        hub.configs.hang(now);
        assert!(hub.due(now) > now);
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
