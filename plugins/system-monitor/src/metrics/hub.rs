//! Has everything read once an interval, each source by itself (SM-REQ-327): what does not answer holds up nothing but
//! what depends on it. There is one for all pages, which never waits: no device is asked twice because two of them show it.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::cards::{used, CardReader, Had, Load, Used};
use super::computer::{
    battery, memory, Battery, NetworkReader, Networks, ProcessorReader, Processors,
};
use super::details::{about, About, DetailReader, Details, Worker};
use super::disks::{Disk, DiskReader, Numbers, OnDisks, Places, Space, VolumeReader};
use super::identity::Identity;
use super::processes::{self, List, Process};
use super::sys::computer::Memory;
use super::sys::plug::{self, Card, Plugged, Volume};
use super::traffic::{Traffic, TrafficReader};
use crate::diagnostics::{note, Event};
use crate::flows::speed::Now;
use crate::heat::sys::ticks;
use crate::source::{Lack, Read, Shown, Source};

/// What is read of the same again sooner than this says little of how much there is in a second.
const APART: Duration = Duration::from_millis(500);

/// What is plugged in. One list that cannot be read takes nothing from the others.
#[derive(Clone, Debug)]
struct Devices {
    disks: Result<Vec<plug::Disk>, Lack>,
    volumes: Result<Vec<Volume>, Lack>,
    cards: Result<Vec<Card>, Lack>,
}

/// `only`: of the volumes just those with one of these letters.
fn devices(only: Option<&[char]>) -> Result<Devices, Lack> {
    let mut devices = all_devices()?;
    if let (Some(only), Ok(volumes)) = (only, &mut devices.volumes) {
        volumes.retain(|v| only.contains(&v.letter));
    }
    Ok(devices)
}

fn all_devices() -> Result<Devices, Lack> {
    #[cfg(feature = "trial")]
    if let Some((disks, volumes, cards)) = crate::trial::fake::devices() {
        return Ok(Devices {
            disks: Ok(disks),
            volumes: Ok(volumes),
            cards: Ok(cards),
        });
    }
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

/// For the sources that have to know whom to ask about.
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

/// How often what is read. What nobody looks at is left alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pace {
    /// The computer as a whole, and its devices.
    pub computer: Option<Duration>,
    /// The processes, and what the cards do for them.
    pub processes: Option<Duration>,
}

impl Pace {
    pub fn all(interval: Duration) -> Pace {
        Pace {
            computer: Some(interval),
            processes: Some(interval),
        }
    }

    /// Of what both have to do with: the more often of the two.
    fn of(self, whose: Whose) -> Option<Duration> {
        match whose {
            Whose::Computer => self.computer,
            Whose::Processes => self.processes,
            Whose::Both => match (self.computer, self.processes) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Whose {
    Computer,
    Processes,
    Both,
}

/// For whom there may be something else to show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct News {
    pub computer: bool,
    pub processes: bool,
}

impl News {
    fn add(&mut self, whose: Whose) {
        self.computer |= whose != Whose::Processes;
        self.processes |= whose != Whose::Computer;
    }
}

/// A device, what is known of it, and when that was read.
#[derive(Clone, Copy, Debug)]
pub struct Row<'a, K, T> {
    pub of: &'a K,
    pub shown: Shown<&'a T>,
    pub read_at: Instant,
    pub last: Option<Read>,
}

pub struct Hub {
    pub processors: Source<Processors>,
    pub memory: Source<Memory>,
    /// None on a computer without one.
    pub battery: Source<Option<Battery>>,
    pub network: Source<Networks>,
    pub processes: Source<List>,
    traffic: Source<Traffic>,
    /// The same as the service counts it, which is exact. None when it does not.
    counted: Option<Arc<Now>>,
    met: Met,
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
    /// Nothing is read of a process but what the list of them says.
    is_brief: bool,
    pace: Pace,
    /// When the next update is due: of the computer, and of the processes.
    next: [Option<Instant>; 2],
    news: News,
    updates: u64,
}

impl Hub {
    /// `wake` is called whenever there may be something new for [`Hub::tick`], on any thread.
    pub fn new(interval: Duration, wake: impl Fn() + Send + Sync + 'static) -> Hub {
        Hub::of(interval, None, wake)
    }

