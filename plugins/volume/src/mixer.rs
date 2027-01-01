//! What Windows says of its volumes made into what the panel shows, and the loop of the thread that asks it.
//!
//! Windows has sessions: a program may have several, and a browser has many. The person has programs. So the sessions of
//! one program on one device are one [`Program`] here, and what the person sets goes to all of them.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use lang::tr;

/// The least time between two looks at the volumes.
pub const GAP: Duration = Duration::from_millis(50);
/// When to look again though nothing was heard, while there is no device or Windows does not answer.
pub const RETRY: Duration = Duration::from_secs(2);
/// The time between two looks at how loud it is, while something is heard; and while what plays is silent.
pub const METER: Duration = Duration::from_millis(100);
const LISTENS: Duration = Duration::from_millis(300);
/// What was heard is silent for so long before it is said to be silent for good.
const QUIET: Duration = Duration::from_secs(3);
/// What is softer than this many decibels under the loudest is silence.
const SOFTEST: f32 = 48.0;
/// Most of what plays is near the loudest: this gives it more of the way, so that music is seen to move.
const SPREAD: f32 = 1.8;
/// How often the sessions are listed before a wish is done, when others come each time or Windows does not answer.
const LISTS: usize = 3;
/// Characters of a name that are shown. Names come from other programs.
pub const MAX_NAME: usize = 40;

/// Whose sound a session is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Owner {
    System,
    /// What tells the file of its program from any other.
    Program(String),
    /// Windows' identifier of a session whose program it does not tell.
    Unknown(String),
}

/// Where Windows has the picture of a program or a device, on this computer.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    /// What the shell calls it: the path of a program, or a packaged app.
    Shell(String),
    /// One of those in a file: `<path>,<number>`.
    In(String),
}

impl Icon {
    /// What Windows' own mixer shows for the system's sounds.
    pub fn system() -> Icon {
        Icon::In(r"%SystemRoot%\System32\AudioSrv.dll,-203".into())
    }

    /// The one Windows has for a device, or a loudspeaker.
    pub fn device(named: Option<String>) -> Icon {
        Icon::In(named.unwrap_or_else(|| r"%SystemRoot%\System32\mmres.dll,-3010".into()))
    }

    /// That of a program that has none.
    pub fn none() -> Icon {
        Icon::In(r"%SystemRoot%\System32\imageres.dll,-15".into())
    }
}

/// A session as Windows has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub owner: Owner,
    /// Of its program; empty when there is none.
    pub name: String,
    pub icon: Icon,
    /// From 0 to 1, of the device's.
    pub volume: f32,
    pub muted: bool,
    pub playing: bool,
    /// False when it is there and gave no answer: the numbers here say nothing then.
    pub known: bool,
}

/// A playback device as Windows has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub id: String,
    pub name: String,
    pub icon: Icon,
    pub default: bool,
    pub volume: f32,
    pub muted: bool,
    pub sessions: Vec<Session>,
    /// Each session on it is among these. Else one that is not may be of any program.
    pub whole: bool,
}

/// What a volume is of: a device, or a program on it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub output: String,
    pub owner: Option<Owner>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// From 0 to 100.
    Percent(i32),
    Muted(bool),
}

/// A device, for the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: u32,
    /// Windows' identifier, which is the same when the device is plugged in again.
    pub output: String,
    pub name: String,
    pub icon: Icon,
    pub default: bool,
    pub percent: i32,
    pub muted: bool,
    pub programs: Vec<Program>,
    /// Each program on it is among these.
    pub whole: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub id: u32,
    pub name: String,
    pub icon: Icon,
    /// The loudest of its sessions. None when not all of them are known.
    pub percent: Option<i32>,
    /// All of its sessions are.
    pub muted: bool,
    pub playing: bool,
    pub system: bool,
    /// Each of its sessions gave an answer. Else the numbers here are not all of it.
    pub known: bool,
}

/// The numbers the panel knows the volumes by, given at first sight and never to another.
#[derive(Default)]
pub struct Numbers {
    ids: HashMap<Key, u32>,
    keys: HashMap<u32, Key>,
    /// The programs that were known once.
    known: HashSet<u32>,
    last: u32,
}

impl Numbers {
    fn of(&mut self, key: Key) -> u32 {
        *self.ids.entry(key).or_insert_with_key(|key| {
            self.last += 1;
            self.keys.insert(self.last, key.clone());
            self.last
        })
    }

    pub fn key(&self, id: u32) -> Option<&Key> {
        self.keys.get(&id)
    }

    /// Whether one is heard through the other: they are the same, or a device and a program on it.
    fn meet(&self, one: u32, other: u32) -> bool {
        let keys = self.key(one).zip(self.key(other));
        let through =
            |(a, b): (&Key, &Key)| a.output == b.output && a.owner.is_none() != b.owner.is_none();
        one == other || keys.is_some_and(through)
    }

    /// Forgets what is gone. That is not known of a device while one may be `missing`, nor of its programs then, nor of a
    /// program that was known once while its device's are not all there. What is `wished` for stays.
    fn forget(&mut self, devices: &[Device], missing: bool, wished: impl Fn(u32) -> bool) {
        let programs = || devices.iter().flat_map(|d| &d.programs);
        let known = programs().filter(|p| p.known).map(|p| p.id);
        self.known.extend(known);
        let there = programs().map(|p| p.id).chain(devices.iter().map(|d| d.id));
        let there: HashSet<u32> = there.collect();
        let whole = devices.iter().map(|d| (d.output.as_str(), d.whole));
        let whole: HashMap<&str, bool> = whole.collect();
        self.keys.retain(|id, key| {
            let may_be_there = match whole.get(key.output.as_str()) {
                Some(whole) => !whole && self.known.contains(id),
                None => missing,
            };
            let kept = there.contains(id) || may_be_there || wished(*id);
            if !kept {
                self.known.remove(id);
                self.ids.remove(key);
            }
            kept
        });
    }

    pub fn devices(&mut self, outputs: Vec<Output>) -> Vec<Device> {
        outputs.into_iter().map(|o| self.device(o)).collect()
    }

    fn device(&mut self, output: Output) -> Device {
        let mut programs: Vec<Program> = Vec::new();
        for s in output.sessions {
            let system = s.owner == Owner::System;
            let id = self.of(Key {
                output: output.id.clone(),
                owner: Some(s.owner),
            });
            let known = s.known && output.whole;
            let percent = known.then(|| percent(s.volume));
            match programs.iter_mut().find(|p| p.id == id) {
                Some(p) => {
                    p.percent = p.percent.zip(percent).map(|(a, b)| a.max(b));
                    p.muted &= s.muted;
                    p.playing |= s.playing;
                    p.known &= known;
                }
                None => programs.push(Program {
                    id,
                    name: if system {
                        tr!("系统声音", "System Sounds").into()
                    } else {
                        named(&s.name, tr!("未知应用", "Unknown App"))
                    },
                    icon: s.icon,
                    percent,
                    muted: s.muted,
                    playing: s.playing,
                    system,
                    known,
                }),
            }
        }
        Device {
            id: self.of(Key {
                output: output.id.clone(),
                owner: None,
            }),
            output: output.id,
            name: named(&output.name, tr!("未知设备", "Unknown Device")),
            icon: output.icon,
            default: output.default,
            percent: percent(output.volume),
            muted: output.muted,
            programs,
            whole: output.whole,
        }
    }
}

fn percent(volume: f32) -> i32 {
    (volume * 100.0).round().clamp(0.0, 100.0) as i32
}

/// A name as it may be drawn: one line, nothing that turns the text around, not too long.
fn named(name: &str, none: &str) -> String {
    let unseen = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    };
    let clean: String = name.chars().filter(|c| !unseen(*c)).collect();
    let clean = clean.trim();
    if clean.is_empty() {
        none.to_string()
    } else if clean.chars().count() > MAX_NAME {
        let cut: String = clean.chars().take(MAX_NAME - 1).collect();
        format!("{}…", cut.trim_end())
    } else {
        clean.to_string()
    }
}

/// What the thread is told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    /// Something changed ([`Marks`]).
    Look,
    /// The person's wish for the volume with this id. `number` grows from one to the next.
    Set {
        id: u32,
        change: Change,
        number: u64,
    },
    Stop,
}

