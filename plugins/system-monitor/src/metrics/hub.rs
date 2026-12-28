//! Has everything read once an interval, each source by itself (SM-REQ-327): what does not answer holds up nothing but
//! what depends on it. It belongs to whoever shows the values, and never waits.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::cards::{used, CardReader, Load, Used};
use super::computer::{
    battery, memory, Battery, NetworkReader, Networks, ProcessorReader, Processors,
};
use super::details::{about, About, DetailReader, Details, Worker};
use super::disks::{Disk, DiskReader, Numbers, OnDisks, Places, Space, VolumeReader};
use super::identity::Identity;
use super::processes::{self, List, Process};
use super::sys::computer::Memory;
use super::sys::plug::{self, Card, Plugged, Volume};
use crate::diagnostics::{note, Event};
use crate::source::{Lack, Shown, Source};

/// What is plugged in. One list that cannot be read takes nothing from the others.
#[derive(Clone, Debug)]
struct Devices {
    disks: Result<Vec<plug::Disk>, Lack>,
    volumes: Result<Vec<Volume>, Lack>,
    cards: Result<Vec<Card>, Lack>,
}

fn devices() -> Result<Devices, Lack> {
    super::read("devices", "", || {
        Ok(Devices {
            disks: plug::disks(),
            volumes: plug::volumes(),
            cards: plug::cards(),
        })
    })
}

#[cfg(feature = "trial")]
impl super::Counters for Devices {
    fn counters(&mut self) -> Vec<&mut u64> {
        Vec::new()
    }
}

/// A source, whatever it gives.
trait Any {
    fn look(&mut self, now: Instant) -> bool;
    fn ask(&mut self, now: Instant, interval: Duration);
    fn every(&mut self, interval: Duration, now: Instant);
    fn changes_at(&self) -> Option<Instant>;
    fn begin_again(&mut self, now: Instant);
    fn is_asked(&self) -> bool;
    fn is_silent(&self, now: Instant) -> bool;
}

impl<T: Send + 'static> Any for Source<T> {
    fn look(&mut self, now: Instant) -> bool {
        Source::look(self, now)
    }
    fn ask(&mut self, now: Instant, interval: Duration) {
        Source::ask(self, now, interval);
    }
    fn every(&mut self, interval: Duration, now: Instant) {
        Source::every(self, interval, now);
    }
    fn changes_at(&self) -> Option<Instant> {
        Source::changes_at(self)
    }
    fn begin_again(&mut self, now: Instant) {
        Source::begin_again(self, now);
    }
    fn is_asked(&self) -> bool {
        Source::is_asked(self)
    }
    fn is_silent(&self, now: Instant) -> bool {
        self.is_asked() && matches!(self.shown(now), Shown::Unavailable(Lack::NoAnswer))
    }
}

/// Read by the cards' sources, which have to know whom to ask about.
#[derive(Clone, Default)]
struct Latest(Arc<Mutex<Arc<Vec<Process>>>>);

impl Latest {
    fn set(&self, all: &Arc<Vec<Process>>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = all.clone();
    }

    fn known(&self) -> Vec<Identity> {
        let all = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        all.iter()
            .map(|p| p.id)
            .filter(Identity::is_known)
            .collect()
    }
}

/// What is read. Whatever nobody looks at is left alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wants {
    All,
    /// The processes, and what the cards do for them.
    Processes,
}

/// A device, what is known of it, and when that was read.
#[derive(Clone, Copy, Debug)]
pub struct Row<'a, K, T> {
    pub of: &'a K,
    pub shown: Shown<&'a T>,
    pub read_at: Instant,
}

pub struct Hub {
    pub processors: Source<Processors>,
    pub memory: Source<Memory>,
    /// None on a computer without one.
    pub battery: Source<Option<Battery>>,
    pub network: Source<Networks>,
    pub processes: Source<List>,
    devices: Source<Devices>,
    disks: BTreeMap<Plugged, Source<Disk>>,
    volumes: BTreeMap<OnDisks, Source<Space>>,
    cards: BTreeMap<Plugged, (Card, Source<Load>)>,
    details: Worker<Identity, Arc<Details>>,
    /// By the process too: another program may be at the path by the time another process is started from it.
    files: Worker<(Identity, Vec<u16>), Arc<About>>,
    numbers: Numbers,
    places: Places,
    latest: Latest,
    wake: Arc<dyn Fn() + Send + Sync>,
    interval: Duration,
    wants: Wants,
    /// When the next update is due.
    next: Option<Instant>,
    updates: u64,
}