    /// For the history: no titles, no files, no command lines, not what a card does for each process, and of the volumes only
    /// those with these letters.
    pub fn brief(
        interval: Duration,
        volumes: Vec<char>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Hub {
        Hub::of(interval, Some(volumes), wake)
    }

    fn of(
        interval: Duration,
        only: Option<Vec<char>>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Hub {
        let is_brief = only.is_some();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let places = Places::default();
        let to = || {
            let wake = wake.clone();
            move || wake()
        };
        let mut network = NetworkReader::default();
        let mut processors = match is_brief {
            true => ProcessorReader::brief(),
            false => ProcessorReader::default(),
        };
        let mut processes = match is_brief {
            true => processes::Reader::without_titles(),
            false => processes::Reader::default(),
        };
        let mut details = DetailReader::default();
        let of = places.clone();
        let latest = Latest::default();
        let (mut traffic, whom) = (TrafficReader::default(), latest.clone());
        Hub {
            processors: Source::new(move |gap| processors.read(gap), to()),
            memory: Source::new(|_| memory(), to()),
            battery: Source::new(|_| battery(), to()),
            network: Source::new(move |gap| network.read(gap), to()),
            processes: Source::new(move |gap| processes.read(gap), to()),
            counted: None,
            met: Met::default(),
            traffic: Source::new(move |gap| traffic.read(&whom.known(), gap), to()),
            devices: Source::new(move |_| devices(only.as_deref()), to()),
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
            latest,
            wake,
            is_brief,
            pace: Pace::all(interval),
            next: [None; 2],
            news: News::default(),
            updates: 0,
        }
    }

    /// From now on it is read that often. A shorter interval counts at once; and what is wanted again after nobody looked
    /// at it is asked at once, and none of what was known of it is shown if that is too old.
    pub fn set_pace(&mut self, pace: Pace, now: Instant) {
        let was = std::mem::replace(&mut self.pace, pace);
        if was == pace {
            return;
        }
        let sides = [
            (was.computer, pace.computer),
            (was.processes, pace.processes),
        ];
        for (next, side) in self.next.iter_mut().zip(sides) {
            *next = match side {
                (Some(_), Some(interval)) => next.map(|next| next.min(now + interval)),
                _ => None,
            };
        }
        self.each(|_, whose, source| match (was.of(whose), pace.of(whose)) {
            (None, Some(_)) => source.begin_again(now),
            (Some(_), Some(interval)) => source.every(interval, now),
            (_, None) => {}
        });
        if pace.processes.is_none() {
            // The cards are not asked about processes nobody looks at.
            self.latest.set(&Arc::default());
        }
    }

    /// Says of the volume of a file whether it may be read now, for whoever reads others than those of processes.
    pub fn power(&self) -> impl Fn(&str) -> super::sys::device::Power + Send + Sync + 'static {
        let places = self.places.clone();
        move |volume| places.power(volume)
    }

    /// An answer is still to come to what was asked.
    pub fn is_waiting(&mut self) -> bool {
        let mut is_waiting = self.details.is_waiting() || self.files.is_waiting();
        self.each(|_, _, source| is_waiting |= source.is_asked());
        is_waiting
    }

    /// All that is wanted, by a number of its own for the log. What was asked before nobody wanted it any more is still
    /// taken in.
    fn each(&mut self, mut to: impl FnMut(u32, Whose, &mut dyn Any)) {
        use Whose::*;
        let (pace, is_brief) = (self.pace, self.is_brief);
        let mut to = |number, whose, source: &mut dyn Any| {
            if pace.of(whose).is_some() || source.is_asked() {
                to(number, whose, source);
            }
        };
        to(1, Computer, &mut self.processors);
        to(2, Computer, &mut self.memory);
        to(3, Computer, &mut self.battery);
        to(4, Computer, &mut self.network);
        to(5, Processes, &mut self.processes);
        if !is_brief {
            to(10, Processes, &mut self.traffic);
        }
        to(6, Both, &mut self.devices);
        self.disks.values_mut().for_each(|s| to(7, Computer, s));
        self.volumes.values_mut().for_each(|s| to(8, Computer, s));
        self.cards.values_mut().for_each(|(_, s)| to(9, Both, s));
    }

    /// For whom there may be something else to show since the last time this was asked.
    pub fn take_news(&mut self) -> News {
        std::mem::take(&mut self.news)
    }

    /// Takes in what has come, and asks anew when that is due. Whether anything else is to be shown now.
    pub fn tick(&mut self, now: Instant) -> bool {
        let mut news = self.news;
        let mut changed = false;
        let was = (self.processes.read_at(), self.devices.read_at());
        self.each(|number, whose, source| {
            let new = source.look(now);
            if new && source.is_silent(now) {
                note(Event::SourceSilent(number));
            }
            if new {
                news.add(whose);
            }
            changed |= new;
        });
        let has_details = self.details.look(now);
        if has_details | self.files.look(now) {
            news.add(Whose::Processes);
            changed = true;
        }
        if self.devices.read_at() != was.1 {
            self.plugged(now);
        }
        if self.pace.processes.is_none() || self.is_brief {
            // What is still taken in is of no use to anybody.
        } else if self.processes.read_at() != was.0 {
            self.listed(now);
            self.want_files(now, true);
        } else if has_details {
            self.want_files(now, false);
        }
        let pace = self.pace;
        let mut is_due = [false; 2];
        for (n, interval) in [pace.computer, pace.processes].into_iter().enumerate() {
            let next = &mut self.next[n];
            let Some(interval) = interval.filter(|_| next.is_none_or(|next| now >= next)) else {
                continue;
            };
            // By the plan and not by when it was looked, so that the intervals do not grow; but nothing is made up for.
            *next = Some(match *next {
                Some(next) if now < next + interval => next + interval,
                _ => now + interval,
            });
            is_due[n] = true;
        }
        let [computer, processes] = is_due;
        if computer != processes && pace.computer == pace.processes {
            // As often, but at other times: everything would be drawn twice as often. The one that was asked waits for the other.
            let (asked, other) = if computer { (0, 1) } else { (1, 0) };
            if let (Some(interval), Some(next)) = (pace.computer, self.next[other]) {
                let is_soon = next < now + APART;
                self.next[asked] = Some(if is_soon { next + interval } else { next });
            }
        }
        if computer || processes {
            self.updates += 1;
            // Time goes on there, whatever comes.
            news.computer |= computer;
            let by_processes = pace.computer.is_none() || pace.processes < pace.computer;
            let is_by_processes = pace.processes.is_some() && by_processes;
            self.each(|_, whose, source| {
                let is_due = match whose {
                    Whose::Computer => computer,
                    Whose::Processes => processes,
                    Whose::Both if is_by_processes => processes,
                    Whose::Both => computer,
                };
                if let Some(interval) = pace.of(whose).filter(|_| is_due) {
                    source.ask(now, interval);
                }
            });
        }
        self.news = news;
        changed
    }

    /// When [`Hub::tick`] has something to do although nothing wakes it.
    pub fn due(&mut self, now: Instant) -> Instant {
        let pace = self.pace;
        let next = |n: usize, side: Option<Duration>| side.map(|_| self.next[n].unwrap_or(now));
        let next = [next(0, pace.computer), next(1, pace.processes)];
        // With nothing to read there is nothing to wait for but what was asked before.
        let mut first = now + Duration::from_secs(60);
        first = next.into_iter().flatten().fold(first, Instant::min);
        self.each(|_, _, source| {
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
        self.met.meet(&all, clock(), ticks());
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
        let (pace, is_brief) = (self.pace, self.is_brief);
        let begin = |whose: Whose, source: &mut dyn Any| {
            if let Some(interval) = pace.of(whose) {
                source.ask(now, interval);
            }
        };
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
                    let mut reader = match is_brief {
                        true => DiskReader::brief(),
                        false => DiskReader::default(),
                    };
                    let read = move |gap| reader.read(&of, &numbers, gap);
                    let mut source = Source::new(read, to());
                    begin(Whose::Computer, &mut source);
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
                    begin(Whose::Computer, &mut source);
                    source
                });
            }
        }
        if let Ok(cards) = &devices.cards {
            self.cards.retain(|_, (card, _)| cards.contains(card));
            for card in cards {
                self.cards.entry(card.plugged.clone()).or_insert_with(|| {
                    let (of, latest) = (card.clone(), self.latest.clone());
                    let mut reader = match is_brief {
                        true => CardReader::brief(),
                        false => CardReader::default(),
                    };
                    let read = move |gap| reader.read(&of, &latest.known(), gap);
                    let mut source = Source::new(read, to());
                    begin(Whose::Both, &mut source);
                    (card.clone(), source)
                });
            }
        }
    }