/// What Windows' own threads leave behind when something changed. They may not wait for anything.
pub struct Marks {
    list: AtomicBool,
    read: AtomicBool,
    to: Sender<Order>,
}

impl Marks {
    pub fn new(to: Sender<Order>) -> Marks {
        Marks {
            list: AtomicBool::new(false),
            read: AtomicBool::new(false),
            to,
        }
    }

    /// A device or a session came or went.
    pub fn list(&self) {
        self.list.store(true, Ordering::SeqCst);
        self.read();
    }

    /// A volume is another.
    pub fn read(&self) {
        if !self.read.swap(true, Ordering::SeqCst) {
            let _ = self.to.send(Order::Look);
        }
    }

    /// Whether there may be other devices or sessions than those listed.
    fn to_list(&self) -> bool {
        self.list.load(Ordering::SeqCst)
    }

    /// The same, and what changes from here on is told again.
    pub(crate) fn take(&self) -> bool {
        self.read.store(false, Ordering::SeqCst);
        self.list.swap(false, Ordering::SeqCst)
    }
}

/// What was found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listing {
    pub outputs: Vec<Output>,
    /// No device is left out because it gave no answer, and the default one is known.
    pub whole: bool,
    /// Something gave no answer or could not be listened to, and tells nobody when it can be.
    pub again: bool,
}

/// Windows' mixer.
pub trait Mixer {
    /// The devices and sessions there are now, which are listened to from here on. None when Windows does not answer.
    fn list(&mut self) -> Option<Listing>;
    /// The volumes of those listed last. None when they are to be listed again.
    fn read(&mut self) -> Option<Listing>;
    /// How loud those of the last look that play are at this moment, from 0 to 1 of what the volume shown for them lets
    /// through: the devices, and each program.
    fn peaks(&self) -> Vec<(Key, f32)> {
        Vec::new()
    }
    /// Sets a volume, from 0 to 1. False when Windows did not take it for each session it is for: they are as they were then.
    fn set(&mut self, key: &Key, volume: f32) -> bool;
    fn mute(&mut self, key: &Key, muted: bool) -> bool;
    /// The volumes at this moment of the quietest and of the loudest of a program's sessions; of a device it is one. None
    /// when one gives no answer.
    fn at(&self, key: &Key) -> Option<(f32, f32)>;
}

/// What became of the person's wishes, up to a look at the volumes, and what that look is worth.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Done {
    /// The number of the last one that was tried.
    pub through: u64,
    /// The volumes set since the look before, by id, and whether Windows took it the last time.
    pub set: Vec<(u32, bool)>,
    /// The last percentage that Windows did take since then, by id, whatever became of a later one.
    pub taken: Vec<(u32, i32)>,
    /// Where a device stood still the last time though Windows took it, by id: its next step is farther.
    pub stood: Vec<(u32, i32)>,
    /// Those muted or unmuted since then, and whether Windows took it the last time.
    pub muted: Vec<(u32, bool)>,
    /// A device may be left out though it is there, or the default one is not known.
    pub missing: bool,
}

/// The thread, until a `Stop`: `tell` gets what each look found and what was done before it, and gives the number of the last
/// wish the person made before that was shown.
///
/// While something plays, `sound` gets how loud each that is heard is, by id and from 0 to 100, each time that is another.
///
/// The first change is looked at at once and the next ones [`GAP`] after it, together. Of the wishes that wait for the same
/// volume only the newest is done.
pub fn work(
    mixer: &mut impl Mixer,
    marks: &Marks,
    orders: &Receiver<Order>,
    tell: impl FnMut(Option<Vec<Device>>, &Done) -> u64,
    sound: impl FnMut(Vec<(u32, u8)>),
) {
    let mut worker = Worker::new(mixer, marks, tell);
    worker.sound = Box::new(sound);
    worker.look();
    while worker.turn(orders) {}
}

/// How loud a peak of 0 to 1 is shown, from 0 to 100: by its decibels, as a person hears it.
fn loud(peak: f32) -> u8 {
    if peak.is_nan() {
        return 0;
    }
    let under = 20.0 * peak.min(1.0).log10();
    (100.0 * (1.0 + under / SOFTEST).max(0.0).powf(SPREAD)).round() as u8
}

/// How loud each is, from the peaks of its sessions.
#[derive(Default)]
struct Meter {
    /// With when it was last heard.
    heard: BTreeMap<u32, (u8, Instant)>,
    /// What was told last.
    told: Vec<(u32, u8)>,
}

impl Meter {
    /// Takes the `peaks` at `now`. What to tell of them, if it is another than the last.
    fn take(
        &mut self,
        peaks: impl Iterator<Item = (u32, f32)>,
        now: Instant,
    ) -> Option<Vec<(u32, u8)>> {
        self.heard.values_mut().for_each(|(level, _)| *level = 0);
        for (id, peak) in peaks {
            let level = loud(peak);
            if level > 0 {
                let (most, at) = self.heard.entry(id).or_insert((0, now));
                (*most, *at) = (level.max(*most), now);
            }
        }
        self.heard
            .retain(|_, (_, at)| now.saturating_duration_since(*at) < QUIET);
        let all: Vec<_> = self.heard.iter().map(|(id, (l, _))| (*id, *l)).collect();
        (all != self.told).then(|| {
            self.told.clone_from(&all);
            all
        })
    }
}

/// What a wish does to what is heard, in the order in which they are done.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Mute,
    Quieter,
    /// It gives no answer, so it is not changed.
    Unknown,
    /// One session of a program is to be quieter and another louder.
    Both,
    Louder,
    Unmute,
}

/// A wish after which something is louder than the person wants it, or may be.
struct Refused {
    id: u32,
    /// It was to be muted. Else it was a volume.
    mute: bool,
    /// The last wish that was made before the person was told. None until then.
    until: Option<u64>,
}

/// Is told how loud each slider's sound is.
type Sound<'a> = Box<dyn FnMut(Vec<(u32, u8)>) + 'a>;

struct Worker<'a, M, T> {
    mixer: &'a mut M,
    marks: &'a Marks,
    tell: T,
    numbers: Numbers,
    /// The programs of which each session was there and gave an answer at the last look.
    known: HashSet<u32>,
    /// What is still to be done, the newest of each kind for each volume, with its number.
    wishes: Vec<(u32, Change, u64)>,
    /// How often was looked for them.
    tries: usize,
    /// The number of the last wish that was heard.
    through: u64,
    done: Done,
    refused: Vec<Refused>,
    /// Windows answered the last time.
    listed: bool,
    /// When to look. None until something changes.
    next: Option<Instant>,
    /// When to list again though nothing was heard: something is missing.
    again: Option<Instant>,
    /// When the next look may be at the earliest.
    free: Instant,
    sound: Sound<'a>,
    meter: Meter,
    /// Something plays, by the last look.
    plays: bool,
    /// When to look how loud it is. None while nothing plays.
    listen: Option<Instant>,
}

impl<'a, M: Mixer, T: FnMut(Option<Vec<Device>>, &Done) -> u64> Worker<'a, M, T> {
    fn new(mixer: &'a mut M, marks: &'a Marks, tell: T) -> Self {
        Worker {
            mixer,
            marks,
            tell,
            numbers: Numbers::default(),
            known: HashSet::new(),
            wishes: Vec::new(),
            tries: 0,
            through: 0,
            done: Done::default(),
            refused: Vec::new(),
            listed: false,
            next: None,
            again: None,
            free: Instant::now(),
            sound: Box::new(|_| ()),
            meter: Meter::default(),
            plays: false,
            listen: None,
        }
    }

