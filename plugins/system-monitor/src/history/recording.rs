//! The thread that records: it has the computer read every ten seconds whether a window is open or not, makes minutes of it,
//! and gives them to the [`Keeper`]. As long as the history is off it reads nothing and waits (SM-REQ-908).

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::device::{self, Is};
use super::keeper::Keeper;
use super::minute::{Recorder, Source};
use super::talk::{Ask, Told};
use super::{Gap, Key, Kind, Minute};
use crate::disk::Folder;
use crate::metrics::hub::{Hub, Pace};
use crate::metrics::rate::{Moment, Sum};
use crate::metrics::sys;
use crate::metrics::sys::device::Power;
use crate::metrics::sys::list::boot;
use crate::metrics::sys::plug::{Plugged, Volume};
use crate::processes::names;
use crate::source::{Read, Shown};

/// How often it is read (SM-REQ-1006).
const EVERY: Duration = Duration::from_secs(10);
/// What was written here goes to the disk for a while after it, and is no use of it by others.
const OWN_USE: Duration = Duration::from_secs(60);
/// So long after others have used the disk it is not kept awake by one more thing (SM-EDGE-1006).
const USED: Duration = Duration::from_secs(12);

enum Letter {
    Ask(Ask),
    /// There may be something new to be read.
    Wake,
    /// A window is there that has heard nothing yet, or none is there any more.
    Window(bool),
    End(Sender<()>),
    /// Nobody has a way to it any more.
    Gone,
}

/// The way to it. The thread has one to itself, so the end of the others does not close it.
#[derive(Clone)]
pub struct History(Arc<Way>);

struct Way(Sender<Letter>);

impl Drop for Way {
    fn drop(&mut self) {
        let _ = self.0.send(Letter::Gone);
    }
}

impl History {
    /// `folder` is that of all data.
    pub fn start(folder: Folder, tell: impl Fn(Told) + Send + 'static) -> History {
        let (to, letters) = channel();
        let wake = to.clone();
        std::thread::spawn(move || work(folder, wake, &letters, tell));
        History(Arc::new(Way(to)))
    }

    pub fn ask(&self, ask: Ask) {
        let _ = self.0 .0.send(Letter::Ask(ask));
    }

    pub fn window(&self, is_there: bool) {
        let _ = self.0 .0.send(Letter::Window(is_there));
    }

    /// Writes what there is, and records nothing more.
    pub fn finish(&self, limit: Duration) {
        let (to, done) = channel();
        if self.0 .0.send(Letter::End(to)).is_ok() {
            let _ = done.recv_timeout(limit);
        }
    }
}