    /// The disks a volume is on, once that is known.
    pub fn disks_of(&self, volume: &Volume) -> Option<Vec<Plugged>> {
        self.places.on(&volume.device)
    }

    /// The disks with a number each that says which they are.
    pub fn disks_by(
        &self,
        now: Instant,
    ) -> impl Iterator<Item = (&plug::Disk, Row<'_, Plugged, Disk>)> {
        let there = match self.devices.shown(now) {
            Shown::Value(devices) => devices.disks.as_deref().unwrap_or_default(),
            _ => &[],
        };
        there.iter().filter_map(move |disk| {
            let (of, source) = self.disks.get_key_value(&disk.plugged)?;
            Some((disk, row(of, source, now)))
        })
    }

    /// The volume with the letter.
    pub fn volume(&self, letter: char) -> Option<&Volume> {
        self.volumes
            .keys()
            .map(|(v, _)| v)
            .find(|v| v.letter == letter)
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

    /// Those that were there when the list was last known, whether it can be had now or not.
    pub fn disks_there(&self, now: Instant) -> Vec<Row<'_, Plugged, Disk>> {
        self.disks.iter().map(|(of, s)| row(of, s, now)).collect()
    }

    /// Whether there is a list of the disks at all.
    pub fn list_of_disks(&self, now: Instant) -> Shown<()> {
        self.devices(now, |d| &d.disks)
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
        self.list_of_cards(now).map(|()| self.cards_there(now))
    }