    fn look(&mut self) {
        let due = self.again.is_some_and(|at| at <= Instant::now());
        let list = self.marks.take() || !self.listed || due;
        let read = if list { None } else { self.mixer.read() };
        let anew = read.is_none();
        let found = read.or_else(|| self.mixer.list());
        self.listed = found.is_some();
        // What a list left out is not in what is read after it either.
        let was = !anew && self.done.missing;
        self.done.missing = was || !found.as_ref().is_some_and(|l| l.whole);
        let wants = |l: &Listing| l.again || l.outputs.is_empty();
        if self.done.missing || found.as_ref().is_some_and(wants) {
            let at = Instant::now() + RETRY;
            self.again = self.again.filter(|_| !anew).or(Some(at));
        } else if anew {
            self.again = None;
        }
        (self.next, self.free) = (None, Instant::now() + GAP);
        let devices = found.map(|f| self.numbers.devices(f.outputs));
        if let Some(devices) = &devices {
            let wished = |id| self.wishes.iter().any(|(of, ..)| *of == id);
            self.numbers.forget(devices, self.done.missing, wished);
        }
        let programs = || devices.iter().flatten().flat_map(|d| &d.programs);
        self.known = programs().filter(|p| p.known).map(|p| p.id).collect();
        self.plays = programs().any(|p| p.playing);
        if self.plays {
            self.listen.get_or_insert(Instant::now());
        }
        let last = (self.tell)(devices, &self.done);
        for refused in &mut self.refused {
            refused.until.get_or_insert(last);
        }
        self.done.set.clear();
        self.done.taken.clear();
        self.done.stood.clear();
        self.done.muted.clear();
    }

    /// Looks how loud it is. Until nothing plays and what was heard is silent for good.
    fn listen(&mut self) {
        let now = Instant::now();
        let ids = &self.numbers.ids;
        let peaks = self.mixer.peaks().into_iter();
        let peaks = peaks.filter_map(|(key, peak)| Some((*ids.get(&key)?, peak)));
        if let Some(levels) = self.meter.take(peaks, now) {
            (self.sound)(levels);
        }
        // It may have taken long: what is told meanwhile has its turn before the next time.
        let now = Instant::now();
        self.listen = match (self.meter.heard.is_empty(), self.plays) {
            (false, _) => Some(now + METER),
            (true, true) => Some(now + LISTENS),
            (true, false) => None,
        };
    }