impl Hub {
    /// `wake` is called whenever there may be something new for [`Hub::tick`], on any thread.
    pub fn new(interval: Duration, wake: impl Fn() + Send + Sync + 'static) -> Hub {
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let places = Places::default();
        let to = || {
            let wake = wake.clone();
            move || wake()
        };
        let (mut processors, mut network) = (ProcessorReader::default(), NetworkReader::default());
        let mut processes = processes::Reader::default();
        let mut details = DetailReader::default();
        let of = places.clone();
        Hub {
            processors: Source::new(move |gap| processors.read(gap), to()),
            memory: Source::new(|_| memory(), to()),
            battery: Source::new(|_| battery(), to()),
            network: Source::new(move |gap| network.read(gap), to()),
            processes: Source::new(move |gap| processes.read(gap), to()),
            devices: Source::new(|_| devices(), to()),
            disks: BTreeMap::new(),
            volumes: BTreeMap::new(),
            cards: BTreeMap::new(),
            details: Worker::new(
                move |of| Arc::new(details.read(of)),
                || Arc::new(Details::lacking(Lack::Unknown)),
                to(),
            ),
            files: Worker::new(
                move |(_, path): &(Identity, Vec<u16>)| {
                    Arc::new(about(path, |volume| of.power(volume)))
                },
                || Arc::new(About::Unavailable(Lack::Unknown)),
                to(),
            ),
            numbers: Numbers::default(),
            places,
            latest: Latest::default(),
            wake,
            interval,
            wants: Wants::All,
            next: None,
            updates: 0,
        }
    }

    /// From now on it is all read that often. A shorter one counts at once.
    pub fn set_interval(&mut self, interval: Duration, now: Instant) {
        if self.interval == interval {
            return;
        }
        self.interval = interval;
        self.next = self.next.map(|next| next.min(now + interval));
        self.each(|_, source| source.every(interval, now));
    }

    pub fn only(mut self, wants: Wants) -> Hub {
        self.wants = wants;
        self
    }

    /// Somebody looks again after nobody did, who had not called [`Hub::tick`] either: all is asked at once.
    pub fn begin_again(&mut self, now: Instant) {
        self.each(|_, source| source.begin_again(now));
        self.next = None;
    }

    /// An answer is still to come to what was asked.
    pub fn is_waiting(&mut self) -> bool {
        let mut is_waiting = self.details.is_waiting() || self.files.is_waiting();
        self.each(|_, source| is_waiting |= source.is_asked());
        is_waiting
    }

    /// All that is wanted, by a number of its own for the log.
    fn each(&mut self, mut to: impl FnMut(u32, &mut dyn Any)) {
        let all = self.wants == Wants::All;
        if all {
            to(1, &mut self.processors);
            to(2, &mut self.memory);
            to(3, &mut self.battery);
            to(4, &mut self.network);
        }
        to(5, &mut self.processes);
        to(6, &mut self.devices);
        // The file of a program is read only where it is certain that its disk is awake, and for that it has to be known
        // once which one that is.
        let all = all || !self.places.are_known();
        // What was asked before that is still taken in.
        let disks = self.disks.values_mut();
        disks.filter(|s| all || s.is_asked()).for_each(|s| to(7, s));
        let volumes = self.volumes.values_mut();
        volumes
            .filter(|s| all || s.is_asked())
            .for_each(|s| to(8, s));
        self.cards.values_mut().for_each(|(_, s)| to(9, s));
    }

    /// Takes in what has come, and asks anew when that is due. Whether anything else is to be shown now.
    pub fn tick(&mut self, now: Instant) -> bool {
        let mut changed = false;
        let was = (self.processes.read_at(), self.devices.read_at());
        self.each(|number, source| {
            let new = source.look(now);
            if new && source.is_silent(now) {
                note(Event::SourceSilent(number));
            }
            changed |= new;
        });
        let has_details = self.details.look(now);
        changed |= has_details;
        changed |= self.files.look(now);
        if self.devices.read_at() != was.1 {
            self.plugged(now);
        }
        if self.processes.read_at() != was.0 {
            self.listed(now);
            self.want_files(now, true);
        } else if has_details {
            self.want_files(now, false);
        }
        if self.next.is_none_or(|next| now >= next) {
            // By the plan and not by when it was looked, so that the intervals do not grow; but nothing is made up for.
            self.next = Some(match self.next {
                Some(next) if now < next + self.interval => next + self.interval,
                _ => now + self.interval,
            });
            self.updates += 1;
            let interval = self.interval;
            self.each(|_, source| source.ask(now, interval));
        }
        changed
    }