    /// The same whether the list of them can be had now or not.
    pub fn cards_there(&self, now: Instant) -> Vec<Row<'_, Card, Load>> {
        let all = self.cards.values().map(|(of, s)| row(of, s, now));
        let is_one = |r: &Row<'_, Card, Load>| match r.shown {
            Shown::Value(load) => !load.is_software,
            _ => true,
        };
        let mut all: Vec<_> = all.filter(is_one).collect();
        // As Windows' own task manager has them: in the order in which they were found.
        all.sort_by_key(|r| r.of.number);
        all
    }

    pub fn list_of_cards(&self, now: Instant) -> Shown<()> {
        self.devices(now, |d| &d.cards)
    }

    /// What the process has used of all cards, by their places in [`Hub::cards`].
    pub fn cards_of(&self, id: &Identity, now: Instant) -> Shown<Used> {
        self.cards(now).map(|cards| used_of(&had_of(&cards, id)))
    }

    pub fn set_counted(&mut self, all: Option<Arc<Now>>) {
        self.counted = all;
    }

    /// What it sends and receives in a second.
    pub fn traffic_of(&self, id: &Identity, now: Instant) -> Shown<f64> {
        if let Some(all) = &self.counted {
            // Windows says it by the number alone, which another may have had a moment ago.
            return match self.met.0.get(id) {
                Some(began) if all.is_all_of(*began) => Shown::Value(all.owner(id.pid).both()),
                _ => Shown::Reading,
            };
        }
        let all = self.traffic.shown(now);
        // One that began after they were asked is there the next time.
        all.and_then(|all| all.get(id).copied().unwrap_or(Shown::Reading))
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

/// Since when each process is known to be there, by the clock that nobody sets ([`ticks`]).
#[derive(Default)]
struct Met(HashMap<Identity, u64>);

impl Met {
    /// `all` are those that are there now, which is at `clock` by the time of day. One that cannot be told from the next with
    /// its number is not among them: it is not known since when it is there.
    fn meet(&mut self, all: &[Identity], clock: u64, ticks: u64) {
        // Of those that were there before anybody looked only the time of day says since when. It is gone by this once, and
        // not again: it can be set while a process runs.
        let is_first = self.0.is_empty();
        let before = std::mem::take(&mut self.0);
        let began = |id: &Identity| {
            let age = id.created.map_or(0, |at| clock.saturating_sub(at) / 10_000);
            ticks.saturating_sub(if is_first { age } else { 0 })
        };
        let met = |id: &Identity| (*id, before.get(id).copied().unwrap_or_else(|| began(id)));
        self.0 = all.iter().filter(|id| id.is_known()).map(met).collect();
    }
}

/// The time of day as Windows writes it when a process began.
fn clock() -> u64 {
    const BEFORE_1970: u64 = 11_644_473_600;
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let since = since.unwrap_or_default() + Duration::from_secs(BEFORE_1970);
    u64::try_from(since.as_nanos() / 100).unwrap_or(u64::MAX)
}

/// What the process has of each of `cards`.
pub fn had_of(cards: &[Row<'_, Card, Load>], id: &Identity) -> Vec<Had> {
    let had = |card: &Row<'_, Card, Load>| match card.shown {
        // One that began after the card was asked is there the next time.
        Shown::Value(load) => load.processes.get(id).copied().unwrap_or(Had::READING),
        Shown::Reading => Had::READING,
        Shown::Unavailable(lack) => Had::lacking(lack),
    };
    cards.iter().map(had).collect()
}

/// What the process has used of `cards`, by their places among them.
pub fn used_of(had: &[Had]) -> Used {
    used(had.iter().map(|had| had.usage.map(|(share, _)| share)))
}

fn row<'a, K, T: Send + 'static>(of: &'a K, source: &'a Source<T>, now: Instant) -> Row<'a, K, T> {
    Row {
        of,
        shown: source.shown(now),
        read_at: source.read_at(),
        last: source.last(),
    }
}