    /// Waits for what comes first and does it. False when it was a `Stop`.
    fn turn(&mut self, orders: &Receiver<Order>) -> bool {
        let now = Instant::now();
        let again = self.again.map(|at| at.max(self.free));
        let due = self.next.into_iter().chain(again).min();
        let first = match due.into_iter().chain(self.listen).min() {
            Some(at) if at <= now => Err(RecvTimeoutError::Timeout),
            Some(at) => orders.recv_timeout(at - now),
            None => orders.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let first = match first {
            Ok(order) => order,
            // It is only time to listen.
            Err(RecvTimeoutError::Timeout) if due.is_none_or(|at| at > Instant::now()) => {
                self.listen();
                return true;
            }
            Err(RecvTimeoutError::Timeout) if self.wishes.is_empty() => {
                self.look();
                return true;
            }
            // For what waits.
            Err(RecvTimeoutError::Timeout) => Order::Look,
            Err(RecvTimeoutError::Disconnected) => Order::Stop,
        };
        let mut stop = self.hear(std::iter::once(first).chain(orders.try_iter()));
        if !self.wishes.is_empty() {
            stop = self.fulfil(orders, stop);
        }
        self.next = Some(self.free);
        !stop
    }

    /// Takes in what is told, up to a `Stop`: then it is true.
    fn hear(&mut self, told: impl Iterator<Item = Order>) -> bool {
        for order in told {
            match order {
                Order::Look => {}
                Order::Set { id, change, number } => {
                    let same =
                        |c: &Change| std::mem::discriminant(c) == std::mem::discriminant(&change);
                    self.wishes.retain(|(of, c, _)| *of != id || !same(c));
                    self.wishes.push((id, change, number));
                    self.through = number;
                }
                Order::Stop => return true,
            }
        }
        false
    }

    /// Whether there may be sessions, of a program that is to be changed, that the last look did not find.
    fn is_stale(&self) -> bool {
        let of_program = |(id, ..): &(u32, Change, u64)| {
            let key = self.numbers.key(*id);
            key.is_some_and(|k| k.owner.is_some())
        };
        // With something to be listed again perhaps not all is listened to, and one came that was not told of.
        self.marks.to_list()
            || !self.listed
            || self.again.is_some() && self.wishes.iter().any(of_program)
    }

    /// Does what is wished, or leaves it until it may be looked first: that waits its time too, for it may be needed for each
    /// value a slider is dragged over. It is waited for here when this is the `last` time. Whether it is, also when that was
    /// told meanwhile.
    fn fulfil(&mut self, orders: &Receiver<Order>, mut last: bool) -> bool {
        let mut stale = self.is_stale();
        while stale {
            let wait = self.free.saturating_duration_since(Instant::now());
            if !wait.is_zero() {
                if !last {
                    return false;
                }
                std::thread::sleep(wait);
            }
            self.again = Some(Instant::now());
            self.look();
            // What the person wished meanwhile takes the place of what was wished before it.
            last = last || self.hear(orders.try_iter());
            self.tries += 1;
            stale = self.tries < LISTS && (self.marks.to_list() || !self.listed);
        }
        self.tries = 0;
        // Nothing may be heard louder than the person wants it at last. So what makes it quieter is first, and is always done.
        // While something is louder than it was to be, what would make that louder still and was wished before the person knew
        // is not done.
        let mut wishes = std::mem::take(&mut self.wishes);
        for (id, change, _) in &wishes {
            if *change == Change::Muted(false) {
                self.refused.retain(|r| !r.mute || r.id != *id);
            }
        }
        // Weighed anew each time: another program or a key of the keyboard may have changed it since.
        while let Some((rank, next)) = self.next_of(&wishes) {
            let (id, change, number) = wishes.remove(next);
            let percent_again = matches!(change, Change::Percent(_));
            let held = rank > Rank::Quieter && {
                let before = |r: &&Refused| r.until.is_none_or(|until| number <= until);
                let mut refused = self.refused.iter().filter(before);
                // A newer volume takes the place of the one that was refused.
                let old = |r: &Refused| percent_again && !r.mute && r.id == id;
                refused.any(|r| self.numbers.meet(r.id, id) && !old(r))
            };
            let key = self.whole(id).cloned();
            let key = key.as_ref();
            match change {
                Change::Percent(p) => {
                    let to = p.clamp(0, 100) as f32 / 100.0;
                    let device = key.filter(|k| k.owner.is_none());
                    let before = device.and_then(|d| self.mixer.at(d)).map(|at| at.0);
                    let may = !held && rank != Rank::Unknown;
                    let took = may && key.is_some_and(|key| self.mixer.set(key, to));
                    let after = device.and_then(|d| self.mixer.at(d)).map(|at| at.0);
                    self.done.stood.retain(|(of, _)| *of != id);
                    if let Some((before, after)) = before.zip(after).filter(|_| took) {
                        if (before - after).abs() < 1e-4 {
                            self.done.stood.push((id, percent(after)));
                        }
                    }
                    self.done.set.retain(|(of, _)| *of != id);
                    self.done.set.push((id, took));
                    // Whatever became of it: a device goes by steps, and may be louder than it was to be.
                    // Nor is it known when a session came meanwhile.
                    let most = self.whole(id).and_then(|k| self.mixer.at(k));
                    let most = most.map(|at| at.1);
                    let quiet = most.is_some_and(|at| at <= if to > 0.0 { to + 1e-4 } else { 0.0 });
                    self.heard(id, false, quiet);
                    if took {
                        self.done.taken.retain(|(of, _)| *of != id);
                        self.done.taken.push((id, p.clamp(0, 100)));
                    }
                }
                Change::Muted(muted) => {
                    let took = !held && key.is_some_and(|key| self.mixer.mute(key, muted));
                    if muted {
                        // Not when a session came meanwhile, which may be heard.
                        let quiet = took && self.whole(id).is_some();
                        self.heard(id, true, quiet);
                    }
                    self.done.muted.retain(|(of, _)| *of != id);
                    self.done.muted.push((id, took));
                }
            }
        }
        self.done.through = self.through;
        // Every wish from here on has a greater number.
        let through = self.through;
        self.refused.retain(|r| r.until.is_none_or(|u| u > through));
        last
    }

    /// The place of the wish to do next, and what it does now.
    fn next_of(&self, wishes: &[(u32, Change, u64)]) -> Option<(Rank, usize)> {
        let rank = |(at, (id, change, _)): (usize, &(u32, Change, u64))| {
            let rank = match *change {
                Change::Muted(true) => Rank::Mute,
                Change::Percent(p) => {
                    let to = p.clamp(0, 100) as f32 / 100.0;
                    match self.whole(*id).and_then(|key| self.mixer.at(key)) {
                        _ if p <= 0 => Rank::Quieter,
                        Some((least, _)) if to <= least + 1e-4 => Rank::Quieter,
                        Some((_, most)) if to >= most - 1e-4 => Rank::Louder,
                        Some(_) => Rank::Both,
                        None => Rank::Unknown,
                    }
                }
                Change::Muted(false) => Rank::Unmute,
            };
            (rank, at)
        };
        wishes.iter().enumerate().map(rank).min()
    }

    /// What has this number, if it can be changed. Of a program all is or nothing: a part would be heard as before.
    fn whole(&self, id: u32) -> Option<&Key> {
        let known = self.known.contains(&id) && !self.marks.to_list();
        let all = |k: &&Key| k.owner.is_none() || known;
        self.numbers.key(id).filter(all)
    }

    /// Notes whether something is as `quiet` as it was to be after a wish to `mute` it, or else to set its volume.
    fn heard(&mut self, id: u32, mute: bool, quiet: bool) {
        self.refused.retain(|r| (r.id, r.mute) != (id, mute));
        if !quiet {
            let until = None;
            self.refused.push(Refused { id, mute, until });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn session(owner: Owner, name: &str, volume: f32, muted: bool, playing: bool) -> Session {
        Session {
            owner,
            name: name.into(),
            icon: Icon::none(),
            volume,
            muted,
            playing,
            known: true,
        }
    }

    fn program(path: &str) -> Owner {
        Owner::Program(path.into())
    }

    fn output(id: &str, sessions: Vec<Session>) -> Output {
        Output {
            id: id.into(),
            name: id.into(),
            icon: Icon::device(None),
            default: id == "a",
            volume: 0.6,
            muted: false,
            sessions,
            whole: true,
        }
    }

    #[test]
    fn a_programs_sessions_on_one_device_are_one() {
        let mut numbers = Numbers::default();
        let sessions = vec![
            session(program("web.exe"), "Web", 0.2, true, false),
            session(program("web.exe"), "Web", 0.333, false, true),
            session(Owner::System, "@%SystemRoot%", 1.0, false, false),
            session(Owner::Unknown("x".into()), "", 0.5, true, false),
            session(Owner::Unknown("y".into()), "", 0.5, true, false),
        ];
        let two = || {
            let web = session(program("web.exe"), "Web", 1.0, false, false);
            vec![output("a", sessions.clone()), output("b", vec![web])]
        };
        let devices = numbers.devices(two());
        let a = &devices[0];
        assert_eq!(
            (a.percent, a.default, devices[1].default),
            (60, true, false)
        );
        let seen: Vec<_> = a
            .programs
            .iter()
            .map(|p| {
                (
                    p.name.as_str(),
                    p.percent.unwrap(),
                    p.muted,
                    p.playing,
                    p.system,
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                ("Web", 33, false, true, false),
                ("系统声音", 100, false, false, true),
                ("未知应用", 50, true, false, false),
                ("未知应用", 50, true, false, false),
            ]
        );
        // The same program on another device is another volume, and all keep their numbers.
        assert_ne!(devices[1].programs[0].id, a.programs[0].id);
        assert_eq!(numbers.devices(two()), devices);
        let key = Key {
            output: "b".into(),
            owner: Some(program("web.exe")),
        };
        assert_eq!(numbers.key(devices[1].programs[0].id), Some(&key));
        assert_eq!((numbers.key(0), numbers.key(99)), (None, None));
        // A program is heard through its device, not through another program or device.
        let (b, web) = (devices[1].id, devices[1].programs[0].id);
        let (system, unknown) = (a.programs[1].id, a.programs[2].id);
        for (one, other, meet) in [
            (web, web, true),
            (b, web, true),
            (a.id, web, false),
            (a.id, b, false),
            (a.id, system, true),
            (system, unknown, false),
        ] {
            assert_eq!(numbers.meet(one, other), meet);
            assert_eq!(numbers.meet(other, one), meet);
        }
    }

    #[test]
    fn what_is_gone_is_forgotten_and_its_number_is_not_given_again() {
        let mut numbers = Numbers::default();
        let one = |name: &str| session(program(name), name, 0.5, false, true);
        let mut look = |sessions: Vec<Session>, whole: bool, wished: u32| {
            let mut a = output("a", sessions);
            a.whole = whole;
            let devices = numbers.devices(vec![a]);
            numbers.forget(&devices, false, |id| id == wished);
            let mut left: Vec<u32> = numbers.keys.keys().copied().collect();
            left.sort_unstable();
            assert_eq!(numbers.ids.len(), left.len());
            left
        };
        // The device is given the last number of a look.
        assert_eq!(look(vec![one("x"), one("y")], true, 0), [1, 2, 3]);
        assert_eq!(look(vec![one("y")], true, 0), [2, 3]);
        assert_eq!(look(vec![one("x")], true, 2), [2, 3, 4]);
        // Not all are there: one that was known may be, one that never was is not kept.
        assert_eq!(look(vec![one("z")], false, 0), [2, 3, 4, 5]);
        assert_eq!(look(vec![one("w")], false, 0), [2, 3, 4, 6]);
        assert_eq!(look(vec![], true, 0), [3]);
        // A device that is gone takes its programs with it, unless it only gave no answer.
        assert_eq!(look(vec![one("x")], true, 0), [3, 7]);
        numbers.forget(&[], true, |_| false);
        assert_eq!(numbers.keys.len(), 2);
        numbers.forget(&[], false, |_| false);
        assert!(numbers.keys.is_empty() && numbers.ids.is_empty() && numbers.known.is_empty());
        assert_eq!(numbers.devices(vec![output("a", vec![])])[0].id, 8);
    }

    #[test]
    fn a_name_is_one_short_line() {
        assert_eq!(named(" 音乐\r\n\u{202e}App\u{200b} ", "?"), "音乐App");
        assert_eq!(named("\u{7}\u{200f} ", "?"), "?");
        let long = named(&"长".repeat(500), "?");
        assert_eq!(long.chars().count(), MAX_NAME);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn a_volume_is_a_whole_percentage() {
        assert_eq!(
            [0.0, 0.333, 0.995, 1.0, 1.5, -1.0, f32::NAN].map(percent),
            [0, 33, 100, 100, 100, 0, 0]
        );
    }

    #[test]
    fn a_program_is_known_when_all_of_its_sessions_are() {
        let mut lost = session(program("web.exe"), "Web", 0.0, false, false);
        lost.known = false;
        let quiet = session(program("web.exe"), "Web", 0.2, true, false);
        let other = session(program("b.exe"), "B", 0.2, true, false);
        for sessions in [
            vec![lost.clone(), quiet.clone(), other.clone()],
            vec![quiet.clone(), other, lost],
        ] {
            let devices = Numbers::default().devices(vec![output("a", sessions)]);
            assert!(devices[0].whole);
            let known = devices[0]
                .programs
                .iter()
                .map(|p| (p.name.as_str(), p.known));
            assert_eq!(known.collect::<Vec<_>>(), [("Web", false), ("B", true)]);
            let percents = devices[0].programs.iter().map(|p| p.percent);
            assert_eq!(percents.collect::<Vec<_>>(), [None, Some(20)]);
        }
        // The one that is not there may be of any program on that device, and of none on another.
        let mut part = output("a", vec![quiet.clone()]);
        part.whole = false;
        let devices = Numbers::default().devices(vec![part, output("b", vec![quiet])]);
        let known = devices.iter().map(|d| (d.whole, d.programs[0].known));
        assert_eq!(known.collect::<Vec<_>>(), [(false, false), (true, true)]);
    }

    /// Does as it is told, and writes that down.
    #[derive(Default)]
    struct Fake {
        did: Vec<String>,
        /// When each `list` and `read` began.
        at: Vec<Instant>,
        /// What the next `list` and `read` give; the usual once empty.
        lists: Vec<Option<Listing>>,
        reads: Vec<Option<Listing>>,
        volume: f32,
        refuses: bool,
        /// Of the program's other session, if it is another.
        loudest: Option<f32>,
        /// The program gives no answer to `at`, or the device.
        silent: bool,
        deaf: bool,
        /// Where another puts the device while the program is set.
        moved: Option<f32>,
        /// Told of a session that comes while the program is set.
        comes: Option<std::sync::Arc<Marks>>,
        /// The same as `refuses`, but only the next one.
        refuses_once: bool,
        /// Where the device is, if not at the usual 0.6, and how far its steps are apart.
        device: Option<f32>,
        step: f32,
        /// How high the program and its device go now. It plays when there is such a thing.
        peak: Option<f32>,
    }

    impl Fake {
        fn usual(&self) -> Listing {
            let web = session(
                program("web.exe"),
                "Web",
                self.volume,
                false,
                self.peak.is_some(),
            );
            let mut a = output("a", vec![web]);
            a.volume = self.device.unwrap_or(a.volume);
            whole(vec![a])
        }

        fn does(&mut self, key: &Key, what: String) {
            let of = key.owner.as_ref().map_or(key.output.as_str(), |_| "web");
            self.did.push(format!("{of} {what}"));
        }
    }

    impl Mixer for Fake {
        fn list(&mut self) -> Option<Listing> {
            self.at.push(Instant::now());
            self.did.push("list".into());
            self.lists.pop().unwrap_or_else(|| Some(self.usual()))
        }

        fn read(&mut self) -> Option<Listing> {
            self.at.push(Instant::now());
            self.did.push("read".into());
            self.reads.pop().unwrap_or_else(|| Some(self.usual()))
        }

        fn peaks(&self) -> Vec<(Key, f32)> {
            let key = |owner| Key {
                output: "a".into(),
                owner,
            };
            let of = |peak| {
                let web = || key(Some(program("web.exe")));
                // One of its two sessions is louder. What was not listed is of no one that is shown.
                let other = key(Some(program("other.exe")));
                [
                    (key(None), peak),
                    (web(), peak / 100.0),
                    (web(), peak),
                    (other, 1.0),
                ]
            };
            self.peak.into_iter().flat_map(of).collect()
        }

        fn set(&mut self, key: &Key, volume: f32) -> bool {
            self.does(key, format!("{volume}"));
            if key.owner.is_some() {
                self.device = self.moved.take().or(self.device);
                self.comes.iter().for_each(|marks| marks.list());
            }
            if self.refuses || std::mem::take(&mut self.refuses_once) {
                return false;
            }
            if key.owner.is_some() {
                (self.volume, self.loudest) = (volume, None);
            } else if self.step > 0.0 {
                self.device = Some((volume / self.step).round() * self.step);
            } else {
                self.device = Some(volume);
            }
            true
        }

        fn at(&self, key: &Key) -> Option<(f32, f32)> {
            let device = self.device.unwrap_or(0.6);
            if key.owner.is_none() {
                return (!self.deaf).then_some((device, device));
            }
            let most = self.loudest.unwrap_or(self.volume);
            (!self.silent).then_some((self.volume, most))
        }

        fn mute(&mut self, key: &Key, muted: bool) -> bool {
            self.does(key, format!("muted {muted}"));
            if key.owner.is_some() {
                self.comes.iter().for_each(|marks| marks.list());
            }
            !self.refuses && !std::mem::take(&mut self.refuses_once)
        }
    }

    fn whole(outputs: Vec<Output>) -> Listing {
        Listing {
            outputs,
            whole: true,
            again: false,
        }
    }

    /// Runs the loop on `fake`; `then` is called after each look with its count, what it found and how far the wishes
    /// were done, and gives orders or marks. It ends with a `Stop`.
    fn run(
        fake: &mut Fake,
        mut then: impl FnMut(usize, Option<Vec<Device>>, &Done, &Marks, &Sender<Order>),
    ) {
        let (tx, rx) = channel();
        let marks = Marks::new(tx.clone());
        let mut looks = 0;
        let tell = |found: Option<Vec<Device>>, done: &Done| {
            looks += 1;
            then(looks, found, done, &marks, &tx);
            // What it orders is ordered by someone who saw this.
            0
        };
        work(fake, &marks, &rx, tell, |_| ());
    }

    fn set(id: u32, change: Change, number: u64) -> Order {
        Order::Set { id, change, number }
    }

    #[test]
    fn of_the_wishes_that_wait_the_newest_is_done_and_then_seen() {
        let mut fake = Fake::default();
        let mut last = None;
        run(&mut fake, |look, found, done, _, to| {
            if look == 1 {
                assert_eq!(done, &Done::default());
                for (at, p) in [10, 20, 30].into_iter().enumerate() {
                    to.send(set(1, Change::Percent(p), at as u64 + 1)).unwrap();
                }
                to.send(set(1, Change::Muted(true), 4)).unwrap();
                to.send(set(2, Change::Percent(5), 5)).unwrap();
                to.send(set(1, Change::Percent(40), 6)).unwrap();
                to.send(set(77, Change::Percent(40), 7)).unwrap();
            } else {
                last = Some((found.unwrap()[0].programs[0].percent.unwrap(), done.clone()));
                // Done though the panel closes with it.
                to.send(set(2, Change::Muted(false), 8)).unwrap();
                to.send(Order::Stop).unwrap();
                to.send(set(2, Change::Muted(true), 9)).unwrap();
            }
        });
        let done = Done {
            through: 7,
            set: vec![(2, true), (77, false), (1, true)],
            taken: vec![(2, 5), (1, 40)],
            stood: Vec::new(),
            muted: vec![(1, true)],
            missing: false,
        };
        assert_eq!(last, Some((40, done)));
        assert_eq!(
            fake.did,
            [
                "list",
                "web muted true",
                "a 0.05",
                "web 0.4",
                "read",
                "a muted false"
            ]
        );
    }

    #[test]
    fn many_changes_are_one_look_a_moment_later() {
        let mut fake = Fake::default();
        run(&mut fake, |look, _, _, marks, to| match look {
            1 | 2 => (0..500).for_each(|_| marks.read()),
            3 => (0..500).for_each(|_| marks.list()),
            _ => to.send(Order::Stop).unwrap(),
        });
        assert_eq!(fake.did, ["list", "read", "read", "list"]);
        assert!(fake.at.windows(2).all(|w| w[1] - w[0] >= GAP));
    }

    #[test]
    fn what_cannot_be_read_is_listed_again() {
        let mut fake = Fake {
            reads: vec![None],
            ..Fake::default()
        };
        run(&mut fake, |look, found, _, marks, to| {
            assert!(found.is_some());
            if look == 1 {
                marks.read();
            } else {
                to.send(Order::Stop).unwrap();
            }
        });
        assert_eq!(fake.did, ["list", "read", "list"]);
    }

    #[test]
    fn with_no_answer_or_no_device_it_looks_again_by_itself() {
        let mut fake = Fake {
            lists: vec![Some(whole(Vec::new())), None],
            ..Fake::default()
        };
        let mut seen = Vec::new();
        let began = Instant::now();
        run(&mut fake, |_, found, done, _, to| {
            seen.push((found.map(|f| f.len()), done.missing));
            if seen.len() == 3 {
                to.send(Order::Stop).unwrap();
            }
        });
        assert_eq!(seen, [(None, true), (Some(0), false), (Some(1), false)]);
        assert_eq!(fake.did, ["list"; 3]);
        assert!(began.elapsed() >= 2 * RETRY);
    }

    #[test]
    fn what_gave_no_answer_is_listed_again_and_the_rest_is_there_meanwhile() {
        let part = || {
            Some(Listing {
                whole: false,
                ..Fake::default().usual()
            })
        };
        let mut fake = Fake {
            lists: vec![part()],
            ..Fake::default()
        };
        let began = Instant::now();
        let mut missing = Vec::new();
        run(&mut fake, |look, found, done, marks, to| {
            assert_eq!(found.unwrap().len(), 1);
            missing.push(done.missing);
            match look {
                1 | 2 => marks.read(),
                3 => {}
                _ => to.send(Order::Stop).unwrap(),
            }
        });
        assert_eq!(fake.did, ["list", "read", "read", "list"]);
        assert!(began.elapsed() >= RETRY);
        assert_eq!(missing, [true, true, true, false]);

        // What gives no answer only later is looked for too, and once is enough. No device is missing for that.
        let part = || {
            Some(Listing {
                again: true,
                ..Fake::default().usual()
            })
        };
        let mut fake = Fake {
            reads: vec![part(), part()],
            ..Fake::default()
        };
        run(&mut fake, |look, _, done, marks, to| {
            assert!(!done.missing);
            match look {
                1 | 2 => marks.read(),
                3 => {}
                _ => to.send(Order::Stop).unwrap(),
            }
        });
        assert_eq!(fake.did, ["list", "read", "read", "list"]);
        assert!(fake.at[3] - fake.at[1] >= RETRY);
    }

    #[test]
    fn a_wish_is_for_the_session_that_just_came_too() {
        let mut fake = Fake::default();
        let mut seen = Vec::new();
        run(&mut fake, |look, _, done, marks, to| {
            seen.push(done.through);
            match look {
                1 => {
                    marks.list();
                    to.send(set(1, Change::Muted(true), 1)).unwrap();
                }
                2 => {}
                _ => to.send(Order::Stop).unwrap(),
            }
        });
        assert_eq!(fake.did, ["list", "list", "web muted true", "read"]);
        assert_eq!(seen, [0, 0, 1]);
    }

    #[test]
    fn a_wish_waits_while_sessions_come_but_not_for_ever() {
        for (coming, did, failed) in [
            (2, ["list"; 3].as_slice(), false),
            (100, ["list"; 1 + LISTS].as_slice(), true),
        ] {
            let mut fake = Fake::default();
            let mut told = None;
            run(&mut fake, |look, _, done, marks, to| {
                if look == 1 {
                    to.send(set(1, Change::Muted(true), 1)).unwrap();
                }
                if look <= coming && told.is_none() {
                    // While that was listed.
                    marks.list();
                }
                if done.through == 1 && told.is_none() {
                    told = Some(done.muted == [(1, false)]);
                    to.send(Order::Stop).unwrap();
                }
            });
            assert_eq!(told, Some(failed));
            assert_eq!(fake.did[..did.len()], *did);
            assert!(fake.at.windows(2).all(|w| w[1] - w[0] >= GAP));
            let muted = fake.did.iter().any(|d| d == "web muted true");
            assert_eq!(muted, !failed);
        }
    }

    #[test]
    fn a_program_is_listed_again_before_a_change_when_not_all_is_listened_to() {
        for (wish, did) in [
            (set(1, Change::Percent(3), 1), ["list", "list", "web 0.03"]),
            // A device has no sessions to miss.
            (set(2, Change::Percent(3), 1), ["list", "a 0.03", "read"]),
        ] {
            let mut deaf = Fake::default().usual();
            deaf.again = true;
            let mut fake = Fake {
                lists: vec![Some(deaf)],
                ..Fake::default()
            };
            run(&mut fake, |look, _, done, _, to| {
                if look == 1 {
                    to.send(wish.clone()).unwrap();
                } else if done.through == 1 {
                    to.send(Order::Stop).unwrap();
                }
            });
            assert_eq!(fake.did[..3], did);
        }
    }

    #[test]
    fn of_two_tries_the_last_is_told_and_two_looks_are_never_close() {
        let mut fake = Fake::default();
        let (tx, rx) = channel();
        let marks = Marks::new(tx.clone());
        let mut worker = Worker::new(&mut fake, &marks, |_, _: &Done| 0);
        worker.look();
        for refuses in [true, false] {
            worker.mixer.refuses = refuses;
            tx.send(set(1, Change::Percent(3), 1)).unwrap();
            tx.send(set(1, Change::Muted(true), 2)).unwrap();
            // Before the next look is due.
            worker.next = None;
            assert!(worker.turn(&rx));
        }
        assert_eq!(worker.done.set, [(1, true)]);
        // What was taken stays so though a later one was not.
        worker.mixer.refuses = true;
        tx.send(set(1, Change::Percent(9), 3)).unwrap();
        worker.next = None;
        assert!(worker.turn(&rx));
        assert_eq!(worker.done.set, [(1, false)]);
        assert_eq!(worker.done.taken, [(1, 3)]);
        assert_eq!(worker.done.muted, [(1, true)]);
        // Something is to be listed again, but a volume was read only now.
        worker.look();
        worker.again = Some(Instant::now());
        assert!(worker.turn(&rx));
        assert_eq!(worker.mixer.did.last().unwrap(), "list");
        let at = &worker.mixer.at;
        assert!(at[at.len() - 1] - at[at.len() - 2] >= GAP);
    }

    #[test]
    fn what_is_soft_is_seen_as_well() {
        let all = [1.0, 0.5, 0.1, 0.01, 0.0011, 0.001, 0.0, 9.0, -1.0, f32::NAN].map(loud);
        assert_eq!(all, [100, 79, 38, 4, 0, 0, 0, 100, 0, 0]);
    }

    #[test]
    fn what_is_silent_for_long_is_told_of_no_more() {
        let mut meter = Meter::default();
        let began = Instant::now();
        let mut at = |ms: u64, peaks: &[(u32, f32)]| {
            let now = began + Duration::from_millis(ms);
            meter.take(peaks.iter().copied(), now)
        };
        assert_eq!(at(0, &[(1, 0.0)]), None, "it was not heard yet");
        // The loudest session of a program is what it is.
        let both = [(2, 0.1), (1, 1.0), (2, 0.01)];
        assert_eq!(at(100, &both), Some(vec![(1, 100), (2, 38)]));
        assert_eq!(at(200, &both), None, "nothing new is nothing told");
        assert_eq!(at(300, &[(1, 1.0), (2, 0.0)]), Some(vec![(1, 100), (2, 0)]));
        assert_eq!(at(3_199, &[(1, 1.0)]), None);
        assert_eq!(at(3_200, &[(1, 1.0)]), Some(vec![(1, 100)]));
        assert_eq!(at(3_300, &[]), Some(vec![(1, 0)]));
        assert_eq!(at(6_199, &[]), None);
        assert_eq!(at(6_200, &[]), Some(vec![]));
        assert_eq!(at(9_000, &[]), None);
    }

    #[test]
    fn it_listens_only_while_something_plays_and_not_too_often() {
        let mut fake = Fake::default();
        let (tx, rx) = channel();
        let marks = Marks::new(tx.clone());
        let mut worker = Worker::new(&mut fake, &marks, |_, _: &Done| 0);
        let told = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let into = told.clone();
        worker.sound = Box::new(move |levels| into.borrow_mut().push((Instant::now(), levels)));
        worker.look();
        assert_eq!(worker.listen, None);
        worker.mixer.peak = Some(0.1);
        worker.look();
        // A turn for each time it listens: nothing else is due.
        for peak in [0.1, 0.1, 1.0, 0.0] {
            worker.mixer.peak = Some(peak);
            assert!(worker.turn(&rx));
        }
        {
            let told = told.borrow();
            let levels: Vec<_> = told.iter().map(|(_, levels)| levels.clone()).collect();
            let both = |level| vec![(1, level), (2, level)];
            assert_eq!(levels, [both(38), both(100), both(0)]);
            assert!(told.windows(2).all(|w| w[1].0 - w[0].0 >= METER));
        }
        // What the person wishes is done meanwhile, and then looked at.
        let looks = worker.mixer.at.len();
        tx.send(set(1, Change::Percent(3), 1)).unwrap();
        let by = Instant::now() + Duration::from_secs(5);
        while worker.mixer.at.len() == looks {
            assert!(Instant::now() < by && worker.turn(&rx));
        }
        assert_eq!(worker.mixer.did[looks..], ["web 0.03", "read"]);
        // Silent for good, it listens less often as long as something plays, and then not at all.
        worker.meter.heard.clear();
        worker.listen();
        assert_eq!(told.borrow().last().unwrap().1, []);
        assert!(worker.listen.unwrap() > Instant::now() + METER);
        worker.mixer.peak = None;
        worker.look();
        worker.listen();
        assert_eq!(worker.listen, None);
    }

    #[test]
    fn a_wish_waits_for_windows_to_answer_also_when_the_panel_closes() {
        for closes in [false, true] {
            // From the back: the first answers.
            let mut lists: Vec<_> = (1..LISTS).map(|_| None).collect();
            lists.push(Some(Fake::default().usual()));
            let mut fake = Fake {
                lists,
                ..Fake::default()
            };
            run(&mut fake, |look, _, done, marks, to| {
                if look == 1 {
                    marks.list();
                    to.send(set(1, Change::Percent(3), 1)).unwrap();
                }
                if done.through == 1 || look == 1 && closes {
                    to.send(Order::Stop).unwrap();
                }
            });
            assert_eq!(fake.did[..5], ["list", "list", "list", "list", "web 0.03"]);
            assert!(fake.at.windows(2).all(|w| w[1] - w[0] >= GAP));
        }
    }

    #[test]
    fn a_device_that_stood_still_is_told_whatever_was_done_before_it() {
        let mut fake = Fake {
            step: 0.1,
            ..Fake::default()
        };
        let (to, orders) = channel();
        let marks = Marks::new(to);
        let mut told = Vec::new();
        let mut worker = Worker::new(&mut fake, &marks, |found, done: &Done| {
            let device = &found.unwrap()[0];
            told.push((device.percent, done.stood.clone()));
            0
        });
        worker.look();
        // Several with no look between them. The program is 1, the device 2.
        for all in [
            &[(2, 70), (2, 71)][..],
            &[(2, 72), (2, 77)],
            &[(2, 81), (1, 5)],
        ] {
            for (id, percent) in all {
                worker.wishes.push((*id, Change::Percent(*percent), 1));
                worker.fulfil(&orders, false);
            }
            worker.look();
        }
        worker.mixer.refuses = true;
        worker.wishes.push((2, Change::Percent(82), 1));
        worker.fulfil(&orders, false);
        worker.look();
        let still = |at| vec![(2, at)];
        assert_eq!(
            told,
            [
                (60, vec![]),
                (70, still(70)),
                (80, vec![]),
                (80, still(80)),
                (80, vec![])
            ]
        );
    }

    #[test]
    fn nothing_is_unmuted_before_its_volume_is_set() {
        let wishes = |muted| {
            let unmute = [Change::Percent(10), Change::Muted(muted)];
            unmute.into_iter().chain([Change::Percent(11)])
        };
        for (muted, refuses, did) in [
            (false, false, &["web 0.11", "web muted false"][..]),
            (true, false, &["web muted true", "web 0.11"]),
            // As loud as it was it stays muted, and that is told.
            (false, true, &["web 0.11"]),
        ] {
            let mut fake = Fake {
                volume: 1.0,
                refuses,
                ..Fake::default()
            };
            let mut told = Done::default();
            run(&mut fake, |look, _, done, _, to| {
                if look == 1 {
                    for (at, change) in wishes(muted).enumerate() {
                        to.send(set(1, change, at as u64 + 1)).unwrap();
                    }
                } else {
                    told = done.clone();
                    to.send(Order::Stop).unwrap();
                }
            });
            let changes: Vec<_> = fake.did.iter().filter(|d| d.starts_with("web")).collect();
            assert_eq!(changes, did);
            assert_eq!((told.through, told.muted), (3, vec![(1, !refuses)]));
        }
    }

    #[test]
    fn what_may_be_too_loud_is_tried_first_and_holds_back_the_rest() {
        let soft = Change::Percent(10);
        // The program has a session at 0% and one at 100%, or does not say, or is not all there.
        for (loudest, silent, gone) in [
            (Some(1.0), false, false),
            (None, true, false),
            (None, false, true),
        ] {
            for then in [(2, Change::Percent(100)), (1, Change::Muted(false))] {
                let mut fake = Fake {
                    loudest,
                    silent,
                    ..Fake::default()
                };
                let (to, orders) = channel();
                let marks = Marks::new(to);
                let mut worker = Worker::new(&mut fake, &marks, |_, _: &Done| 0);
                worker.look();
                worker.mixer.refuses_once = !gone;
                if gone {
                    worker.known.clear();
                }
                worker.wishes.extend([(then.0, then.1, 1), (1, soft, 2)]);
                worker.fulfil(&orders, false);
                let did = &worker.mixer.did[1..];
                assert!(did.iter().all(|d| d == "web 0.1"), "{did:?}");
                assert_eq!(did.len(), usize::from(!gone && !silent));
            }
        }
    }

    #[test]
    fn a_device_that_stays_louder_than_wished_is_not_unmuted_before_that_is_told() {
        let run = |device: f32, wishes: &[(u32, Change)]| {
            let mut fake = Fake {
                device: Some(device),
                step: 0.2,
                ..Fake::default()
            };
            let (to, orders) = channel();
            let marks = Marks::new(to);
            let mut worker = Worker::new(&mut fake, &marks, |_, _: &Done| 0);
            worker.look();
            for (id, change) in wishes {
                worker.wishes.push((*id, *change, 1));
                worker.fulfil(&orders, false);
            }
            worker.mixer.did.split_off(1)
        };
        let to = Change::Percent;
        let unmute = Change::Muted(false);
        // It stays at 20%, which is more than 11% and not more than 25%.
        assert_eq!(run(0.2, &[(2, to(11)), (2, unmute)]), ["a 0.11"]);
        // So it is when it goes there from below.
        assert_eq!(run(0.0, &[(2, to(11)), (2, unmute)]), ["a 0.11"]);
        assert_eq!(run(0.2, &[(2, to(11)), (1, to(90))]), ["a 0.11"]);
        assert_eq!(
            run(0.2, &[(2, to(25)), (2, unmute)]),
            ["a 0.25", "a muted false"]
        );
        // Dragged down and up again.
        assert_eq!(run(0.2, &[(2, to(11)), (2, to(60))]), ["a 0.11", "a 0.6"]);
    }

    #[test]
    fn what_happens_between_two_wishes_counts() {
        let done = |fake: &mut Fake, marks: &Marks, wishes: &[(u32, Change)]| {
            let (_to, orders) = channel();
            let mut worker = Worker::new(fake, marks, |_, _: &Done| 0);
            worker.look();
            let wishes = wishes.iter().map(|(id, change)| (*id, *change, 1));
            worker.wishes.extend(wishes);
            worker.fulfil(&orders, false);
            worker.mixer.did.split_off(1)
        };
        let marks = || std::sync::Arc::new(Marks::new(channel().0));
        let (soft, to_90) = (Change::Percent(10), Change::Percent(90));
        let unmute = Change::Muted(false);
        // The device was to be quieter, and is to be louder since someone turned it down: not while the program is loud.
        let loud = || Fake {
            volume: 1.0,
            device: Some(1.0),
            ..Fake::default()
        };
        let mut fake = Fake {
            refuses_once: true,
            moved: Some(0.05),
            ..loud()
        };
        assert_eq!(
            done(&mut fake, &marks(), &[(1, soft), (2, to_90)]),
            ["web 0.1"]
        );
        // A session of the program comes, and nobody knows how loud it is.
        let both = marks();
        let mut fake = Fake {
            comes: Some(both.clone()),
            ..loud()
        };
        assert_eq!(
            done(&mut fake, &both, &[(1, soft), (2, unmute)]),
            ["web 0.1"]
        );
        let both = marks();
        let mut fake = Fake {
            comes: Some(both.clone()),
            ..loud()
        };
        assert_eq!(
            done(&mut fake, &both, &[(1, Change::Muted(true)), (2, unmute)]),
            ["web muted true"]
        );
        // Almost silent is not silent.
        let mut fake = Fake {
            volume: 0.004,
            refuses_once: true,
            ..Fake::default()
        };
        let silent = Change::Percent(0);
        assert_eq!(
            done(&mut fake, &marks(), &[(1, silent), (1, unmute)]),
            ["web 0"]
        );
        assert_eq!(
            done(&mut loud(), &marks(), &[(1, soft), (2, unmute)]).len(),
            2
        );
    }

    #[test]
    fn a_device_that_does_not_tell_is_not_set_and_no_program_on_it_is_louder() {
        let mut fake = Fake {
            loudest: Some(1.0),
            deaf: true,
            ..Fake::default()
        };
        let (to, orders) = channel();
        let marks = Marks::new(to);
        let mut worker = Worker::new(&mut fake, &marks, |_, _: &Done| 0);
        worker.look();
        for device in [10, 100] {
            let device = Change::Percent(device);
            let both = Change::Percent(10);
            worker.wishes.extend([(1, both, 1), (2, device, 2)]);
            worker.fulfil(&orders, false);
            assert_eq!(worker.done.set, [(2, false), (1, false)]);
        }
        assert_eq!(worker.mixer.did, ["list"]);
        // It is silenced all the same.
        worker.wishes.push((2, Change::Percent(0), 3));
        worker.fulfil(&orders, false);
        assert_eq!(worker.mixer.did[1..], ["a 0"]);
    }

    #[test]
    fn what_is_wished_during_a_look_takes_the_place_of_what_waits() {
        for stop in [false, true] {
            let mut fake = Fake::default();
            run(&mut fake, |look, _, done, marks, to| match look {
                1 => {
                    to.send(set(1, Change::Percent(100), 1)).unwrap();
                    to.send(set(1, Change::Muted(false), 2)).unwrap();
                    marks.list();
                }
                2 => {
                    assert_eq!(done.through, 0, "both wait for this look");
                    to.send(set(1, Change::Percent(10), 3)).unwrap();
                    if stop {
                        to.send(Order::Stop).unwrap();
                        to.send(set(1, Change::Percent(90), 4)).unwrap();
                    }
                }
                _ => to.send(Order::Stop).unwrap(),
            });
            let changes = fake.did.iter().filter(|d| d.starts_with("web"));
            assert!(changes.eq(["web 0.1", "web muted false"]));
        }
    }

    #[test]
    fn what_was_refused_holds_back_what_was_wished_before_it_was_told() {
        use std::cell::Cell;
        let (mute, unmute) = (Change::Muted(true), Change::Muted(false));
        let (soft, loud) = (Change::Percent(10), Change::Percent(100));
        // The program is 1, the device 2: one is heard through the other. What is quieter is done all the same.
        for (one, other) in [(1, 1), (1, 2), (2, 1), (2, 2)] {
            // A newer volume is what counts, unless it is another's.
            let another = usize::from(one != other);
            for (first, then, held) in [
                (soft, unmute, 1),
                (mute, loud, 1),
                (soft, loud, another),
                (mute, soft, 0),
                (mute, Change::Percent(0), 0),
                // It was to be louder, and is not.
                (Change::Percent(90), unmute, 0),
                (soft, mute, 0),
            ] {
                for between in ["nothing", "a turn", "a look", "a stop"] {
                    let mut fake = Fake {
                        volume: 0.5,
                        ..Fake::default()
                    };
                    let (to, orders) = channel();
                    let marks = Marks::new(to);
                    let made = Cell::new(0);
                    let mut worker = Worker::new(&mut fake, &marks, |_, _: &Done| made.get());
                    worker.look();
                    made.set(2);
                    // Only what comes first is refused.
                    worker.mixer.refuses_once = true;
                    worker.wishes.push((one, first, 1));
                    if between != "nothing" {
                        worker.through = 1;
                        worker.fulfil(&orders, false);
                    }
                    if between == "a look" || between == "a stop" {
                        marks.list();
                    }
                    worker.wishes.push((other, then, 2));
                    worker.through = 2;
                    worker.fulfil(&orders, between == "a stop");
                    if between == "a look" {
                        assert_eq!(worker.wishes.len(), 1, "it waits for the look");
                        std::thread::sleep(GAP);
                        worker.fulfil(&orders, false);
                    }
                    let changes = |d: &&String| *d != "list" && *d != "read";
                    let did = |fake: &Fake| fake.did.iter().filter(changes).count();
                    let what = format!("{one} {first:?}, {between}, {other} {then:?}");
                    assert_eq!(did(worker.mixer), 2 - held, "{what}");
                    // Told, the person asks again.
                    worker.look();
                    worker.wishes.push((other, then, 3));
                    worker.through = 3;
                    worker.fulfil(&orders, false);
                    assert_eq!(did(worker.mixer), 3 - held, "{what}");
                    assert!(worker.refused.is_empty());
                }
            }
        }
        // It need not be muted any more, so its volume is set, and then it is heard.
        let mut fake = Fake::default();
        let (to, orders) = channel();
        let marks = Marks::new(to);
        let mut worker = Worker::new(&mut fake, &marks, |_, _: &Done| 0);
        worker.look();
        worker.mixer.refuses_once = true;
        worker.wishes.push((1, mute, 1));
        worker.fulfil(&orders, false);
        worker.wishes.extend([(1, unmute, 2), (1, loud, 3)]);
        worker.fulfil(&orders, false);
        assert_eq!(worker.mixer.did[2..], ["web 1", "web muted false"]);
    }

    #[test]
    fn a_slider_that_is_dragged_does_not_list_each_time() {
        // Something is never listened to.
        let deaf = || {
            let mut listing = Fake::default().usual();
            listing.again = true;
            Some(listing)
        };
        let mut fake = Fake {
            lists: (0..100).map(|_| deaf()).collect(),
            ..Fake::default()
        };
        run(&mut fake, |look, _, done, _, to| {
            let to = to.clone();
            if look == 1 {
                // More than one a millisecond, for several times the least time between two looks.
                std::thread::spawn(move || {
                    for number in 1..=200 {
                        let percent = Change::Percent(number as i32 % 100);
                        if to.send(set(1, percent, number)).is_err() {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(1));
                    }
                });
            } else if done.through == 200 {
                to.send(Order::Stop).unwrap();
            }
        });
        // The last look of all may be one for the volumes only.
        let lists = fake.did.iter().filter(|d| *d == "list").count();
        assert!(lists > 2);
        assert!(fake.at.windows(2).all(|w| w[1] - w[0] >= GAP));
        let last = fake.did.iter().rfind(|d| d.starts_with("web"));
        assert_eq!(last.unwrap(), "web 0");
    }

    #[test]
    fn a_wish_for_a_program_that_is_not_all_there_is_refused() {
        let usual = || Fake::default().usual();
        let mut part = usual();
        (part.outputs[0].whole, part.again) = (false, true);
        let mut lost = usual();
        (lost.outputs[0].sessions[0].known, lost.again) = (false, true);
        for listing in [part, lost] {
            let mut fake = Fake {
                lists: vec![Some(listing), Some(usual())],
                ..Fake::default()
            };
            let mut told = Vec::new();
            run(&mut fake, |look, _, done, marks, to| match look {
                1 => {
                    marks.list();
                    to.send(set(1, Change::Percent(3), 1)).unwrap();
                    to.send(set(1, Change::Muted(false), 2)).unwrap();
                    to.send(set(2, Change::Percent(5), 3)).unwrap();
                }
                2 => {}
                _ => {
                    told = done.set.clone();
                    assert_eq!(done.muted, [(1, false)]);
                    to.send(Order::Stop).unwrap();
                }
            });
            assert_eq!(fake.did, ["list", "list", "a 0.05", "read"]);
            assert_eq!(told, [(2, true), (1, false)]);
        }
    }

    #[test]
    fn a_percentage_that_was_refused_is_told_once() {
        let mut fake = Fake {
            refuses: true,
            ..Fake::default()
        };
        let mut seen = Vec::new();
        run(&mut fake, |look, _, done, marks, to| {
            seen.push(done.clone());
            match look {
                1 => {
                    to.send(set(1, Change::Percent(3), 1)).unwrap();
                    to.send(set(1, Change::Muted(true), 2)).unwrap();
                }
                2 => marks.read(),
                _ => to.send(Order::Stop).unwrap(),
            }
        });
        let missing = false;
        let done = |through, set: Vec<_>| Done {
            through,
            muted: set.iter().map(|(id, _)| (*id, false)).collect(),
            set,
            taken: Vec::new(),
            stood: Vec::new(),
            missing,
        };
        assert_eq!(
            seen,
            [done(0, vec![]), done(2, vec![(1, false)]), done(2, vec![])]
        );
    }
}