    /// When [`Hub::tick`] has something to do although nothing wakes it.
    pub fn due(&mut self, now: Instant) -> Instant {
        let mut first = self.next.unwrap_or(now);
        self.each(|_, source| {
            first = source.changes_at().map_or(first, |at| first.min(at));
        });
        let late = [self.details.changes_at(now), self.files.changes_at(now)];
        late.into_iter().flatten().fold(first, Instant::min)
    }

    /// How often it was asked for everything.
    pub fn updates(&self) -> u64 {
        self.updates
    }

    /// Asks about the processes that are new, and about what was refused of the others.
    fn listed(&mut self, now: Instant) {
        let Shown::Value(list) = self.processes.shown(now) else {
            return;
        };
        self.latest.set(&list.all);
        let all: Vec<Identity> = list.all.iter().map(|p| p.id).collect();
        let known = all.into_iter().filter(Identity::is_known);
        self.details.want(known, |details| details.is_due(), now);
    }

    /// Asks about the files that are new, and once an update about those that were left alone.
    fn want_files(&mut self, now: Instant, is_update: bool) {
        let Shown::Value(list) = self.processes.shown(now) else {
            return;
        };
        let native = |p: &Process| {
            let path = self.details.shown(&p.id, now).value()?.native.clone();
            Some((p.id, path?))
        };
        let files: Vec<_> = list.all.iter().filter_map(native).collect();
        self.files
            .want(files, |about| is_update && about.is_due(), now);
    }

    /// Has a source for each device that is there, and none for one that is not (SM-EDGE-309).
    fn plugged(&mut self, now: Instant) {
        let Shown::Value(devices) = self.devices.shown(now) else {
            return;
        };
        let devices = devices.clone();
        let interval = self.interval;
        let begin = |source: &mut dyn Any| source.ask(now, interval);
        let to = || {
            let wake = self.wake.clone();
            move || wake()
        };
        if let Ok(disks) = &devices.disks {
            let is_there = |of: &Plugged| disks.iter().any(|d| d.plugged == *of);
            self.disks.retain(|of, _| is_there(of));
            self.numbers.keep(disks.iter().map(|d| &d.plugged));
            for disk in disks {
                self.disks.entry(disk.plugged.clone()).or_insert_with(|| {
                    let (of, numbers) = (disk.plugged.clone(), self.numbers.clone());
                    let mut reader = DiskReader::default();
                    let read = move |gap| reader.read(&of, &numbers, gap);
                    let mut source = Source::new(read, to());
                    begin(&mut source);
                    source
                });
            }
        }
        if let (Ok(disks), Ok(volumes)) = (&devices.disks, &devices.volumes) {
            let of = |volume: &Volume| {
                let on = plug::candidates(volume, disks).into_iter();
                (volume.clone(), on.map(|d| d.plugged.clone()).collect())
            };
            let all: Vec<OnDisks> = volumes.iter().map(of).collect();
            self.volumes.retain(|of, _| all.contains(of));
            self.places.keep(&all);
            for of in all {
                self.volumes.entry(of).or_insert_with_key(|(volume, on)| {
                    let (numbers, places) = (self.numbers.clone(), self.places.clone());
                    let mut reader =
                        VolumeReader::new(volume.device.clone(), on.clone(), numbers, places);
                    let mut source = Source::new(move |_| reader.read(), to());
                    begin(&mut source);
                    source
                });
            }
        }
        if let Ok(cards) = &devices.cards {
            self.cards.retain(|_, (card, _)| cards.contains(card));
            for card in cards {
                self.cards.entry(card.plugged.clone()).or_insert_with(|| {
                    let (of, latest) = (card.clone(), self.latest.clone());
                    let mut reader = CardReader::default();
                    let read = move |gap| reader.read(&of, &latest.known(), gap);
                    let mut source = Source::new(read, to());
                    begin(&mut source);
                    (card.clone(), source)
                });
            }
        }
    }