fn work(
    folder: Folder,
    wake: Sender<Letter>,
    letters: &Receiver<Letter>,
    tell: impl Fn(Told) + Send + 'static,
) {
    let mut of = Recording {
        letter: letter(folder.path()),
        keeper: Keeper::new(folder, tell),
        wake,
        hub: None,
        recorder: None,
        moment: sys::now(),
        wrote: None,
        used: Used::default(),
        there: There::default(),
    };
    #[cfg(feature = "trial")]
    of.keeper.set_space(crate::trial::number("history-space"));
    loop {
        let due = of.due(Instant::now());
        let letter = match due {
            Some(due) => letters.recv_timeout(due.saturating_duration_since(Instant::now())),
            None => letters.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match letter {
            Ok(Letter::Ask(ask)) => of.ask(ask),
            Ok(Letter::Window(true)) => of.keeper.tell_again(),
            Ok(Letter::Window(false)) => of.keeper.alone(Instant::now()),
            Ok(Letter::End(done)) => {
                of.stops();
                let _ = done.send(());
                return;
            }
            Ok(Letter::Wake) | Err(RecvTimeoutError::Timeout) => {}
            Ok(Letter::Gone) | Err(RecvTimeoutError::Disconnected) => return,
        }
        of.tick();
    }
}

/// The drive a path begins with.
pub fn letter(path: &Path) -> Option<char> {
    let path = path.to_str()?;
    let mut path = path.strip_prefix(r"\\?\").unwrap_or(path).chars();
    let letter = path.next().filter(char::is_ascii_alphabetic)?;
    (path.next() == Some(':')).then_some(letter.to_ascii_uppercase())
}

/// The one Windows is on.
pub fn system() -> char {
    let drive = std::env::var("SystemDrive").unwrap_or_default();
    letter(Path::new(&drive)).unwrap_or('C')
}

/// What is known of each device that is there.
pub type Devices = Vec<(Kind, Is)>;

/// The devices there are, by what they are known again, and the kinds of which one is there that cannot be known yet. None
/// as long as it is not known which there are.
pub fn there(hub: &Hub, now: Instant) -> Option<(Devices, HashSet<Kind>)> {
    let Shown::Value(network) = hub.network.shown(now) else {
        return None;
    };
    let lists = [hub.list_of_disks(now), hub.list_of_cards(now)];
    if lists.iter().any(|l| !matches!(l, Shown::Value(()))) {
        return None;
    }
    let mut unknown = HashSet::new();
    let hardware = network.each.iter().filter(|n| n.is_hardware);
    let mut all: Vec<_> = hardware
        .map(|n| (Kind::Network, Is::Network(n.key.1)))
        .collect();
    for (disk, row) in hub.disks_by(now) {
        let own = row.shown.and_then(|d| d.own.as_ref());
        match device::disk(row.of, disk.by, own) {
            Some(is) => all.push((Kind::Disk, is)),
            None => drop(unknown.insert(Kind::Disk)),
        }
    }
    for row in hub.cards_there(now) {
        all.push((Kind::Card, device::card(&row.of.plugged, row.of.by)));
    }
    Some((all, unknown))
}

struct Recording {
    /// Of the drive the history is on.
    letter: Option<char>,
    keeper: Keeper,
    wake: Sender<Letter>,
    hub: Option<Hub>,
    recorder: Option<Recorder>,
    /// When it was here last.
    moment: Moment,
    /// When something was written here, and what others have done with its disk.
    wrote: Option<Instant>,
    used: Used,
    there: There,
}

/// What was there when it could be read last: of these it is said when nothing can be had.
#[derive(Default)]
struct There {
    has_battery: bool,
    networks: Vec<Key>,
}

/// When others have used one of the disks the history is on.
#[derive(Default)]
struct Used {
    last: Option<Instant>,
    /// The last reading that was looked at for that, of each of them.
    seen: HashMap<Plugged, Instant>,
}

impl Used {
    fn is_new(&mut self, disk: &Plugged, read: Instant) -> bool {
        let seen = self.seen.insert(disk.clone(), read);
        seen.is_none_or(|seen| seen < read)
    }

    /// The disks are not read at the same moment, and which is the last here says nothing.
    fn note(&mut self, read: Instant) {
        self.last = self.last.max(Some(read));
    }
}

impl Recording {
    fn due(&mut self, now: Instant) -> Option<Instant> {
        let is_on = self.keeper.is_on();
        let hub = self.hub.as_mut().filter(|_| is_on).map(|h| h.due(now));
        let recorder = self.recorder.as_ref().filter(|_| is_on);
        let recorder = recorder.and_then(Recorder::due);
        [hub, recorder, self.keeper.due()]
            .into_iter()
            .flatten()
            .min()
    }

    fn ask(&mut self, ask: Ask) {
        let was_on = self.keeper.is_on();
        let is_on = match ask {
            Ask::Plan(plan) => plan.on == Some(true),
            _ => was_on,
        };
        if was_on && !is_on {
            self.pauses();
        }
        if is_on && !was_on {
            // Before the history is opened it is to be known whether its disk sleeps.
            self.begins();
        }
        let may_write = self.may_write(Instant::now());
        self.keeper.ask(ask, may_write, Instant::now());
    }

    fn begins(&mut self) {
        let now = Instant::now();
        let hub = self.hub.get_or_insert_with(|| {
            let wake = std::sync::Mutex::new(self.wake.clone());
            let mut volumes: Vec<char> = self.letter.into_iter().collect();
            volumes.push(system());
            Hub::brief(EVERY, volumes, move || {
                if let Ok(wake) = wake.lock() {
                    let _ = wake.send(Letter::Wake);
                }
            })
        });
        hub.set_pace(Pace::all(EVERY), now);
        let first = self.recorder.as_ref().map_or(0, |r| r.after(now));
        self.recorder = Some(Recorder::new(now, first, boot()));
        self.moment = sys::now();
    }

    /// What there is up to now is a minute too, though a short one.
    fn pauses(&mut self) {
        let now = Instant::now();
        self.take(now);
        if let Some(recorder) = &mut self.recorder {
            let all = recorder.cut(now);
            self.put(all, now);
        }
        if let Some(hub) = &mut self.hub {
            let none = Pace {
                computer: None,
                processes: None,
            };
            hub.set_pace(none, now);
        }
    }

    fn stops(&mut self) {
        if self.keeper.is_on() {
            self.pauses();
        }
        let now = Instant::now();
        let may_write = self.may_write(now);
        self.keeper.finish(may_write, now);
    }

    fn tick(&mut self) {
        let now = Instant::now();
        if self.keeper.due().is_some_and(|due| due <= now) {
            let may_read = self.may_write(now);
            self.keeper.wait(may_read, now);
        }
        if !self.keeper.is_on() {
            if self.keeper.has_waiting() {
                let may_write = self.may_write(now);
                self.keeper.save(may_write, now);
            }
            return;
        }
        let moment = sys::now();
        if let Some(recorder) = &self.recorder {
            let slept = moment.slept.saturating_sub(self.moment.slept) / 10_000_000;
            let from = recorder.number(self.moment.at);
            self.keeper.miss(from, Gap::Slept, slept);
        }
        self.moment = moment;
        if let Some(hub) = &mut self.hub {
            hub.tick(now);
        }
        self.take(now);
    }

    /// Takes down what is new, and gives away the minutes that are whole.
    fn take(&mut self, now: Instant) {
        let (Some(hub), Some(recorder)) = (&self.hub, &mut self.recorder) else {
            return;
        };
        let time = (now, crate::time::now());
        note(hub, recorder, &mut self.keeper, &mut self.there, time);
        let mut all = Vec::new();
        all.extend(std::iter::from_fn(|| recorder.take(now)));
        self.is_used(now);
        self.put(all, now);
        if self.keeper.has_waiting() {
            let may_write = self.may_write(now);
            self.save(may_write, now);
        }
    }

    fn put(&mut self, all: Vec<Minute>, now: Instant) {
        if all.is_empty() {
            return;
        }
        // Read anew each time: there may be another account by now.
        let names = names::read();
        #[cfg(feature = "trial")]
        let names = names.map(crate::trial::names);
        for minute in all {
            let may_write = self.may_write(now);
            self.keeper.put(minute, names.as_ref(), may_write, now);
            self.wrote = may_write.then_some(now).or(self.wrote);
        }
        let recorder = self.recorder.iter().flat_map(Recorder::keys);
        let keys = recorder.chain(self.there.networks.iter().copied());
        let used: HashSet<u64> = keys.map(|k| k.id).collect();
        self.keeper.forget(|id| used.contains(&id));
    }

    fn save(&mut self, may_write: bool, now: Instant) {
        self.keeper.save(may_write, now);
        self.wrote = may_write.then_some(now).or(self.wrote);
    }

    /// Whether others have used the disk the history is on.
    fn is_used(&mut self, now: Instant) {
        let Some(hub) = &self.hub else { return };
        let volume = self.letter.and_then(|l| hub.volume(l));
        let on = volume.and_then(|v| hub.disks_of(v)).unwrap_or_default();
        self.used.seen.retain(|disk, _| on.contains(disk));
        for row in hub
            .disks_there(now)
            .into_iter()
            .filter(|r| on.contains(r.of))
        {
            let (Some(last), Shown::Value(disk)) = (row.last, row.shown) else {
                continue;
            };
            if !self.used.is_new(row.of, last.at) {
                continue;
            }
            let is_own = self.wrote.is_some_and(|w| last.at < w + EVERY + OWN_USE);
            let moved = [disk.read, disk.written].map(|m| m.value().unwrap_or(0.));
            if moved.iter().sum::<f64>() > 0. && !is_own {
                self.used.note(last.at);
            }
        }
    }

    /// Whether the disk the history is on may be written to: it is Windows' own and awake, or others use it just now.
    fn may_write(&self, now: Instant) -> bool {
        #[cfg(feature = "trial")]
        if crate::trial::wants("history-asleep") {
            return false;
        }
        let Some((hub, letter)) = self.hub.as_ref().zip(self.letter) else {
            // It is on another computer; or nothing was recorded yet, and the program has only just begun.
            return true;
        };
        let Some(volume) = hub.volume(letter) else {
            return letter == system() || !crate::metrics::sys::plug::is_here(letter);
        };
        let disks = |of: &Volume| hub.disks_of(of);
        let windows = hub.volume(system()).and_then(disks);
        let is_windows = letter == system()
            || disks(volume)
                .zip(windows)
                .is_some_and(|(own, windows)| own.iter().all(|d| windows.contains(d)));
        match hub.power()(&volume.device) {
            Power::Asleep => false,
            // Windows itself is on it. That it does not say how it is, is no reason to keep nothing.
            Power::On | Power::Unknown if is_windows => true,
            Power::Unknown => false,
            Power::On => self
                .used
                .last
                .is_some_and(|used| now.saturating_duration_since(used) < EVERY + USED),
        }
    }
}

/// All that was read since the last time.
fn note(
    hub: &Hub,
    recorder: &mut Recorder,
    keeper: &mut Keeper,
    there: &mut There,
    now: (Instant, i64),
) {
    let at = now.0;
    // Of one that has gone nothing is waited for.
    let (disks, cards) = (hub.disks_there(at), hub.cards_there(at));
    let battery = hub.battery.shown(at);
    recorder.keep(|source| match source {
        Source::Disk(of) => disks.iter().any(|r| r.of == of),
        Source::Card(of) => cards.iter().any(|r| r.of.plugged == *of),
        Source::Battery => !matches!(battery, Shown::Value(None)),
        _ => true,
    });
    let read = |recorder: &mut Recorder, of: Source, last: Option<Read>| {
        last.and_then(|last| recorder.read(of, last, now))
    };

    if let Some(covered) = read(recorder, Source::Processors, hub.processors.last()) {
        let all = hub.processors.shown(at).and_then(|p| p.all);
        recorder.item(&covered, Key::only(Kind::Processors), None, &[all], |n| n);
    }
    if let Some(covered) = read(recorder, Source::Memory, hub.memory.last()) {
        let of = hub.memory.shown(at);
        let total = of.value().map(|m| m.total);
        let used = of.map(|m| m.used() as f64);
        recorder.item(&covered, Key::only(Kind::Memory), None, &[used], |n| {
            total.unwrap_or(n)
        });
    }
    match battery {
        Shown::Value(of) => there.has_battery = of.is_some(),
        Shown::Reading | Shown::Unavailable(_) => {}
    }
    if there.has_battery {
        if let Some(covered) = read(recorder, Source::Battery, hub.battery.last()) {
            let of = battery.and_then(|b| (*b).map_or(Shown::Reading, Shown::Value));
            recorder.battery(&covered, of);
        }
    }
    networks(hub, recorder, keeper, there, now);

    for (disk, row) in hub.disks_by(at) {
        let Some(covered) = read(recorder, Source::Disk(row.of.clone()), row.last) else {
            continue;
        };
        let own = row.shown.and_then(|d| d.own.as_ref());
        let Some(is) = device::disk(row.of, disk.by, own) else {
            continue;
        };
        let key = keeper.key(Kind::Disk, is);
        let name = row.shown.value().and_then(|d| d.name.as_ref().value());
        let of = |part: fn(&crate::metrics::disks::Disk) -> Shown<f64>| row.shown.and_then(part);
        let values = [of(|d| d.active), of(|d| d.read), of(|d| d.written)];
        recorder.item(&covered, key, name, &values, |n| n);
    }
    for row in &cards {
        let Some(covered) = read(recorder, Source::Card(row.of.plugged.clone()), row.last) else {
            continue;
        };
        let key = keeper.key(Kind::Card, device::card(&row.of.plugged, row.of.by));
        let dedicated = row.shown.map(|l| l.dedicated as f64);
        let values = [row.shown.and_then(|l| l.usage), dedicated];
        recorder.item(&covered, key, Some(&row.of.name), &values, |n| n);
    }
    if let Some(covered) = read(recorder, Source::Processes, hub.processes.last()) {
        if let Shown::Value(list) = hub.processes.shown(at) {
            recorder.processes(&covered, &list.all);
        }
    }
}

fn networks(
    hub: &Hub,
    recorder: &mut Recorder,
    keeper: &mut Keeper,
    there: &mut There,
    now: (Instant, i64),
) {
    let last = hub.network.last();
    let Some(covered) = last.and_then(|l| recorder.read(Source::Network, l, now)) else {
        return;
    };
    let of = hub.network.shown(now.0);
    let total = Key::only(Kind::Total);
    let Shown::Value(all) = of else {
        let none = of.and_then(|_| Shown::Reading);
        for key in &there.networks {
            recorder.item(&covered, *key, None, &[none; 2], |n| n);
        }
        return;
    };
    there.networks.clear();
    let hardware: Vec<_> = all.each.iter().filter(|n| n.is_hardware).collect();
    if hardware.is_empty() {
        return;
    }
    let sums: [Sum; 2] = [all.received, all.sent];
    let is_missing = u64::from(sums.iter().any(|s| s.missing > 0));
    recorder.item(&covered, total, None, &sums.map(|s| s.sum), |n| {
        n | is_missing
    });
    there.networks.push(total);
    for network in hardware {
        let key = keeper.key(Kind::Network, Is::Network(network.key.1));
        let values = [network.received, network.sent];
        recorder.item(&covered, key, Some(&network.name), &values, |n| n);
        there.networks.push(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::tests::Temp;
    use crate::history::talk::{Plan, Stop};

    #[test]
    fn a_path_is_on_a_drive_or_not() {
        let of = |path: &str| letter(Path::new(path));
        assert_eq!(of(r"c:\a"), Some('C'));
        assert_eq!(of(r"\\?\D:\a"), Some('D'));
        assert_eq!(of(r"\\server\share"), None);
        assert_eq!(of("C:"), Some('C'));
    }

    #[test]
    fn a_start_of_windows_has_a_number() {
        assert!(boot() != 0 && boot() == boot());
    }

    /// A volume on two disks, both in use, of which the one that comes first was read last.
    #[test]
    fn each_disk_is_looked_at_by_itself_and_the_last_use_counts() {
        let mut used = Used::default();
        let [first, second] = ["a", "b"].map(|path| Plugged {
            path: path.into(),
            since: 0,
        });
        let early = Instant::now();
        let late = early + Duration::from_secs(5);
        for (disk, read) in [(&first, late), (&second, early)] {
            assert!(used.is_new(disk, read));
            used.note(read);
            assert!(!used.is_new(disk, read), "it was looked at");
        }
        assert_eq!(used.last, Some(late));
        assert!(used.is_new(&second, late));
    }

    #[test]
    fn it_ends_with_the_last_way_to_it() {
        let temp = Temp::new();
        let (tell, told) = channel();
        let history = History::start(Folder::new(&temp.0), move |t| _ = tell.send(t));
        let other = history.clone();
        drop(history);
        let short = told.recv_timeout(Duration::from_millis(200));
        assert_eq!(short.err(), Some(RecvTimeoutError::Timeout));
        drop(other);
        let long = told.recv_timeout(Duration::from_secs(10));
        assert_eq!(long.err(), Some(RecvTimeoutError::Disconnected));
    }

    /// What this computer does for a few seconds, and what is left of it on the disk.
    #[test]
    fn what_this_computer_does_is_written_when_it_ends() {
        let temp = Temp::new();
        let (tell, told) = channel();
        let history = History::start(Folder::new(&temp.0), move |t| _ = tell.send(t));
        let plan = |on| {
            Ask::Plan(Plan {
                on: Some(on),
                keep: Some(1000),
            })
        };
        history.ask(plan(false));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!temp.0.join(super::super::FOLDER).exists());
        history.ask(plan(true));
        std::thread::sleep(Duration::from_secs(11));
        history.finish(Duration::from_secs(5));
        let all: Vec<Told> = told.try_iter().collect();
        let Some(Told::Now(first)) = all.first() else {
            panic!("{all:?}");
        };
        assert_eq!(first.stop, Some(Stop::Off));
        let Some(Told::Now(last)) = all.last() else {
            panic!("{all:?}");
        };
        assert_eq!(last.all.unwrap().count(), 1);
        let file = temp
            .0
            .join(super::super::FOLDER)
            .join("minutes-0000000000.bin");
        let segment = super::super::segment::Segment::read(&std::fs::read(file).unwrap()).unwrap();
        let minute = segment.minute(0);
        let has = |kind| minute.items.iter().any(|i| i.key.kind == kind);
        assert!(has(Kind::Processors) && has(Kind::Memory) && has(Kind::Disk));
        assert!((10..=14).contains(&minute.time.seconds));
        assert_eq!(minute.tops[1].all.len(), super::super::BUSIEST);
    }
}