/// What tests have it say, instead of this computer.
#[cfg(test)]
impl Hub {
    pub fn give_devices(
        &mut self,
        disks: Vec<plug::Disk>,
        volumes: Vec<Volume>,
        cards: Vec<Card>,
        at: Instant,
        gap: Duration,
    ) {
        let devices = Devices {
            disks: Ok(disks),
            volumes: Ok(volumes),
            cards: Ok(cards),
        };
        self.devices.give(Ok(devices), at, gap);
        self.plugged(at);
    }

    pub fn disk(&mut self, of: &Plugged) -> &mut Source<Disk> {
        self.disks.get_mut(of).unwrap()
    }

    pub fn card(&mut self, of: &Plugged) -> &mut Source<Load> {
        &mut self.cards.get_mut(of).unwrap().1
    }

    /// Where the volume is, unless nobody knows.
    pub fn give_volume(
        &mut self,
        letter: char,
        space: Space,
        on: Option<Vec<Plugged>>,
        at: Instant,
        gap: Duration,
    ) {
        let mut all = self.volumes.iter_mut();
        let ((volume, _), source) = all.find(|((v, _), _)| v.letter == letter).unwrap();
        source.give(Ok(space), at, gap);
        if let Some(on) = on {
            self.places.give(&volume.device, on);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{channel, Receiver};

    use crate::metrics::identity::Sequence;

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
    fn since_when_one_is_there_does_not_change_with_the_time_of_day() {
        let id = |pid: u32, created| Identity {
            pid,
            created: Some(created),
            sequence: Sequence::Known(pid.into()),
        };
        // In ten millionths of a second, and the other in thousandths.
        let (second, hour) = (10_000_000, 36_000_000_000);
        let (day, old, new) = (24 * hour, id(1, 23 * hour), id(2, 24 * hour + second));
        let mut met = Met::default();
        met.meet(&[old], day, 90_000_000);
        assert_eq!(met.0[&old], 90_000_000 - 3_600_000);
        // It is set back by an hour: what began since is known from now on, whatever it says.
        met.meet(&[old, new], day - hour, 90_002_000);
        assert_eq!((met.0[&old], met.0[&new]), (86_400_000, 90_002_000));
        met.meet(&[new], day - hour, 90_003_000);
        assert_eq!((met.0.len(), met.0[&new]), (1, 90_002_000));
        // Of two that cannot be told from each other the second has nothing of the first.
        let unknown = Identity {
            created: None,
            sequence: Sequence::Unread,
            ..new
        };
        met.meet(&[new, unknown], day, 90_004_000);
        assert!(!unknown.is_known() && !met.0.contains_key(&unknown));
        // The same at the first look: it is not there for longer than is known.
        let mut met = Met::default();
        met.meet(&[new], day - hour, 90_003_000);
        assert_eq!(met.0[&new], 90_003_000);
    }

    #[test]
    fn each_side_is_read_as_often_as_it_is_wanted() {
        let (woken, wake) = channel();
        let woken = Mutex::new(woken);
        let mut hub = Hub::new(EVERY, move || {
            let _ = woken.lock().unwrap().send(());
        });
        let pace = |computer, processes| Pace {
            computer,
            processes,
        };
        hub.set_pace(pace(Some(EVERY), None), Instant::now());
        until(&mut hub, &wake, |hub, _| hub.updates() >= 3);
        assert!(hub.memory.last().is_some() && hub.processes.last().is_none());
        assert!(hub.latest.known().is_empty());

        hub.set_pace(pace(Some(EVERY * 100), Some(EVERY)), Instant::now());
        until(&mut hub, &wake, |hub, now| {
            hub.processes.shown(now).value().is_some() && !hub.latest.known().is_empty()
        });
        // What was due by the old time is still asked.
        let before = hub.updates();
        until(&mut hub, &wake, |hub, _| hub.updates() >= before + 2);
        let (memory, before) = (hub.memory.read_at(), hub.updates());
        until(&mut hub, &wake, |hub, _| hub.updates() >= before + 2);
        assert_eq!(hub.memory.read_at(), memory, "it waits for its own time");

        // Nobody looks at the processes for a while, and what was known of them is not shown again.
        hub.set_pace(pace(Some(EVERY * 100), None), Instant::now());
        // What is still on its way would be late a minute from now, and then there is something to do.
        let end = Instant::now() + Duration::from_secs(20);
        while hub.is_waiting() {
            assert!(Instant::now() < end, "it did not come");
            std::thread::sleep(Duration::from_millis(5));
            hub.tick(Instant::now());
        }
        assert!(hub.latest.known().is_empty());
        let later = Instant::now() + Duration::from_secs(60);
        hub.set_pace(pace(Some(EVERY * 100), Some(EVERY)), later);
        assert!(hub.processes.shown(later).value().is_none());
        assert!(hub.due(later) <= later, "it is asked at once");
        hub.set_pace(pace(None, None), later);
        assert!(hub.due(later) > later);
    }

    /// What is asked of a device is asked for both, and no more often than the one that wants it most (SPEC 03).
    #[test]
    fn what_both_sides_need_is_read_once() {
        let mut hub = Hub::new(EVERY, || {});
        let from = Instant::now();
        let end = from + EVERY * 8;
        let mut reads = std::collections::HashSet::new();
        while Instant::now() < end {
            hub.tick(Instant::now());
            reads.extend(hub.devices.last().map(|r| r.at));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!((2..=9).contains(&reads.len()), "{}", reads.len());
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
    fn what_is_read_as_often_is_read_together() {
        const EACH: Duration = Duration::from_secs(5);
        let start = Instant::now();
        // When somebody begins to look at the processes too, and how much later both are read.
        for (looked, together) in [(2000, 5000), (4400, 5000), (4600, 10_000)] {
            let mut hub = Hub::new(EACH, || {});
            hub.set_pace(
                Pace {
                    processes: None,
                    ..Pace::all(EACH)
                },
                start,
            );
            hub.tick(start);
            let looked = start + Duration::from_millis(looked);
            hub.set_pace(Pace::all(EACH), looked);
            hub.tick(looked);
            assert_eq!(hub.updates(), 2, "they are read at once");
            let together = Some(start + Duration::from_millis(together));
            assert_eq!(hub.next[1], together);
            hub.tick(start + EACH);
            hub.tick(start + EACH * 2);
            assert_eq!(hub.next, [Some(start + EACH * 3); 2]);
            assert_eq!(hub.updates(), 4);
        }
    }

    #[test]
    fn a_new_interval_counts_at_once_if_it_is_shorter() {
        let mut hub = Hub::new(EVERY * 100, || {});
        let start = Instant::now();
        hub.tick(start);
        assert_eq!(hub.updates(), 1);
        hub.set_pace(Pace::all(EVERY), start);
        assert!(hub.due(start) <= start + EVERY);
        hub.tick(start + EVERY);
        assert_eq!(hub.updates(), 2);
        // Nothing is made up for after a break.
        hub.tick(start + EVERY * 9);
        hub.tick(start + EVERY * 9);
        assert_eq!(hub.updates(), 3);
    }
}