    /// The list of a kind of device, or why there is none.
    fn devices<T>(
        &self,
        now: Instant,
        of: impl Fn(&Devices) -> &Result<Vec<T>, Lack>,
    ) -> Shown<()> {
        let devices = self.devices.shown(now);
        devices.and_then(|d| of(d).as_ref().map(|_| ()).map_err(|l| *l).into())
    }

    pub fn disks(&self, now: Instant) -> Shown<Vec<Row<'_, Plugged, Disk>>> {
        let all = self.devices(now, |d| &d.disks);
        all.map(|()| self.disks.iter().map(|(of, s)| row(of, s, now)).collect())
    }

    pub fn volumes(&self, now: Instant) -> Shown<Vec<Row<'_, Volume, Space>>> {
        // Which there are is known only together with the disks they are on.
        let disks = self.devices(now, |d| &d.disks);
        let all = disks.and_then(|()| self.devices(now, |d| &d.volumes));
        all.map(|()| {
            let all = self.volumes.iter();
            all.map(|((of, _), s)| row(of, s, now)).collect()
        })
    }

    /// Without those that are only the processor in another guise (SM-REQ-318).
    pub fn cards(&self, now: Instant) -> Shown<Vec<Row<'_, Card, Load>>> {
        let all = self.devices(now, |d| &d.cards);
        all.map(|()| {
            let all = self.cards.values().map(|(of, s)| row(of, s, now));
            all.filter(|r| !matches!(r.shown, Shown::Value(load) if load.is_software))
                .collect()
        })
    }

    /// What the process has used of all cards, by their places in [`Hub::cards`].
    pub fn cards_of(&self, id: &Identity, now: Instant) -> Shown<Used> {
        self.cards(now).map(|cards| used_of(&cards, id))
    }

    pub fn details(&self, id: &Identity, now: Instant) -> Shown<&Arc<Details>> {
        // Of one that is gone, or cannot be told from the next, there will be none.
        match id.is_known() && self.details.knows(id) {
            true => self.details.shown(id, now),
            false => Shown::Unavailable(Lack::Unknown),
        }
    }

    /// What the file of the program says, if it is known which that is.
    pub fn file(&self, id: &Identity, now: Instant) -> Shown<&Arc<About>> {
        self.details(id, now)
            .and_then(|details| match &details.native {
                Some(path) => self.files.shown(&(*id, path.clone()), now),
                None => details
                    .path
                    .as_ref()
                    .and_then(|_| Shown::Unavailable(Lack::Unknown)),
            })
    }

    /// Its command line may be another by now, which only it decides (SM-EDGE-313).
    pub fn read_again(&mut self, id: &Identity, now: Instant) {
        self.details.again(id, now);
    }
}

/// What the process has used of `cards`, by their places among them.
pub fn used_of(cards: &[Row<'_, Card, Load>], id: &Identity) -> Used {
    used(cards.iter().map(|card| {
        let load = card.shown.as_ref();
        // One that began after the card was asked is there the next time.
        load.and_then(|l| l.processes.get(id).copied().unwrap_or(Shown::Reading))
    }))
}

fn row<'a, K, T: Send + 'static>(of: &'a K, source: &'a Source<T>, now: Instant) -> Row<'a, K, T> {
    Row {
        of,
        shown: source.shown(now),
        read_at: source.read_at(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{channel, Receiver};

    use super::*;

    const EVERY: Duration = Duration::from_millis(300);

    fn until(hub: &mut Hub, woken: &Receiver<()>, is: impl Fn(&Hub, Instant) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !is(hub, Instant::now()) {
            assert!(Instant::now() < end, "it did not come");
            let left = hub
                .due(Instant::now())
                .saturating_duration_since(Instant::now());
            let _ = woken.recv_timeout(left);
            hub.tick(Instant::now());
        }
    }

    #[test]
    fn everything_of_this_computer_is_there_after_two_updates() {
        let (woken, wake) = channel();
        let woken = Mutex::new(woken);
        let mut hub = Hub::new(EVERY, move || {
            let _ = woken.lock().unwrap().send(());
        });
        assert_eq!(hub.processors.shown(Instant::now()), Shown::Reading);
        until(&mut hub, &wake, |hub, now| {
            let all = hub.processors.shown(now).and_then(|p| p.all);
            let list = hub.processes.shown(now).value();
            let own = list.and_then(|l| l.all.iter().find(|p| p.id.pid == std::process::id()));
            let own = own.map(|p| p.id);
            all.value().is_some()
                && hub.memory.shown(now).value().is_some()
                && hub.battery.shown(now).value().is_some()
                && hub.network.shown(now).value().is_some()
                && hub.disks(now).value().is_some_and(|d| !d.is_empty())
                && hub.volumes(now).value().is_some_and(|v| {
                    v.iter()
                        .any(|v| v.shown.value().is_some_and(|s| s.free.value().is_some()))
                })
                && hub.cards(now).value().is_some()
                && own.is_some_and(|own| {
                    hub.details(&own, now).value().is_some()
                        && hub
                            .file(&own, now)
                            .value()
                            .is_some_and(|about| matches!(**about, About::Said(_)))
                })
        });
        let before = hub.updates();
        until(&mut hub, &wake, |hub, _| hub.updates() >= before + 2);
        assert!(hub
            .disks
            .values()
            .all(|d| d.shown(Instant::now()).value().is_some()));
    }

    #[test]
    fn only_what_is_wanted_is_read_and_the_disks_until_their_volumes_are_known() {
        let (woken, wake) = channel();
        let woken = Mutex::new(woken);
        let mut hub = Hub::new(EVERY, move || {
            let _ = woken.lock().unwrap().send(());
        })
        .only(Wants::Processes);
        until(&mut hub, &wake, |hub, now| {
            let list = hub.processes.shown(now).value();
            let own = list.and_then(|l| l.all.iter().find(|p| p.id.pid == std::process::id()));
            let file = own.and_then(|own| hub.file(&own.id, now).value());
            file.is_some_and(|about| matches!(**about, About::Said(_)))
                && hub.places.are_known()
                && !hub.disks.values().any(Source::is_asked)
                && !hub.volumes.values().any(Source::is_asked)
        });
        let read = |hub: &Hub| hub.disks.values().map(Source::read_at).collect::<Vec<_>>();
        let (disks, before) = (read(&hub), hub.updates());
        until(&mut hub, &wake, |hub, _| hub.updates() >= before + 2);
        assert_eq!(read(&hub), disks);
        let now = Instant::now();
        assert_eq!(hub.processors.shown(now), Shown::Reading);
        assert!(!hub.processors.is_asked() && !hub.network.is_asked());
        // Nobody looks for a while.
        let later = now + Duration::from_secs(60);
        hub.begin_again(later);
        assert!(hub.processes.shown(later).value().is_none());
        assert_eq!(hub.due(later), later);
    }

    #[test]
    fn volumes_are_unknown_when_the_disks_they_are_on_are() {
        let (woken, wake) = channel();
        let mut hub = Hub::new(EVERY * 100, || {});
        let read = |_| {
            Ok(Devices {
                disks: Err(Lack::Administrator),
                volumes: Ok(Vec::new()),
                cards: Ok(Vec::new()),
            })
        };
        hub.devices = Source::new(read, move || woken.send(()).unwrap());
        hub.tick(Instant::now());
        wake.recv().unwrap();
        hub.tick(Instant::now());
        let now = Instant::now();
        let lack = Some(Lack::Administrator);
        let why = |shown: Shown<usize>| match shown {
            Shown::Unavailable(lack) => Some(lack),
            _ => None,
        };
        assert_eq!(why(hub.disks(now).map(|d| d.len())), lack);
        assert_eq!(why(hub.volumes(now).map(|v| v.len())), lack);
        assert_eq!(hub.cards(now).map(|c| c.len()), Shown::Value(0));
    }

    #[test]
    fn a_new_interval_counts_at_once_if_it_is_shorter() {
        let mut hub = Hub::new(EVERY * 100, || {});
        let start = Instant::now();
        hub.tick(start);
        assert_eq!(hub.updates(), 1);
        hub.set_interval(EVERY, start);
        assert!(hub.due(start) <= start + EVERY);
        hub.tick(start + EVERY);
        assert_eq!(hub.updates(), 2);
        // Nothing is made up for after a break.
        hub.tick(start + EVERY * 9);
        hub.tick(start + EVERY * 9);
        assert_eq!(hub.updates(), 3);
    }
}
